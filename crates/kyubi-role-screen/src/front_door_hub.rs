//! The context hub at the composition root: the hub's own sealed log (`context-hub` beside the
//! state store), the hub rebuilt from it, and the adapters that turn each producer's output into
//! evidence. Producers never call the hub or each other; only this file wires them:
//! - a person: a mapping change applied on a page (placements and units, sealed with who);
//! - the syntax engine's naming pattern: the pre-fill's guess of each tag still to name;
//! - the document engine and learning: [`from_finding`] and [`from_relation`] (fed as those
//!   engines publish their results);
//! - the maths profiler: [`from_behaviour`] (a behaviour proposal for a tag).
use super::*;
use kyubi_context_contract::evidence::{
    ClaimKind, Evidence, Source, Standing, Subject, SubjectKind,
};
use kyubi_context_hub::{Hub, Settings as HubSettings};

/// The hub and where it seals.
pub(super) struct HubHost {
    hub: Hub,
    dir: PathBuf,
    edge: kyubi_core::EdgeId,
    bounds: kyubi_context_contract::evidence::Bounds,
}

impl HubHost {
    fn hub_bounds(&self) -> kyubi_context_contract::evidence::Bounds {
        self.bounds
    }
}

/// A tag as the hub names it.
pub(crate) fn tag_subject(device: &str, address: &str) -> Subject {
    Subject {
        kind: SubjectKind::Tag,
        id: format!("{device}\t{address}"),
    }
}

/// One claim; `at_ms` and `by` are set by the caller when they differ.
fn evidence(
    subject: Subject,
    claim: ClaimKind,
    value: String,
    source: Source,
    weight: f64,
    reason: &str,
) -> Evidence {
    Evidence {
        subject,
        claim,
        value,
        source,
        weight,
        reasons: vec![reason.to_owned()],
        at_ms: 0,
        by: None,
    }
}

fn stamped(mut e: Evidence, at_ms: i64, by: Option<&str>) -> Evidence {
    e.at_ms = at_ms;
    e.by = by.map(str::to_owned);
    e
}

/// A row's place: the values of the schema's columns, in order, joined with `/`.
fn placement(p: &Prepared, cells: impl Fn(&str) -> String) -> Option<String> {
    let levels: Vec<String> = p
        .columns
        .iter()
        .map(|c| cells(&c.column))
        .filter(|v| !v.trim().is_empty())
        .collect();
    (!levels.is_empty()).then(|| levels.join("/"))
}

/// A person's confirmation of a row: its placement and unit.
pub(crate) fn from_confirmed(
    p: &Prepared,
    row: &RawMappingRow,
    by: &str,
    at_ms: i64,
) -> Vec<Evidence> {
    let subject = tag_subject(&row.device, &row.address);
    let mut out = Vec::new();
    if let Some(at) = placement(p, |c| row.cell(c).trim().to_owned()) {
        out.push(stamped(
            evidence(
                subject.clone(),
                ClaimKind::Placement,
                at,
                Source::Person,
                1.0,
                "confirmed on a page",
            ),
            at_ms,
            Some(by),
        ));
    }
    if !row.uom.trim().is_empty() {
        out.push(stamped(
            evidence(
                subject,
                ClaimKind::Unit,
                row.uom.trim().to_owned(),
                Source::Person,
                1.0,
                "confirmed on a page",
            ),
            at_ms,
            Some(by),
        ));
    }
    out
}

/// The naming pattern's guess for a tag still to name (the pre-fill reads names by pattern).
pub(crate) fn from_guess(
    p: &Prepared,
    row: &RawMappingRow,
    settings: &HubSettings,
    at_ms: i64,
) -> Option<Evidence> {
    let guessed: BTreeMap<String, String> = row
        .guessed
        .split(';')
        .filter_map(|pair| {
            pair.split_once('=')
                .map(|(c, v)| (c.trim().to_owned(), v.trim().to_owned()))
        })
        .collect();
    let at = placement(p, |c| guessed.get(c).cloned().unwrap_or_default())?;
    let weight = settings.confidence(&row.confidence)?;
    let reason = if row.reason.trim().is_empty() {
        "read from the name"
    } else {
        row.reason.trim()
    };
    Some(stamped(
        evidence(
            tag_subject(&row.device, &row.address),
            ClaimKind::Placement,
            at,
            Source::Syntax,
            weight,
            reason,
        ),
        at_ms,
        None,
    ))
}

