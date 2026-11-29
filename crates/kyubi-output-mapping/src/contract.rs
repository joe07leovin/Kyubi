use crate::{Central, Description, Direction, EdgeSchema, Refused, Settings};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// One line of a mapping: a central part (or `@field`, a copy of another field of this
/// contract) to an output field.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    /// The central part, or `@other.field` to send the same value as another field.
    pub part: String,
    /// The output field.
    pub field: String,
    /// Who set the line: `proposed`, or the person who changed it.
    pub by: String,
}

/// One table's readable name in a contract (SQL outputs): the role the output's layout gives
/// the table, the name it has in the database, who set it, the name it had before (so the
/// output renames it, keeping its rows), and why it carries a suffix when it does.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableLine {
    /// `<entity>.current`, `<entity>.history` or `<entity>.ids` (the history's identity table,
    /// whose line turns that history table's foreign keys on).
    pub role: String,
    /// The table's name in the database.
    pub name: String,
    /// `proposed`, or the person who set it.
    pub by: String,
    /// The name it had under the contract this one replaced; none for the output's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Why the name carries a suffix (another contract in the same database holds the name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// The mapping between Kyubi and one output, or one source: the contract. Versioned; each
/// delivery batch carries `output@version`. An inbound contract (`direction = "in"`) maps a
/// source's fields into the central schema with the same lines, read the other way, and may pin
/// one value of a field to one value of a part (`device=D7` to `machine=P-101`): the names a
/// person confirmed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    /// The output (or, inbound, the source) it is for.
    pub output: String,
    /// Which way it maps: out of the central schema (the default, left out of the file), or in.
    #[serde(default, skip_serializing_if = "Direction::is_out")]
    pub direction: Direction,
    /// Its version: 1 for the first signed contract, one more for each applied change.
    pub version: u32,
    /// The edge schema it maps to: `id@version#fingerprint`, the exact schema it was signed
    /// on ([`crate::EdgeSchema::pin`]); a contract signed before schemas were pinned says
    /// `id@version`.
    pub base: String,
    /// Model groups the signer accepted losing ("loses"), recorded in the signed contract.
    #[serde(default)]
    pub losses: BTreeSet<String>,
    /// Its lines.
    pub line: Vec<Line>,
    /// Its tables' names (SQL outputs); none keeps the names the output has always used.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub table: Vec<TableLine>,
}

/// What a review found: the proposed contract and the lines that changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    /// The contract that would apply.
    pub contract: Contract,
    /// Lines added or changed against the contract it replaces.
    pub changed: Vec<Line>,
    /// Lines removed.
    pub removed: Vec<Line>,
    /// Tables whose name is new or changes (a rename keeps the table's rows).
    pub renamed: Vec<TableLine>,
}

/// A re-sign proposal: a contract on a version a newer one replaces, moved onto the newer one
/// line by line. Never applied by itself; it goes through review like any change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resign {
    /// The contract proposed on the newer version.
    pub contract: Contract,
    /// Lines with no place on the newer version (shown, never silently dropped).
    pub dropped: Vec<Line>,
    /// Fields whose type on the target changes: a table that already exists cannot take them
    /// in place; they need a new versioned table first (hole 46).
    pub retyped: Vec<Retyped>,
}

impl Resign {
    /// Whether this re-sign must wait for a new versioned target: a field's type changes and
    /// the newer schema's target keeps one type per field once made (`settings`'
    /// `fixed_type_styles`, a database table that exists). Other targets re-sign normally.
    #[must_use]
    pub fn needs_new_target(&self, new: &EdgeSchema, settings: &Settings) -> bool {
        !self.retyped.is_empty() && settings.fixed_type_styles.iter().any(|s| *s == new.style)
    }
}

/// One field whose type on the target changes between the version signed and the newer one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retyped {
    /// The field on the newer version.
    pub field: String,
    /// The type the target held it as.
    pub was: String,
    /// The type the newer version holds it as.
    pub now: String,
}

/// An applied change, for the log to seal: who, the digests before and after, the version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    /// The output.
    pub output: String,
    /// The version that applied.
    pub version: u32,
    /// Who applied it.
    pub by: String,
    /// The digest of the contract it replaced; none for the first.
    pub before: Option<String>,
    /// The digest of the contract that applied.
    pub after: String,
    /// Groups the signer accepted losing.
    pub losses: BTreeSet<String>,
}

