//! Reviewed natural-key lookups; identifiers are checked and values are always bound.
use crate::{Driver, Error, Param, Row, profile::SqlPlan, values::Binder};
use serde::Deserialize;
use serde_json::Value;
/// A person's reviewed choice of a destination key and its unique natural key.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lookup {
    /// Existing destination relation containing the site's key.
    pub table: String,
    /// Destination key column to write.
    pub key: String,
    /// Unique natural-key column matched by equality.
    pub natural: String,
    /// Confirmed input attribute, or reference.attribute for a related thing.
    pub source: String,
    /// Named reviewer/approval reference, stored in the reviewed layout settings.
    pub approved_by: String,
}
impl Lookup {
    /// Validate all identifiers before a connection or query is attempted.
    pub fn validate(&self) -> Result<(), Error> {
        for name in [&self.table, &self.key, &self.natural] {
            crate::table(name)?;
        }
        if self.source.is_empty() || self.approved_by.trim().is_empty() {
            return Err(Error::Detail(format!(
                "Table {}: natural-key mapping requires a source and person's approval",
                self.table
            )));
        }
        Ok(())
    }
    /// Bound scalar key lookup, never a Kyubi identity literal.
    pub fn expression(&self, value: Value, binder: &mut Binder<'_>) -> Result<String, Error> {
        self.validate()?;
        Ok(format!(
            "(SELECT {} FROM {} WHERE {}={})",
            self.key,
            self.table,
            self.natural,
            binder.value(Param::from_value(value, false)?)?
        ))
    }
    /// Resolve a declared attribute path (an attribute, or `reference.attribute`) of the
    /// member the CLR wrote, never of the context set itself.
    pub fn input(&self, member: &kyubi_clr::output::ModelRow) -> Result<Value, Error> {
        member
            .text(&self.source)
            .map(|text| Value::String(text.to_owned()))
            .ok_or_else(|| {
                Error::Detail(format!(
                    "Table {}: missing confirmed natural key {}",
                    self.table, self.source
                ))
            })
    }
    /// Refuse missing or ambiguous keys before any write in the transaction.
    pub async fn check<D: Driver>(
        &self,
        driver: &mut D,
        plan: &SqlPlan,
        value: Value,
    ) -> Result<(), Error> {
        self.validate()?;
        let mut binder = Binder::new(plan);
        let sql = format!(
            "SELECT COUNT(*) FROM {} WHERE {}={}",
            self.table,
            self.natural,
            binder.value(Param::from_value(value, false)?)?
        );
        if driver.query(&sql, &binder.params).await?.as_deref() != Some("1") {
            return Err(Error::Detail(format!(
                "Table {}, natural key {}: expected exactly one site key",
                self.table, self.natural
            )));
        }
        Ok(())
    }
}
/// Check all lookups without retaining a cache across rows or deliveries.
pub async fn validate_row<D: Driver>(
    driver: &mut D,
    plan: &SqlPlan,
    layout: &crate::layout::Layout,
    rows: &crate::rows::RowTables,
    row: &Row,
) -> Result<(), Error> {
    if let Some(model) = &row.model {
        for table in &layout.context {
            for member in model
                .current()
                .iter()
                .chain(model.closed())
                .filter(|m| m.entity() == table.entity)
            {
                for lookup in table.lookups.values() {
                    lookup.check(driver, plan, lookup.input(member)?).await?;
                }
            }
        }
    }
    for typed in &row.typed {
        for column in &layout.column {
            let Some(lookup) = &column.lookup else {
                continue;
            };
            let source = column.lookup_source.ok_or_else(|| {
                Error::Detail(format!("Column {}: a lookup names its source", column.name))
            })?;
            let value = match rows.part(typed, source) {
                None | Some(kyubi_clr::output::Cell::Null(_)) => continue,
                Some(kyubi_clr::output::Cell::Text(text)) => Value::String(text.clone()),
                Some(_) => {
                    return Err(Error::Detail(format!(
                        "Column {}: a natural key is text",
                        column.name
                    )));
                }
            };
            lookup.check(driver, plan, value).await?;
        }
    }
    Ok(())
}
