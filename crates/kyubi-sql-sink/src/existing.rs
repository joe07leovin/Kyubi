//! Inspect destination-owned columns before preparing or delivering any rows.
use crate::{
    Driver, Error, Param,
    layout::Layout,
    profile::{SqlPlan, render},
    values::Binder,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
/// One column reported by the destination catalog.
pub struct Column {
    /// Destination spelling.
    pub name: String,
    #[serde(rename = "type")]
    /// Destination SQL type including width/precision.
    pub data_type: String,
}
fn bounded<'a>(plan: &SqlPlan, table: &str, response: &'a str) -> Result<&'a str, Error> {
    let limit = plan.catalog_bytes.ok_or_else(|| {
        Error::Detail(format!("Table {table}: profile has no catalog byte budget"))
    })?;
    if response.len() > limit.get() {
        return Err(Error::Detail(format!(
            "Table {table}: catalog response exceeds {} bytes",
            limit.get()
        )));
    }
    Ok(response)
}
fn detail(table: &str, column: &str, expected: &str, actual: &str) -> Error {
    Error::Detail(format!(
        "Table {table}, column {column}: expected {expected}; {actual}"
    ))
}
pub(crate) fn split_type(value: &str, plan: &SqlPlan) -> Option<(String, Vec<u64>)> {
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
                .map(|v| {
                    if v.trim() == "max" {
                        Some(u64::MAX)
                    } else {
                        v.trim().parse::<u64>().ok()
                    }
                })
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
async fn check<D: Driver + ?Sized>(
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
    let columns: Vec<Column> = serde_json::from_str(bounded(plan, table, &result)?)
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
pub async fn validate<D: Driver + ?Sized>(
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
        check_keys(
            driver,
            plan,
            &table.name(base)?,
            &table
                .keys
                .iter()
                .map(|role| table.columns[role].clone())
                .collect::<Vec<_>>(),
        )
        .await?;
        for (role, lookup) in &table.lookups {
            check(
                driver,
                plan,
                &lookup.table,
                BTreeMap::from([(lookup.key.clone(), storage_type(table.type_key(role))?)]),
            )
            .await?;
            check_keys(
                driver,
                plan,
                &lookup.table,
                std::slice::from_ref(&lookup.natural),
            )
            .await?;
        }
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
    for column in &layout.column {
        if let Some(lookup) = &column.lookup {
            check_keys(
                driver,
                plan,
                &lookup.table,
                std::slice::from_ref(&lookup.natural),
            )
            .await?;
        }
    }
    Ok(())
}

async fn check_keys<D: Driver + ?Sized>(
    driver: &mut D,
    plan: &SqlPlan,
    table: &str,
    expected: &[String],
) -> Result<(), Error> {
    let template = plan
        .catalog_keys
        .as_deref()
        .ok_or_else(|| Error::Detail(format!("Table {table}: profile cannot inspect keys")))?;
    let response = query_table(driver, plan, template, table).await?;
    let keys: Vec<Vec<String>> = serde_json::from_str(&response)
        .map_err(|_| Error::Detail(format!("Table {table}: malformed catalog keys")))?;
    let expected: std::collections::BTreeSet<_> = expected.iter().collect();
    if !keys
        .iter()
        .any(|key| key.iter().collect::<std::collections::BTreeSet<_>>() == expected)
    {
        return Err(Error::Detail(format!(
            "Table {table}: expected unique key columns {expected:?}"
        )));
    }
    Ok(())
}

/// Destination-owned structure, read without creating or changing anything.
#[derive(Clone, Debug, Serialize)]
pub struct CatalogTable {
    /// Physical table spelling.
    pub name: String,
    /// Visible columns and their actual types.
    pub columns: Vec<Column>,
    /// Each primary/unique constraint as an ordered column list.
    pub keys: Vec<Vec<String>>,
}
/// Read one reviewed catalog template with a bound table value.
pub async fn query_table<D: Driver + ?Sized>(
    driver: &mut D,
    plan: &SqlPlan,
    template: &str,
    table: &str,
) -> Result<String, Error> {
    let mut binder = Binder::new(plan);
    let value = binder.value(Param::Text(table.into()))?;
    let sql = render(template, &BTreeMap::from([("table_name".into(), value)]))?;
    let response = driver
        .query(&sql, &binder.params)
        .await?
        .ok_or_else(|| Error::Detail(format!("Table {table}: catalog response is absent")))?;
    bounded(plan, table, &response)?;
    Ok(response)
}
/// Read tables, columns, types and keys within a caller-supplied table budget.
pub async fn discover<D: Driver + ?Sized>(
    driver: &mut D,
    plan: &SqlPlan,
    limit: std::num::NonZeroUsize,
) -> Result<Vec<CatalogTable>, Error> {
    let tables = plan
        .catalog_tables
        .as_deref()
        .ok_or_else(|| Error::Detail("Profile cannot inspect destination tables".into()))?;
    let response = driver.query(tables, &[]).await?.ok_or(Error::Protocol)?;
    let names: Vec<String> =
        serde_json::from_str(bounded(plan, "catalog", &response)?).map_err(crate::failure)?;
    if names.len() > limit.get() {
        return Err(Error::Detail(
            "Destination catalog exceeds table budget".into(),
        ));
    }
    let mut output = Vec::new();
    for name in names {
        crate::table(&name)?;
        let columns = query_table(
            driver,
            plan,
            plan.catalog_columns.as_deref().ok_or(Error::Protocol)?,
            &name,
        )
        .await?;
        let keys = query_table(
            driver,
            plan,
            plan.catalog_keys.as_deref().ok_or(Error::Protocol)?,
            &name,
        )
        .await?;
        output.push(CatalogTable {
            name,
            columns: serde_json::from_str(&columns).map_err(crate::failure)?,
            keys: serde_json::from_str(&keys).map_err(crate::failure)?,
        });
    }
    Ok(output)
}
/// An unapproved name/type match, suitable for presenting during layout review.
#[derive(Debug, Serialize)]
pub struct Proposal {
    /// Logical type to be mapped.
    pub entity: String,
    /// Candidate destination table.
    pub table: String,
    /// Attribute to destination column candidates; omitted attributes need a person's choice.
    pub columns: BTreeMap<String, String>,
    /// Discovered keys, never inferred from Kyubi identities.
    pub keys: Vec<Vec<String>>,
    /// Always false: discovery never authorizes a write.
    pub approved: bool,
}
/// Propose exact name/type matches; ambiguous candidates stay separate for a person to choose.
pub fn propose(
    schema: &BTreeMap<String, kyubi_context_contract::context_rows::Definition>,
    catalog: &[CatalogTable],
    plan: &SqlPlan,
) -> Vec<Proposal> {
    let mut proposals = Vec::new();
    for (entity, definition) in schema {
        for table in catalog {
            let columns = definition
                .attributes
                .iter()
                .filter_map(|(attribute, kind)| {
                    let expected = plan.types.get(kind)?;
                    let matches: Vec<_> = table
                        .columns
                        .iter()
                        .filter(|c| {
                            c.name.eq_ignore_ascii_case(attribute)
                                && fits(expected, &c.data_type, plan)
                        })
                        .collect();
                    (matches.len() == 1).then(|| (attribute.clone(), matches[0].name.clone()))
                })
                .collect::<BTreeMap<_, _>>();
            if !columns.is_empty() || table.name.eq_ignore_ascii_case(entity) {
                proposals.push(Proposal {
                    entity: entity.clone(),
                    table: table.name.clone(),
                    columns,
                    keys: table.keys.clone(),
                    approved: false,
                });
            }
        }
    }
    proposals
}

/// The named tables' columns, as the target describes them (the host's mapping-contract
/// check): `table.column` with the column's own type. A table the target no longer has gives
/// no columns.
///
/// # Errors
/// The profile cannot inspect its tables, a name is not a table name, or a catalog reply is
/// over its budget.
pub async fn describe<D: Driver + ?Sized>(
    driver: &mut D,
    plan: &SqlPlan,
    only: &[String],
) -> Result<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>, Error> {
    let template = plan
        .catalog_columns
        .as_deref()
        .ok_or_else(|| Error::Detail("Profile cannot inspect destination tables".into()))?;
    let mut out = Vec::new();
    for name in only {
        crate::table(name)?;
        let columns: Vec<Column> =
            serde_json::from_str(&query_table(driver, plan, template, name).await?)
                .map_err(crate::failure)?;
        out.extend(columns.into_iter().map(|c| {
            kyubi_adapter_contract::adapter_sink::DescribedField {
                name: format!("{name}.{}", c.name),
                native: c.data_type,
            }
        }));
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod budget_tests {
    use super::*;
    #[test]
    fn hostile_catalog_is_bounded_before_parsing() {
        let mut plan: SqlPlan =
            toml::from_str(include_str!("../../../connectors/native-postgres/sql.toml")).unwrap();
        plan.catalog_bytes = std::num::NonZeroUsize::new(2);
        assert!(bounded(&plan, "site", "[]").is_ok());
        assert!(
            bounded(&plan, "site", "[[]]")
                .unwrap_err()
                .to_string()
                .contains("catalog response exceeds 2 bytes")
        );
        plan.catalog_bytes = None;
        assert!(
            bounded(&plan, "site", "[]")
                .unwrap_err()
                .to_string()
                .contains("no catalog byte budget")
        );
    }
}
