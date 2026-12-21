//! Controlled fault injection for the tests T9 and T10.
//!
//! A request can carry `"simulateFailure": {"step", "type", "times"}`. It is
//! honoured only when `FAULT_INJECTION_ENABLED=true`, and only for the Lambda
//! whose step name matches. There is no randomness: the behaviour depends on
//! the request data and on an attempt counter stored in DynamoDB.
//!
//! - `PERMANENT`: always fails with `PermanentError` (Catch path).
//! - `TRANSIENT`: fails with `TransientError` for the first `times` attempts
//!   and succeeds afterwards (Retry path).

use aws_sdk_dynamodb::types::{AttributeValue, ReturnValue};
use aws_sdk_dynamodb::Client;

use crate::config::{flag_enabled, require_env};
use crate::db::transient;
use crate::models::SimulateFailure;
use crate::AppError;

/// Step names used in `simulateFailure.step`.
pub mod step {
    pub const LOAD_REQUEST: &str = "LOAD_REQUEST";
    pub const CLAIM_REGISTRATION: &str = "CLAIM_REGISTRATION";
    pub const CHECK_ELIGIBILITY: &str = "CHECK_ELIGIBILITY";
    pub const CHECK_TUITION: &str = "CHECK_TUITION";
    pub const LOAD_STUDENT_CONTEXT: &str = "LOAD_STUDENT_CONTEXT";
    pub const NOTIFY: &str = "NOTIFY";
}

/// Where the attempt counters live and whether injection is switched on.
pub struct FaultInjector {
    pub ddb: Client,
    pub table: String,
    pub enabled: bool,
}

impl FaultInjector {
    /// Reads `FAULT_INJECTION_TABLE` and `FAULT_INJECTION_ENABLED` from the environment.
    pub fn from_env(ddb: Client) -> Result<Self, AppError> {
        Ok(FaultInjector {
            ddb,
            table: require_env("FAULT_INJECTION_TABLE")?,
            enabled: flag_enabled("FAULT_INJECTION_ENABLED"),
        })
    }

    /// Fails on purpose if the request asks for it at this `step`.
    pub async fn inject(
        &self,
        registration_id: &str,
        simulate: Option<&SimulateFailure>,
        step: &str,
    ) -> Result<(), AppError> {
        let Some(fault) = simulate.filter(|f| self.enabled && f.step == step) else {
            return Ok(());
        };
        match fault.kind.as_str() {
            "PERMANENT" => Err(AppError::Permanent(format!(
                "injected permanent failure at {step}"
            ))),
            "TRANSIENT" => {
                let attempt = self.next_attempt(registration_id, step).await?;
                if transient_should_fail(attempt, fault.times) {
                    Err(AppError::Transient(format!(
                        "injected transient failure at {step} (attempt {attempt} of {})",
                        fault.times
                    )))
                } else {
                    Ok(())
                }
            }
            _ => Ok(()),
        }
    }

    /// Atomically increments and returns the attempt counter (1 for the first call).
    async fn next_attempt(&self, registration_id: &str, step: &str) -> Result<u32, AppError> {
        let response = self
            .ddb
            .update_item()
            .table_name(&self.table)
            .key(
                "faultKey",
                AttributeValue::S(format!("{registration_id}#{step}")),
            )
            .update_expression("ADD attempts :one")
            .expression_attribute_values(":one", AttributeValue::N("1".into()))
            .return_values(ReturnValue::UpdatedNew)
            .send()
            .await
            .map_err(transient("fault counter"))?;

        response
            .attributes()
            .and_then(|a| a.get("attempts"))
            .and_then(|v| v.as_n().ok())
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| AppError::Permanent("fault counter has no attempts value".into()))
    }
}

/// `times` transient failures, then success.
pub fn transient_should_fail(attempt: u32, times: u32) -> bool {
    attempt <= times
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fails_exactly_times_attempts() {
        let results: Vec<bool> = (1..=4).map(|a| transient_should_fail(a, 2)).collect();
        assert_eq!(results, [true, true, false, false]);
    }

    #[test]
    fn zero_times_never_fails() {
        assert!(!transient_should_fail(1, 0));
    }
}
