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
    /// Resolve a declared attribute path within this sealed context snapshot only.
    pub fn input(
        &self,
        projection: &kyubi_context_contract::context_rows::Projection,
        snapshot: &kyubi_context_contract::context_rows::Snapshot,
    ) -> Result<Value, Error> {
        let value = attribute(&self.source, projection, snapshot);
        value.map(Value::String).ok_or_else(|| {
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
/// Read a declared attribute, including one reference traversal, at the member's effective time.
pub fn attribute(
    source: &str,
    projection: &kyubi_context_contract::context_rows::Projection,
    snapshot: &kyubi_context_contract::context_rows::Snapshot,
) -> Option<String> {
    let effective = if projection.valid_to == Some(projection.valid_from) {
        snapshot
            .closed
            .iter()
            .find(|row| {
                row.entity == projection.entity
                    && row.id == projection.id
                    && row.valid_to == projection.valid_to
            })
            .map_or(projection.valid_from, |row| row.valid_from)
    } else {
        projection.valid_from
    };
    if let Some((reference, attribute)) = source.split_once('.') {
        let id = projection.fields.get(reference).and_then(Option::as_deref);
        let entity = snapshot
            .schema
            .get(&projection.entity)
            .and_then(|d| d.references.get(reference));
        let related = snapshot
            .rows()
            .into_iter()
            .chain(snapshot.closed.clone())
            .find(|r| {
                Some(r.id.as_str()) == id
                    && Some(&r.entity) == entity
                    && r.valid_from <= effective
                    && r.valid_to.is_none_or(|end| effective < end)
            });
        related.and_then(|r| r.fields.get(attribute).cloned().flatten())
    } else {
        projection.fields.get(source).cloned().flatten()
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
    if let Some(snapshot) = &row.context {
        for table in &layout.context {
            for projection in snapshot
                .rows()
                .iter()
                .chain(&snapshot.closed)
                .filter(|p| p.entity == table.entity)
            {
                for lookup in table.lookups.values() {
                    lookup
                        .check(driver, plan, lookup.input(projection, snapshot)?)
                        .await?;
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
