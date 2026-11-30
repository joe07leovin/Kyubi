//! Each source's inbound contract on a real box (docs/designs/output-mapping.md, section 2c):
//! Kyubi proposes it from the naming pattern on Tags, the source card's edge schema, the places
//! already confirmed and its guesses; a person signs it through the setup review and apply (the
//! site's approval policy, no second signer); a line change is the contract's next version.
//! A tag the signed contract does not read waits unplaced: placing by the pattern leaves it out.
//! The same library builds the view here and on the simulator.
use super::*;
use kyubi_output_mapping::{Central, Library, Settings, Signed, SourceEdit, SourceEditError};

/// One source as its contract reads it.
struct One {
    source: String,
    tags: Vec<kyubi_output_mapping::SourceTag>,
    card: Option<String>,
}

#[derive(Default)]
pub(super) struct SourceNameEvidence {
    pub(super) waits: BTreeMap<(String, String), String>,
    pub(super) words: BTreeMap<(String, String), LanguageGuess>,
}

#[derive(Default)]
pub(super) struct LanguageGuess {
    pub(super) reasons: Vec<String>,
    pub(super) cells: BTreeMap<String, String>,
}

impl LanguageGuess {
    fn from_parts(
        dictionary: &kyubi_context::dictionary_pack::Dictionary,
        languages: &[String],
        parts: impl IntoIterator<Item = String>,
        columns: &kyubi_collector::behaviour::Columns,
    ) -> Self {
        use kyubi_context::dictionary_pack::ConceptGroup;
        let mut result = Self::default();
        let mut candidates = BTreeMap::<&str, Option<&str>>::new();
        for word in parts {
            if kyubi_context::uses_multiple_scripts(&word) {
                result.reasons.push(format!("mixed scripts in {word:?}"));
            }
            let Some((tag, ids)) = dictionary.source_word(languages, &word) else {
                continue;
            };
            for id in ids {
                let Some((group, alias)) = dictionary.concept_ids.name(*id) else {
                    continue;
                };
                let column = match group {
                    ConceptGroup::EquipmentClass => &columns.class,
                    ConceptGroup::SignalProperty => &columns.property,
                    _ => continue,
                };
                if !column.is_empty() {
                    let choice = (ids.len() == 1).then_some(alias);
                    let current = candidates.entry(column).or_insert(choice);
                    if *current != choice {
                        *current = None;
                    }
                    result
                        .reasons
                        .push(format!("matched {word:?} ({tag}) -> {alias}"));
                }
            }
        }
        for (column, alias) in candidates {
            if let Some(alias) = alias {
                result.cells.insert(column.to_owned(), alias.to_owned());
            }
        }
        result
    }
}

impl Ports {
    /// The edge schema each configured source's card names, by source.
    fn source_cards(&self, library: &Library, settings: &Settings) -> BTreeMap<String, String> {
        let Ok(channels) = kyubi_collector::workspace::load(&self.config) else {
            return BTreeMap::new();
        };
        let artifacts = kyubi_collector::settings::effective(&self.config)
            .ok()
            .and_then(|policy| {
                kyubi_config::packages::DirectoryPackages::in_state(
                    &kyubi_collector::state::dir(&self.config),
                    policy.packages,
                )
                .and_then(|repository| repository.artifacts())
                .ok()
            })
            .unwrap_or_default();
        channels
            .installed
            .connections
            .iter()
            .filter_map(|c| {
                let text = artifacts
                    .iter()
                    .find(|(p, _)| p.manifest.id == c.adapter)
                    .and_then(|(p, a)| crate::presentation::card_text(p, a, settings.max_bytes))?;
                kyubi_output_mapping::Target::inbound_of_card(&text, library)
                    .inspect_err(|e| tracing::warn!("{}: {e}", c.id))
                    .ok()
                    .flatten()
                    .map(|id| (c.id.clone(), id))
            })
            .collect()
    }

