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

/// A row of the `Students` table.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Student {
    pub student_id: String,
    pub name: String,
    pub status: String,
    pub eligible: bool,
    pub tuition_status: String,
    pub max_credits: u32,
}

/// One meeting slot of a section, e.g. `MON 09:00-11:50`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Slot {
    pub day: String,
    pub start: String,
    pub end: String,
}

/// Result of a student check Lambda. `reason` is set only when `ok` is false.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct CheckResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl CheckResult {
    pub fn from_rule(rule: Result<(), &'static str>) -> Self {
        match rule {
            Ok(()) => CheckResult {
                ok: true,
                reason: None,
            },
            Err(reason) => CheckResult {
                ok: false,
                reason: Some(reason.to_string()),
            },
        }
    }
}

/// One course of the academic history (`AcademicHistory` table).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub course_id: String,
    /// `PASSED`, `FAILED` or `IN_PROGRESS`.
    pub status: String,
}

/// A course the student is already enrolled in this semester (`Enrollments` table).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EnrolledCourse {
    pub course_id: String,
    pub section_id: String,
    pub credits: u32,
    pub schedule: Vec<Slot>,
}

/// Everything later steps need to know about the student, loaded once.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StudentContext {
    pub max_credits: u32,
    pub registered_credits: u32,
    pub history: Vec<HistoryEntry>,
    pub enrollments: Vec<EnrolledCourse>,
}

// ---------------------------------------------------------------------------
// WP4: course evaluation, planning, enrolment and the final result
// ---------------------------------------------------------------------------

/// Outcome of one requested course. Serialised as `APPROVED` / `REJECTED`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ItemStatus {
    Approved,
    Rejected,
}

/// Status of a whole registration request.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RequestStatus {
    Processing,
    Approved,
    PartiallyApproved,
    Rejected,
    Failed,
}

/// A row of the `Courses` table.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Course {
    pub course_id: String,
    pub name: String,
    pub credits: u32,
    #[serde(default)]
    pub prerequisites: Vec<String>,
}

/// A row of the `Sections` table.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub course_id: String,
    pub section_id: String,
    pub semester: String,
    pub max_capacity: u32,
    pub enrolled_count: u32,
    pub schedule: Vec<Slot>,
}

/// Result of `check_course` for one requested course.
/// `credits` and `schedule` are filled only when `ok` is true.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CourseCheck {
    pub course_id: String,
    pub section_id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default)]
    pub credits: u32,
    #[serde(default)]
    pub schedule: Vec<Slot>,
}

/// The planning decision for one course, in request order.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ItemDecision {
    pub course_id: String,
    pub section_id: String,
    pub status: ItemStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default)]
    pub credits: u32,
    #[serde(default)]
    pub schedule: Vec<Slot>,
}

/// The final result of one course (also what `enroll_course` returns).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ItemResult {
    pub course_id: String,
    pub section_id: String,
    pub status: ItemStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The final result of a registration request, stored in `Registrations`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FinalResult {
    pub status: RequestStatus,
    pub items: Vec<ItemResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejection_reason: Option<String>,
}
