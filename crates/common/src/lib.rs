//! Shared building blocks for all Lambda functions.

pub mod config;
pub mod conflicts;
pub mod db;
pub mod enroll;
pub mod error;
pub mod fault;
pub mod models;
pub mod outcome;
pub mod report;
pub mod rules;
pub mod validation;

pub use error::AppError;

/// Structured JSON logging for Lambda (one JSON object per line).
pub fn init_tracing() {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_target(false)
        .without_time()
        .init();
}

/// Current time as an ISO-8601 UTC string, e.g. `2026-12-21T09:41:07.123Z`.
/// The string sorts in time order, so it can be used as a DynamoDB sort key.
pub fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