    /// Every source that sent names, with its tags as a proposal reads them.
    fn inbound_sources(
        &self,
        p: &Prepared,
        library: &Library,
        settings: &Settings,
    ) -> Result<Vec<One>, api::Error> {
        let items = self.tag_items(p)?;
        let cards = self.source_cards(library, settings);
        let fallback: Vec<&kyubi_output_mapping::EdgeSchema> = library
            .get(&settings.source.default_edge_schema)
            .into_iter()
            .collect();
        let mut by: BTreeMap<String, One> = BTreeMap::new();
        for i in &items {
            let source = &i.tag.device;
            let one = by.entry(source.clone()).or_insert_with(|| One {
                source: source.clone(),
                tags: Vec::new(),
                card: cards.get(source).cloned(),
            });
            let schemas: Vec<&kyubi_output_mapping::EdgeSchema> = one
                .card
                .as_deref()
                .and_then(|id| library.get(id))
                .into_iter()
                .chain(fallback.iter().copied())
                .collect();
            one.tags.push(kyubi_output_mapping::source_tag(
                &i.name, i.placed, &i.cells, &i.guessed, &schemas,
            ));
        }
        Ok(by.into_values().collect())
    }

    /// The pattern Site Ã¢â‚¬Âº Tags shows before a person changes it, when one reads.
    fn read_pattern(&self) -> Option<api::NamePattern> {
        self.tag_pattern(None, api::TagShow::All, None, None, NonZeroUsize::MIN)
            .ok()
            .map(|v| v.pattern)
    }

    fn proposal_of(
        &self,
        one: &One,
        signed: Option<&Signed>,
        pattern: Option<&api::NamePattern>,
        dictionary: Option<&kyubi_context::dictionary_pack::Dictionary>,
        (central, library, settings): (&Central, &Library, &Settings),
    ) -> (
        Option<kyubi_output_mapping::SourceProposal>,
        Option<api::SourceLanguageSample>,
    ) {
        let mut proposal = kyubi_output_mapping::propose_for(
            &one.source,
            &one.tags,
            one.card.as_deref().and_then(|id| library.get(id)),
            library.get(&settings.source.default_edge_schema),
            pattern,
            signed,
            central,
            settings,
        );
        let active = signed
            .map(|s| (&s.contract, &s.schema))
            .or_else(|| proposal.as_ref().map(|p| (&p.contract, &p.schema)));
        let sample = active.and_then(|(contract, schema)| {
            let dictionary = dictionary?;
            let reader =
                kyubi_output_mapping::Inbound::new(contract, schema, central, settings).ok()?;
            let words = one
                .tags
                .iter()
                .filter(|tag| tag.name.len() <= settings.source.max_name_bytes)
                .flat_map(|tag| reader.segments(&tag.name))
                .filter_map(|(text, field)| field.map(|_| text));
            let (parts, hits) = dictionary.language_shares(words);
            let mut languages: Vec<_> = hits
                .into_iter()
                .map(|(language, matched)| api::SourceLanguageHits {
                    language: language.to_owned(),
                    matched,
                })
                .collect();
            languages.sort_by(|a, b| {
                b.matched
                    .cmp(&a.matched)
                    .then_with(|| a.language.cmp(&b.language))
            });
            Some(api::SourceLanguageSample { parts, languages })
        });
        if signed.is_none()
            && let (Some(candidate), Some(evidence)) = (&mut proposal, &sample)
        {
            candidate.contract.languages = evidence
                .languages
                .iter()
                .filter(|h| h.matched > 0)
                .map(|h| h.language.clone())
                .collect();
        }
        (proposal, sample)
    }

