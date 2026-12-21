//! `build_report`: builds the registration summary of one semester.
//!
//! Reads the `Registrations` and `Sections` tables through their `BySemester`
//! indexes (a `Query`, never a `Scan`) and lets `common::report` do the
//! counting. The workflow stores the returned report in S3.
//!
//! Input: `{ "semester": "2026-FALL" }`.
//! Output: `{ "report": <report>, "fileStamp": "20261221T100055Z" }`.

use std::collections::HashMap;

use aws_sdk_dynamodb::types::AttributeValue;
use aws_sdk_dynamodb::Client;
use common::config::require_env;
use common::models::Section;
use common::report::{build, file_stamp, RegistrationSummary, Report};
use common::{db, now_iso, AppError};
use lambda_runtime::{service_fn, Diagnostic, Error, LambdaEvent};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
struct Input {
    semester: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Output {
    report: Report,
    file_stamp: String,
}

struct Context {
    ddb: Client,
    registrations_table: String,
    sections_table: String,
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    common::init_tracing();
    let ctx = Context {
        registrations_table: require_env("REGISTRATIONS_TABLE")?,
        sections_table: require_env("SECTIONS_TABLE")?,
        ddb: db::client().await,
    };
    let ctx = &ctx;

    lambda_runtime::run(service_fn(move |event: LambdaEvent<Input>| async move {
        handler(ctx, event.payload).await.map_err(Diagnostic::from)
    }))
    .await
}

async fn handler(ctx: &Context, input: Input) -> Result<Output, AppError> {
    if input.semester.is_empty() {
        return Err(AppError::Validation("semester must not be empty".into()));
    }
    let semester = AttributeValue::S(input.semester.clone());
    let values = || HashMap::from([(":s".to_string(), semester.clone())]);

    // `status` is a reserved word, so the projection uses an alias.
    let registrations: Vec<RegistrationSummary> = db::query_index(
        &ctx.ddb,
        &ctx.registrations_table,
        "BySemester",
        "semester = :s",
        values(),
        Some("#status, duplicateAttempts"),
        HashMap::from([("#status".to_string(), "status".to_string())]),
    )
    .await?;

    let sections: Vec<Section> = db::query_index(
        &ctx.ddb,
        &ctx.sections_table,
        "BySemester",
        "semester = :s",
        values(),
        None,
        HashMap::new(),
    )
    .await?;

    let generated_at = now_iso();
    let report = build(
        &input.semester,
        &registrations,
        &sections,
        generated_at.clone(),
    );
    tracing::info!(
        semester = %input.semester,
        requests = registrations.len(),
        sections = sections.len(),
        "report built"
    );

    Ok(Output {
        report,
        file_stamp: file_stamp(&generated_at),
    })
}
