//! A signed contract's table names (owner 2026-11-25: "table and column names are part of the
//! contract"). They arrive as lines: `table:<entity>.<current|history|ids>` to the name, and
//! `renamed:<role>` to the name the table had under the contract before. A layout without them
//! keeps the names it always had. Each name is checked against the database's own profile
//! (identifier length, reserved words) before anything is run; nothing else ever reaches a
//! statement. A table that must take a new name is renamed, never dropped, so its rows stay.
use crate::{Error, layout::Layout, profile::SqlPlan};
use kyubi_adapter_contract::adapter_sink::MappedLine;
use std::collections::BTreeMap;

/// The table names of a signed contract.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names {
    /// Role to name.
    pub tables: BTreeMap<String, String>,
    /// Role to the name it had before (the previous contract's).
    pub from: BTreeMap<String, String>,
}

impl Names {
    /// The names among `lines`, and the other lines (columns) as they came.
    ///
    /// # Errors
    /// A name the database's profile refuses, or a role given twice.
    pub fn split(lines: &[MappedLine], plan: &SqlPlan) -> Result<(Self, Vec<MappedLine>), Error> {
        let mut names = Self::default();
        let mut columns = Vec::new();
        for line in lines {
            let (map, role) = if let Some(role) = line.part.strip_prefix("table:") {
                (&mut names.tables, role)
            } else if let Some(role) = line.part.strip_prefix("renamed:") {
                (&mut names.from, role)
            } else {
                columns.push(line.clone());
                continue;
            };
            check(&line.field, plan)?;
            if map.insert(role.to_owned(), line.field.clone()).is_some() {
                return Err(Error::Detail(format!("contract names table {role} twice")));
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        if names.tables.values().any(|n| !seen.insert(n)) {
            return Err(Error::Detail("contract gives two tables one name".into()));
        }
        Ok((names, columns))
    }

    /// The layout under these names: each created context (history) table, current table and
    /// history identity table the contract names takes its name. Destination-owned tables
    /// never change. For a layout projected from `unprojected` (already named), a history table
    /// the unprojected layout lists keeps the name projection gave it: a changed shape gives it
    /// a new table beside the named one, never a write into a table without its columns.
    #[must_use]
    pub fn apply(&self, layout: &Layout, unprojected: Option<&Layout>) -> Layout {
        let mut out = layout.clone();
        if self.tables.is_empty() || layout.existing {
            return out;
        }
        let listed = |entity: &str| {
            unprojected.is_some_and(|u| u.context.iter().any(|t| t.entity == entity))
        };
        for table in out
            .context
            .iter_mut()
            .filter(|t| !t.existing && !listed(&t.entity))
        {
            if let Some(name) = self.tables.get(&format!("{}.history", table.entity)) {
                name.clone_into(&mut table.table);
            }
        }
        if !out.context.iter().any(|t| t.existing) {
            for table in &mut out.current {
                if let Some(name) = self.tables.get(&format!("{}.current", table.entity)) {
                    name.clone_into(&mut table.table);
                }
            }
        }
        out.identities = self
            .tables
            .iter()
            .filter_map(|(role, name)| {
                role.strip_suffix(".ids")
                    .map(|entity| (entity.to_owned(), name.clone()))
            })
            .filter(|(entity, _)| {
                out.context
                    .iter()
                    .any(|t| &t.entity == entity && !t.existing)
            })
            .collect();
        out
    }

    /// Each named table of `named` whose name differs from what it was called: the role, the new
    /// name and the names it may have now (the previous contract's, then the layout's own), as
    /// rendered over `base`.
    ///
    /// # Errors
    /// A name does not render.
    pub fn moves(
        &self,
        named: &Layout,
        own: &Layout,
        base: &str,
    ) -> Result<Vec<(String, String, Vec<String>)>, Error> {
        let mut out = Vec::new();
        let mut push = |role: String, new: String, own: Option<String>| {
            let mut was: Vec<String> = self.from.get(&role).cloned().into_iter().collect();
            was.extend(own);
            was.retain(|w| *w != new);
            was.dedup();
            if !was.is_empty() {
                out.push((role, new, was));
            }
        };
        for table in named.context.iter().filter(|t| !t.existing) {
            let role = format!("{}.history", table.entity);
            if self.tables.contains_key(&role) {
                let old = own
                    .context
                    .iter()
                    .find(|t| t.entity == table.entity)
                    .map(|t| t.name(base))
                    .transpose()?;
                push(role, table.name(base)?, old);
            }
        }
        for table in &named.current {
            let role = format!("{}.current", table.entity);
            if self.tables.contains_key(&role) {
                let old = own
                    .current
                    .iter()
                    .find(|t| t.entity == table.entity)
                    .map(|t| t.name(base))
                    .transpose()?;
                push(role, table.name(base)?, old);
            }
        }
        for (entity, name) in &named.identities {
            push(format!("{entity}.ids"), name.clone(), None);
        }
        Ok(out)
    }
}

/// A name the database takes: an identifier, within the profile's length, not one of its
/// reserved words.
///
/// # Errors
/// Why the database would refuse it.
pub fn check(name: &str, plan: &SqlPlan) -> Result<(), Error> {
    crate::table(name).map_err(|_| {
        Error::Detail(format!(
            "contract table name `{}` is not a plain identifier",
            name.chars().take(64).collect::<String>()
        ))
    })?;
    if plan.identifier_bytes.is_some_and(|n| name.len() > n.get()) {
        return Err(Error::Detail(format!(
            "contract table name `{name}` is longer than this database takes"
        )));
    }
    if plan
        .reserved_words
        .iter()
        .any(|w| w.eq_ignore_ascii_case(name))
    {
        return Err(Error::Detail(format!(
            "contract table name `{name}` is a reserved word in this database"
        )));
    }
    Ok(())
}
