//! The simulated outputs' mapping contracts, made by the real library from the shipped edge
//! schemas (EXAMPLE outputs): one signed and losing relationships, one paused because its target
//! dropped a mapped column, and an archive in the same database as the first, whose table names
//! carry a suffix with the reason (the first holds the plain names).
use kyubi_engine_api::{Error, OutputContractsView};
use kyubi_output_mapping::{Central, Contract, Fit, Library, Settings, output_view};
use std::collections::BTreeSet;

/// Contract changes applied in the simulator: per output, its versions since the shipped one
/// and the lines a person changed (field to central part, or unmapped).
#[derive(Debug, Default, Clone)]
pub(crate) struct Edits {
    languages: std::collections::BTreeMap<String, String>,
    versions: std::collections::BTreeMap<String, u32>,
    lines: std::collections::BTreeMap<(String, String), Option<String>>,
    tables: std::collections::BTreeMap<(String, String), String>,
}

impl Edits {
    /// A line changed by `by`: applied as the contract's next version.
    pub(crate) fn line(&mut self, output: &str, field: &str, part: Option<&str>) {
        self.lines.insert(
            (output.to_owned(), field.to_owned()),
            part.map(str::to_owned),
        );
        *self.versions.entry(output.to_owned()).or_default() += 1;
    }
    pub(crate) fn languages(&self) -> impl Iterator<Item = (&str, &str)> {
        self.languages
            .iter()
            .map(|(output, language)| (output.as_str(), language.as_str()))
    }

    /// Select or clear the output language after checking the resulting contract.
    pub(crate) fn language(&mut self, output: &str, language: Option<&str>) -> Result<(), Error> {
        let mut next = self.clone();
        if let Some(tag) = language {
            next.languages.insert(output.to_owned(), tag.to_owned());
        } else {
            next.languages.remove(output);
        }
        *next.versions.entry(output.to_owned()).or_default() += 1;
        if !edited(&next)?.outputs.iter().any(|o| o.output == output) {
            return Err(Error::NotFound);
        }
        *self = next;
        Ok(())
    }
    /// A table renamed: applied as the contract's next version, refused (nothing changed) when
    /// the name is not one a table may have or another output in its database holds it.
    pub(crate) fn table(&mut self, output: &str, role: &str, name: &str) -> Result<(), Error> {
        let mut next = self.clone();
        next.tables
            .insert((output.to_owned(), role.to_owned()), name.to_owned());
        *next.versions.entry(output.to_owned()).or_default() += 1;
        let view = edited(&next)?;
        let shown = view
            .outputs
            .iter()
            .find(|o| o.output == output)
            .and_then(|o| o.contract.as_ref())
            .ok_or(Error::NotFound)?;
        if !shown
            .tables
            .iter()
            .any(|t| t.role == role && t.name == name)
        {
            return Err(Error::InvalidRequest);
        }
        *self = next;
        Ok(())
    }
    /// Several lines a person changed, signed at once: the contract's next version.
    /// Refused, nothing changed, when they make no contract the output takes.
    pub(crate) fn lines(
        &mut self,
        output: &str,
        changes: &[kyubi_engine_api::LineChange],
    ) -> Result<(), Error> {
        let mut next = self.clone();
        for c in changes {
            next.lines
                .insert((output.to_owned(), c.field.clone()), c.part.clone());
        }
        *next.versions.entry(output.to_owned()).or_default() += 1;
        let (central, settings, library) = library()?;
        let view = edited(&next)?;
        let shown = view
            .outputs
            .iter()
            .find(|o| o.output == output)
            .ok_or(Error::NotFound)?;
        let contract = shown.contract.as_ref().ok_or(Error::NotFound)?;
        let schema = library
            .get(contract.base.split('@').next().unwrap_or_default())
            .ok_or(Error::Unavailable)?;
        let lines: Vec<_> = contract
            .lines
            .iter()
            .map(|l| kyubi_engine_api::PreviewLine {
                part: l.part.clone(),
                field: l.field.clone(),
            })
            .collect();
        kyubi_output_mapping::unsigned(
            &Contract::propose(output, schema, &central, None),
            &lines,
            schema,
            &central,
            &settings,
        )
        .map_err(|_| Error::InvalidRequest)?;
        if matches!(shown.fit, kyubi_engine_api::FitView::CantTake { .. }) {
            return Err(Error::InvalidRequest);
        }
        *self = next;
        Ok(())
    }
    /// The proposed change signed: the next version.
    pub(crate) fn proposal(&mut self, output: &str) {
        *self.versions.entry(output.to_owned()).or_default() += 1;
    }
}