    /// Every source's inbound contract as the screens show it.
    pub(crate) fn source_contracts_view(&self) -> Result<api::SourceContractsView, api::Error> {
        let central = Central::shipped().map_err(|_| api::Error::Unavailable)?;
        let (library, settings) =
            kyubi_collector::output_contracts::library().map_err(|_| api::Error::Unavailable)?;
        let p = self.prepared()?;
        let pattern = self.read_pattern();
        let folder = kyubi_collector::source_contracts::folder(&self.config);
        let mut sources = Vec::new();
        for one in self.inbound_sources(&p, &library, &settings)? {
            let signed = kyubi_collector::source_contracts::signed(&folder, &one.source, &settings)
                .map_err(|e| {
                    tracing::warn!("{e:#}");
                    api::Error::Unavailable
                })?;
            let (proposal, sample) = self.proposal_of(
                &one,
                signed.as_ref(),
                pattern.as_ref(),
                p.dictionary.as_deref(),
                (&central, &library, &settings),
            );
            let mut view = kyubi_output_mapping::source_view(
                &one.source,
                signed.as_ref(),
                proposal.as_ref(),
                &one.tags,
                &central,
                &settings,
            );
            view.language_sample = sample;
            sources.push(view);
        }
        Ok(api::SourceContractsView { sources })
    }

    /// What came in from `source`: the newest record of each name it sends, newest first, as
    /// received before any mapping (value, unit, quality, time), each name in the pieces its
    /// contract (signed, else proposed) reads. Bounded by `[source] came_in`; nothing changes.
    pub(crate) fn came_in_view(&self, source: &str) -> Result<api::SourceCameInView, api::Error> {
        let central = Central::shipped().map_err(|_| api::Error::Unavailable)?;
        let (library, settings) =
            kyubi_collector::output_contracts::library().map_err(|_| api::Error::Unavailable)?;
        let policy = kyubi_collector::settings::effective(&self.config)
            .map_err(|_| api::Error::Unavailable)?;
        let names = self
            .tracker
            .names
            .read()
            .map_err(|_| api::Error::Unavailable)?
            .clone();
        let mut records: Vec<kyubi_collector::log_view::Latest> = {
            let points = self
                .tracker
                .points
                .read()
                .map_err(|_| api::Error::Unavailable)?;
            points
                .values()
                .filter(|e| {
                    names
                        .channel_of(e)
                        .is_some_and(|c| c.device.as_str() == source)
                })
                .filter_map(|e| names.latest_of(e, policy.inspection))
                .collect()
        };
        records.sort_by_key(|l| std::cmp::Reverse(l.at_ms));
        let total = u64::try_from(records.len()).unwrap_or(u64::MAX);
        // The contract the screen shows: signed, else Kyubi's proposal.
        let p = self.prepared()?;
        let pattern = self.read_pattern();
        let folder = kyubi_collector::source_contracts::folder(&self.config);
        let signed = kyubi_collector::source_contracts::signed(&folder, source, &settings)
            .map_err(|_| api::Error::Unavailable)?;
        let proposal = self
            .inbound_sources(&p, &library, &settings)?
            .iter()
            .find(|one| one.source == source)
            .and_then(|one| {
                self.proposal_of(
                    one,
                    signed.as_ref(),
                    pattern.as_ref(),
                    p.dictionary.as_deref(),
                    (&central, &library, &settings),
                )
                .0
            });
        let prefix = format!("{source} ");
        let items = records
            .into_iter()
            .take(settings.source.came_in)
            .map(|l| {
                let name = l.point.strip_prefix(&prefix).unwrap_or(&l.point);
                api::CameInRow {
                    name: kyubi_output_mapping::came_in_name(
                        name,
                        signed.as_ref(),
                        proposal.as_ref(),
                        &central,
                        &settings,
                    )
                    .into_iter()
                    .map(|(text, field)| api::CameInPiece { text, field })
                    .collect(),
                    value: l.value,
                    unit: l.unit,
                    quality: l.quality,
                    at_ms: l.at_ms,
                }
            })
            .collect();
        Ok(api::SourceCameInView {
            source: source.to_owned(),
            items,
            total,
            unavailable: None,
        })
    }

