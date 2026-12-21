//! Loads the fictional seed data from `db/seed/*.json` into the DynamoDB tables
//! of the deployed stack.
//!
//! Usage (from the repository root, with `AWS_PROFILE` set):
//!
//! ```text
//! cargo run -p seed                 # load / overwrite seed items
//! cargo run -p seed -- --reset      # empty every table first, then load
//! ```
//!
//! Table names are read from the CloudFormation stack outputs, so nothing is
//! hard-coded.

use std::{collections::HashMap, fs, path::PathBuf};

use anyhow::{bail, Context, Result};
use aws_sdk_dynamodb::types::AttributeValue;
use aws_sdk_dynamodb::Client as Dynamo;
use serde_json::Value;

/// Seed files: `(file name, CloudFormation output key holding the table name)`.
const SEED_TABLES: [(&str, &str); 4] = [
    ("students.json", "StudentsTableName"),
    ("courses.json", "CoursesTableName"),
    ("sections.json", "SectionsTableName"),
    ("academic_history.json", "AcademicHistoryTableName"),
];

/// Tables filled by the workflow at run time. `--reset` empties them (and the seed tables).
const RUNTIME_TABLES: [&str; 4] = [
    "EnrollmentsTableName",
    "StudentSemestersTableName",
    "RegistrationsTableName",
    "FaultInjectionTableName",
];

struct Options {
    stack: String,
    seed_dir: PathBuf,
    reset: bool,
}

fn parse_args() -> Result<Options> {
    let mut options = Options {
        stack: "course-registration".to_string(),
        seed_dir: PathBuf::from("db/seed"),
        reset: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--reset" => options.reset = true,
            "--stack" => options.stack = args.next().context("--stack needs a value")?,
            "--seed-dir" => {
                options.seed_dir = args.next().context("--seed-dir needs a value")?.into()
            }
            other => bail!("unknown argument: {other}"),
        }
    }
    Ok(options)
}

/// Converts plain JSON into a DynamoDB attribute value.
///
/// The recursion mirrors the JSON shape: objects become maps (`M`), arrays
/// become lists (`L`) and numbers keep their text form (`N`).
fn to_attr(value: &Value) -> AttributeValue {
    match value {
        Value::Null => AttributeValue::Null(true),
        Value::Bool(b) => AttributeValue::Bool(*b),
        Value::Number(n) => AttributeValue::N(n.to_string()),
        Value::String(s) => AttributeValue::S(s.clone()),
        Value::Array(items) => AttributeValue::L(items.iter().map(to_attr).collect()),
        Value::Object(map) => AttributeValue::M(
            map.iter()
                .map(|(key, val)| (key.clone(), to_attr(val)))
                .collect(),
        ),
    }
}

/// Reads the stack outputs into a map `OutputKey -> OutputValue`.
async fn stack_outputs(stack: &str) -> Result<HashMap<String, String>> {
    let config = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
    let cfn = aws_sdk_cloudformation::Client::new(&config);
    let response = cfn
        .describe_stacks()
        .stack_name(stack)
        .send()
        .await
        .with_context(|| format!("cannot describe stack {stack}"))?;
    let outputs = response
        .stacks()
        .first()
        .with_context(|| format!("stack {stack} not found"))?
        .outputs();
    Ok(outputs
        .iter()
        .filter_map(|o| Some((o.output_key()?.to_string(), o.output_value()?.to_string())))
        .collect())
}

fn table_name<'a>(outputs: &'a HashMap<String, String>, key: &str) -> Result<&'a str> {
    outputs
        .get(key)
        .map(String::as_str)
        .with_context(|| format!("stack output {key} is missing (is the stack deployed?)"))
}

/// Deletes every item of a table. Key attribute names come from the table
/// itself, so this works for any table.
async fn clear_table(ddb: &Dynamo, table: &str) -> Result<usize> {
    let described = ddb.describe_table().table_name(table).send().await?;
    let key_names: Vec<String> = described
        .table()
        .map(|t| t.key_schema())
        .unwrap_or_default()
        .iter()
        .map(|k| k.attribute_name().to_string())
        .collect();

    let mut deleted = 0;
    let mut pages = ddb.scan().table_name(table).into_paginator().send();
    while let Some(page) = pages.next().await {
        for item in page?.items() {
            let mut request = ddb.delete_item().table_name(table);
            for name in &key_names {
                let value = item.get(name).context("scanned item misses a key")?;
                request = request.key(name, value.clone());
            }
            request.send().await?;
            deleted += 1;
        }
    }
    Ok(deleted)
}

async fn load_file(ddb: &Dynamo, options: &Options, file: &str, table: &str) -> Result<usize> {
    let path = options.seed_dir.join(file);
    let text = fs::read_to_string(&path).with_context(|| format!("cannot read {path:?}"))?;
    let items: Vec<Value> =
        serde_json::from_str(&text).with_context(|| format!("{path:?} is not a JSON array"))?;

    for item in &items {
        let Value::Object(map) = item else {
            bail!("{file}: every entry must be a JSON object");
        };
        let attrs: HashMap<String, AttributeValue> =
            map.iter().map(|(k, v)| (k.clone(), to_attr(v))).collect();
        ddb.put_item()
            .table_name(table)
            .set_item(Some(attrs))
            .send()
            .await
            .with_context(|| format!("put_item failed for {file}"))?;
    }
    Ok(items.len())
}

#[tokio::main]
async fn main() -> Result<()> {
    let options = parse_args()?;
    let outputs = stack_outputs(&options.stack).await?;
    let config = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
    let ddb = Dynamo::new(&config);

    if options.reset {
        // Seed tables are emptied too, so renamed or removed seed items cannot linger.
        let seed_keys = SEED_TABLES.iter().map(|(_, key)| *key);
        for key in RUNTIME_TABLES.into_iter().chain(seed_keys) {
            let table = table_name(&outputs, key)?;
            let deleted = clear_table(&ddb, table).await?;
            println!("reset  {key}: {deleted} item(s) deleted");
        }
    }

    for (file, key) in SEED_TABLES {
        let table = table_name(&outputs, key)?;
        let count = load_file(&ddb, &options, file, table).await?;
        println!("seeded {key}: {count} item(s) from {file}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn converts_scalars() {
        assert_eq!(to_attr(&json!("a")), AttributeValue::S("a".into()));
        assert_eq!(to_attr(&json!(18)), AttributeValue::N("18".into()));
        assert_eq!(to_attr(&json!(true)), AttributeValue::Bool(true));
    }

    #[test]
    fn converts_nested_schedule() {
        let attr = to_attr(&json!([{ "day": "MON", "start": "09:00" }]));
        let AttributeValue::L(list) = attr else {
            panic!("expected a list");
        };
        let AttributeValue::M(entry) = &list[0] else {
            panic!("expected a map");
        };
        assert_eq!(entry["day"], AttributeValue::S("MON".into()));
    }
}
