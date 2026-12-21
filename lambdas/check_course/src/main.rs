//! `check_course`: checks ONE requested course (run once per course by a Map state).
//!
//! Reads the course and the section, applies `common::rules::course` and
//! returns a `CourseCheck`. A failed check is a business answer (`ok = false`
//! plus a reason), not an error. On success it also returns the credits and
//! the schedule, which the planning step needs.

use aws_sdk_dynamodb::types::AttributeValue;
use aws_sdk_dynamodb::Client;
use common::config::require_env;
use common::models::{Course, CourseCheck, CourseRequest, EnrolledCourse, HistoryEntry, Section};
use common::{db, rules, AppError};
use lambda_runtime::{service_fn, Diagnostic, Error, LambdaEvent};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct Input {
    semester: String,
    course: CourseRequest,
    #[serde(default)]
    history: Vec<HistoryEntry>,
    #[serde(default)]
    enrollments: Vec<EnrolledCourse>,
}

struct Context {
    ddb: Client,
    courses_table: String,
    sections_table: String,
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    common::init_tracing();
    let ctx = Context {
        courses_table: require_env("COURSES_TABLE")?,
        sections_table: require_env("SECTIONS_TABLE")?,
        ddb: db::client().await,
    };
    let ctx = &ctx;

    lambda_runtime::run(service_fn(move |event: LambdaEvent<Input>| async move {
        handler(ctx, event.payload).await.map_err(Diagnostic::from)
    }))
    .await
}

async fn handler(ctx: &Context, input: Input) -> Result<CourseCheck, AppError> {
    let course_id = input.course.course_id.clone();
    let section_id = input.course.section_id.clone();

    let course: Option<Course> = ctx
        .ddb
        .get_item()
        .table_name(&ctx.courses_table)
        .key("courseId", AttributeValue::S(course_id.clone()))
        .consistent_read(true)
        .send()
        .await
        .map_err(db::transient("get course"))?
        .item
        .map(serde_dynamo::from_item)
        .transpose()
        .map_err(db::corrupt("course"))?;

    let section: Option<Section> = ctx
        .ddb
        .get_item()
        .table_name(&ctx.sections_table)
        .key("courseId", AttributeValue::S(course_id.clone()))
        .key(
            "sectionKey",
            AttributeValue::S(format!("{}#{}", input.semester, section_id)),
        )
        .consistent_read(true)
        .send()
        .await
        .map_err(db::transient("get section"))?
        .item
        .map(serde_dynamo::from_item)
        .transpose()
        .map_err(db::corrupt("section"))?;

    let verdict = rules::course(
        course.as_ref(),
        section.as_ref(),
        &input.history,
        &input.enrollments,
    );
    tracing::info!(course = %course_id, section = %section_id, ok = verdict.is_ok(), "course checked");

    // `course` and `section` exist whenever the verdict is Ok.
    Ok(match (verdict, course, section) {
        (Ok(()), Some(course), Some(section)) => CourseCheck {
            course_id,
            section_id,
            ok: true,
            reason: None,
            credits: course.credits,
            schedule: section.schedule,
        },
        (Err(reason), _, _) => CourseCheck {
            course_id,
            section_id,
            ok: false,
            reason: Some(reason.to_string()),
            credits: 0,
            schedule: vec![],
        },
        (Ok(()), _, _) => {
            return Err(AppError::Permanent(
                "course rule passed without course data".into(),
            ))
        }
    })
}
