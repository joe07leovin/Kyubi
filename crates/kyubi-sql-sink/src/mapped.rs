//! The one renderer for row- and object-shaped outputs (SQL tables, webhook JSON, Influx
//! lines): a signed contract's lines reshape the reviewed layout, so a changed line changes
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

/// The column a line writes in `layout`: for a line the edge schema writes to the layout's own
/// column ([`MappedLine::layout_column`]: `site.name` is the readings table's `site` column,
/// never a column called `name`), the column `layout` gives the line's part; otherwise the name
/// its field gives (a field a person named). None: the layout has no column for that part.
pub(crate) fn column<'a>(
    layout: &'a Layout,
    parts: &BTreeMap<String, Vec<Field>>,
    line: &'a MappedLine,
) -> Option<&'a str> {
    if !line.layout_column {
        return Some(named(&line.field));
    }
    let fields = parts.get(&line.part)?;
    layout
        .column
        .iter()
        .find(|c| fields.contains(&c.field))
        .map(|c| c.name.as_str())
}

/// [`column`] with the shipped central fields.
///
/// # Errors
/// The central fields do not read.
pub(crate) fn column_in<'a>(
    layout: &'a Layout,
    line: &'a MappedLine,
) -> Result<Option<&'a str>, Error> {
    Ok(column(layout, &parts()?, line))
}

/// What `layout` really writes in a nested JSON body: each central part it carries, with the
/// field path that holds it (`readable.value` for a column in the `readable` scope, else the
/// column's own name). A package that does not take the contract's lines answers "describe
/// yourself" from this, so a line its writer does not honour is not claimed.
///
/// # Errors
/// The central fields do not read.
pub fn emitted(layout: &Layout) -> Result<std::collections::BTreeSet<(String, String)>, Error> {
    let parts = parts()?;
    let mut out = std::collections::BTreeSet::new();
    for (part, fields) in &parts {
        for c in layout.column.iter().filter(|c| fields.contains(&c.field)) {
            let path = if c.json_scope.is_empty() {
                c.name.clone()
            } else {
                format!("{}.{}", c.json_scope, c.name)
            };
            out.insert((part.clone(), path));
        }
    }
    Ok(out)
}

/// The line field naming a point's own timestamp, outside any tag or field
/// (`context/edge/influx-series.toml`).
pub const INFLUX_TIME: &str = "time";

/// [`emitted`] for line protocol: each central part `layout` really writes, with the line field
/// that names where a point holds it (`tag.<key>` for a tag, `field.<key>` for a field, the key
/// the line protocol writes: [`Layout::influx_lines`]), and the part a point's own timestamp is
/// written from ([`INFLUX_TIME`]: the layout's `influx.time`), wherever its columns went.
///
/// # Errors
/// The central fields do not read.
pub fn influx_emitted(
    layout: &Layout,
) -> Result<std::collections::BTreeSet<(String, String)>, Error> {
    let parts = parts()?;
    let mut out = std::collections::BTreeSet::new();
    for (part, fields) in &parts {
        for c in layout.column.iter().filter(|c| fields.contains(&c.field)) {
            out.insert((part.clone(), influx_path(c)));
        }
        if fields.contains(&layout.influx.time) {
            out.insert((part.clone(), INFLUX_TIME.to_owned()));
        }
    }
    Ok(out)
}

/// The line field naming where line protocol holds column `c`: `tag.<key>` or `field.<key>`.
fn influx_path(c: &crate::layout::Column) -> String {
    let container = if c.tag { "tag" } else { "field" };
    format!("{container}.{}", c.influx_name.as_ref().unwrap_or(&c.name))
}

/// Where one mapped line lands in line protocol: a tag or a field, under which key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfluxKey {
    /// The line's output field (`field.value`, `tag.site`).
    pub field: String,
    /// Written as a tag (always a string), else as a field.
    pub tag: bool,
    /// The key it is written under.
    pub key: String,
    /// The type it is written as: what the bucket must hold for this key.
    pub written: crate::layout::Type,
}

