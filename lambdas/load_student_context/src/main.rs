//! `load_student_context`: loads what later steps need to know about the student.
//!
//! Academic history, the courses already enrolled in the request's semester
//! (with their schedules), the credits already registered and `maxCredits`.
//!
//! Input: the registration request. Output: a `StudentContext`.
//! An unknown student gives an empty context; `check_eligibility` reports it.

use aws_sdk_dynamodb::types::AttributeValue;
use aws_sdk_dynamodb::Client;
use common::config::require_env;
use common::fault::{step, FaultInjector};
use common::models::{EnrolledCourse, HistoryEntry, RegistrationRequest, StudentContext};
use common::{db, AppError};
use lambda_runtime::{service_fn, Diagnostic, Error, LambdaEvent};
use serde::Deserialize;

struct Context {
    ddb: Client,
    students_table: String,
    history_table: String,
    enrollments_table: String,
    semesters_table: String,
    faults: FaultInjector,
}

/// The only attribute we need from `StudentSemesters`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SemesterCredits {
    registered_credits: u32,
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    common::init_tracing();
    let ddb = db::client().await;
    let ctx = Context {
        students_table: require_env("STUDENTS_TABLE")?,
        history_table: require_env("ACADEMIC_HISTORY_TABLE")?,
        enrollments_table: require_env("ENROLLMENTS_TABLE")?,
        semesters_table: require_env("STUDENT_SEMESTERS_TABLE")?,
        faults: FaultInjector::from_env(ddb.clone())?,
        ddb,
    };
    let ctx = &ctx;

    lambda_runtime::run(service_fn(
        move |event: LambdaEvent<RegistrationRequest>| async move {
            handler(ctx, event.payload).await.map_err(Diagnostic::from)
        },
    ))
    .await
}

async fn handler(ctx: &Context, request: RegistrationRequest) -> Result<StudentContext, AppError> {
    ctx.faults
        .inject(
            &request.registration_id,
            request.simulate_failure.as_ref(),
            step::LOAD_STUDENT_CONTEXT,
        )
        .await?;

    let student_id = AttributeValue::S(request.student_id.clone());

    let student = db::get_student(&ctx.ddb, &ctx.students_table, &request.student_id).await?;

    let history: Vec<HistoryEntry> = db::query_all(
        &ctx.ddb,
        &ctx.history_table,
        "studentId = :s",
        [(":s".to_string(), student_id.clone())].into(),
    )
    .await?;

    // Enrollment keys look like `<semester>#<courseId>`, so one prefix query
    // returns exactly the courses of this semester.
    let enrollments: Vec<EnrolledCourse> = db::query_all(
        &ctx.ddb,
        &ctx.enrollments_table,
        "studentId = :s AND begins_with(enrollKey, :p)",
        [
            (":s".to_string(), student_id.clone()),
            (
                ":p".to_string(),
                AttributeValue::S(format!("{}#", request.semester)),
            ),
        ]
        .into(),
    )
    .await?;

    let credits = ctx
        .ddb
        .get_item()
        .table_name(&ctx.semesters_table)
        .key("studentId", student_id)
        .key("semester", AttributeValue::S(request.semester.clone()))
        .consistent_read(true)
        .send()
        .await
        .map_err(db::transient("get semester credits"))?
        .item
        .map(serde_dynamo::from_item::<_, SemesterCredits>)
        .transpose()
        .map_err(db::corrupt("semester credits"))?
        .map_or(0, |c| c.registered_credits);

    tracing::info!(
        registration = %request.registration_id,
        history = history.len(),
        enrollments = enrollments.len(),
        "student context loaded"
    );

    Ok(StudentContext {
        max_credits: student.map_or(0, |s| s.max_credits),
        registered_credits: credits,
        history,
        enrollments,
    })
}
