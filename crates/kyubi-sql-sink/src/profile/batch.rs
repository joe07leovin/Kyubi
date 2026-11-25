//! Parameter-bound multi-row writes for destinations with transactional evidence tables.
use super::{Binder, Database, Error, Param, Planned, Row};
use std::{
    num::{NonZeroU64, NonZeroUsize},
    time::{Duration, Instant},
};

/// Limits and exact evidence comparison supplied by a transactional SQL profile.
#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BatchPlan {
    /// Maximum readings per statement group.
    pub rows: NonZeroUsize,
    /// Driver parameter ceiling per statement.
    pub parameters: NonZeroUsize,
    /// Maximum time spent collecting rows before flushing a group.
    pub flush_ms: NonZeroU64,
    /// Scalar statement returning the number of exact matching rows as text.
    pub count: String,
    /// Dialect-specific byte-exact comparison to a bound evidence value.
    pub matches: String,
}

impl<D: Database> Planned<D> {
    pub(super) fn can_batch(&self, rows: &[Row]) -> bool {
        self.plan.batch.is_some()
            && self.plan.values.bound()
            && self.plan.begin.is_some()
            && self.plan.commit.is_some()
            && self.plan.rollback.is_some()
            && !self.layout.existing
            && rows.len() > 1
            && rows.iter().all(|r| r.context.is_none())
            && self.layout.column.iter().all(|c| c.lookup.is_none())
    }

    pub(super) async fn write_batches(&mut self, rows: &[Row]) -> Result<(), Error> {
        let batch = self.plan.batch.clone().ok_or(Error::Protocol)?;
        let limit = batch
            .rows
            .get()
            .min(batch.parameters.get() / self.layout.column.len().max(3));
        if limit == 0 {
            return Err(Error::Protocol);
        }
        let readings = self.layout.table(&self.table)?;
        let columns = self.layout.names();
        let mut remaining = rows;
        while !remaining.is_empty() {
            let start = Instant::now();
            let mut evidence = Binder::new(&self.plan);
            let mut values = Binder::new(&self.plan);
            let mut readback = Binder::new(&self.plan);
            let mut keys = Vec::new();
            let mut projections = Vec::new();
            let mut checks = Vec::new();
            for row in remaining.iter().take(limit) {
                let key = vec![
                    Param::Text(row.log.clone()),
                    Param::Text(row.position.clone()),
                    Param::Text(row.evidence.clone()),
                ];
                let log = readback.value(key[0].clone())?;
                let position = readback.value(key[1].clone())?;
                let expected = readback.value(key[2].clone())?;
                let matches = batch.matches.replace("{evidence}", &expected);
                checks.push(format!(
                    "(log_id={log} AND position={position} AND {matches})"
                ));
                keys.push(tuple(&mut evidence, key)?);
                projections.push(tuple(
                    &mut values,
                    self.layout.sql_params(row, &self.plan)?,
                )?);
                if start.elapsed() >= Duration::from_millis(batch.flush_ms.get()) {
                    break;
                }
            }
            let count = keys.len();
            let sql = format!(
                "INSERT INTO {} (log_id,position,evidence) VALUES {}",
                self.table,
                keys.join(",")
            );
            let projection_sql = format!(
                "INSERT INTO {readings} ({columns}) VALUES {}",
                projections.join(",")
            );
            let verify = batch
                .count
                .replace("{table}", &self.table)
                .replace("{checks}", &checks.join(" OR "));
            let evidence_params = evidence.params;
            let projection_params = values.params;
            let check_params = readback.params;
            for row in &remaining[..count] {
                self.register_point(row).await?;
            }
            self.driver.execute(&sql, &evidence_params).await?;
            self.driver
                .execute(&projection_sql, &projection_params)
                .await?;
            let found = self.driver.query(&verify, &check_params).await?;
            if found.and_then(|n| n.parse::<usize>().ok()) != Some(count) {
                return Err(Error::Protocol);
            }
            remaining = &remaining[count..];
        }
        Ok(())
    }
}

fn tuple(binder: &mut Binder<'_>, values: Vec<Param>) -> Result<String, Error> {
    let fields = values
        .into_iter()
        .map(|v| binder.value(v))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(format!("({})", fields.join(",")))
}
