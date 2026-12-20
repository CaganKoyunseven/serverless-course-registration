//! Data shapes shared between Lambdas and the state machine (JSON, camelCase).

use serde::{Deserialize, Serialize};

/// One registration request file uploaded to S3.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RegistrationRequest {
    pub registration_id: String,
    pub student_id: String,
    pub semester: String,
    pub courses: Vec<CourseRequest>,
    /// Test-only fault injection, honoured only when
    /// `FAULT_INJECTION_ENABLED=true` (see README, "Fault injection").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub simulate_failure: Option<SimulateFailure>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CourseRequest {
    pub course_id: String,
    pub section_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SimulateFailure {
    /// Which step should fail, e.g. `LOAD_REQUEST`.
    pub step: String,
    /// `TRANSIENT` or `PERMANENT`.
    #[serde(rename = "type")]
    pub kind: String,
    /// How many attempts fail before one succeeds (used from WP3 on).
    #[serde(default)]
    pub times: u32,
}
