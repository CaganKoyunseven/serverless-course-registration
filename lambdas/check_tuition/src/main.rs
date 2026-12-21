//! `check_tuition`: the student's tuition must be fully paid (`PAID`).
//!
//! Input: the registration request. Output: `{ "ok": bool, "reason"?: string }`.
//! A missing student or unpaid tuition is a business answer (`ok = false`), not an error.

use aws_sdk_dynamodb::Client;
use common::config::require_env;
use common::fault::{step, FaultInjector};
use common::models::{CheckResult, RegistrationRequest};
use common::{db, rules, AppError};
use lambda_runtime::{service_fn, Diagnostic, Error, LambdaEvent};

struct Context {
    ddb: Client,
    students_table: String,
    faults: FaultInjector,
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    common::init_tracing();
    let ddb = db::client().await;
    let ctx = Context {
        students_table: require_env("STUDENTS_TABLE")?,
        faults: FaultInjector::from_env(ddb.clone())?,
        ddb,
    };
    let ctx = &ctx;

    lambda_runtime::run(service_fn(
        move |event: LambdaEvent<RegistrationRequest>| async move {
            handler(ctx, event.payload).await.map_err(Diagnostic::from)
        },
    ))
    .await
}

async fn handler(ctx: &Context, request: RegistrationRequest) -> Result<CheckResult, AppError> {
    ctx.faults
        .inject(
            &request.registration_id,
            request.simulate_failure.as_ref(),
            step::CHECK_TUITION,
        )
        .await?;

    let student = db::get_student(&ctx.ddb, &ctx.students_table, &request.student_id).await?;
    let result = CheckResult::from_rule(rules::tuition(student.as_ref()));
    tracing::info!(registration = %request.registration_id, ok = result.ok, "tuition checked");
    Ok(result)
}