/// Where each of `lines` lands when `layout` is written under them ([`apply`]): the same
/// columns the delivery writes, so a describe answers for exactly what is sent. A line is
/// answered only where the written body holds its part under that line's own field (the
/// pairs [`influx_emitted`] names): of two lines for one part, the one the reshape overwrote
/// is not.
///
/// # Errors
/// As [`apply`], or the central fields do not read.
pub fn influx_keys(layout: &Layout, lines: &[MappedLine]) -> Result<Vec<InfluxKey>, Error> {
    let applied = apply(layout, lines)?;
    // What the body holds is [`influx_emitted`]'s answer, never this function's own.
    let held = influx_emitted(&applied)?;
    let parts = parts()?;
    let mut out = Vec::new();
    for line in lines {
        if !held.contains(&(line.part.clone(), line.field.clone())) {
            continue;
        }
        let Some(fields) = parts.get(&line.part) else {
            continue;
        };
        // The column every reading writes this part to, under this line's own field; a part
        // written only for some points (a point's own projection) is answered by that column,
        // rather than left as gone.
        let carrying = |general: bool| {
            applied.column.iter().find(|c| {
                c.point.is_none() == general
                    && fields.contains(&c.field)
                    && influx_path(c) == line.field
            })
        };
        if let Some(c) = carrying(true).or_else(|| carrying(false)) {
            out.push(InfluxKey {
                field: line.field.clone(),
                tag: c.tag,
                key: c.influx_name.clone().unwrap_or_else(|| c.name.clone()),
                written: c.data_type,
            });
        }
    }
    Ok(out)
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
                    c.influx_name = None;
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
    use crate::{Error, Row, layout::Layout};
    use kyubi_adapter_contract::adapter_sink::{MappedLine, PreviewItem, PreviewPiece};
    use kyubi_sink_process::preview::{plain, push};

    /// A table row (SQL family) as the delivery binds it: each column with the value
    /// [`Layout::value`] gives it, one per line, marked with the line that produced it: the
    /// line naming this column whose part this column carries (several lines may end in the
    /// same column name, `site.name` and `area.name`; only the one carrying it is marked).
    ///
    /// # Errors
    /// A column cannot represent this record's value (the delivery would refuse it too), or
    /// the central fields do not read.
    pub fn row(
        layout: &Layout,
        row: &Row,
        lines: &[MappedLine],
    ) -> Result<Vec<PreviewPiece>, Error> {
        let parts = super::parts()?;
        let mut out = Vec::new();
        for c in &layout.column {
            let value = layout.value(c, row)?;
            let text = format!("{} = {value}\n", c.name);
            let produced = lines
                .iter()
                .find(|l| {
                    super::column(layout, &parts, l) == Some(c.name.as_str())
                        && parts.get(&l.part).is_some_and(|f| f.contains(&c.field))
                })
                .map(|l| l.field.as_str());
            match produced {
                Some(field) => out.push(PreviewPiece {
                    text,
                    field: Some(field.to_owned()),
                    value: plain(&value),
                }),
                None => push(&mut out, text),
            }
        }
        Ok(out)
    }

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
        all_mut(log, site_name, envelopes, limit, |row| render(row))
    }

    pub(crate) fn all_mut<F>(
        log: &kyubi_core::LogId,
        site_name: Option<&str>,
        envelopes: &[kyubi_core::Envelope],
        limit: std::num::NonZeroUsize,
        mut render: F,
    ) -> Result<(Vec<PreviewItem>, u64), Error>
    where
        F: FnMut(&mut Row) -> Result<Vec<PreviewItem>, Error>,
    {
        let mut items = Vec::new();
        let mut more = 0u64;
        for envelope in envelopes.iter().rev() {
            let mut row = Row::from_envelope(log, envelope)
                .map_err(|e| Error::Detail(e.to_string()))?
                .named(site_name);
            for item in render(&mut row)? {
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

    fn row() -> crate::Row {
        let log = kyubi_core::testing::sample_log();
        let e = kyubi_core::testing::sealed_chain(&log, 1).remove(0);
        let mut readable = crate::Readable::from_envelope(&e);
        readable.source_time_ms = Some(1_700_000_000_001);
        readable.point = Some("temperature".into());
        readable.value_f64 = Some(21.5);
        crate::Row {
            folded: false,
            site: log.edge.to_string(),
            site_name: None,
            context: None,
            log_name: log.to_string(),
            log: log.genesis().to_string(),
            position: "1".into(),
            evidence: "abcd".into(),
            readable,
        }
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
    fn webhook_payloads_take_the_key_a_changed_line_names() {
        let layout = Layout::parse(include_str!("../layouts/default.toml")).unwrap();
        let r = row();
        let before = apply(&layout, &lines("reading.point"))
            .unwrap()
            .object(&r, "fixture/raw", true)
            .unwrap();
        let after = apply(&layout, &lines("reading.tag"))
            .unwrap()
            .object(&r, "fixture/raw", true)
            .unwrap();
        assert_eq!(before["readable"]["point"], "temperature");
        assert_eq!(after["readable"]["tag"], "temperature");
        assert!(after["readable"].get("point").is_none());
    }

    #[test]
    fn influx_lines_take_the_name_a_changed_line_names() {
        let layout = Layout::parse(include_str!("../layouts/default.toml")).unwrap();
        let r = row();
        let before = apply(&layout, &lines("reading.point"))
            .unwrap()
            .influx_lines(&r)
            .unwrap();
        let after = apply(&layout, &lines("reading.tag"))
            .unwrap()
            .influx_lines(&r)
            .unwrap();
        assert_ne!(before, after);
        assert!(after.contains("tag="), "{after}");
    }

    #[test]
    fn previews_mark_the_part_each_line_produced_in_every_shape() {
        let layout = Layout::parse(include_str!("../layouts/default.toml")).unwrap();
        let r = row();
        let l = lines("reading.tag");
        let mapped = apply(&layout, &l).unwrap();
        let json =
            kyubi_sink_process::preview::json(&mapped.object(&r, "fixture/raw", true).unwrap(), &l);
        let tag = json
            .iter()
            .find(|p| p.field.as_deref() == Some("reading.tag"))
            .unwrap();
        assert_eq!(tag.text, "\"tag\": \"temperature\"");
        assert_eq!(tag.value.as_deref(), Some("temperature"));
        // The pieces put together are the body the delivery sends, pretty printed.
        let whole: String = json.iter().map(|p| p.text.as_str()).collect();
        let back: serde_json::Value = serde_json::from_str(&whole).unwrap();
        assert_eq!(back, mapped.object(&r, "fixture/raw", true).unwrap());
        let sql = preview::row(&reshape(&layout, &l, Unmapped::Keep).unwrap(), &r, &l).unwrap();
        assert!(
            sql.iter()
                .any(|p| p.field.as_deref() == Some("reading.value_f64")
                    && p.value.as_deref() == Some("21.5"))
        );
        let line = mapped.influx_lines(&r).unwrap();
        let influx = kyubi_sink_process::preview::influx(&line, &l);
        assert_eq!(
            influx.iter().map(|p| p.text.as_str()).collect::<String>(),
            line
        );
        assert!(
            influx
                .iter()
                .any(|p| p.field.as_deref() == Some("reading.tag") && p.text.starts_with("tag="))
        );
    }

    #[test]
    fn a_column_is_marked_only_with_the_line_whose_part_it_carries() {
        let layout = Layout::parse(include_str!("../layouts/default.toml")).unwrap();
        let r = row();
        // Two lines end in `name`; only the site's carries the column written as `name`.
        let l = vec![
            line("area", "area.name"),
            line("site", "site.name"),
            line("value", "reading.value_f64"),
            line("time", "reading.source_time_ms"),
        ];
        let shaped = reshape(&layout, &l, Unmapped::Keep).unwrap();
        let pieces = preview::row(&shaped, &r, &l).unwrap();
        let named: Vec<_> = pieces
            .iter()
            .filter(|p| p.text.starts_with("name = "))
            .collect();
        assert_eq!(named.len(), 1);
        assert_eq!(named[0].field.as_deref(), Some("site.name"));
        assert!(
            !pieces
                .iter()
                .any(|p| p.field.as_deref() == Some("area.name"))
        );
    }

    #[test]
    fn influx_emitted_names_the_points_own_time_from_the_part_the_writer_stamps_it_with() {
        let layout = Layout::parse(include_str!("../layouts/default.toml")).unwrap();
        // Whatever the lines do to the columns, each point is stamped from `influx.time`.
        let held = influx_emitted(&apply(&layout, &lines("reading.tag")).unwrap()).unwrap();
        assert!(held.contains(&("time".to_owned(), INFLUX_TIME.to_owned())));
        // No other part is written as the point's time.
        assert_eq!(
            held.iter().filter(|(_, path)| path == INFLUX_TIME).count(),
            1
        );
        // A layout stamping points from a field no central part carries writes no part there.
        let mut own = layout.clone();
        own.influx.time = own.influx.fallback_time;
        assert!(
            !influx_emitted(&own)
                .unwrap()
                .iter()
                .any(|(_, path)| path == INFLUX_TIME)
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
