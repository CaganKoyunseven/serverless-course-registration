//! `load_request`: reads the uploaded registration file from S3, parses it and
//! validates its structure.
//!
//! Output contract (consumed by the state machine):
//! - `valid = true`  -> `request` holds the parsed request
//! - `valid = false` -> `reason` holds a reject reason (business rejection)
//! - unreadable / non-JSON file -> `ValidationError` (caught by the workflow)
//! - S3 service problems -> `TransientError` (retried by the workflow)

use aws_sdk_s3::Client;
use common::config::{flag_enabled, require_env};
use common::models::RegistrationRequest;
use common::validation::validate_request;
use common::AppError;
use lambda_runtime::{service_fn, Diagnostic, Error, LambdaEvent};
use serde::{Deserialize, Serialize};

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
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_target(false)
        .without_time()
        .init();

    let config = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
    let client = Client::new(&config);

    lambda_runtime::run(service_fn(|event: LambdaEvent<Input>| {
        let client = client.clone();
        async move {
            handler(&client, event.payload)
                .await
                .map_err(Diagnostic::from)
        }
    }))
    .await
}

async fn handler(client: &Client, input: Input) -> Result<Output, AppError> {
    tracing::info!(key = %input.key, "loading registration file");

    let active_semester = require_env("ACTIVE_SEMESTER")?;

    let object = client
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

    inject_fault(&request)?;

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

/// WP1 spike only: an injected failure for this step always fails, so the
/// workflow's Retry (TransientError) and Catch paths can be demonstrated.
/// The attempt counter (`times`) arrives with the FaultInjection table in WP3.
fn inject_fault(request: &RegistrationRequest) -> Result<(), AppError> {
    if !flag_enabled("FAULT_INJECTION_ENABLED") {
        return Ok(());
    }
    match &request.simulate_failure {
        Some(f) if f.step == "LOAD_REQUEST" => match f.kind.as_str() {
            "TRANSIENT" => Err(AppError::Transient("injected transient failure".into())),
            "PERMANENT" => Err(AppError::Permanent("injected permanent failure".into())),
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}