/// A document finding about a subject (`type`, `unit`, `on` a machine, a `connection`).
pub(crate) fn from_finding(
    subject: Subject,
    kind: &str,
    value: &str,
    sure: &str,
    page: u32,
    settings: &HubSettings,
    at_ms: i64,
) -> Option<Evidence> {
    let claim = match kind {
        "type" | "machine" | "instrument" => ClaimKind::Type,
        "unit" => ClaimKind::Unit,
        "on" => ClaimKind::Placement,
        "connection" => ClaimKind::Relation,
        _ => return None,
    };
    let value = if claim == ClaimKind::Relation {
        format!("connects to:{value}")
    } else {
        value.to_owned()
    };
    Some(stamped(
        evidence(
            subject,
            claim,
            value,
            Source::Documents,
            settings.confidence(sure)?,
            &format!("in a document, page {page}"),
        ),
        at_ms,
        None,
    ))
}

/// A relation learned between two signals (one predicts the other).
pub(crate) fn from_relation(
    input: Subject,
    target: &str,
    kind: &str,
    sure: &str,
    settings: &HubSettings,
    at_ms: i64,
) -> Option<Evidence> {
    Some(stamped(
        evidence(
            input,
            ClaimKind::Relation,
            format!("{kind}:{target}"),
            Source::Learning,
            settings.confidence(sure)?,
            "learned from the readings",
        ),
        at_ms,
        None,
    ))
}

/// The maths profiler's proposal for a tag (what it measures, from how its values behave).
pub(crate) fn from_behaviour(
    subject: Subject,
    proposed: &str,
    sure: &str,
    settings: &HubSettings,
    at_ms: i64,
) -> Option<Evidence> {
    (!proposed.trim().is_empty()).then_some(())?;
    Some(stamped(
        evidence(
            subject,
            ClaimKind::Type,
            proposed.trim().to_owned(),
            Source::Maths,
            settings.confidence(sure)?,
            "from how the values behave",
        ),
        at_ms,
        None,
    ))
}

fn hub_dir(config: &Path) -> PathBuf {
    kyubi_collector::state::store(config).with_file_name("context-hub")
}

/// Seal `records` in the hub's log, on a thread of its own (callers may be inside a runtime).
fn seal(
    dir: &Path,
    edge: &kyubi_core::EdgeId,
    owners: &kyubi_core::KindOwners,
    records: Vec<kyubi_core::Record>,
) -> Result<(), api::Error> {
    if records.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(dir).map_err(|_| api::Error::Unavailable)?;
    let (dir, edge, owners) = (dir.to_owned(), edge.clone(), owners.clone());
    std::thread::scope(|scope| {
        scope
            .spawn(move || -> anyhow::Result<()> {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                runtime.block_on(async {
                    let wal = kyubi_collector::at_rest::chosen(kyubi_wal::WalConfig::builder(
                        &dir,
                        LogId {
                            edge,
                            kind: kyubi_core::LogKind::Derived,
                        },
                        kyubi_wal::LogMode::Sealing,
                        Arc::new(kyubi_collector::log_view::NoAlarms),
                    ))
                    .owners(owners)
                    .build()?;
                    let mut writer = kyubi_wal::WalWriter::<kyubi_wal::Sealing>::open(wal).await?;
                    writer.append(records).await?;
                    writer.record_acked_head().await?;
                    writer.close().await?;
                    anyhow::Ok(())
                })
            })
            .join()
            .map_err(|_| anyhow!("sealing thread stopped"))?
    })
    .map_err(|e| {
        tracing::warn!("the context hub cannot seal: {e:#}");
        api::Error::Unavailable
    })
}

