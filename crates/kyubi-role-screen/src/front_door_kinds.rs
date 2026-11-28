//! Kind proposals (Decisions › Kinds): each machine's kind scored from its evidence by
//! `kyubi_context::kind_proposals`, with the site's measures, names, confirmed site rules and
//! what its documents say; set with `MappingEdit::SetKind`, or declined. A decline is kept with
//! a fingerprint of the evidence it was made on: new evidence proposes the kind again.
use super::{Ports, Prepared, Work};
use kyubi_context::kind_proposals::{self as kinds, DocumentSays, MachineEvidence, SiteKindRule};
use kyubi_context::mapping_rules::MappingStatus;
use kyubi_engine_api as api;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;

/// A person's decline of a proposed kind, by the machine's model path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Declined {
    kind: String,
    /// The evidence it was declined on.
    fingerprint: String,
    by: String,
    at_ms: i64,
}

/// A person's decision on a site rule proposed from confirmed kinds, by its letter code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RuleDecision {
    kind: String,
    confirmed: bool,
    /// The machines it was proposed from.
    from: Vec<String>,
    by: String,
    at_ms: i64,
}

/// One machine's proposal and the fingerprint of its evidence.
type Proposed = (api::KindProposalView, Option<String>);

fn fingerprint(best: &kinds::Scored) -> String {
    let mut hasher = Sha256::new();
    hasher.update(best.kind.as_bytes());
    for r in &best.reasons {
        hasher.update([0]);
        hasher.update(r.as_bytes());
    }
    kyubi_fs::hex::encode(&hasher.finalize())
}

fn score_view(s: &kinds::Scored) -> api::KindScoreView {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let percent = (s.score.clamp(0.0, 1.0) * 100.0).round() as u8;
    api::KindScoreView {
        kind: s.kind.clone(),
        percent,
        reasons: s.reasons.clone(),
    }
}

impl Ports {
    fn declined_file(&self) -> std::path::PathBuf {
        kyubi_collector::state::dir(&self.config).join("kind-declined.json")
    }

    fn declined(&self) -> Result<BTreeMap<String, Declined>, api::Error> {
        let bytes = kyubi_collector::run_reload::read(&self.declined_file(), self.read_limit())
            .map_err(|_| api::Error::Unavailable)?
            .unwrap_or_default();
        if bytes.is_empty() {
            return Ok(BTreeMap::new());
        }
        serde_json::from_slice(&bytes).map_err(|_| api::Error::Unavailable)
    }

    fn rules_file(&self) -> std::path::PathBuf {
        kyubi_collector::state::dir(&self.config).join("kind-rules.json")
    }

    fn rule_decisions(&self) -> Result<BTreeMap<String, RuleDecision>, api::Error> {
        let bytes = kyubi_collector::run_reload::read(&self.rules_file(), self.read_limit())
            .map_err(|_| api::Error::Unavailable)?
            .unwrap_or_default();
        if bytes.is_empty() {
            return Ok(BTreeMap::new());
        }
        serde_json::from_slice(&bytes).map_err(|_| api::Error::Unavailable)
    }

    /// The site rules a person confirmed that name a kind: the workbook's, then those confirmed
    /// here from a proposal, each with where it comes from.
    pub(super) fn kind_rules(&self, p: &Prepared) -> Vec<SiteKindRule> {
        let mut rules = self.workbook_kind_rules(p);
        for (code, d) in self.rule_decisions().unwrap_or_default() {
            if d.confirmed {
                let when = kyubi_collector::log_view::utc_text(
                    std::time::UNIX_EPOCH
                        + std::time::Duration::from_millis(u64::try_from(d.at_ms).unwrap_or(0)),
                );
                rules.push(SiteKindRule {
                    name_match: kinds::NameMatch::LeadingCode,
                    contains: code,
                    kind: d.kind,
                    origin: format!(
                        "proposed from {}; confirmed by {} {when}",
                        d.from.join(", "),
                        d.by
                    ),
                });
            }
        }
        rules
    }

    /// Site rules to propose from the machines whose kind is confirmed.
    fn rules_waiting(&self, p: &Prepared) -> Result<Vec<kinds::RuleProposal>, api::Error> {
        let policy = kinds::Policy::shipped().map_err(|_| api::Error::Unavailable)?;
        let confirmed: Vec<(String, String)> = p
            .machines
            .iter()
            .filter_map(|m| Some((m.node.label.clone(), m.kind.clone()?)))
            .collect();
        let decided: std::collections::BTreeSet<String> = self
            .rule_decisions()?
            .into_keys()
            .chain(
                self.workbook_kind_rules(p)
                    .into_iter()
                    .map(|r| r.contains.to_uppercase()),
            )
            .collect();
        Ok(kinds::rule_proposals(
            &p.ontology,
            &policy,
            &confirmed,
            &decided,
        ))
    }

