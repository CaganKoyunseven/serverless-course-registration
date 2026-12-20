//! Runtime configuration read from environment variables set in `template.yaml`.

use crate::AppError;

/// Reads a required environment variable.
pub fn require_env(name: &str) -> Result<String, AppError> {
    std::env::var(name).map_err(|_| AppError::Permanent(format!("missing env var {name}")))
}

/// `true` only when the variable is exactly `"true"`.
pub fn flag_enabled(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| v == "true")
}