    /// Build the candidate against the current contract and check its exact storage size.
    /// Review discards the prepared bytes; apply repeats the checks before writing.
    pub(crate) fn prepare_source_contract(
        &self,
        edit: &api::SetupEdit,
        by: &str,
    ) -> Result<
        (
            kyubi_collector::source_contracts::Prepared,
            kyubi_output_mapping::Change,
        ),
        api::Error,
    > {
        let (source, change) = match edit {
            api::SetupEdit::SourceContractLine {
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
            api::SetupEdit::SourceContractLines { source, lines } => {
                (source, SourceEdit::Lines { lines })
            }
            api::SetupEdit::SourceContractProposal {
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
            _ => return Err(api::Error::InvalidRequest),
        };
        let central = Central::shipped().map_err(|_| api::Error::Unavailable)?;
        let (library, settings) =
            kyubi_collector::output_contracts::library().map_err(|_| api::Error::Unavailable)?;
        let p = self.prepared()?;
        let one = self
            .inbound_sources(&p, &library, &settings)?
            .into_iter()
            .find(|o| &o.source == source)
            .ok_or(api::Error::NotFound)?;
        let folder = kyubi_collector::source_contracts::folder(&self.config);
        let current = kyubi_collector::source_contracts::signed(&folder, source, &settings)
            .map_err(|_| api::Error::Unavailable)?;
        let pattern = self.read_pattern();
        let (proposal, _) = self.proposal_of(
            &one,
            current.as_ref(),
            pattern.as_ref(),
            p.dictionary.as_deref(),
            (&central, &library, &settings),
        );
        let (signed, change) = kyubi_output_mapping::source_edit(
            current.as_ref(),
            proposal.as_ref(),
            &change,
            by,
            &central,
            &settings,
        )
        .map_err(|e| match e {
            SourceEditError::Missing => api::Error::NotFound,
            SourceEditError::Stale => api::Error::Conflict,
            SourceEditError::Refused(why) => {
                tracing::info!("inbound contract change for {source} refused: {why}");
                api::Error::InvalidRequest
            }
        })?;
        let prepared =
            kyubi_collector::source_contracts::prepare(&folder, source, &signed, &settings)
                .map_err(|e| {
                    tracing::info!("inbound contract change for {source} refused: {e}");
                    match e {
                        kyubi_collector::source_contracts::PrepareError::TooLarge { .. } => {
                            api::Error::Budget
                        }
                        kyubi_collector::source_contracts::PrepareError::Encode(_) => {
                            api::Error::Unavailable
                        }
                    }
                })?;
        Ok((prepared, change))
    }

    pub(crate) fn change_source_contract(
        &self,
        edit: &api::SetupEdit,
        by: &str,
    ) -> Result<(), api::Error> {
        let (prepared, change) = self.prepare_source_contract(edit, by)?;
        prepared.keep().map_err(|e| {
            tracing::warn!("{e:#}");
            api::Error::Unavailable
        })?;
        tracing::info!(
            "inbound contract {}@{} applied by {}: {:?} -> {}",
            change.output,
            change.version,
            change.by,
            change.before,
            change.after
        );
        Ok(())
    }

    /// The tags (device, address) a signed inbound contract does not read: placing by the
    /// pattern leaves them waiting, never mis-placed.
    pub(super) fn source_name_evidence(&self, p: &Prepared) -> SourceNameEvidence {
        let (Ok(central), Ok((_, settings))) = (
            Central::shipped(),
            kyubi_collector::output_contracts::library(),
        ) else {
            return SourceNameEvidence::default();
        };
        let folder = kyubi_collector::source_contracts::folder(&self.config);
        let devices: std::collections::BTreeSet<_> =
            p.rows.iter().map(|row| row.device.as_str()).collect();
        let signed: Vec<_> = devices
            .into_iter()
            .filter_map(|device| {
                let record = kyubi_collector::source_contracts::signed(&folder, device, &settings)
                    .inspect_err(|e| tracing::warn!("{e:#}"))
                    .ok()
                    .flatten()?;
                Some((device, record))
            })
            .collect();
        let readers: BTreeMap<_, _> = signed
            .iter()
            .filter_map(|(device, record)| {
                let reader = kyubi_output_mapping::Inbound::new(
                    &record.contract,
                    &record.schema,
                    &central,
                    &settings,
                )
                .ok()?;
                Some((*device, (reader, &record.contract.languages)))
            })
            .collect();
        let mut out = SourceNameEvidence::default();
        for row in &p.rows {
            if let Some((inbound, languages)) = readers.get(row.device.as_str()) {
                let name = row.source_name();
                if let kyubi_output_mapping::Placed::Waits(why) = inbound.place(name) {
                    out.waits
                        .insert((row.device.clone(), row.address.clone()), why);
                }
                if languages.is_empty() || !is_unsure(row) {
                    continue;
                }
                if let Some(dictionary) = &p.dictionary {
                    let parts = inbound
                        .segments(name)
                        .into_iter()
                        .filter_map(|(word, field)| field.map(|_| word));
                    let guess = LanguageGuess::from_parts(dictionary, languages, parts, &p.naming);
                    if !guess.reasons.is_empty() {
                        out.words
                            .insert((row.device.clone(), row.address.clone()), guess);
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod language_tests {
    use super::*;
    use kyubi_context::dictionary_pack::ConceptGroup;
    #[test]
    #[allow(clippy::unwrap_used)]
    fn german_source_contract_names_equipment_and_measures_for_a_portuguese_output() {
        use kyubi_collector::{language_words, site_language};
        use kyubi_output_mapping::{Contract, Inbound, SourceTag};
        let root = tempfile::tempdir().unwrap();
        let budget = api::ReadBudget {
            bytes: NonZeroUsize::new(8192).unwrap(),
            items: NonZeroUsize::new(16).unwrap(),
            calls: NonZeroUsize::MIN,
        };
        let mut dictionary = kyubi_collector::ontology::test_dictionary();
        let revision = api::Digest(kyubi_core::Hash32::from_bytes([1; 32]));
        for (language, ids) in [("de", &[20, 21, 151, 166][..]), ("pt", &[20, 151][..])] {
            for &number in ids {
                let id = std::num::NonZeroU32::new(number).unwrap();
                let site = site_language::SiteLanguage::load(
                    root.path(),
                    &dictionary.id,
                    language,
                    revision,
                    budget.bytes,
                )
                .unwrap();
                let decisions = language_words::Decisions::for_language(language, site.decisions());
                let lookup = |id| language_words::exact(&dictionary, language, id, &decisions);
                let candidate = lookup(id).unwrap().candidates.remove(0);
                let decision = api::LanguageDecision::LanguageAccept {
                    language: language.into(),
                    row: candidate.review_candidate(language, id).unwrap(),
                };
                let rows = decision.resolve(budget, lookup).unwrap();
                site.append(api::SiteWordingDecision {
                    language: language.into(),
                    refused: false,
                    signed: api::WordingAcceptance {
                        by: "reviewer".into(),
                        at_ms: 1,
                    },
                    rows,
                })
                .unwrap();
            }
        }
        site_language::apply_words(&mut dictionary, root.path(), budget.bytes).unwrap();
        let central = Central::shipped().unwrap();
        let (library, settings) = kyubi_collector::output_contracts::library().unwrap();
        let tags: Vec<_> = [
            "Objects/Labor/Zelle/Kreiselpumpe/Beschleunigung",
            "Objects/Labor/Zelle/Zentrifuge/Zeit",
        ]
        .into_iter()
        .map(|name| SourceTag {
            name: name.into(),
            ..SourceTag::default()
        })
        .collect();
        let mut p = kyubi_output_mapping::propose_source(
            "lab",
            &tags,
            &[library.get("opcua-tree").unwrap()],
            None,
            None,
            &central,
            &settings,
        )
        .unwrap();
        p.contract.languages = vec!["de".into()];
        let reviewed = Contract::review(None, p.contract, &p.schema, &central, &settings).unwrap();
        let (signed, _) = Contract::apply(None, reviewed, "reviewer").unwrap();
        let inbound = Inbound::new(&signed, &p.schema, &central, &settings).unwrap();
        let output_schema = library.get("sql-context").unwrap();
        let mut output = Contract::propose("lab-db", output_schema, &central, None);
        output.language = Some("pt".into());
        let reviewed = Contract::review(None, output, output_schema, &central, &settings).unwrap();
        let (output, _) = Contract::apply(None, reviewed, "reviewer").unwrap();
        let policy =
            site_language::LabelPolicy::for_config(&root.path().join("plant.toml"), budget.bytes)
                .unwrap();
        let cols = kyubi_collector::behaviour::Columns {
            object: "machine".into(),
            class: "kind".into(),
            property: "measure".into(),
        };
        for (tag, (equipment, property, translated)) in
            tags.iter().zip([(20, 151, true), (21, 166, false)])
        {
            let parts = inbound
                .segments(&tag.name)
                .into_iter()
                .filter_map(|(word, field)| field.map(|_| word));
            let guess = LanguageGuess::from_parts(&dictionary, &signed.languages, parts, &cols);
            for (id, column, group) in [
                (equipment, &cols.class, ConceptGroup::EquipmentClass),
                (property, &cols.property, ConceptGroup::SignalProperty),
            ] {
                let id = std::num::NonZeroU32::new(id).unwrap();
                let alias = &guess.cells[column];
                assert_eq!(dictionary.concept_ids.id(group, alias), Some(id));
                let label = policy
                    .label(&dictionary, group, alias, output.language.as_deref())
                    .unwrap();
                let expected = if translated {
                    dictionary.wording("pt", id)
                } else {
                    dictionary.base_wording(id)
                }
                .unwrap();
                assert_eq!(label.text, expected.label);
                assert_eq!(
                    label.source,
                    if translated {
                        kyubi_context_contract::LabelSource::Output
                    } else {
                        kyubi_context_contract::LabelSource::Dictionary
                    }
                );
            }
        }
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn accepted_german_parts_propose_schema_cells_and_ambiguous_words_stay_unplaced() {
        let mut dictionary = kyubi_collector::ontology::test_dictionary();
        let pump = dictionary
            .concept_ids
            .id(ConceptGroup::EquipmentClass, "centrifugal-pump")
            .unwrap();
        let measure = dictionary
            .concept_ids
            .after(None)
            .find(|(_, group, _)| *group == ConceptGroup::SignalProperty)
            .map(|(id, _, alias)| (id, alias.to_owned()))
            .unwrap();
        let columns = kyubi_collector::behaviour::Columns {
            object: "owner".into(),
            class: "kind".into(),
            property: "quantity".into(),
        };
        let languages = vec!["de".into()];
        let word = dictionary.wording("de", pump).unwrap().label.clone();
        dictionary.set_accepted_words(
            "de",
            [
                (
                    pump,
                    word.clone(),
                    vec!["geteilt".into()],
                    kyubi_context::dictionary_pack::WordSource::Signed,
                ),
                (
                    measure.0,
                    "Messwert".into(),
                    vec!["geteilt".into()],
                    kyubi_context::dictionary_pack::WordSource::Signed,
                ),
            ],
        );
        let guess = LanguageGuess::from_parts(
            &dictionary,
            &languages,
            [word.to_uppercase(), "Messwert".to_owned()],
            &columns,
        );
        assert_eq!(guess.cells.get("kind").unwrap(), "centrifugal-pump");
        assert_eq!(guess.cells.get("quantity").unwrap(), &measure.1);
        assert!(guess.reasons.iter().all(|r| r.contains("(de)")));
        let ambiguous =
            LanguageGuess::from_parts(&dictionary, &languages, ["geteilt".to_owned()], &columns);
        assert!(ambiguous.cells.is_empty());
        assert_eq!(ambiguous.reasons.len(), 2);
        let mixed =
            LanguageGuess::from_parts(&dictionary, &languages, ["Мesswert".to_owned()], &columns);
        assert!(mixed.cells.is_empty());
        assert!(mixed.reasons.iter().any(|r| r.contains("mixed scripts")));
        assert!(!kyubi_context::uses_multiple_scripts("Mês 2"));
    }
}
