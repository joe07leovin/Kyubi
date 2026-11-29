//! The simulated sources' inbound contracts, made by the real library from the shipped edge
//! schemas (EXAMPLE sources, no plant names): the EXAMPLE PLC whose tags Site › Tags places by
//! its naming pattern (no contract signed yet: Kyubi's proposal, every placement kept), and the
//! pushed sources of `fake_sources.toml`, each signed from its first births whose later births
//! renamed a device and gave a metric a folder level: those tags wait as "contract broken", the
//! rest keep flowing.
//! Inbound contract edits apply here as the engine applies them (review, apply, next version).
use crate::tag_pattern::Item;
use kyubi_engine_api::{Error, NamePattern, SetupEdit, SourceContractsView};
use kyubi_output_mapping::{
    Central, EdgeSchema, Settings, Signed, SourceEdit, SourceEditError, SourceTag, propose_for,
    source_edit, source_tag, source_view,
};
use std::collections::BTreeMap;

/// Who signed the simulator's first contract.
const SIGNER: &str = "simulated person";

/// One EXAMPLE pushed source, from `fake_sources.toml`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Pushed {
    name: String,
    edge_schema: String,
    born: Vec<String>,
    later: Vec<String>,
}

impl Pushed {
    /// Every name it sent: its first births, then the later ones.
    fn names(&self) -> Vec<&str> {
        self.born
            .iter()
            .chain(&self.later)
            .map(String::as_str)
            .collect()
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PushedSources {
    source: Vec<Pushed>,
}

/// The EXAMPLE pushed sources; none when the file cannot be read (a test checks it can).
fn pushed() -> Vec<Pushed> {
    toml::from_str::<PushedSources>(include_str!("fake_sources.toml"))
        .map(|p| p.source)
        .unwrap_or_default()
}

fn plain(names: &[&str]) -> Vec<SourceTag> {
    names
        .iter()
        .map(|n| SourceTag {
            name: (*n).to_owned(),
            ..SourceTag::default()
        })
        .collect()
}

/// Inbound contracts signed in the simulator, by source.
#[derive(Debug, Clone)]
pub(crate) struct Sources {
    signed: BTreeMap<String, Signed>,
}

impl Default for Sources {
    /// Each pushed source signed from its first births.
    fn default() -> Self {
        let mut signed = BTreeMap::new();
        let Ok((central, settings, library)) = crate::fake_contracts::library() else {
            return Self { signed };
        };
        for source in pushed() {
            let born: Vec<&str> = source.born.iter().map(String::as_str).collect();
            if let Some(card) = library.get(&source.edge_schema)
                && let Some(p) = propose_for(
                    &source.name,
                    &plain(&born),
                    Some(card),
                    None,
                    None,
                    None,
                    &central,
                    &settings,
                )
                && let Ok((s, _)) = source_edit(
                    None,
                    Some(&p),
                    &SourceEdit::Proposal {
                        languages: None,
                        digest: &p.contract.digest(),
                    },
                    SIGNER,
                    &central,
                    &settings,
                )
            {
                signed.insert(source.name, s);
            }
        }
        Self { signed }
    }
}

/// One simulated source: its name, tags, card edge schema and the pattern on Tags.
struct One<'a> {
    source: String,
    tags: Vec<SourceTag>,
    card: Option<&'a EdgeSchema>,
    pattern: Option<&'a NamePattern>,
}

fn sources<'a>(
    items: &[Item],
    pattern: &'a NamePattern,
    library: &'a kyubi_output_mapping::Library,
    settings: &Settings,
) -> Vec<One<'a>> {
    let fallback: Vec<&EdgeSchema> = library
        .get(&settings.source.default_edge_schema)
        .into_iter()
        .collect();
    let plc = items
        .first()
        .map(|i| i.tag.device.clone())
        .unwrap_or_default();
    let mut all = vec![One {
        tags: items
            .iter()
            .map(|i| source_tag(&i.name, i.placed, &i.cells, &i.guessed, &fallback))
            .collect(),
        source: plc,
        card: None,
        pattern: Some(pattern),
    }];
    all.extend(pushed().into_iter().map(|p| One {
        tags: plain(&p.names()),
        card: library.get(&p.edge_schema),
        source: p.name,
        pattern: None,
    }));
    all
}

impl Sources {
    fn proposal(
        &self,
        one: &One<'_>,
        library: &kyubi_output_mapping::Library,
        central: &Central,
        settings: &Settings,
    ) -> Option<kyubi_output_mapping::SourceProposal> {
        propose_for(
            &one.source,
            &one.tags,
            one.card,
            library.get(&settings.source.default_edge_schema),
            one.pattern,
            self.signed.get(&one.source),
            central,
            settings,
        )
    }