impl Contract {
    /// The SHA-256 of its lines, base and losses, in a fixed order: what is sealed and compared.
    #[must_use]
    pub fn digest(&self) -> String {
        let mut lines = self.line.clone();
        lines.sort();
        let mut hasher = Sha256::new();
        // An outbound contract's digest is as it always was; an inbound one says so first.
        if self.direction == Direction::In {
            hasher.update(b"in");
            hasher.update([0]);
        }
        hasher.update(self.output.as_bytes());
        hasher.update([0]);
        hasher.update(self.base.as_bytes());
        hasher.update([0]);
        for loss in &self.losses {
            hasher.update(loss.as_bytes());
            hasher.update([0]);
        }
        for l in &lines {
            for s in [&l.part, &l.field, &l.by] {
                hasher.update(s.as_bytes());
                hasher.update([0]);
            }
        }
        // Tables only when it has them: a contract signed before names keeps its digest.
        let mut tables = self.table.clone();
        tables.sort();
        for t in &tables {
            hasher.update(b"table\0");
            for s in [&t.role, &t.name, &t.by] {
                hasher.update(s.as_bytes());
                hasher.update([0]);
            }
            hasher.update(t.from.as_deref().unwrap_or_default().as_bytes());
            hasher.update([0]);
        }
        kyubi_fs::hex::encode(&hasher.finalize())
    }

    /// The name each delivery batch carries: `output@version`.
    #[must_use]
    pub fn cite(&self) -> String {
        format!("{}@{}", self.output, self.version)
    }

    /// The contract Kyubi proposes for an output: the edge schema's own lines, then, for any
    /// target field the edge schema doesn't name, a central part with the same name and type.
    #[must_use]
    pub fn propose(
        output: &str,
        schema: &EdgeSchema,
        central: &Central,
        described: Option<&Description>,
    ) -> Self {
        let mut line: Vec<Line> = schema
            .field
            .iter()
            .filter(|f| f.faces(Direction::Out))
            .filter_map(|f| {
                f.from.as_ref().map(|from| Line {
                    part: from.clone(),
                    field: f.name.clone(),
                    by: "proposed".into(),
                })
            })
            .collect();
        if let Some(described) = described {
            let taken: BTreeSet<String> = line.iter().map(|l| l.field.clone()).collect();
            for (name, desc) in &described.fields {
                if taken.contains(name) {
                    continue;
                }
                let leaf = name
                    .rsplit(['.', '/'])
                    .next()
                    .unwrap_or(name)
                    .to_ascii_lowercase();
                if let Some(part) = central.part(&leaf)
                    && desc
                        .kind
                        .as_deref()
                        .is_some_and(|k| Central::fits(&part.kind, k))
                {
                    line.push(Line {
                        part: part.name.clone(),
                        field: name.clone(),
                        by: "proposed".into(),
                    });
                }
            }
        }
        line.sort();
        let table = schema
            .table
            .iter()
            .map(|t| TableLine {
                role: t.role.clone(),
                name: t.name.clone(),
                by: "proposed".into(),
                from: None,
                why: None,
            })
            .collect();
        Self {
            output: output.into(),
            direction: Direction::Out,
            version: 0,
            base: schema.pin(),
            losses: BTreeSet::new(),
            line,
            table,
        }
    }

    /// The proposal kept clear of names other contracts in the same database hold (`taken`:
    /// name to output): only a clashing name gets this output's suffix, with the reason.
    #[must_use]
    pub fn clear_of(mut self, taken: &BTreeMap<String, String>, settings: &Settings) -> Self {
        for t in &mut self.table {
            if let Some(other) = taken.get(&t.name).filter(|o| **o != self.output) {
                let name = crate::names::suffixed(&t.name, &self.output, &settings.names);
                t.why = Some(format!(
                    "{} is already used by {other} in the same database",
                    t.name
                ));
                t.name = name;
            }
        }
        self
    }

