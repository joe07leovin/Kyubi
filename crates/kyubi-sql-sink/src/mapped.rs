//! The one renderer for row- and object-shaped outputs (SQL tables, SQL-over-HTTP rows): a
//! signed contract's lines reshape the reviewed layout, so a changed line changes
//! what lands. The layout is only the proposal; with no lines it applies unchanged.
use crate::Error;
use crate::layout::{Field, Layout};
use kyubi_adapter_contract::adapter_sink::MappedLine;
use std::collections::BTreeMap;

const CENTRAL_FIELDS: &str = include_str!("../central-fields.toml");

/// Central part to the layout fields that carry it (data, `central-fields.toml`).
fn parts() -> Result<BTreeMap<String, Vec<Field>>, Error> {
    toml::from_str(CENTRAL_FIELDS)
        .map_err(|e| Error::Detail(format!("central-fields.toml does not read: {e}")))
}

/// The column name a line's output field gives: the part after its container
/// (`reading.measured` gives `measured`), or the whole field when it has no container.
fn named(field: &str) -> &str {
    field.rsplit_once('.').map_or(field, |(_, c)| c)
}

/// What happens to a column carrying a central part that no line maps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unmapped {
    /// Not written: a payload or line output simply leaves the field out.
    Drop,
    /// Written under its layout name: a table's existing column may refuse a missing value,
    /// so a row is never sent in a shape the table rejects.
    Keep,
}

/// The layout written under `lines`: each column carrying a central part takes the name its
/// line gives (a new name is added to an existing table, nullable); a column carrying a
/// central part no line maps is dropped or kept, as `unmapped` says. Columns that are not
/// central parts (the sealed evidence, log, position) always stay.
///
/// # Errors
/// A line names a column twice, or an empty or unsafe column name.
pub fn apply(layout: &Layout, lines: &[MappedLine]) -> Result<Layout, Error> {
    reshape(layout, lines, Unmapped::Drop)
}

/// [`apply`], choosing what happens to an unmapped central part.
///
/// # Errors
/// As [`apply`].
pub fn reshape(layout: &Layout, lines: &[MappedLine], unmapped: Unmapped) -> Result<Layout, Error> {
    if lines.is_empty() {
        return Ok(layout.clone());
    }
    let parts = parts()?;
    let mut carried: BTreeMap<Field, &str> = BTreeMap::new();
    for line in lines {
        let Some(fields) = parts.get(&line.part) else {
            continue;
        };
        if line.layout_column {
            // Written where the layout draws it: the layout's own column, never renamed.
            for field in fields {
                if let Some(c) = layout.column.iter().find(|c| c.field == *field) {
                    carried.insert(*field, c.name.as_str());
                }
            }
            continue;
        }
        let name = named(&line.field);
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(Error::Detail(format!(
                "contract line `{} -> {}` names no usable column",
                line.part, line.field
            )));
        }
        for field in fields {
            carried.insert(*field, name);
        }
    }
    let central: Vec<Field> = parts.values().flatten().copied().collect();
    let mut out = layout.clone();
    let mut names = std::collections::BTreeSet::new();
    out.column.retain_mut(|c| {
        if !central.contains(&c.field) {
            return true;
        }
        match carried.get(&c.field) {
            Some(name) => {
                if c.name != *name {
                    c.name = (*name).to_owned();
                    c.added = true;
                }
                true
            }
            None => unmapped == Unmapped::Keep,
        }
    });
    for c in &out.column {
        if !names.insert(c.name.clone()) {
            return Err(Error::Detail(format!(
                "contract lines name column `{}` twice",
                c.name
            )));
        }
    }
    Ok(out)
}

/// Preview pieces: the same renderer's output, each part marked with the line whose column
/// produced it ("Will send"). Nothing here renders anything of its own.
pub mod preview {
    use crate::{Error, Row};
    use kyubi_adapter_contract::adapter_sink::{PreviewItem, PreviewPiece};
    use kyubi_sink_process::preview::push;

    /// The items for the readings among `envelopes`, newest first, at most `limit`, and how
    /// many more they would make. A context snapshot is left out: only a renderer that writes
    /// one shows it (see [`all`]).
    ///
    /// # Errors
    /// A record cannot become a row, or the renderer refuses it.
    pub fn each<F>(
        log: &kyubi_core::LogId,
        site_name: Option<&str>,
        envelopes: &[kyubi_core::Envelope],
        limit: std::num::NonZeroUsize,
        mut render: F,
    ) -> Result<(Vec<PreviewItem>, u64), Error>
    where
        F: FnMut(&Row) -> Result<PreviewItem, Error>,
    {
        all(log, site_name, envelopes, limit, |row| {
            if row.context.is_some() {
                Ok(Vec::new())
            } else {
                render(row).map(|item| vec![item])
            }
        })
    }

