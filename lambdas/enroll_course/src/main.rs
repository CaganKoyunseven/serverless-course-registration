//! `enroll_course`: enrols ONE approved course with a single DynamoDB transaction.
//!
//! `TransactWriteItems` applies three writes together or not at all:
//!
//! 1. `Enrollments`: put the enrolment, only if the student has none for this
//!    course and semester (`ALREADY_ENROLLED` otherwise)
//! 2. `Sections`: `enrolledCount + 1`, only while `enrolledCount < maxCapacity`
//!    (`CAPACITY_FULL` otherwise)
//! 3. `StudentSemesters`: add the credits, only while the total stays within
//!    `maxCredits` (`CREDIT_LIMIT_EXCEEDED` otherwise)
//!
//! Because the conditions are checked inside the transaction, two requests
//! racing for the last seat, or one student sending two requests that
//! together exceed the credit limit, cannot both succeed. A rejected course
//! changes nothing.
//!
//! Retries are safe without a client token: if an earlier attempt already
//! applied the enrolment, the conditional put fails and the blocking item
//! carries this same `registrationId`, which counts as success. (A token would
//! not help here, because `enrolledAt` differs between attempts and DynamoDB
//! rejects a reused token with different parameters.)

use aws_sdk_dynamodb::operation::transact_write_items::TransactWriteItemsError;
use aws_sdk_dynamodb::types::{
    AttributeValue, Put, ReturnValuesOnConditionCheckFailure, TransactWriteItem, Update,
};
use aws_sdk_dynamodb::Client;
use common::config::require_env;
use common::db::{self, transient};
use common::enroll::{classify_cancellation, Cancellation};
use common::models::{ItemDecision, ItemResult, ItemStatus, Slot};
use common::rules::CREDIT_LIMIT_EXCEEDED;
use common::{now_iso, AppError};
use lambda_runtime::{service_fn, Diagnostic, Error, LambdaEvent};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    registration_id: String,
    student_id: String,
    semester: String,
    max_credits: u32,
    /// An approved decision from `resolve_conflicts`.
    course: ItemDecision,
}

/// The item written to `Enrollments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EnrollmentItem<'a> {
    student_id: &'a str,
    enroll_key: String,
    course_id: &'a str,
    semester: &'a str,
    section_id: &'a str,
    registration_id: &'a str,
    credits: u32,
    schedule: &'a [Slot],
    enrolled_at: String,
}

/// Only the attribute we read back from a blocking enrolment.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExistingEnrollment {
    registration_id: String,
}

struct Context {
    ddb: Client,
    enrollments_table: String,
    sections_table: String,
    semesters_table: String,
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    common::init_tracing();
    let ctx = Context {
        enrollments_table: require_env("ENROLLMENTS_TABLE")?,
        sections_table: require_env("SECTIONS_TABLE")?,
        semesters_table: require_env("STUDENT_SEMESTERS_TABLE")?,
        ddb: db::client().await,
    };
    let ctx = &ctx;

    lambda_runtime::run(service_fn(move |event: LambdaEvent<Input>| async move {
        handler(ctx, event.payload).await.map_err(Diagnostic::from)
    }))
    .await
}

fn s(value: &str) -> AttributeValue {
    AttributeValue::S(value.to_string())
}

fn n(value: u32) -> AttributeValue {
    AttributeValue::N(value.to_string())
}

fn build_error(e: aws_sdk_dynamodb::error::BuildError) -> AppError {
    AppError::Permanent(format!("cannot build transaction: {e}"))
}

fn result(input: &Input, status: ItemStatus, reason: Option<&str>) -> ItemResult {
    ItemResult {
        course_id: input.course.course_id.clone(),
        section_id: input.course.section_id.clone(),
        status,
        reason: reason.map(str::to_string),
    }
}