    /// Refused when one of its table names is held by another contract in the same database.
    ///
    /// # Errors
    /// The name and the output holding it.
    pub fn clash(&self, taken: &BTreeMap<String, String>) -> Result<(), Refused> {
        for t in &self.table {
            if let Some(other) = taken.get(&t.name).filter(|o| **o != self.output) {
                return Err(Refused::new(format!(
                    "mapping for {}: table {} is already used by {other} in the same database",
                    self.output, t.name
                )));
            }
        }
        Ok(())
    }

    /// Check a contract: size, every part central (or a copy of a field it maps), types that
    /// fit, no field twice, no copy chain that loops.
    ///
    /// # Errors
    /// The first fault, in plain words; nothing is half applied.
    pub fn check(
        &self,
        schema: &EdgeSchema,
        central: &Central,
        settings: &Settings,
    ) -> Result<(), Refused> {
        if self.direction == Direction::In {
            return crate::source::check_in(self, schema, central, settings);
        }
        if self.line.len() + self.table.len() > settings.max_lines {
            return Err(Refused::new(format!(
                "mapping for {}: {} lines, more than max_lines ({})",
                self.output,
                self.line.len() + self.table.len(),
                settings.max_lines
            )));
        }
        let mut roles = BTreeSet::new();
        let mut names = BTreeSet::new();
        for t in &self.table {
            if schema.table(&t.role).is_none() {
                return Err(Refused::new(format!(
                    "mapping for {}: {} is not a table of {}",
                    self.output, t.role, schema.id
                )));
            }
            crate::names::check(&t.name, &settings.names)
                .map_err(|e| Refused::new(format!("mapping for {}: {e}", self.output)))?;
            if let Some(from) = &t.from {
                crate::names::check(from, &settings.names)
                    .map_err(|e| Refused::new(format!("mapping for {}: {e}", self.output)))?;
            }
            if !roles.insert(&t.role) || !names.insert(&t.name) {
                return Err(Refused::new(format!(
                    "mapping for {}: table {} or name {} twice",
                    self.output, t.role, t.name
                )));
            }
        }
        if !schema.is_cited_by(&self.base) {
            return Err(Refused::new(format!(
                "mapping for {}: made for {}, not {}",
                self.output,
                self.base,
                schema.pin()
            )));
        }
        let mut by_field: BTreeMap<&str, &str> = BTreeMap::new();
        for l in &self.line {
            if by_field.insert(&l.field, &l.part).is_some() {
                return Err(Refused::new(format!(
                    "mapping for {}: {} is mapped twice",
                    self.output, l.field
                )));
            }
        }
        for l in &self.line {
            let field = schema.field(&l.field).ok_or_else(|| {
                Refused::new(format!(
                    "mapping for {}: {} is not a field of {}",
                    self.output, l.field, schema.id
                ))
            })?;
            let kind = self.resolve(&l.part, &by_field, central)?;
            if !Central::fits(&kind, &field.kind) {
                return Err(Refused::new(format!(
                    "mapping for {}: {} is {} but {} is {kind}",
                    self.output, l.field, field.kind, l.part
                )));
            }
        }
        for g in &self.losses {
            if !central.has_group(g) {
                return Err(Refused::new(format!(
                    "mapping for {}: loses unknown {g}",
                    self.output
                )));
            }
        }
        Ok(())
    }

    /// The central type a line's part stands for, following `@field` copies; a chain that comes
    /// back to itself is refused.
    fn resolve(
        &self,
        part: &str,
        by_field: &BTreeMap<&str, &str>,
        central: &Central,
    ) -> Result<String, Refused> {
        let mut seen = BTreeSet::new();
        let mut at = part;
        while let Some(field) = at.strip_prefix('@') {
            if !seen.insert(field) || seen.len() > by_field.len() {
                return Err(Refused::new(format!(
                    "mapping for {}: a copy chain loops at {field}",
                    self.output
                )));
            }
            at = by_field.get(field).ok_or_else(|| {
                Refused::new(format!(
                    "mapping for {}: copies {field}, which is not mapped",
                    self.output
                ))
            })?;
        }
        central.part(at).map(|p| p.kind.clone()).ok_or_else(|| {
            Refused::new(format!(
                "mapping for {}: {at} is not a central part",
                self.output
            ))
        })
    }