    /// Every simulated source's contract view.
    pub(crate) fn view(
        &self,
        items: &[Item],
        pattern: &NamePattern,
    ) -> Result<SourceContractsView, Error> {
        let (central, settings, library) = crate::fake_contracts::library()?;
        Ok(SourceContractsView {
            sources: sources(items, pattern, &library, &settings)
                .iter()
                .map(|one| {
                    let proposal = self.proposal(one, &library, &central, &settings);
                    source_view(
                        &one.source,
                        self.signed.get(&one.source),
                        proposal.as_ref(),
                        &one.tags,
                        &central,
                        &settings,
                    )
                })
                .collect(),
        })
    }

    /// Apply one inbound contract edit by `by`, as the engine does.
    pub(crate) fn edit(
        &mut self,
        items: &[Item],
        pattern: &NamePattern,
        edit: &SetupEdit,
        by: &str,
    ) -> Result<(), Error> {
        let (central, settings, library) = crate::fake_contracts::library()?;
        let (source, change) = match edit {
            SetupEdit::SourceContractLine {
                source,
                field,
                part,
            } => (
                source,
                SourceEdit::Line {
                    field,
                    part: part.as_deref(),
                },
            ),
            SetupEdit::SourceContractLines { source, lines } => {
                (source, SourceEdit::Lines { lines })
            }
            SetupEdit::SourceContractProposal {
                source,
                digest,
                languages,
            } => (
                source,
                SourceEdit::Proposal {
                    digest,
                    languages: languages.as_deref(),
                },
            ),
            _ => return Err(Error::InvalidRequest),
        };
        let all = sources(items, pattern, &library, &settings);
        let one = all
            .iter()
            .find(|o| &o.source == source)
            .ok_or(Error::NotFound)?;
        let proposal = self.proposal(one, &library, &central, &settings);
        let (signed, _) = source_edit(
            self.signed.get(source),
            proposal.as_ref(),
            &change,
            by,
            &central,
            &settings,
        )
        .map_err(|e| match e {
            SourceEditError::Missing => Error::NotFound,
            SourceEditError::Stale => Error::Conflict,
            SourceEditError::Refused(_) => Error::InvalidRequest,
        })?;
        self.signed.insert(source.clone(), signed);
        Ok(())
    }

    /// What came in from `source`: the newest record of each of its names as received (the
    /// EXAMPLE values the simulated plant read at `at_ms`), each name in the pieces its
    /// contract (signed, else proposed) reads; bounded by the `[source] came_in` setting.
    pub(crate) fn came_in(
        &self,
        items: &[Item],
        pattern: &NamePattern,
        source: &str,
        at_ms: i64,
    ) -> Result<kyubi_engine_api::SourceCameInView, Error> {
        let (central, settings, library) = crate::fake_contracts::library()?;
        let all = sources(items, pattern, &library, &settings);
        let one = all
            .iter()
            .find(|o| o.source == source)
            .ok_or(Error::NotFound)?;
        let proposal = self.proposal(one, &library, &central, &settings);
        let signed = self.signed.get(source);
        // The PLC's names carry their own newest value; a pushed source's births carry EXAMPLE
        // ones.
        let pushed = pushed().into_iter().find(|p| p.name == source);
        let mut records: Vec<(String, Option<String>, Option<i64>)> = if let Some(p) = pushed {
            p.names()
                .iter()
                .zip(0i64..)
                .map(|(name, n)| {
                    (
                        (*name).to_owned(),
                        Some(format!("{}", 40 + n * 7)),
                        Some(at_ms - n * 1_000),
                    )
                })
                .collect()
        } else {
            // Their times moved so the newest is `at_ms`, each keeping its age to the others.
            let newest = items.iter().filter_map(|i| i.at_ms).max().unwrap_or(at_ms);
            items
                .iter()
                .map(|i| {
                    (
                        i.name.clone(),
                        i.last.clone(),
                        i.at_ms.map(|t| at_ms - (newest - t)),
                    )
                })
                .collect()
        };
        records.sort_by_key(|(_, _, at)| std::cmp::Reverse(*at));
        let total = u64::try_from(records.len()).unwrap_or(u64::MAX);
        let items = records
            .into_iter()
            .take(settings.source.came_in)
            .map(|(name, value, at)| kyubi_engine_api::CameInRow {
                name: kyubi_output_mapping::came_in_name(
                    &name,
                    signed,
                    proposal.as_ref(),
                    &central,
                    &settings,
                )
                .into_iter()
                .map(|(text, field)| kyubi_engine_api::CameInPiece { text, field })
                .collect(),
                value,
                unit: None,
                quality: Some("good".into()),
                at_ms: at,
            })
            .collect();
        Ok(kyubi_engine_api::SourceCameInView {
            source: source.to_owned(),
            items,
            total,
            unavailable: None,
        })
    }

