//! Inspect destination-owned columns before preparing or delivering any rows.
use crate::{
    Database, Error, Param,
    layout::Layout,
    profile::{SqlPlan, render},
    values::Binder,
};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Column {
    name: String,
    #[serde(rename = "type")]
    data_type: String,
}
fn detail(table: &str, column: &str, expected: &str, actual: &str) -> Error {
    Error::Detail(format!(
        "Table {table}, column {column}: expected {expected}; {actual}"
    ))
}
fn split_type(value: &str, plan: &SqlPlan) -> Option<(String, Vec<u64>)> {
    let value = value.trim().to_lowercase();
    let value = value.strip_suffix(" not null").unwrap_or(&value).trim();
    let (base, dimensions) = if let Some((base, rest)) = value.split_once('(') {
        let (dimensions, suffix) = rest.split_once(')')?;
        let base = format!("{} {}", base.trim(), suffix.trim())
            .trim()
            .to_owned();
        (
            base,
            dimensions
                .split(',')
                .map(|v| v.trim().parse::<u64>().ok())
                .collect::<Option<Vec<_>>>()?,
        )
    } else {
        (value.to_owned(), vec![])
    };
    Some((
        plan.catalog_aliases.get(&base).cloned().unwrap_or(base),
        dimensions,
    ))
}
/// Conservative compatibility: identical types or a widening explicitly named by the profile.
pub fn fits(expected: &str, actual: &str, plan: &SqlPlan) -> bool {
    let (Some((want, bounds)), Some((got, available))) =
        (split_type(expected, plan), split_type(actual, plan))
    else {
        return false;
    };
    if want != got {
        return plan
            .catalog_widening
            .get(&want)
            .is_some_and(|types| types.contains(&got))
            && available.is_empty();
    }
    match (bounds.as_slice(), available.as_slice()) {
        ([], []) => true,
        ([width], [capacity]) => capacity >= width,
        ([precision, scale], [capacity, actual_scale]) => {
            actual_scale >= scale
                && capacity
                    .checked_sub(*actual_scale)
                    .zip(precision.checked_sub(*scale))
                    .is_some_and(|(actual, expected)| actual >= expected)
        }
        _ => false,
    }
}
async fn check<D: Database>(
    driver: &mut D,
    plan: &SqlPlan,
    table: &str,
    expected: BTreeMap<String, String>,
) -> Result<(), Error> {
    let template = plan.catalog_columns.as_ref().ok_or_else(|| {
        Error::Detail(format!(
            "Table {table}: profile cannot inspect existing columns"
        ))
    })?;
    let mut binder = Binder::new(plan);
    let name = binder.value(Param::Text(table.into()))?;
    let sql = render(template, &BTreeMap::from([("table_name".into(), name)]))?;
    let result = driver.query(&sql, &binder.params).await?.ok_or_else(|| {
        Error::Detail(format!(
            "Table {table}: absent or not visible to this account"
        ))
    })?;
    let columns: Vec<Column> = serde_json::from_str(&result)
        .map_err(|_| Error::Detail(format!("Table {table}: malformed catalog response")))?;
    let mut actual = BTreeMap::new();
    for column in columns {
        if actual.insert(column.name, column.data_type).is_some() {
            return Err(Error::Detail(format!(
                "Table {table}: ambiguous catalog columns"
            )));
        }
    }
    for (column, expected) in expected {
        let found = actual
            .get(&column)
            .ok_or_else(|| detail(table, &column, &expected, "column is missing"))?;
        if !fits(&expected, found, plan) {
            return Err(detail(
                table,
                &column,
                &expected,
                &format!("found incompatible type {found}"),
            ));
        }
    }
    Ok(())
}
/// Validate all existing tables before any schema preparation or first row.
pub async fn validate<D: Database>(
    driver: &mut D,
    plan: &SqlPlan,
    layout: &Layout,
    base: &str,
) -> Result<(), Error> {
    let storage_type = |key: &str| {
        plan.types
            .get(key)
            .cloned()
            .ok_or_else(|| Error::Detail(format!("Missing SQL type {key}")))
    };
    if layout.existing {
        if plan.evidence_columns.is_empty() {
            return Err(Error::Detail(format!(
                "Table {base}: profile does not declare evidence columns"
            )));
        }
        check(
            driver,
            plan,
            base,
            plan.evidence_columns
                .iter()
                .map(|(column, key)| Ok((column.clone(), storage_type(key)?)))
                .collect::<Result<_, Error>>()?,
        )
        .await?;
        check(
            driver,
            plan,
            &layout.table(base)?,
            layout
                .column
                .iter()
                .map(|column| Ok((column.name.clone(), storage_type(layout.type_key(column))?)))
                .collect::<Result<_, Error>>()?,
        )
        .await?;
    }
    for table in layout.context.iter().filter(|table| table.existing) {
        check(
            driver,
            plan,
            &table.name(base)?,
            table
                .columns
                .iter()
                .map(|(role, column)| Ok((column.clone(), storage_type(table.type_key(role))?)))
                .collect::<Result<_, Error>>()?,
        )
        .await?;
    }
    Ok(())
}