impl Ports {
    /// The hub, rebuilt from its sealed log the first time it is asked for.
    fn hub(&self) -> Result<std::sync::MutexGuard<'_, Option<HubHost>>, api::Error> {
        let mut held = self.hub.lock().map_err(|_| api::Error::Unavailable)?;
        if held.is_none() {
            let settings = HubSettings::for_config(&self.config).map_err(|e| {
                tracing::warn!("hub settings refused: {e}");
                api::Error::Unavailable
            })?;
            let dir = hub_dir(&self.config);
            let channels = kyubi_collector::workspace::load(&self.config)
                .map_err(|_| api::Error::Unavailable)?;
            let edge = channels
                .edge_id(None)
                .map_err(|_| api::Error::Unavailable)?;
            let mut records = Vec::new();
            if dir.join("manifest").exists()
                || std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_some())
            {
                let reader = kyubi_collector::log_view::open(&dir, &self.owners)
                    .map_err(|_| api::Error::Unavailable)?;
                let page = kyubi_core::Limit::new(
                    u32::try_from(self.screens.page_items.get()).unwrap_or(u32::MAX),
                )
                .map_err(|_| api::Error::Unavailable)?;
                let mut after = None;
                loop {
                    let rows = reader
                        .rows_since_blocking(after, page)
                        .map_err(|_| api::Error::Unavailable)?;
                    let Some(last) = rows.last() else { break };
                    after = Some(last.id());
                    records.extend(rows.iter().map(|e| e.record().clone()));
                }
            }
            let bounds = settings.bounds;
            let hub = Hub::replay(settings, &records).map_err(|e| {
                tracing::warn!("the context hub cannot replay its log: {e}");
                api::Error::Unavailable
            })?;
            *held = Some(HubHost {
                hub,
                dir,
                edge,
                bounds,
            });
        }
        Ok(held)
    }

    /// Fold `evidence` into the hub and seal what changed.
    pub(super) fn hub_submit(&self, evidence: Vec<Evidence>) -> Result<(), api::Error> {
        let mut held = self.hub()?;
        let host = held.as_mut().ok_or(api::Error::Unavailable)?;
        let mut records = Vec::new();
        for item in evidence {
            match host.hub.submit(item) {
                Ok(sealed) => records.extend(sealed),
                Err(refused) => tracing::info!("evidence refused by the context hub: {refused}"),
            }
        }
        seal(&host.dir, &host.edge, &self.owners, records)
    }

    /// Fold a person's `evidence` and seal it, or refuse it whole: nothing is sealed when the
    /// hub refuses any of it.
    pub(super) fn hub_submit_all(&self, evidence: Vec<Evidence>) -> Result<(), api::Error> {
        let mut held = self.hub()?;
        let host = held.as_mut().ok_or(api::Error::Unavailable)?;
        for item in &evidence {
            item.check_within(host.hub_bounds()).map_err(|refused| {
                tracing::info!("evidence refused by the context hub: {refused}");
                api::Error::InvalidRequest
            })?;
        }
        let mut records = Vec::new();
        for item in evidence {
            records.extend(host.hub.submit(item).map_err(|refused| {
                tracing::info!("evidence refused by the context hub: {refused}");
                api::Error::InvalidRequest
            })?);
        }
        seal(&host.dir, &host.edge, &self.owners, records)
    }

    /// The relations between machines a person confirmed: each subject id and the relation.
    pub(super) fn hub_links(&self) -> Result<Vec<(String, String)>, api::Error> {
        let held = self.hub()?;
        let host = held.as_ref().ok_or(api::Error::Unavailable)?;
        Ok(host
            .hub
            .decisions()
            .filter(|d| {
                d.subject.kind == SubjectKind::Link
                    && d.claim == ClaimKind::Relation
                    && d.standing == Standing::Confirmed
            })
            .map(|d| (d.subject.id.clone(), d.value.clone()))
            .collect())
    }

    /// The rule breaches people kept as exceptions: each sealed decision's subject id
    /// (`<node path>\t<rule>\t<other path>`).
    pub(super) fn hub_exceptions(&self) -> Result<Vec<String>, api::Error> {
        let held = self.hub()?;
        let host = held.as_ref().ok_or(api::Error::Unavailable)?;
        Ok(host
            .hub
            .decisions()
            .filter(|d| {
                d.subject.kind == SubjectKind::Asset
                    && d.claim == ClaimKind::Exception
                    && d.standing == Standing::Confirmed
            })
            .map(|d| d.subject.id.clone())
            .collect())
    }

    /// The producers' current evidence, through their adapters: the naming pattern's guesses,
    /// the maths profiler's proposals for the tags at the head of the list, the document
    /// engine's findings and learning's relations. Unchanged claims seal nothing.
    fn hub_sync(&self) -> Result<(), api::Error> {
        let p = self.prepared()?;
        let settings =
            HubSettings::for_config(&self.config).map_err(|_| api::Error::Unavailable)?;
        let now = (self.now)().get();
        let mut evidence: Vec<Evidence> = p
            .rows
            .iter()
            .filter(|r| is_unsure(r))
            .filter_map(|r| from_guess(&p, r, &settings, now))
            .collect();
        let head: Vec<usize> = self
            .to_look_at(&p)
            .into_iter()
            .take(self.screens.page_items.get())
            .collect();
        let conflict = self.behaviour.conflict_words();
        for (&i, tagged) in head.iter().zip(
            &self
                .behaviour
                .tagged(&p.rows, &head, &p.naming, &p.weights, now),
        ) {
            let row = &p.rows[i];
            if let kyubi_context::behaviour::weigh::Answer::Proposed { name, .. } =
                &tagged.proposal.answer
            {
                let sure = kyubi_collector::behaviour::shown(row, tagged, &conflict).confidence;
                evidence.extend(from_behaviour(
                    tag_subject(&row.device, &row.address),
                    name,
                    &sure,
                    &settings,
                    now,
                ));
            }
        }
        if let Ok(documents) =
            self.documents
                .look(None, self.screens.page_items.get(), &self.filing_targets())
        {
            for document in &documents.documents {
                for f in &document.findings {
                    let subject = Subject {
                        kind: SubjectKind::Asset,
                        id: f.subject.clone(),
                    };
                    evidence.extend(from_finding(
                        subject, &f.kind, &f.value, &f.sure, f.page, &settings, now,
                    ));
                }
            }
        }
        if let Ok(learning) = self.learning_view() {
            for pack in &learning.packs {
                let Some(target) = &pack.target else { continue };
                for input in &pack.inputs {
                    let subject = Subject {
                        kind: SubjectKind::Asset,
                        id: input.clone(),
                    };
                    evidence.extend(from_relation(
                        subject, target, &pack.kind, "medium", &settings, now,
                    ));
                }
            }
        }
        self.hub_submit(evidence)
    }

    /// After a mapping change applied by a person: their confirmations, as evidence that wins.
    pub(super) fn hub_confirmed(&self, before: &Prepared, by: &str) -> Result<(), api::Error> {
        let after = self.prepared()?;
        let now = (self.now)().get();
        let was: HashMap<(&str, &str), &RawMappingRow> = before
            .rows
            .iter()
            .map(|r| ((r.device.as_str(), r.address.as_str()), r))
            .collect();
        let confirmed = after
            .rows
            .iter()
            .filter(|r| {
                !is_unsure(r) && MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed)
            })
            .filter(|r| {
                was.get(&(r.device.as_str(), r.address.as_str()))
                    .is_none_or(|old| {
                        is_unsure(old)
                            || old.uom != r.uom
                            || placement(before, |c| old.cell(c).trim().to_owned())
                                != placement(&after, |c| r.cell(c).trim().to_owned())
                    })
            })
            .flat_map(|r| from_confirmed(&after, r, by, now))
            .collect();
        self.hub_submit(confirmed)
    }

    pub(super) fn why(&self, subject: &api::WhySubject) -> Result<api::WhyView, api::Error> {
        self.hub_sync()?;
        let kind = match subject.kind.as_str() {
            "tag" => SubjectKind::Tag,
            "asset" => SubjectKind::Asset,
            _ => return Err(api::Error::InvalidRequest),
        };
        let held = self.hub()?;
        let host = held.as_ref().ok_or(api::Error::Unavailable)?;
        let claims = host
            .hub
            .why(&Subject {
                kind,
                id: subject.id.clone(),
            })
            .into_iter()
            .map(|w| api::ClaimView {
                claim: w.claim.name().to_owned(),
                value: w.decision.value,
                standing: w.decision.standing.name().to_owned(),
                why: w.decision.why,
                evidence: w
                    .evidence
                    .into_iter()
                    .map(|e| api::ClaimEvidence {
                        source: e.source.name().to_owned(),
                        value: e.value,
                        weight: api::Number(e.weight),
                        reasons: e.reasons,
                        at_ms: e.at_ms,
                        by: e.by,
                    })
                    .collect(),
            })
            .collect();
        Ok(api::WhyView {
            subject: subject.clone(),
            claims,
        })
    }

    pub(super) fn evidence_conflicts(
        &self,
        after: Option<&api::Name>,
        limit: NonZeroUsize,
    ) -> Result<api::ConflictsView, api::Error> {
        self.hub_sync()?;
        let held = self.hub()?;
        let host = held.as_ref().ok_or(api::Error::Unavailable)?;
        let (all, total) = host.hub.conflicts(None, usize::MAX);
        let start = offset(after, all.len())?;
        let end = start.saturating_add(limit.get()).min(all.len());
        let items = all[start..end]
            .iter()
            .filter(|d| d.standing == Standing::Conflict)
            .map(|d| api::ConflictView {
                subject: api::WhySubject {
                    kind: match d.subject.kind {
                        SubjectKind::Tag => "tag",
                        SubjectKind::Asset => "asset",
                        SubjectKind::Link => "link",
                    }
                    .to_owned(),
                    id: d.subject.id.clone(),
                },
                claim: d.claim.name().to_owned(),
                value: d.value.clone(),
                why: d.why.clone(),
            })
            .collect();
        Ok(api::ConflictsView {
            page: api::Page {
                items,
                next: (end < all.len())
                    .then(|| api::Name::new(end.to_string()))
                    .transpose()?,
            },
            total: total as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn each_producers_output_becomes_evidence_of_its_own_source() {
        let settings = HubSettings::shipped();
        let pump = tag_subject("plc", "DB10.0");
        let found = from_finding(
            pump.clone(),
            "connection",
            "Tank 301",
            "high",
            2,
            &settings,
            1,
        )
        .unwrap();
        assert_eq!(
            (found.source, found.claim, found.value.as_str()),
            (
                Source::Documents,
                ClaimKind::Relation,
                "connects to:Tank 301"
            )
        );
        assert!((found.weight - 0.9).abs() < 1e-9);
        assert!(
            from_finding(pump.clone(), "event", "x", "high", 1, &settings, 1).is_none(),
            "not a claim the hub keeps"
        );
        assert!(
            from_finding(pump.clone(), "unit", "bar", "certain", 1, &settings, 1).is_none(),
            "a confidence the settings do not know"
        );
        let learned = from_relation(
            pump.clone(),
            "press-1/flow",
            "predicts",
            "medium",
            &settings,
            1,
        )
        .unwrap();
        assert_eq!(
            (learned.source, learned.value.as_str()),
            (Source::Learning, "predicts:press-1/flow")
        );
        let behaves =
            from_behaviour(pump.clone(), "rotational speed", "low", &settings, 1).unwrap();
        assert_eq!(
            (behaves.source, behaves.claim),
            (Source::Maths, ClaimKind::Type)
        );
        assert!(from_behaviour(pump, " ", "low", &settings, 1).is_none());
    }
}