    /// Whether `source` is one the simulator has.
    pub(crate) fn has(&self, items: &[Item], source: &str) -> bool {
        pushed().iter().any(|p| p.name == source)
            || items.first().is_some_and(|i| i.tag.device == source)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn pattern() -> NamePattern {
        NamePattern {
            separator: "-".into(),
            positions: ["site", "area", "equipment", "signal"]
                .iter()
                .map(|role| kyubi_engine_api::PatternPosition {
                    role: (*role).into(),
                    typed: false,
                    meanings: BTreeMap::new(),
                })
                .collect(),
        }
    }

    #[test]
    fn the_simulator_proposes_signs_shows_drift_and_applies_a_line() {
        let mut items = crate::fake_tags::items(0);
        // One tag already placed: it is kept through the upgrade.
        items[0].placed = true;
        items[0].cells = crate::fake_tags::LEVELS
            .iter()
            .zip(items[0].name.split('-'))
            .map(|((l, _), v)| ((*l).to_owned(), v.to_owned()))
            .collect();
        let pattern = pattern();
        let mut sources = Sources::default();
        let v = sources.view(&items, &pattern).unwrap();
        assert_eq!(v.sources.len(), 2);
        let plc = &v.sources[0];
        assert!(plc.contract.is_none());
        let proposal = plc.proposal.as_ref().unwrap();
        assert_eq!(plc.verdict, kyubi_engine_api::SourceVerdict::NotSigned {});
        assert!(
            plc.rows
                .iter()
                .any(|r| r.part == "machine" && r.field.as_deref() == Some("equipment"))
        );
        // The Sparkplug source: signed, two tags wait as broken, the rest flow.
        let sp = &v.sources[1];
        assert_eq!(sp.contract.as_ref().unwrap().cite, "simulated-sparkplug@1");
        assert_eq!(sp.broken_total, 2);
        assert!(
            sp.broken
                .iter()
                .all(|b| b.why.starts_with("contract broken:"))
        );
        assert_eq!(sp.placed, 6);
        // A person signs the PLC's proposal exactly as shown; a stale digest is refused.
        let plc_name = plc.source.clone();
        let stale = SetupEdit::SourceContractProposal {
            languages: None,
            source: plc_name.clone(),
            digest: "00".into(),
        };
        assert_eq!(
            sources.edit(&items, &pattern, &stale, "a person"),
            Err(Error::Conflict)
        );
        let sign = SetupEdit::SourceContractProposal {
            languages: None,
            source: plc_name.clone(),
            digest: proposal.digest.clone(),
        };
        sources.edit(&items, &pattern, &sign, "a person").unwrap();
        let v = sources.view(&items, &pattern).unwrap();
        let plc = &v.sources[0];
        assert_eq!(plc.contract.as_ref().unwrap().cite, format!("{plc_name}@1"));
        assert_eq!(plc.placed as usize, items.len() - plc.broken_total as usize);
        // A changed line is the next version.
        let line = SetupEdit::SourceContractLine {
            source: plc_name.clone(),
            field: "signal".into(),
            part: Some("unit".into()),
        };
        sources.edit(&items, &pattern, &line, "a person").unwrap();
        let v = sources.view(&items, &pattern).unwrap();
        assert_eq!(
            v.sources[0].contract.as_ref().unwrap().cite,
            format!("{plc_name}@2")
        );
        // An unknown source is not found; a hostile line is refused whole.
        let nope = SetupEdit::SourceContractLine {
            source: "nope".into(),
            field: "x".into(),
            part: None,
        };
        assert_eq!(
            sources.edit(&items, &pattern, &nope, "a person"),
            Err(Error::NotFound)
        );
        let bad = SetupEdit::SourceContractLine {
            source: plc_name,
            field: "signal\u{0}".into(),
            part: Some("site".into()),
        };
        assert_eq!(
            sources.edit(&items, &pattern, &bad, "a person"),
            Err(Error::InvalidRequest)
        );
    }

    #[test]
    fn what_came_in_shows_names_as_received_marked_by_the_field_that_reads_them() {
        let items = crate::fake_tags::items(1_764_000_000_000);
        let sources = Sources::default();
        let pushed = pushed().remove(0).name;
        let v = sources
            .came_in(&items, &pattern(), &pushed, 1_764_000_000_000)
            .unwrap();
        assert_eq!(v.total, 8);
        // Newest first, every record with its time.
        assert!(v.items.windows(2).all(|w| w[0].at_ms >= w[1].at_ms));
        let first = &v.items[0];
        let text: String = first.name.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(text, "ExampleGroup/Edge1/Dev1/speed");
        assert!(
            first
                .name
                .iter()
                .any(|p| p.text == "Dev1" && p.field.as_deref() == Some("device"))
        );
        // A name the contract does not read is shown as received, nothing marked.
        let later = v
            .items
            .iter()
            .find(|r| r.name.iter().any(|p| p.text.contains("Motor")))
            .unwrap();
        assert_eq!(later.name.len(), 1);
        assert!(later.name[0].field.is_none());
        // The PLC (no contract signed yet): its names read by Kyubi's proposal.
        let plc = &items[0].tag.device;
        let p = sources
            .came_in(&items, &pattern(), plc, 1_764_000_000_000)
            .unwrap();
        assert!(!p.items.is_empty() && p.items.len() <= 20);
        assert!(sources.came_in(&items, &pattern(), "nobody", 0).is_err());
    }
}
