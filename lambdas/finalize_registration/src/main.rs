//! `finalize_registration`: computes the final result and stores it.
//!
//! Input: the request, plus either a request-level `rejectionReason` or the
//! planning `decisions` and the `enrollResults` of the enrolment Map.
//! The result (status, per-course items, `processedAt`) is written to the
//! `Registrations` record that `claim_registration` created.

use aws_sdk_dynamodb::types::AttributeValue;
use aws_sdk_dynamodb::Client;
use common::config::require_env;
use common::models::{FinalResult, ItemDecision, ItemResult, RegistrationRequest};
use common::outcome::finalize;
use common::{db, now_iso, AppError};
use lambda_runtime::{service_fn, Diagnostic, Error, LambdaEvent};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    request: RegistrationRequest,
    rejection_reason: Option<String>,
    #[serde(default)]
    decisions: Vec<ItemDecision>,
    #[serde(default)]
    enroll_results: Vec<ItemResult>,
}

struct Context {
    ddb: Client,
    registrations_table: String,
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    common::init_tracing();
    let ctx = Context {
        registrations_table: require_env("REGISTRATIONS_TABLE")?,
        ddb: db::client().await,
    };
    let ctx = &ctx;

    lambda_runtime::run(service_fn(move |event: LambdaEvent<Input>| async move {
        handler(ctx, event.payload).await.map_err(Diagnostic::from)
    }))
    .await
}

async fn handler(ctx: &Context, input: Input) -> Result<FinalResult, AppError> {
    let result = finalize(
        &input.request.courses,
        input.rejection_reason.as_deref(),
        &input.decisions,
        &input.enroll_results,
    );

    let status = serde_dynamo::to_attribute_value(result.status)
        .map_err(|e| AppError::Permanent(format!("cannot encode status: {e}")))?;
    let items = serde_dynamo::to_attribute_value(&result.items)
        .map_err(|e| AppError::Permanent(format!("cannot encode items: {e}")))?;

    // `status` and `items` are reserved words in DynamoDB expressions, hence the aliases.
    let mut update = ctx
        .ddb
        .update_item()
        .table_name(&ctx.registrations_table)
        .key(
            "registrationId",
            AttributeValue::S(input.request.registration_id.clone()),
        )
        .condition_expression("attribute_exists(registrationId)")
        .expression_attribute_names("#status", "status")
        .expression_attribute_names("#items", "items")
        .expression_attribute_values(":status", status)
        .expression_attribute_values(":items", items)
        .expression_attribute_values(":now", AttributeValue::S(now_iso()));

    update = match &result.rejection_reason {
        Some(reason) => update
            .update_expression(
                "SET #status = :status, #items = :items, processedAt = :now, rejectionReason = :reason",
            )
            .expression_attribute_values(":reason", AttributeValue::S(reason.clone())),
        None => update
            .update_expression("SET #status = :status, #items = :items, processedAt = :now"),
    };

    update.send().await.map_err(|e| {
        let missing = e
            .as_service_error()
            .is_some_and(|s| s.is_conditional_check_failed_exception());
        if missing {
            AppError::Permanent("registration record does not exist".into())
        } else {
            db::transient("finalize registration")(e)
        }
    })?;

    tracing::info!(
        registration = %input.request.registration_id,
        status = ?result.status,
        "registration finalized"
    );
    Ok(result)
}
