//! Error type shared by every Lambda.
//!
//! Step Functions Retry/Catch rules match on the Lambda `errorType`, so each
//! variant maps to one fixed name: `TransientError`, `PermanentError` or
//! `ValidationError`. The ASL definitions must use exactly these names.

use lambda_runtime::Diagnostic;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// Temporary problem (throttling, timeout, 5xx). Safe to retry.
    #[error("{0}")]
    Transient(String),
    /// Retrying will not help (bug, missing configuration, injected failure).
    #[error("{0}")]
    Permanent(String),
    /// The input itself is malformed.
    #[error("{0}")]
    Validation(String),
}

impl AppError {
    pub const TRANSIENT: &'static str = "TransientError";
    pub const PERMANENT: &'static str = "PermanentError";
    pub const VALIDATION: &'static str = "ValidationError";

    /// The `errorType` value that Step Functions sees.
    pub fn error_type(&self) -> &'static str {
        match self {
            AppError::Transient(_) => Self::TRANSIENT,
            AppError::Permanent(_) => Self::PERMANENT,
            AppError::Validation(_) => Self::VALIDATION,
        }
    }
}

impl From<AppError> for Diagnostic {
    fn from(err: AppError) -> Self {
        Diagnostic {
            error_type: err.error_type().into(),
            error_message: err.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_each_variant_to_its_error_type() {
        let cases = [
            (AppError::Transient("t".into()), "TransientError"),
            (AppError::Permanent("p".into()), "PermanentError"),
            (AppError::Validation("v".into()), "ValidationError"),
        ];
        for (err, expected) in cases {
            let diag: Diagnostic = err.into();
            assert_eq!(diag.error_type, expected);
        }
    }
}