    /// A person confirms or declines a proposed site rule, on the proposals they saw.
    pub(super) fn review_kind_rule(
        &self,
        digest: &api::Digest,
        code: &str,
        confirmed: bool,
    ) -> Result<Work, api::Error> {
        let p = self.prepared()?;
        if self.kinds_digest_now(&p)? != *digest {
            return Err(api::Error::Conflict);
        }
        let rule = self
            .rules_waiting(&p)?
            .into_iter()
            .find(|r| r.contains == code)
            .ok_or(api::Error::NotFound)?;
        Ok(Work::KindRule {
            code: rule.contains,
            kind: rule.kind,
            from: rule.from,
            confirmed,
        })
    }

    /// Keep a decision on a proposed site rule: confirmed, it is evidence from now on.
    pub(super) fn apply_kind_rule(
        &self,
        code: &str,
        kind: &str,
        from: &[String],
        confirmed: bool,
        by: &str,
    ) -> Result<(), api::Error> {
        let mut held = self.rule_decisions()?;
        held.insert(
            code.to_owned(),
            RuleDecision {
                kind: kind.to_owned(),
                confirmed,
                from: from.to_vec(),
                by: by.to_owned(),
                at_ms: (self.now)().get(),
            },
        );
        let text = serde_json::to_vec_pretty(&held).map_err(|_| api::Error::Unavailable)?;
        kyubi_collector::files::save(&self.rules_file(), &text).map_err(|e| {
            tracing::warn!("a site rule decision could not be kept: {e:#}");
            api::Error::Unavailable
        })
    }

    /// The workbook's site rules a person confirmed that name a kind.
    fn workbook_kind_rules(&self, p: &Prepared) -> Vec<SiteKindRule> {
        let Ok(schema) = p.context.mapping_schema() else {
            return Vec::new();
        };
        let store = kyubi_collector::state::store(&self.config);
        let Ok(held) = kyubi_collector::mapping_bundle::current(&store) else {
            return Vec::new();
        };
        kyubi_base::mapping_export::read_stored_rules(&schema, &held.rules)
            .unwrap_or_default()
            .into_iter()
            .filter(|line| line.status == MappingStatus::Confirmed)
            .filter(|line| line.rule.means.field.eq_ignore_ascii_case(&p.naming.class))
            .map(|line| SiteKindRule {
                name_match: kinds::NameMatch::Substring,
                contains: line.rule.contains.clone(),
                kind: line.rule.means.text.clone(),
                origin: if line.note.is_empty() {
                    "confirmed on this site".into()
                } else {
                    line.note.clone()
                },
            })
            .collect()
    }

    /// Every machine's proposal, in machine order, with the fingerprint of the evidence behind
    /// its best kind.
    fn proposals_now(&self, p: &Prepared) -> Result<Vec<Proposed>, api::Error> {
        let policy = kinds::Policy::shipped().map_err(|_| api::Error::Unavailable)?;
        let rules = self.kind_rules(p);
        let said = self
            .documents
            .kinds_said(self.screens.page_items.get() * 100);
        // A PLC type is read without the export's machine prefix (`FB_PumpCtrl` is PumpCtrl): the
        // prefixes are the reader's data.
        let prefixes = kyubi_documents::plc::Profiles::shipped()
            .map(|p| p.words.machine_prefixes)
            .unwrap_or_default();
        let bare = |says: &str| -> String {
            prefixes
                .iter()
                .find_map(|prefix| says.strip_prefix(prefix.as_str()))
                .unwrap_or(says)
                .to_owned()
        };
        let mut out = Vec::new();
        for m in &p.machines {
            let rows: Vec<_> = p
                .bindings
                .get(&m.node.id)
                .into_iter()
                .flatten()
                .filter_map(|&i| p.rows.get(i))
                .collect();
            let evidence = MachineEvidence {
                label: m.node.label.clone(),
                tags: rows
                    .iter()
                    .map(|r| r.tag_name.clone())
                    .filter(|t| !t.is_empty())
                    .collect(),
                measures: rows
                    .iter()
                    .map(|r| r.signal_property.clone())
                    .filter(|s| !s.is_empty())
                    .collect(),
                documents: said
                    .iter()
                    .filter(|(subject, ..)| {
                        kyubi_documents::program_file::same_name(subject, &m.node.label)
                    })
                    .map(|(_, says, document, place)| DocumentSays {
                        document: document.clone(),
                        says: bare(says),
                        place: place.clone(),
                    })
                    .collect(),
            };
            let found = kinds::propose(&p.ontology, &p.weights, &rules, &policy, &evidence);
            let print = found.best.as_ref().map(fingerprint);
            out.push((
                api::KindProposalView {
                    machine: m.node.clone(),
                    now: m.kind.clone(),
                    best: found.best.as_ref().map(score_view),
                    runner_up: found.runner_up.as_ref().map(score_view),
                    won_by: found.won_by.map(|s| s.as_str().to_owned()),
                    overruled: found.overruled,
                    would_decide: found.would_decide,
                },
                print,
            ));
        }
        Ok(out)
    }

