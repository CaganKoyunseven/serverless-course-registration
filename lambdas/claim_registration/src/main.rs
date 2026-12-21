//! `claim_registration`: the idempotency gate of the workflow.
//!
//! A conditional `PutItem` (`attribute_not_exists(registrationId)`) creates the
//! registration record with status `PROCESSING`. If the record already exists,
//! the request is a duplicate: nothing is processed again, the original record
//! is kept and its `duplicateAttempts` counter is incremented.
//!
//! Input: `{ "request": <registration request>, "sourceKey": "<s3 key>" }`.
//! Output: `{ "duplicate": bool }`.

use aws_sdk_dynamodb::types::AttributeValue;
use aws_sdk_dynamodb::Client;
use common::config::require_env;
use common::fault::{step, FaultInjector};
use common::models::RegistrationRequest;
use common::{db, now_iso, AppError};
use lambda_runtime::{service_fn, Diagnostic, Error, LambdaEvent};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    request: RegistrationRequest,
    source_key: String,
}

#[derive(Debug, Serialize)]
struct Output {
    duplicate: bool,
}

struct Context {
    ddb: Client,
    registrations_table: String,
    faults: FaultInjector,
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    common::init_tracing();
    let ddb = db::client().await;
    let ctx = Context {
        registrations_table: require_env("REGISTRATIONS_TABLE")?,
        faults: FaultInjector::from_env(ddb.clone())?,
        ddb,
    };
    let ctx = &ctx;

    lambda_runtime::run(service_fn(move |event: LambdaEvent<Input>| async move {
        handler(ctx, event.payload).await.map_err(Diagnostic::from)
    }))
    .await
}

async fn handler(ctx: &Context, input: Input) -> Result<Output, AppError> {
    let request = &input.request;
    ctx.faults
        .inject(
            &request.registration_id,
            request.simulate_failure.as_ref(),
            step::CLAIM_REGISTRATION,
        )
        .await?;

    let key = AttributeValue::S(request.registration_id.clone());
    let put = ctx
        .ddb
        .put_item()
        .table_name(&ctx.registrations_table)
        .item("registrationId", key.clone())
        .item("studentId", AttributeValue::S(request.student_id.clone()))
        .item("semester", AttributeValue::S(request.semester.clone()))
        .item("status", AttributeValue::S("PROCESSING".into()))
        .item("sourceKey", AttributeValue::S(input.source_key.clone()))
        .item("receivedAt", AttributeValue::S(now_iso()))
        .item("duplicateAttempts", AttributeValue::N("0".into()))
        .condition_expression("attribute_not_exists(registrationId)")
        .send()
        .await;

    match put {
        Ok(_) => {
            tracing::info!(registration = %request.registration_id, "registration claimed");
            Ok(Output { duplicate: false })
        }
        Err(e)
            if e.as_service_error()
                .is_some_and(|s| s.is_conditional_check_failed_exception()) =>
        {
            ctx.ddb
                .update_item()
                .table_name(&ctx.registrations_table)
                .key("registrationId", key)
                .update_expression("ADD duplicateAttempts :one")
                .expression_attribute_values(":one", AttributeValue::N("1".into()))
                .send()
                .await
                .map_err(db::transient("count duplicate"))?;
            tracing::warn!(registration = %request.registration_id, "duplicate request ignored");
            Ok(Output { duplicate: true })
        }
        Err(e) => Err(db::transient("claim registration")(e)),
    }
}