async fn handler(ctx: &Context, input: Input) -> Result<ItemResult, AppError> {
    let course = &input.course;
    if course.status != ItemStatus::Approved {
        return Err(AppError::Validation(
            "enroll_course only accepts approved courses".into(),
        ));
    }

    // The credits alone already exceed the limit: no need to ask the database.
    let Some(headroom) = input.max_credits.checked_sub(course.credits) else {
        return Ok(result(
            &input,
            ItemStatus::Rejected,
            Some(CREDIT_LIMIT_EXCEEDED),
        ));
    };

    let item = serde_dynamo::to_item(EnrollmentItem {
        student_id: &input.student_id,
        enroll_key: format!("{}#{}", input.semester, course.course_id),
        course_id: &course.course_id,
        semester: &input.semester,
        section_id: &course.section_id,
        registration_id: &input.registration_id,
        credits: course.credits,
        schedule: &course.schedule,
        enrolled_at: now_iso(),
    })
    .map_err(|e| AppError::Permanent(format!("cannot encode enrolment: {e}")))?;

    let put_enrollment = Put::builder()
        .table_name(&ctx.enrollments_table)
        .set_item(Some(item))
        .condition_expression("attribute_not_exists(studentId)")
        // On failure, return the blocking item so we can see who owns it.
        .return_values_on_condition_check_failure(ReturnValuesOnConditionCheckFailure::AllOld)
        .build()
        .map_err(build_error)?;

    let bump_section = Update::builder()
        .table_name(&ctx.sections_table)
        .key("courseId", s(&course.course_id))
        .key(
            "sectionKey",
            s(&format!("{}#{}", input.semester, course.section_id)),
        )
        .update_expression("SET enrolledCount = enrolledCount + :one")
        .condition_expression("attribute_exists(courseId) AND enrolledCount < maxCapacity")
        .expression_attribute_values(":one", n(1))
        .build()
        .map_err(build_error)?;

    let add_credits = Update::builder()
        .table_name(&ctx.semesters_table)
        .key("studentId", s(&input.student_id))
        .key("semester", s(&input.semester))
        .update_expression(
            "SET registeredCredits = if_not_exists(registeredCredits, :zero) + :credits",
        )
        .condition_expression(
            "attribute_not_exists(registeredCredits) OR registeredCredits <= :headroom",
        )
        .expression_attribute_values(":zero", n(0))
        .expression_attribute_values(":credits", n(course.credits))
        .expression_attribute_values(":headroom", n(headroom))
        .build()
        .map_err(build_error)?;

    let response = ctx
        .ddb
        .transact_write_items()
        .transact_items(TransactWriteItem::builder().put(put_enrollment).build())
        .transact_items(TransactWriteItem::builder().update(bump_section).build())
        .transact_items(TransactWriteItem::builder().update(add_credits).build())
        .send()
        .await;

    let error = match response {
        Ok(_) => {
            tracing::info!(course = %course.course_id, "enrolled");
            return Ok(result(&input, ItemStatus::Approved, None));
        }
        Err(e) => e,
    };

    // Not a cancellation (network, throttling, ...): let the workflow retry.
    let Some(TransactWriteItemsError::TransactionCanceledException(cancelled)) =
        error.as_service_error()
    else {
        return Err(transient("enrol transaction")(error));
    };

    let reasons = cancelled.cancellation_reasons();
    let codes: Vec<Option<&str>> = reasons.iter().map(|r| r.code()).collect();
    let existing: Option<String> = reasons
        .first()
        .and_then(|r| r.item.clone())
        .and_then(|old| serde_dynamo::from_item::<_, ExistingEnrollment>(old).ok())
        .map(|e| e.registration_id);

    match classify_cancellation(&codes, existing.as_deref(), &input.registration_id) {
        Cancellation::AlreadyDone => {
            tracing::info!(course = %course.course_id, "enrolment already applied by this request");
            Ok(result(&input, ItemStatus::Approved, None))
        }
        Cancellation::Rejected(reason) => {
            tracing::warn!(course = %course.course_id, %reason, "enrolment refused");
            Ok(result(&input, ItemStatus::Rejected, Some(reason)))
        }
        Cancellation::Transient => Err(AppError::Transient(format!(
            "transaction cancelled: {codes:?}"
        ))),
    }
}