    /// What waits for a person: a proposed kind the machine does not have and nobody declined on
    /// this evidence; then the machines without a kind that nothing decides yet.
    fn waiting_kinds(&self, p: &Prepared) -> Result<(Vec<Proposed>, Vec<Proposed>), api::Error> {
        let declined = self.declined()?;
        let mut proposed = Vec::new();
        let mut undecided = Vec::new();
        for (view, print) in self.proposals_now(p)? {
            let path = p
                .paths
                .get(&view.machine.id)
                .map(|path| super::links::key(path));
            match &view.best {
                Some(best) => {
                    let same = view.now.as_deref() == Some(best.kind.as_str());
                    let refused = path
                        .as_ref()
                        .and_then(|k| declined.get(k))
                        .is_some_and(|d| {
                            d.kind == best.kind && Some(&d.fingerprint) == print.as_ref()
                        });
                    if !same && !refused {
                        proposed.push((view, print));
                    }
                }
                None if view.now.is_none() => undecided.push((view, print)),
                None => {}
            }
        }
        Ok((proposed, undecided))
    }

    fn kinds_digest(
        p: &Prepared,
        proposed: &[Proposed],
        rules: &[kinds::RuleProposal],
        declined: &[u8],
    ) -> api::Digest {
        let mut hasher = Sha256::new();
        hasher.update(p.view.0.as_bytes());
        for (view, print) in proposed {
            hasher.update(view.machine.id.as_str().as_bytes());
            hasher.update(print.as_deref().unwrap_or_default().as_bytes());
        }
        for r in rules {
            hasher.update([0]);
            hasher.update(r.contains.as_bytes());
            hasher.update(r.kind.as_bytes());
        }
        hasher.update(declined);
        api::Digest(kyubi_core::Hash32::from_bytes(hasher.finalize().into()))
    }

    /// The digest of what waits now (what a decision is made on).
    fn kinds_digest_now(&self, p: &Prepared) -> Result<api::Digest, api::Error> {
        let (proposed, _) = self.waiting_kinds(p)?;
        let rules = self.rules_waiting(p)?;
        let declined = serde_json::to_vec(&(self.declined()?, self.rule_decisions()?))
            .map_err(|_| api::Error::Unavailable)?;
        Ok(Self::kinds_digest(p, &proposed, &rules, &declined))
    }

    /// Decisions › Kinds.
    pub(super) fn kind_proposals(
        &self,
        limit: usize,
    ) -> Result<api::MachineKindProposalsView, api::Error> {
        let p = self.prepared()?;
        let (proposed, undecided) = self.waiting_kinds(&p)?;
        let rules = self.rules_waiting(&p)?;
        let digest = self.kinds_digest_now(&p)?;
        Ok(api::MachineKindProposalsView {
            rules: rules
                .iter()
                .take(limit)
                .map(|r| api::KindRuleProposalView {
                    contains: r.contains.clone(),
                    kind: r.kind.clone(),
                    from: r.from.clone(),
                })
                .collect(),
            total: proposed.len() as u64,
            undecided: undecided.len() as u64,
            items: proposed
                .iter()
                .chain(&undecided)
                .take(limit)
                .map(|(v, _)| v.clone())
                .collect(),
            view: p.view,
            digest,
        })
    }

    /// A person declines a machine's proposed kind, on the proposals they saw.
    pub(super) fn review_kind_decline(
        &self,
        digest: &api::Digest,
        machine: &api::Name,
    ) -> Result<Work, api::Error> {
        let p = self.prepared()?;
        if self.kinds_digest_now(&p)? != *digest {
            return Err(api::Error::Conflict);
        }
        let (proposed, _) = self.waiting_kinds(&p)?;
        let (view, print) = proposed
            .iter()
            .find(|(v, _)| &v.machine.id == machine)
            .ok_or(api::Error::NotFound)?;
        let path = p.paths.get(machine).ok_or(api::Error::NotFound)?;
        Ok(Work::KindDecline {
            path: super::links::key(path),
            kind: view
                .best
                .as_ref()
                .map(|b| b.kind.clone())
                .ok_or(api::Error::NotFound)?,
            fingerprint: print.clone().unwrap_or_default(),
        })
    }

    /// Keep a decline: the machine's kind is not proposed again on this evidence.
    pub(super) fn apply_kind_decline(
        &self,
        path: &str,
        kind: &str,
        fingerprint: &str,
        by: &str,
    ) -> Result<(), api::Error> {
        let mut held = self.declined()?;
        held.insert(
            path.to_owned(),
            Declined {
                kind: kind.to_owned(),
                fingerprint: fingerprint.to_owned(),
                by: by.to_owned(),
                at_ms: (self.now)().get(),
            },
        );
        let text = serde_json::to_vec_pretty(&held).map_err(|_| api::Error::Unavailable)?;
        kyubi_collector::files::save(&self.declined_file(), &text).map_err(|e| {
            tracing::warn!("a declined kind could not be kept: {e:#}");
            api::Error::Unavailable
        })
    }
}