    /// Every item `render` makes for `envelopes` (newest first; one record may make several:
    /// a context snapshot writes many tables), at most `limit` kept and the rest counted.
    ///
    /// # Errors
    /// A record cannot become a row, or the renderer refuses it.
    pub fn all<F>(
        log: &kyubi_core::LogId,
        site_name: Option<&str>,
        envelopes: &[kyubi_core::Envelope],
        limit: std::num::NonZeroUsize,
        mut render: F,
    ) -> Result<(Vec<PreviewItem>, u64), Error>
    where
        F: FnMut(&Row) -> Result<Vec<PreviewItem>, Error>,
    {
        let mut items = Vec::new();
        let mut more = 0u64;
        for envelope in envelopes.iter().rev() {
            let row = kyubi_clr::record::Identity::of(log, envelope)
                .map(Row::new)
                .map_err(|e| Error::Detail(e.to_string()))?
                .named(site_name);
            for item in render(&row)? {
                if items.len() < limit.get() {
                    items.push(item);
                } else {
                    more = more.saturating_add(1);
                }
            }
        }
        Ok((items, more))
    }

    /// A statement as the delivery sends it, laid out for a person: a new line before each
    /// clause word outside quoted text, the table's name marked with the line that names it.
    #[must_use]
    pub fn statement(sql: &str, table: &str, line: Option<&str>) -> Vec<PreviewPiece> {
        let mut text = String::with_capacity(sql.len() + 16);
        let mut quoted = false;
        let bytes = sql.as_bytes();
        let mut index = 0;
        while index < sql.len() {
            let ch = sql[index..].chars().next().unwrap_or(' ');
            if ch == '\'' {
                quoted = !quoted;
            }
            if !quoted && ch == ' ' && index > 0 {
                let rest = &sql[index + 1..];
                if ["SELECT ", "WHERE ", "SET ", "AND "]
                    .iter()
                    .any(|w| rest.starts_with(w))
                    && bytes.get(index + 1).is_some()
                {
                    text.push_str(if rest.starts_with("AND ") {
                        "\n  "
                    } else {
                        "\n"
                    });
                    index += 1;
                    continue;
                }
            }
            text.push(ch);
            index += ch.len_utf8();
        }
        text.push('\n');
        let mut out = Vec::new();
        match (line, text.find(table)) {
            (Some(field), Some(at)) if !table.is_empty() => {
                push(&mut out, text[..at].to_owned());
                out.push(PreviewPiece {
                    text: table.to_owned(),
                    field: Some(field.to_owned()),
                    value: Some(table.to_owned()),
                });
                push(&mut out, text[at + table.len()..].to_owned());
            }
            _ => push(&mut out, text),
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(part: &str, field: &str) -> MappedLine {
        MappedLine {
            part: part.into(),
            field: field.into(),
            layout_column: false,
        }
    }

    #[test]
    fn a_changed_line_renames_the_column_and_a_missing_line_drops_it() {
        let layout = Layout::parse(include_str!("../layouts/default.toml")).unwrap();
        let none = apply(&layout, &[]).unwrap();
        assert_eq!(
            none.column.iter().map(|c| &c.name).collect::<Vec<_>>(),
            layout.column.iter().map(|c| &c.name).collect::<Vec<_>>()
        );
        let mapped = apply(
            &layout,
            &[
                line("value", "reading.measured"),
                line("signal", "reading.tag"),
                line("time", "reading.source_time_ms"),
            ],
        )
        .unwrap();
        let names: Vec<&str> = mapped.column.iter().map(|c| c.name.as_str()).collect();
        assert!(names.contains(&"measured") && names.contains(&"tag"));
        assert!(!names.contains(&"value_f64") && !names.contains(&"point"));
        // No line for unit, quality or site: not written. The evidence always stays.
        assert!(!names.contains(&"unit") && !names.contains(&"quality"));
        assert!(names.contains(&"log_id") && names.contains(&"position"));
        assert!(
            mapped
                .column
                .iter()
                .any(|c| c.name == "measured" && c.added)
        );
    }

    fn lines(signal: &str) -> Vec<MappedLine> {
        vec![
            line("value", "reading.value_f64"),
            line("signal", signal),
            line("time", "reading.source_time_ms"),
        ]
    }

    #[test]
    fn sql_rows_take_the_column_a_changed_line_names_and_keep_the_rest() {
        let layout = Layout::parse(include_str!("../layouts/default.toml")).unwrap();
        let keep = |l: &[MappedLine]| reshape(&layout, l, Unmapped::Keep).unwrap().names();
        let (before, after) = (keep(&lines("reading.point")), keep(&lines("reading.tag")));
        assert!(before.contains(",point,") && !before.contains(",tag,"));
        assert!(after.contains(",tag,") && !after.contains(",point,"));
        // No line for site or quality: a table still gets them (its NOT NULL columns need them).
        assert!(
            after.contains(",site,") && after.contains(",quality,"),
            "{after}"
        );
    }
    #[test]
    fn hostile_lines_are_refused() {
        let layout = Layout::parse(include_str!("../layouts/default.toml")).unwrap();
        assert!(apply(&layout, &[line("value", "reading.drop table;")]).is_err());
        assert!(apply(&layout, &[line("value", "reading.")]).is_err());
        assert!(apply(&layout, &[line("value", "x.log_id")]).is_err());
    }
}
