//! Small DynamoDB helpers shared by the Lambdas.

use aws_sdk_dynamodb::error::DisplayErrorContext;
use aws_sdk_dynamodb::types::AttributeValue;
use aws_sdk_dynamodb::Client;
use std::collections::HashMap;

use crate::models::Student;
use crate::AppError;

/// One DynamoDB item as returned by the SDK.
pub type Item = HashMap<String, AttributeValue>;

/// Creates the DynamoDB client from the Lambda's environment (region, role).
pub async fn client() -> Client {
    let config = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
    Client::new(&config)
}

/// Turns any SDK error into a `TransientError`.
///
/// Throttling, timeouts and 5xx answers are temporary, and the workflow's
/// Retry (3 attempts, exponential backoff) handles them. A real bug would show
/// up as the same error three times and then reach the Catch path.
pub fn transient<E>(context: &'static str) -> impl FnOnce(E) -> AppError
where
    E: std::error::Error + 'static,
{
    move |e| AppError::Transient(format!("{context}: {}", DisplayErrorContext(&e)))
}

/// A stored item that cannot be read as the expected shape is a data bug, and
/// retrying will not fix it.
pub fn corrupt(context: &'static str) -> impl FnOnce(serde_dynamo::Error) -> AppError {
    move |e| AppError::Permanent(format!("{context}: stored item is malformed: {e}"))
}

/// Reads one student with a strongly consistent read. `None` if unknown.
pub async fn get_student(
    ddb: &Client,
    table: &str,
    student_id: &str,
) -> Result<Option<Student>, AppError> {
    let response = ddb
        .get_item()
        .table_name(table)
        .key("studentId", AttributeValue::S(student_id.to_string()))
        .consistent_read(true)
        .send()
        .await
        .map_err(transient("get student"))?;

    response
        .item
        .map(|item| serde_dynamo::from_item(item).map_err(corrupt("student")))
        .transpose()
}

/// Runs a `Query` on the table and collects every page (the 1 MB page limit
/// is handled by the paginator) into typed values.
pub async fn query_all<T: serde::de::DeserializeOwned>(
    ddb: &Client,
    table: &str,
    key_condition: &str,
    values: Item,
) -> Result<Vec<T>, AppError> {
    run_query(
        ddb,
        table,
        None,
        key_condition,
        values,
        None,
        HashMap::new(),
    )
    .await
}

/// Same, on a global secondary index. A GSI cannot be read consistently, so
/// the result may lag behind the latest writes by a moment (fine for reports).
/// `projection` limits the returned attributes; `names` defines the `#aliases`
/// it uses.
pub async fn query_index<T: serde::de::DeserializeOwned>(
    ddb: &Client,
    table: &str,
    index: &str,
    key_condition: &str,
    values: Item,
    projection: Option<&str>,
    names: HashMap<String, String>,
) -> Result<Vec<T>, AppError> {
    run_query(
        ddb,
        table,
        Some(index),
        key_condition,
        values,
        projection,
        names,
    )
    .await
}

async fn run_query<T: serde::de::DeserializeOwned>(
    ddb: &Client,
    table: &str,
    index: Option<&str>,
    key_condition: &str,
    values: Item,
    projection: Option<&str>,
    names: HashMap<String, String>,
) -> Result<Vec<T>, AppError> {
    let mut request = ddb
        .query()
        .table_name(table)
        .key_condition_expression(key_condition)
        .set_expression_attribute_values(Some(values))
        // Indexes reject consistent reads.
        .consistent_read(index.is_none());
    if let Some(index) = index {
        request = request.index_name(index);
    }
    if let Some(projection) = projection {
        request = request.projection_expression(projection);
    }
    if !names.is_empty() {
        request = request.set_expression_attribute_names(Some(names));
    }

    let mut stream = request.into_paginator().items().send();
    let mut items = Vec::new();
    while let Some(item) = stream.next().await {
        items.push(item.map_err(transient("query"))?);
    }
    serde_dynamo::from_items(items).map_err(corrupt("query result"))
}