/// One EXAMPLE output, from `fake_outputs.toml`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Simulated {
    name: String,
    edge_schema: String,
    #[serde(default)]
    paused: Option<String>,
    #[serde(default)]
    shared: bool,
    /// Its target cannot describe itself: every mapped field is Kyubi's own, shown unchecked.
    #[serde(default)]
    self_made: bool,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SimulatedOutputs {
    output: Vec<Simulated>,
}

/// The EXAMPLE outputs; none when the file cannot be read (a test checks it can).
fn simulated() -> Vec<Simulated> {
    toml::from_str::<SimulatedOutputs>(include_str!("fake_outputs.toml"))
        .map(|o| o.output)
        .unwrap_or_default()
}

/// The central schema, the shipped limits and the edge-schema library beside the repository,
/// as the simulator reads them for outputs and sources alike.
pub(crate) fn library() -> Result<(Central, Settings, Library), Error> {
    let central = Central::shipped().map_err(|_| Error::Unavailable)?;
    let settings = Settings::shipped().map_err(|_| Error::Unavailable)?;
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/edge");
    let library = Library::load(&folder, &central, &settings).map_err(|_| Error::Unavailable)?;
    Ok((central, settings, library))
}

pub(crate) fn edited(edits: &Edits) -> Result<OutputContractsView, Error> {
    let (central, settings, library) = library()?;
    let held: BTreeSet<String> = central.groups().iter().map(|g| g.name.clone()).collect();
    let mut outputs = Vec::new();
    // Contracts already made for the outputs in the simulated plant database.
    let mut database: Vec<Contract> = Vec::new();
    for Simulated {
        name,
        edge_schema,
        paused,
        shared,
        self_made,
    } in simulated()
    {
        let name = name.as_str();
        let Some(schema) = library.get(&edge_schema) else {
            continue;
        };
        let taken = kyubi_output_mapping::taken(&database);
        let mut contract =
            Contract::propose(name, schema, &central, None).clear_of(&taken, &settings);
        contract.language = edits.languages.get(name).cloned();
        contract.version = 1 + edits.versions.get(name).copied().unwrap_or(0);
        for ((output, role), table) in &edits.tables {
            if output == name {
                contract =
                    kyubi_output_mapping::with_table(&contract, role, table, "simulated person");
            }
        }
        if contract.check(schema, &central, &settings).is_err() || contract.clash(&taken).is_err() {
            return Err(Error::InvalidRequest);
        }
        if shared {
            database.push(contract.clone());
        }
        for ((output, field), part) in &edits.lines {
            if output != name {
                continue;
            }
            contract.line.retain(|l| &l.field != field);
            if let Some(part) = part {
                contract.line.push(kyubi_output_mapping::Line {
                    part: part.clone(),
                    field: field.clone(),
                    by: "simulated person".into(),
                });
            }
        }
        if contract.language.is_some() {
            contract
                .check(schema, &central, &settings)
                .map_err(|_| Error::InvalidRequest)?;
        }
        let target = kyubi_output_mapping::Target {
            accepts: held.clone(),
            style: schema.style.clone(),
            edge_schema: schema.id.clone(),
        };
        let fit: Fit = kyubi_output_mapping::fit(&held, Some(&target), schema, &contract, &central);
        if let Fit::Loses(parts) = &fit {
            contract.losses = parts.clone();
        }
        let unchecked = if self_made {
            contract
                .line
                .iter()
                .map(|l| kyubi_engine_api::UncheckedFieldView {
                    field: l.field.clone(),
                    why: kyubi_engine_api::UncheckedWhy::SelfMade,
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut view = output_view(
            name,
            Some(&contract),
            &fit,
            None,
            kyubi_output_mapping::Checked { paused, unchecked },
            Some(schema),
            &central,
        );
        // One proposed line the simulator marks as Kyubi's guess, with why, so the map shows an
        // undecided row (test support only: a real box takes guesses from the edge schema).
        if name == "simulated-output" {
            for field in view.fields.iter_mut().filter(|f| f.name == GUESSED.0) {
                field.guess = Some(GUESSED.1.to_owned());
            }
        }
        outputs.push(view);
    }
    Ok(OutputContractsView { outputs })
}

/// The simulated output's field Kyubi's proposal fills by a guess, and why.
const GUESSED: (&str, &str) = (
    "machine.parent_id",
    "EXAMPLE: no column says what a machine belongs to; Kyubi took the nearest level above it",
);

/// Which entity's tables (`asset.history`, ...) the simulated context writes each target object
/// into, as the context layout derives them from the plant's schema pack.
const SIMULATED_ENTITY: &[(&str, &str)] = &[
    ("site", "asset"),
    ("area", "asset"),
    ("machine", "asset"),
    ("kind", "asset"),
    ("relation", "flow"),
    ("current", "point"),
];

/// EXAMPLE values the simulated readings carry, per central part (the simulated plant's).
const EXAMPLE: &[(&str, &str)] = &[
    ("site", "EXAMPLE Site"),
    ("area", "EXAMPLE-A1"),
    ("machine", "EXAMPLE-P-101"),
    ("kind", "Pump"),
    ("parent", "EXAMPLE-A1"),
    ("relation", "feeds"),
    ("related", "EXAMPLE-P-102"),
    ("signal", "EXAMPLE-P-101/speed"),
    ("value", "1482"),
    ("unit", "rpm"),
    ("quality", "good"),
    ("latest_value", "1482"),
];

/// The simulated "Will send": the fit of `lines` by the real library, and the EXAMPLE reading's
/// row and context tables in the shape the SQL renderer gives (each column a piece marked with
/// its line, every table under its readable name). The broker output's real package renders its messages; the simulator does not, and
/// says so. Lines that make no contract the output takes are refused, as the engine refuses them.
pub(crate) fn preview(
    edits: &Edits,
    output: &str,
    lines: &[kyubi_engine_api::PreviewLine],
) -> Result<kyubi_engine_api::OutputPreviewView, Error> {
    let (central, settings, library) = library()?;
    let view = edited(edits)?;
    let shown = view
        .outputs
        .iter()
        .find(|o| o.output == output)
        .ok_or(Error::NotFound)?;
    let base = shown.contract.as_ref().ok_or(Error::NotFound)?;
    let schema = library
        .get(base.base.split('@').next().unwrap_or_default())
        .ok_or(Error::Unavailable)?;
    let proposed = Contract::propose(output, schema, &central, None);
    let contract = kyubi_output_mapping::unsigned(&proposed, lines, schema, &central, &settings)
        .map_err(|_| Error::InvalidRequest)?;
    let held: BTreeSet<String> = central.groups().iter().map(|g| g.name.clone()).collect();
    let target = kyubi_output_mapping::Target {
        accepts: held.clone(),
        style: schema.style.clone(),
        edge_schema: schema.id.clone(),
    };
    let fit = kyubi_output_mapping::fit_view(&kyubi_output_mapping::fit(
        &held,
        Some(&target),
        schema,
        &contract,
        &central,
    ));
    if schema.style != "tables" {
        return Ok(kyubi_engine_api::OutputPreviewView {
            output: output.to_owned(),
            fit,
            items: vec![],
            more: 0,
            at_ms: None,
            unavailable: Some(
                "EXAMPLE: the simulator renders only its SQL outputs; a real broker output's package shows its messages here".into(),
            ),
        });
    }
    // One EXAMPLE reading and the EXAMPLE context sealed last, in the shape the SQL renderer
    // gives: the readings row first, then every table the contract names under its readable
    // name (identity, history, current), each column a line fills marked with that line.
    let read_at = utc_text(wall_ms());
    let value_of = |part: &str| {
        if part == "time" || part == "latest_time" {
            return read_at.clone();
        }
        EXAMPLE
            .iter()
            .find(|(p, _)| *p == part)
            .map(|(_, v)| (*v).to_owned())
            .unwrap_or_default()
    };
    let piece = |l: &kyubi_output_mapping::Line| {
        let value = value_of(&l.part);
        let (object, column) = l.field.rsplit_once('.').unwrap_or(("", l.field.as_str()));
        // A context table holds every level in one table: the row says which level it is.
        let text = if object == "kind" {
            format!("kind = {value}\n")
        } else if object == "reading" || object == "current" || column != "name" {
            format!("{column} = {value}\n")
        } else {
            format!("{object}: label = {value}\n")
        };
        kyubi_engine_api::PreviewPieceView {
            text,
            field: Some(l.field.clone()),
            value: Some(value),
        }
    };
    let object_of = |l: &kyubi_output_mapping::Line| {
        schema
            .field(&l.field)
            .and_then(|f| f.object())
            .map(str::to_owned)
    };
    let mut all: Vec<kyubi_engine_api::PreviewItemView> = Vec::new();
    let readings: Vec<_> = contract
        .line
        .iter()
        .filter(|l| object_of(l).as_deref() == Some("reading"))
        .map(piece)
        .collect();
    if !readings.is_empty() {
        all.push(kyubi_engine_api::PreviewItemView {
            place: "INSERT INTO readings".into(),
            pieces: readings,
        });
    }
    // In the order the delivery writes them: identities, then history, then current.
    let mut tables: Vec<_> = base.tables.iter().collect();
    tables.sort_by_key(|t| {
        ["ids", "history", "current"]
            .iter()
            .position(|k| t.role.ends_with(k))
            .unwrap_or(3)
    });
    for table in tables {
        let (entity, kind) = table.role.split_once('.').unwrap_or((&table.role, ""));
        let pieces: Vec<_> = if kind == "ids" {
            vec![kyubi_engine_api::PreviewPieceView {
                text: format!("log = EXAMPLE\nid = EXAMPLE-{entity}-1\n"),
                field: None,
                value: None,
            }]
        } else {
            let mut filled: Vec<_> = contract
                .line
                .iter()
                .filter(|l| {
                    object_of(l).is_some_and(|o| {
                        SIMULATED_ENTITY
                            .iter()
                            .any(|(ob, e)| *ob == o && *e == entity)
                    })
                })
                .collect();
            filled.sort_by_key(|l| {
                let object = object_of(l);
                schema
                    .object
                    .iter()
                    .position(|o| Some(&o.name) == object.as_ref())
            });
            filled.into_iter().map(piece).collect()
        };
        let pieces = if pieces.is_empty() {
            vec![kyubi_engine_api::PreviewPieceView {
                text: format!("id = EXAMPLE-{entity}-1\n"),
                field: None,
                value: None,
            }]
        } else {
            pieces
        };
        let verb = if kind == "current" {
            "UPDATE"
        } else {
            "INSERT INTO"
        };
        all.push(kyubi_engine_api::PreviewItemView {
            place: format!("{verb} {}", table.name),
            pieces,
        });
    }
    let total = all.len();
    let items: Vec<_> = all.into_iter().take(settings.preview.items).collect();
    let shown_items = items.len();
    Ok(kyubi_engine_api::OutputPreviewView {
        output: output.to_owned(),
        fit,
        items,
        more: u64::try_from(total - shown_items).unwrap_or_default(),
        // The simulated reading is the newest one: read just now.
        at_ms: u64::try_from(wall_ms()).ok(),
        unavailable: None,
    })
}

/// The wall clock, for what the simulator says it read just now.
pub(crate) fn wall_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// A wall-clock time as UTC text (`2026-11-25T10:42:07Z`).
fn utc_text(ms: i64) -> String {
    let (year, month, day, hour, minute, second, _) = kyubi_fs::calendar::parts_ms(ms);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// The simulated "What arrived": EXAMPLE rows for a table output, the plain refusal a package
/// that cannot read back gives for any other shape (as the real packages answer), paged by the
/// shipped settings.
pub(crate) fn arrived(
    output: &str,
    after: Option<&str>,
) -> Result<kyubi_engine_api::OutputArrivedView, Error> {
    let (_, settings, library) = library()?;
    let limit = settings.arrived.default.min(settings.arrived.max);
    let shown = simulated()
        .into_iter()
        .find(|o| o.name == output)
        .ok_or(Error::NotFound)?;
    let schema = library.get(&shown.edge_schema).ok_or(Error::Unavailable)?;
    if schema.style != "tables" {
        return Ok(kyubi_engine_api::OutputArrivedView {
            output: output.to_owned(),
            items: vec![],
            next: None,
            unavailable: Some(
                "EXAMPLE: this output cannot read back what arrived at its target".into(),
            ),
        });
    }
    let total = 120usize;
    let skip: usize = after
        .map_or(Ok(0), str::parse)
        .map_err(|_| Error::InvalidRequest)?;
    let items = (skip..total.min(skip + limit))
        .map(|i| kyubi_engine_api::ArrivedRow {
            place: "readings".into(),
            text: format!(
                r#"{{"log_id":"EXAMPLE","position":{},"point":"EXAMPLE-P-101/speed","value_f64":{}}}"#,
                total - i,
                1480 + (i % 7)
            ),
        })
        .collect::<Vec<_>>();
    let next = (skip + items.len() < total).then(|| (skip + items.len()).to_string());
    Ok(kyubi_engine_api::OutputArrivedView {
        output: output.to_owned(),
        items,
        next,
        unavailable: None,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::Edits;

    #[test]
    fn language_coverage_lists_only_outputs_that_still_select_the_pack() {
        let languages = crate::fake_language::Languages::default();
        let mut packs = languages.packs().unwrap();
        let tag = packs.packs.first().unwrap().language.clone();
        let mut edits = Edits::default();
        edits.language("simulated-output", Some(&tag)).unwrap();
        edits.language("simulated-archive", Some(&tag)).unwrap();
        packs.set_outputs(edits.languages());
        assert_eq!(
            packs.packs[0].outputs,
            ["simulated-archive", "simulated-output"]
        );
        assert!(packs.packs.iter().skip(1).all(|p| p.outputs.is_empty()));
        edits.language("simulated-archive", None).unwrap();
        packs.set_outputs(edits.languages());
        assert_eq!(packs.packs[0].outputs, ["simulated-output"]);
    }

    #[test]
    fn selecting_and_clearing_an_output_language_versions_only_that_contract() {
        let mut edits = Edits::default();
        let contract = |edits: &Edits, name: &str| {
            super::edited(edits)
                .unwrap()
                .outputs
                .into_iter()
                .find(|o| o.output == name)
                .unwrap()
                .contract
                .unwrap()
        };
        let output = "simulated-output";
        let before = contract(&edits, output);
        let archive = contract(&edits, "simulated-archive");
        edits.language(output, Some("pt-BR")).unwrap();
        let selected = contract(&edits, output);
        assert_eq!(selected.language.as_deref(), Some("pt-BR"));
        assert_ne!(selected.digest, before.digest);
        assert_eq!(selected.cite, "simulated-output@2");
        assert!(edits.language(output, Some("not a tag")).is_err());
        assert_eq!(contract(&edits, output), selected);
        assert_eq!(contract(&edits, "simulated-archive"), archive);
        edits.language(output, None).unwrap();
        let cleared = contract(&edits, output);
        assert_eq!(cleared.language, None);
        assert_eq!(cleared.cite, "simulated-output@3");
    }

    #[test]
    fn the_archive_in_the_same_database_gets_suffixed_names_with_the_reason_and_a_rename_applies() {
        let mut edits = Edits::default();
        let v = super::edited(&edits).unwrap();
        let tables = |v: &kyubi_engine_api::OutputContractsView, o: &str| {
            v.outputs
                .iter()
                .find(|x| x.output == o)
                .unwrap()
                .contract
                .clone()
                .unwrap()
                .tables
        };
        let plain = tables(&v, "simulated-output");
        assert!(
            plain
                .iter()
                .any(|t| t.name == "assets_current" && t.why.is_none())
        );
        let archive = tables(&v, "simulated-archive");
        let assets = archive.iter().find(|t| t.role == "asset.current").unwrap();
        assert!(
            assets.name.starts_with("assets_current_"),
            "{}",
            assets.name
        );
        assert_eq!(
            assets.why.as_deref(),
            Some("assets_current is already used by simulated-output in the same database")
        );
        edits
            .table("simulated-output", "asset.current", "plant_assets")
            .unwrap();
        let v = super::edited(&edits).unwrap();
        let one = v.outputs[0].contract.as_ref().unwrap();
        assert_eq!(one.cite, "simulated-output@2");
        assert!(
            one.tables
                .iter()
                .any(|t| t.name == "plant_assets" && t.by == "simulated person")
        );
        // Hostile, or held by the other output in the database: refused, nothing changed.
        for bad in ["x; drop table y", "select", "parts_current"] {
            assert!(
                edits
                    .table("simulated-output", "asset.current", bad)
                    .is_err()
            );
        }
        let held = archive
            .iter()
            .find(|t| t.role == "part.current")
            .unwrap()
            .name
            .clone();
        assert!(
            edits
                .table("simulated-output", "point.current", &held)
                .is_err()
        );
        assert_eq!(
            super::edited(&edits).unwrap().outputs[0]
                .contract
                .as_ref()
                .unwrap()
                .cite,
            "simulated-output@2"
        );
    }

    #[test]
    fn a_changed_line_and_a_signed_proposal_become_the_next_versions() {
        let mut edits = Edits::default();
        edits.line("simulated-output", "site.name", Some("area"));
        let v = super::edited(&edits).unwrap();
        let one = &v.outputs[0].contract.as_ref().unwrap();
        assert_eq!(one.cite, "simulated-output@2");
        assert!(
            one.lines
                .iter()
                .any(|l| l.field == "site.name" && l.part == "area")
        );
        edits.line("simulated-output", "site.name", None);
        edits.proposal("simulated-output");
        let v = super::edited(&edits).unwrap();
        let one = &v.outputs[0].contract.as_ref().unwrap();
        assert_eq!(one.cite, "simulated-output@4");
        assert!(!one.lines.iter().any(|l| l.field == "site.name"));
    }

    #[test]
    fn will_send_follows_the_lines_shown_marks_each_piece_and_refuses_hostile_lines() {
        let edits = Edits::default();
        let line = |part: &str, field: &str| kyubi_engine_api::PreviewLine {
            part: part.into(),
            field: field.into(),
        };
        let v = super::preview(
            &edits,
            "simulated-output",
            &[
                line("time", "reading.source_time_ms"),
                line("area", "site.name"),
            ],
        )
        .unwrap();
        assert!(!v.items.is_empty() && v.unavailable.is_none());
        let piece = v
            .items
            .iter()
            .flat_map(|i| &i.pieces)
            .find(|p| p.field.as_deref() == Some("site.name"))
            .unwrap();
        assert_eq!(piece.value.as_deref(), Some("EXAMPLE-A1"));
        assert!(matches!(v.fit, kyubi_engine_api::FitView::Loses { .. }));
        // Every table the contract names is shown under its readable name, the readings first.
        let signed: Vec<_> = super::edited(&edits).unwrap().outputs[0]
            .contract
            .as_ref()
            .unwrap()
            .lines
            .iter()
            .map(|l| line(&l.part, &l.field))
            .collect();
        let all = super::preview(&edits, "simulated-output", &signed).unwrap();
        assert_eq!(all.items[0].place, "INSERT INTO readings");
        let places: Vec<String> = all
            .items
            .iter()
            .map(|i| i.place.clone())
            .chain((0..all.more).map(|_| String::new()))
            .collect();
        for table in [
            "assets_history",
            "assets_current",
            "assets_ids",
            "points_current",
        ] {
            assert!(
                places.iter().any(|p| p.ends_with(table)),
                "{table}: {places:?}"
            );
        }
        assert!(!places.iter().any(|p| p.contains("example_")));
        // The time line taken away: the output can't take it (time is required).
        let v = super::preview(&edits, "simulated-output", &[line("area", "site.name")]).unwrap();
        assert!(matches!(v.fit, kyubi_engine_api::FitView::CantTake { .. }));
        for bad in [
            line("value", "reading.drop table x"),
            line("nonsense", "reading.source_time_ms"),
            line("site", "reading.value_f64"),
        ] {
            assert!(super::preview(&edits, "simulated-output", &[bad]).is_err());
        }
        let uns = super::preview(&edits, "example-uns", &[line("time", "readable.time")]).unwrap();
        assert!(uns.items.is_empty() && uns.unavailable.is_some());
    }

    #[test]
    fn signing_several_lines_is_one_version() {
        let mut edits = Edits::default();
        edits
            .lines(
                "simulated-output",
                &[
                    kyubi_engine_api::LineChange {
                        field: "site.name".into(),
                        part: Some("area".into()),
                    },
                    kyubi_engine_api::LineChange {
                        field: "reading.unit".into(),
                        part: None,
                    },
                ],
            )
            .unwrap();
        // The time line taken away (the output can't take it), or a hostile field: refused.
        for bad in [
            kyubi_engine_api::LineChange {
                field: "reading.source_time_ms".into(),
                part: None,
            },
            kyubi_engine_api::LineChange {
                field: "reading.x; drop table y".into(),
                part: Some("value".into()),
            },
        ] {
            assert!(edits.lines("simulated-output", &[bad]).is_err());
        }
        let v = super::edited(&edits).unwrap();
        let one = v.outputs[0].contract.as_ref().unwrap();
        assert_eq!(one.cite, "simulated-output@2");
        assert!(
            one.lines
                .iter()
                .any(|l| l.field == "site.name" && l.part == "area")
        );
        assert!(!one.lines.iter().any(|l| l.field == "reading.unit"));
    }

    #[test]
    fn the_simulated_outputs_show_a_signed_contract_and_one_paused_by_a_broken_contract() {
        let v = super::edited(&Edits::default()).unwrap();
        assert_eq!(v.outputs.len(), 4);
        assert!(
            v.outputs
                .iter()
                .all(|o| o.contract.is_some() && !o.fields.is_empty())
        );
        // A target that cannot describe itself: every mapped field is listed as unchecked.
        let stream = v
            .outputs
            .iter()
            .find(|o| o.output == "example-stream")
            .unwrap();
        assert!(!stream.unchecked.is_empty());
        assert!(
            stream
                .unchecked
                .iter()
                .all(|u| u.why == kyubi_engine_api::UncheckedWhy::SelfMade)
        );
        assert!(
            v.outputs
                .iter()
                .filter(|o| o.output != "example-stream")
                .all(|o| o.unchecked.is_empty())
        );
        assert!(v.outputs.iter().any(|o| {
            o.paused
                .as_deref()
                .is_some_and(|p| p.starts_with("contract broken:"))
        }));
    }

    #[test]
    fn the_simulator_shows_one_guess_readable_names_and_times_near_now() {
        let edits = Edits::default();
        let v = super::edited(&edits).unwrap();
        let out = &v.outputs[0];
        let guessed: Vec<_> = out.fields.iter().filter(|f| f.guess.is_some()).collect();
        assert_eq!(guessed.len(), 1, "one undecided row with its reason");
        assert!(guessed[0].guess.as_deref().unwrap().starts_with("EXAMPLE"));
        let now = super::wall_ms();
        let p = super::preview(
            &edits,
            "simulated-output",
            &[kyubi_engine_api::PreviewLine {
                part: "time".into(),
                field: "reading.source_time_ms".into(),
            }],
        )
        .unwrap();
        let at = i64::try_from(p.at_ms.unwrap()).unwrap();
        assert!((now - at).abs() < 60_000, "read just now");
        let a = super::arrived("simulated-output", None).unwrap();
        assert!(a.items.iter().all(|i| i.place == "readings"));
        let refused = super::arrived("example-uns", None).unwrap();
        assert!(refused.items.is_empty() && refused.unavailable.is_some());
        assert!(matches!(
            super::arrived("nobody", None),
            Err(kyubi_engine_api::Error::NotFound)
        ));
        assert_eq!(super::utc_text(1_764_067_327_000), "2025-11-25T10:42:07Z");
        assert_eq!(super::utc_text(0), "1970-01-01T00:00:00Z");
    }
}
