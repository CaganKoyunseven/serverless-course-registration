//! `send_notification`: simulated notification to the student.
//!
//! No real e-mail or SMS is sent: the message is built and logged (student and
//! registration ids only, never personal data) and `notificationStatus = SENT`
//! is stored. Fault injection (`step = NOTIFY`, `PERMANENT`) makes this step
//! fail on purpose so the workflow can show decision D11: the registration
//! result stays as it is and only `notificationStatus` becomes `FAILED`.

use aws_sdk_dynamodb::types::AttributeValue;
use aws_sdk_dynamodb::Client;
use common::config::require_env;
use common::fault::{step, FaultInjector};
use common::models::{FinalResult, ItemStatus, RegistrationRequest};
use common::{db, AppError};
use lambda_runtime::{service_fn, Diagnostic, Error, LambdaEvent};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
struct Input {
    request: RegistrationRequest,
    result: FinalResult,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Output {
    notification_status: &'static str,
    message: String,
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

/// One readable line, e.g. `Registration REG-1 for STU-101: PARTIALLY_APPROVED (2 approved, 1 rejected)`.
fn build_message(request: &RegistrationRequest, result: &FinalResult) -> String {
    let approved = result
        .items
        .iter()
        .filter(|i| i.status == ItemStatus::Approved)
        .count();
    let rejected = result.items.len() - approved;
    // `{:?}` prints the enum variant name; the serde name is the upper-case one.
    let status = serde_json::to_value(result.status)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
    format!(
        "Registration {} for {}: {status} ({approved} approved, {rejected} rejected)",
        request.registration_id, request.student_id
    )
}

async fn handler(ctx: &Context, input: Input) -> Result<Output, AppError> {
    let request = &input.request;
    ctx.faults
        .inject(
            &request.registration_id,
            request.simulate_failure.as_ref(),
            step::NOTIFY,
        )
        .await?;

    let message = build_message(request, &input.result);
    tracing::info!(%message, "notification sent (simulated)");

    ctx.ddb
        .update_item()
        .table_name(&ctx.registrations_table)
        .key(
            "registrationId",
            AttributeValue::S(request.registration_id.clone()),
        )
        .update_expression("SET notificationStatus = :sent")
        .expression_attribute_values(":sent", AttributeValue::S("SENT".into()))
        .send()
        .await
        .map_err(db::transient("store notification status"))?;

    Ok(Output {
        notification_status: "SENT",
        message,
    })
}
