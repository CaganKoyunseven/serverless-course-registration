//! `load_request`: reads the uploaded registration file from S3, parses it and
//! validates its structure.
//!
//! Output contract (consumed by the state machine):
//! - `valid = true`  -> `request` holds the parsed request
//! - `valid = false` -> `reason` holds a reject reason (business rejection)
//! - unreadable / non-JSON file -> `ValidationError` (caught by the workflow)
//! - S3 service problems -> `TransientError` (retried by the workflow)

use aws_sdk_s3::Client;
use common::config::require_env;
use common::fault::{step, FaultInjector};
use common::models::RegistrationRequest;
use common::validation::validate_request;
use common::{db, AppError};
use lambda_runtime::{service_fn, Diagnostic, Error, LambdaEvent};
use serde::{Deserialize, Serialize};

struct Context {
    s3: Client,
    faults: FaultInjector,
}

#[derive(Debug, Deserialize)]
struct Input {
    bucket: String,
    key: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Output {
    valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    request: Option<RegistrationRequest>,
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    common::init_tracing();

    let config = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
    let ctx = Context {
        s3: Client::new(&config),
        faults: FaultInjector::from_env(db::client().await)?,
    };
    let ctx = &ctx;

    lambda_runtime::run(service_fn(move |event: LambdaEvent<Input>| async move {
        handler(ctx, event.payload).await.map_err(Diagnostic::from)
    }))
    .await
}

async fn handler(ctx: &Context, input: Input) -> Result<Output, AppError> {
    tracing::info!(key = %input.key, "loading registration file");

    let active_semester = require_env("ACTIVE_SEMESTER")?;

    let object = ctx
        .s3
        .get_object()
        .bucket(&input.bucket)
        .key(&input.key)
        .send()
        .await
        .map_err(|e| AppError::Transient(format!("S3 get_object failed: {e}")))?;

    let bytes = object
        .body
        .collect()
        .await
        .map_err(|e| AppError::Transient(format!("S3 body read failed: {e}")))?
        .into_bytes();

    let request: RegistrationRequest = serde_json::from_slice(&bytes)
        .map_err(|e| AppError::Validation(format!("file is not a valid request: {e}")))?;

    ctx.faults
        .inject(
            &request.registration_id,
            request.simulate_failure.as_ref(),
            step::LOAD_REQUEST,
        )
        .await?;

    match validate_request(&request, &active_semester) {
        Ok(()) => Ok(Output {
            valid: true,
            reason: None,
            request: Some(request),
        }),
        Err(reason) => {
            tracing::warn!(%reason, "request rejected by validation");
            Ok(Output {
                valid: false,
                reason: Some(reason),
                request: None,
            })
        }
    }
}
