//! `resolve_conflicts`: the planning pass over the whole request.
//!
//! It needs all course checks at once (a conflict is between two courses), so
//! it runs after the per-course Map, not inside it. It does no I/O; the rules
//! live in `common::conflicts` and are unit tested there.
//!
//! Output: every decision in request order, the approved ones separately
//! (`toEnroll`, the input of the enrolment Map) and their count.

use common::conflicts::{resolve, PlanInput};
use common::models::{CourseCheck, CourseRequest, EnrolledCourse, ItemDecision, ItemStatus};
use common::AppError;
use lambda_runtime::{service_fn, Diagnostic, Error, LambdaEvent};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    courses: Vec<CourseRequest>,
    checks: Vec<CourseCheck>,
    #[serde(default)]
    enrollments: Vec<EnrolledCourse>,
    registered_credits: u32,
    max_credits: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Output {
    decisions: Vec<ItemDecision>,
    to_enroll: Vec<ItemDecision>,
    approved_count: usize,
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    common::init_tracing();
    lambda_runtime::run(service_fn(|event: LambdaEvent<Input>| async move {
        handler(event.payload).map_err(Diagnostic::from)
    }))
    .await
}

fn handler(input: Input) -> Result<Output, AppError> {
    if input.courses.len() != input.checks.len() {
        return Err(AppError::Validation(format!(
            "{} courses but {} checks",
            input.courses.len(),
            input.checks.len()
        )));
    }

    let decisions = resolve(&PlanInput {
        courses: &input.courses,
        checks: &input.checks,
        enrollments: &input.enrollments,
        registered_credits: input.registered_credits,
        max_credits: input.max_credits,
    });

    let to_enroll: Vec<ItemDecision> = decisions
        .iter()
        .filter(|d| d.status == ItemStatus::Approved)
        .cloned()
        .collect();
    tracing::info!(
        requested = decisions.len(),
        approved = to_enroll.len(),
        "plan resolved"
    );

    Ok(Output {
        approved_count: to_enroll.len(),
        decisions,
        to_enroll,
    })
}