    /// Move a contract signed on `old` onto `new`, which replaces it (`new.replaces` names
    /// `old`): each line to the field `new` gives it (renamed by the replacement's field map,
    /// or the same name), kept only where the part still fits; the lines that do not are
    /// listed, never dropped silently. The proposal cites `new` exactly; the person reviews
    /// and signs it.
    ///
    /// # Errors
    /// `new` does not replace `old`.
    pub fn resign(
        &self,
        old: &EdgeSchema,
        new: &EdgeSchema,
        central: &Central,
    ) -> Result<Resign, Refused> {
        let replaced = new
            .replaces
            .iter()
            .find(|r| r.base == old.cite())
            .ok_or_else(|| {
                Refused::new(format!(
                    "mapping for {}: {} does not replace {}",
                    self.output,
                    new.cite(),
                    old.cite()
                ))
            })?;
        let mut line = Vec::new();
        let mut dropped = Vec::new();
        let mut retyped = Vec::new();
        for l in &self.line {
            let name = replaced.field.get(&l.field).unwrap_or(&l.field);
            let fits = new.field(name).filter(|f| {
                central
                    .part(&l.part)
                    .is_some_and(|p| Central::fits(&p.kind, &f.kind))
            });
            let Some(field) = fits else {
                dropped.push(l.clone());
                continue;
            };
            if let Some(before) = old.field(&l.field)
                && before.described() != field.described()
            {
                retyped.push(Retyped {
                    field: field.name.clone(),
                    was: before.described().to_owned(),
                    now: field.described().to_owned(),
                });
            }
            line.push(Line {
                part: l.part.clone(),
                field: field.name.clone(),
                by: l.by.clone(),
            });
        }
        line.sort();
        Ok(Resign {
            contract: Self {
                base: new.pin(),
                line,
                ..self.clone()
            },
            dropped,
            retyped,
        })
    }

    /// Review a proposed contract against the one in force: the lines that change. The version
    /// that would apply is one more than the current one.
    ///
    /// # Errors
    /// The proposal is refused by [`Contract::check`], or is for another output.
    pub fn review(
        current: Option<&Self>,
        mut proposed: Self,
        schema: &EdgeSchema,
        central: &Central,
        settings: &Settings,
    ) -> Result<Proposal, Refused> {
        if let Some(c) = current
            && (c.output != proposed.output || c.direction != proposed.direction)
        {
            return Err(Refused::new("mapping: proposed for another output"));
        }
        proposed.check(schema, central, settings)?;
        proposed.version = current.map_or(1, |c| c.version + 1);
        let old: BTreeSet<&Line> = current.map(|c| c.line.iter().collect()).unwrap_or_default();
        let new: BTreeSet<&Line> = proposed.line.iter().collect();
        let changed = new.difference(&old).map(|l| (*l).clone()).collect();
        let removed = old.difference(&new).map(|l| (*l).clone()).collect();
        let before: BTreeMap<&str, &str> = current
            .map(|c| {
                c.table
                    .iter()
                    .map(|t| (t.role.as_str(), t.name.as_str()))
                    .collect()
            })
            .unwrap_or_default();
        let renamed = proposed
            .table
            .iter()
            .filter(|t| before.get(t.role.as_str()) != Some(&t.name.as_str()))
            .cloned()
            .collect();
        Ok(Proposal {
            contract: proposed,
            changed,
            removed,
            renamed,
        })
    }

    /// Apply a reviewed proposal: the change record the log seals. Refused if the contract in
    /// force moved since the review (a stale review).
    ///
    /// # Errors
    /// The current contract is no longer the one the review was made against.
    pub fn apply(
        current: Option<&Self>,
        reviewed: Proposal,
        by: &str,
    ) -> Result<(Self, Change), Refused> {
        let expected = current.map_or(1, |c| c.version + 1);
        if reviewed.contract.version != expected {
            return Err(Refused::new(
                "mapping: the contract changed since this review; review again",
            ));
        }
        let change = Change {
            output: reviewed.contract.output.clone(),
            version: reviewed.contract.version,
            by: by.into(),
            before: current.map(Self::digest),
            after: reviewed.contract.digest(),
            losses: reviewed.contract.losses.clone(),
        };
        Ok((reviewed.contract, change))
    }
}
