//! Relations between machines ("Pump 1 feeds Tank 2"): a person proposes one of the relations
//! the packs declare (`[links]` in a schema pack, never a list in code), it waits on Decisions,
//! and a person approves it (sealed in the context hub as a confirmed relation, with who, when
//! and why) or turns it down. The confirmed set is kept beside the stored mapping for the
//! collector, which seals it into the context every output reads (a SQL output's flow table).
//! A sentence is read as a draft with the packs' own words; a draft is never applied by itself.
//! Removing a confirmed relation goes the same way: proposed, decided by a person, and sealed
//! as that person's claim that the relation is removed (the hub keeps both, in order).
use super::{Ports, Prepared, Work, sha};
use kyubi_context::context_mapping::ConfirmedLink;
use kyubi_context_contract::evidence::{ClaimKind, Evidence, Source, Subject, SubjectKind};
use kyubi_engine_api as api;
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::path::PathBuf;

/// One proposal as it waits.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    id: String,
    relation: String,
    from: Vec<(String, String)>,
    to: Vec<(String, String)>,
    why: String,
    by: String,
    at_ms: i64,
    /// A removal of a confirmed relation, not an addition.
    #[serde(default)]
    remove: bool,
    /// The document version a drawing's tie comes from: confirming that version approves it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    document: Option<String>,
}

/// The hub's value for a relation a person confirmed, for one a person removed, and for a
/// proposal a person turned down.
const CONFIRMED: &str = "confirmed";
const REMOVED: &str = "removed";
const REFUSED: &str = "refused";
/// The decision data's name for an answer about a relationship.
const LINK_ANSWER: &str = "link";

/// What a person may answer to each kind of proposal (the shipped decision data).
fn reasons() -> Result<kyubi_decisions::Reasons, api::Error> {
    kyubi_decisions::Reasons::parse(include_str!("../../../context/decisions/reasons.toml"))
        .map_err(|e| {
            tracing::warn!("the decision data cannot be read: {e}");
            api::Error::Unavailable
        })
}

/// A turned-down relationship as the decision engine checks it: the reason must be one a link
/// takes, and one that asks for the right value cannot be a plain no.
fn refusal(
    proposal: &Proposal,
    because: &api::Because,
    by: &str,
    at_ms: i64,
) -> Result<kyubi_decisions::Decision, api::Error> {
    reasons()?
        .decide(
            kyubi_decisions::Proposal {
                kind: LINK_ANSWER.to_owned(),
                // The proposal's own id: the hub's subject joins its parts with tabs, which an
                // answer's plain text does not carry.
                subject: proposal.id.clone(),
                proposed: proposal.relation.clone(),
                rule: proposal.by.clone(),
            },
            kyubi_decisions::Answer::No {
                reason: because.reason.clone(),
                note: because.note.clone(),
            },
            by,
            at_ms,
        )
        .map_err(|e| {
            tracing::debug!("a relationship answer is refused: {e}");
            api::Error::InvalidRequest
        })
}

/// A machine's path as the hub names it: `level=segment` joined with `/`.
pub(super) fn key(path: &[(String, String)]) -> String {
    path.iter()
        .map(|(l, s)| format!("{l}={s}"))
        .collect::<Vec<_>>()
        .join("/")
}

fn unkey(text: &str) -> Option<Vec<(String, String)>> {
    text.split('/')
        .map(|part| {
            part.split_once('=')
                .map(|(l, s)| (l.to_owned(), s.to_owned()))
        })
        .collect()
}

/// The hub's subject for one relation between two machines: each relation kind has its own,
/// so "feeds" and another kind between the same two machines never overwrite each other.
fn subject(relation: &str, from: &[(String, String)], to: &[(String, String)]) -> Subject {
    Subject {
        kind: SubjectKind::Link,
        id: format!("{relation}\t{}\t{}", key(from), key(to)),
    }
}

/// Only manual proposals and the IDs of reviewed document evidence are persisted.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedProposals {
    manual: Vec<Proposal>,
    reviewed: BTreeSet<String>,
}

struct LinkReview {
    pending: Vec<Proposal>,
    bytes: Vec<u8>,
    reviewed: BTreeSet<String>,
}

fn document_proposals(
    documents: &kyubi_documents::Documents,
    p: &Prepared,
    confirmed: &[ConfirmedLink],
    reviewed: &BTreeSet<String>,
    pending: &mut Vec<Proposal>,
    cap: usize,
) {
    let mut paths = BTreeMap::new();
    for machine in &p.machines {
        if let Some(path) = p.paths.get(&machine.node.id) {
            let owner = path
                .iter()
                .map(|(_, segment)| segment.as_str())
                .collect::<Vec<_>>()
                .join("/");
            paths
                .entry(owner)
                .and_modify(|slot| *slot = None)
                .or_insert(Some(path));
        }
    }
    let mut meanings = BTreeMap::new();
    let link_kinds = p.context.links();
    for (kind, spec) in link_kinds.clone() {
        for (reader, findings) in spec.document_findings {
            for finding in findings {
                meanings
                    .entry((reader.clone(), finding))
                    .or_insert_with(Vec::new)
                    .push(kind.clone());
            }
        }
    }
    let mut occupied: BTreeSet<_> = confirmed
        .iter()
        .map(|l| (l.relation.clone(), l.from.clone(), l.to.clone()))
        .chain(
            pending
                .iter()
                .map(|l| (l.relation.clone(), l.from.clone(), l.to.clone())),
        )
        .collect();
    // An item a version declared is an end of its ties as much as one matched to a machine.
    let mut declared_by = BTreeMap::<&str, Vec<_>>::new();
    for declaration in documents.declared() {
        declared_by
            .entry(declaration.version.as_str())
            .or_default()
            .push(declaration);
    }
    for (version, _) in documents.versions() {
        if pending.len() >= cap {
            break;
        }
        let Some(doc) = documents.get(&version) else {
            continue;
        };
        let mut owners = kyubi_documents::filing::confirmed_item_owners(doc);
        for declaration in declared_by.get(version.as_str()).into_iter().flatten() {
            // Its own declaration says where the item is, whatever a link said before.
            owners.insert(
                declaration.item.clone(),
                kyubi_documents::declared::owner(&declaration.place),
            );
        }
        if owners.is_empty() {
            continue;
        }
        for f in &doc.findings {
            let (Some(item), Some(other)) = (&f.item, &f.other_item) else {
                continue;
            };
            // The tie's own word names its link kind through the dictionary's sources; a
            // statement with no word of its own (one item written inside another) is read by
            // the schema pack's entry for that reader.
            let named = f.relation.as_deref().and_then(|word| {
                let dictionary = p.dictionary.as_ref()?;
                let (id, group) = dictionary.concept_named_by(&f.how, word)?;
                let (_, alias) = dictionary.concept_ids.name(id)?;
                (group == kyubi_context::dictionary_pack::ConceptGroup::LinkKind
                    && link_kinds.contains_key(alias))
                .then(|| vec![alias.to_owned()])
            });
            let Some(kinds) = named
                .as_ref()
                .or_else(|| meanings.get(&(f.how.clone(), f.kind.clone())))
                .filter(|_| named.is_some() || f.relation.is_none())
            else {
                continue;
            };
            let endpoint = |id: &str| {
                owners
                    .get(id)
                    .and_then(|owner| paths.get(owner).copied().flatten())
            };
            let (Some(from), Some(to)) = (endpoint(item), endpoint(other)) else {
                continue;
            };
            if from == to {
                continue;
            }
            for relation in kinds {
                if pending.len() >= cap {
                    return;
                }
                let evidence =
                    serde_json::json!([version, item, other, relation, f.place, from, to]);
                let id = format!(
                    "d{}",
                    kyubi_fs::hex::encode(&Sha256::digest(evidence.to_string().as_bytes())[..12])
                );
                if reviewed.contains(&id)
                    || !occupied.insert((relation.clone(), from.clone(), to.clone()))
                {
                    continue;
                }
                let mut why = format!("{} ({}) - {}", doc.name, version, f.place);
                if let Some(status) = &f.status {
                    why.push_str(" / ");
                    why.push_str(status);
                }
                pending.push(Proposal {
                    id,
                    relation: relation.clone(),
                    from: from.clone(),
                    to: to.clone(),
                    why,
                    by: f.how.clone(),
                    at_ms: doc.at_ms,
                    remove: false,
                    document: Some(version.clone()),
                });
            }
        }
    }
}

impl Ports {
    fn proposals_file(&self) -> PathBuf {
        kyubi_collector::state::dir(&self.config).join("link-proposals.json")
    }

    fn links_store(&self) -> PathBuf {
        kyubi_collector::state::store(&self.config)
    }

    pub(super) fn read_limit(&self) -> usize {
        kyubi_collector::settings::effective(&self.config)
            .map(|s| s.runtime.runtime_input_max_bytes.get())
            .unwrap_or(usize::MAX)
    }

    /// The waiting proposals and the bytes they were read from.
    fn proposals(&self, p: &Prepared) -> Result<LinkReview, api::Error> {
        let bytes = kyubi_collector::run_reload::read(&self.proposals_file(), self.read_limit())
            .map_err(|_| api::Error::Unavailable)?
            .unwrap_or_default();
        let saved: SavedProposals = if bytes.is_empty() {
            SavedProposals::default()
        } else if let Ok(manual) = serde_json::from_slice::<Vec<Proposal>>(&bytes) {
            SavedProposals {
                manual,
                reviewed: BTreeSet::new(),
            }
        } else {
            serde_json::from_slice(&bytes).map_err(|_| api::Error::Unavailable)?
        };
        let confirmed = self.confirmed_links()?;
        let mut pending = saved.manual;
        self.documents.with_filed_documents(|documents| {
            document_proposals(
                documents,
                p,
                &confirmed,
                &saved.reviewed,
                &mut pending,
                self.screens.link_proposals,
            )
        })?;
        let bytes = serde_json::to_vec(&pending).map_err(|_| api::Error::Unavailable)?;
        Ok(LinkReview {
            pending,
            bytes,
            reviewed: saved.reviewed,
        })
    }

    /// Write the relations the hub holds as confirmed where the collector and the outputs read
    /// them: the hub is the record, this file its readable copy.
    fn keep_confirmed(&self, previous: &[ConfirmedLink], now: i64) -> Result<(), api::Error> {
        let confirmed: Vec<ConfirmedLink> = self
            .hub_links()?
            .into_iter()
            .filter(|(_, value)| value == CONFIRMED)
            .filter_map(|(id, _)| {
                let mut parts = id.splitn(3, '\t');
                let (relation, a, b) = (parts.next()?, parts.next()?, parts.next()?);
                Some(ConfirmedLink {
                    relation: relation.to_owned(),
                    from: unkey(a)?,
                    to: unkey(b)?,
                })
            })
            .collect();
        self.definitions
            .approve_links(previous, &confirmed, kyubi_core::TimestampMs::new(now))
            .map_err(|e| {
                tracing::warn!("the confirmed relations could not be kept: {e:#}");
                api::Error::Unavailable
            })
    }

    /// A person confirmed a drawing: its ties are what the engineer drew, so each is sealed as
    /// that person's claim, exactly as approving it on its own would. A tie someone already
    /// turned down stays turned down (it is reviewed, so it is not listed again). Returns how
    /// many were approved.
    pub(super) fn approve_drawn_links(
        &self,
        version: &str,
        by: &str,
        now: i64,
    ) -> Result<usize, api::Error> {
        let p = self.prepared()?;
        let mut approved = 0;
        // The list is bounded per read; approved ties leave it, so each pass reaches the next.
        loop {
            let LinkReview {
                pending,
                mut reviewed,
                ..
            } = self.proposals(&p)?;
            let (drawn, manual): (Vec<_>, Vec<_>) = pending
                .into_iter()
                .partition(|x| x.document.as_deref() == Some(version));
            if drawn.is_empty() {
                break;
            }
            for tie in &drawn {
                let previous = self.confirmed_links()?;
                self.hub_submit_all(vec![Evidence {
                    subject: subject(&tie.relation, &tie.from, &tie.to),
                    claim: ClaimKind::Relation,
                    value: CONFIRMED.to_owned(),
                    source: Source::Person,
                    weight: 1.0,
                    reasons: vec![
                        tie.why.clone(),
                        format!("proposed by {}", tie.by),
                        "confirmed with its drawing".to_owned(),
                    ],
                    at_ms: now,
                    by: Some(by.to_owned()),
                }])?;
                self.keep_confirmed(&previous, now)?;
            }
            approved += drawn.len();
            reviewed.extend(drawn.into_iter().map(|tie| tie.id));
            let manual: Vec<_> = manual
                .into_iter()
                .filter(|proposal| !proposal.id.starts_with('d'))
                .collect();
            let text = serde_json::to_vec_pretty(&SavedProposals { manual, reviewed })
                .map_err(|_| api::Error::Unavailable)?;
            if text.len() > self.read_limit() {
                return Err(api::Error::Budget);
            }
            kyubi_collector::files::save(&self.proposals_file(), &text).map_err(|e| {
                tracing::warn!("the waiting relations could not be kept: {e:#}");
                api::Error::Unavailable
            })?;
        }
        Ok(approved)
    }

    /// Every confirmed drawing's pipes, approved by the person who confirmed it at the time
    /// they did (a drawing confirmed before 2026-11-29 left them waiting). Ties someone has
    /// answered already are not touched.
    pub(super) fn approve_confirmed_drawings(&self) -> Result<usize, api::Error> {
        let confirmed: Vec<(String, String, i64)> = self.documents.with_filed_documents(|d| {
            d.versions()
                .into_iter()
                .filter_map(|(version, _)| match &d.get(&version)?.decision {
                    Some((true, by, at)) => Some((version, by.clone(), *at)),
                    _ => None,
                })
                .collect()
        })?;
        let mut approved = 0;
        for (version, by, at) in confirmed {
            approved += self.approve_drawn_links(&version, &by, at)?;
        }
        Ok(approved)
    }

    /// The confirmed relations, as the collector reads them.
    pub(super) fn confirmed_links(&self) -> Result<Vec<ConfirmedLink>, api::Error> {
        kyubi_collector::context_links::read(&self.links_store(), self.read_limit())
            .map_err(|_| api::Error::Unavailable)
    }

    /// What a relationship change is made on: the model, the waiting and the confirmed.
    fn links_digest(&self, p: &Prepared, proposals: &[u8]) -> Result<api::Digest, api::Error> {
        let confirmed =
            serde_json::to_vec(&self.confirmed_links()?).map_err(|_| api::Error::Unavailable)?;
        let mut all = p.view.0.as_bytes().to_vec();
        for part in [proposals, confirmed.as_slice()] {
            all.extend((part.len() as u64).to_be_bytes());
            all.extend(part);
        }
        Ok(sha(&all))
    }

    /// The machines of the model (nodes at the schema's owner level), by id.
    fn machine<'a>(&self, p: &'a Prepared, id: &api::Name) -> Option<&'a api::PlantNode> {
        let (node, _) = p.nodes.get(id)?;
        let owner = p.context.pack.owner_level.as_deref();
        (node.level.is_some() && (owner.is_none() || node.level.as_deref() == owner))
            .then_some(node)
    }

    fn node_at(&self, p: &Prepared, path: &[(String, String)]) -> Option<api::PlantNode> {
        p.paths
            .iter()
            .find(|(_, at)| at.as_slice() == path)
            .and_then(|(id, _)| p.nodes.get(id))
            .map(|(node, _)| node.clone())
    }

    fn proposal_view(&self, p: &Prepared, proposal: &Proposal) -> Option<api::LinkProposalView> {
        let kinds = p.context.links();
        Some(api::LinkProposalView {
            id: api::Name::new(proposal.id.clone()).ok()?,
            from: self.node_at(p, &proposal.from)?,
            word: kinds.get(&proposal.relation)?.forward.clone(),
            relation: proposal.relation.clone(),
            to: self.node_at(p, &proposal.to)?,
            why: proposal.why.clone(),
            by: proposal.by.clone(),
            at_ms: proposal.at_ms,
            remove: proposal.remove,
        })
    }

    pub(super) fn link_proposals(
        &self,
        page: NonZeroUsize,
    ) -> Result<api::LinkProposalsView, api::Error> {
        let p = self.prepared()?;
        let LinkReview {
            pending: held,
            bytes,
            ..
        } = self.proposals(&p)?;
        let shown: Vec<_> = held
            .iter()
            .filter_map(|proposal| self.proposal_view(&p, proposal))
            .collect();
        Ok(api::LinkProposalsView {
            total: shown.len() as u64,
            items: shown
                .into_iter()
                .take(page.get().min(self.screens.page_items.get()))
                .collect(),
            digest: self.links_digest(&p, &bytes)?,
        })
    }

    /// The machine's confirmed relations both ways, the declared kinds and what waits on it.
    pub(super) fn links_of(
        &self,
        p: &Prepared,
        machine: &api::Name,
        view: &mut api::RelationshipsView,
    ) -> Result<(), api::Error> {
        let kinds = p.context.links();
        let here = p.paths.get(machine).ok_or(api::Error::NotFound)?;
        for link in self.confirmed_links()? {
            let Some(kind) = kinds.get(&link.relation) else {
                continue;
            };
            if &link.from == here
                && let Some(node) = self.node_at(p, &link.to)
            {
                view.links_out.push(api::LinkedNode {
                    relation: link.relation.clone(),
                    word: kind.forward.clone(),
                    node,
                });
            }
            if &link.to == here
                && let Some(node) = self.node_at(p, &link.from)
            {
                view.links_in.push(api::LinkedNode {
                    relation: link.relation.clone(),
                    word: kind.back.clone(),
                    node,
                });
            }
        }
        view.link_kinds = kinds
            .iter()
            .map(|(id, k)| api::LinkKindView {
                id: id.clone(),
                forward: k.forward.clone(),
                back: k.back.clone(),
            })
            .collect();
        view.proposed = self
            .proposals(p)?
            .pending
            .iter()
            .filter(|proposal| &proposal.from == here || &proposal.to == here)
            .filter_map(|proposal| self.proposal_view(p, proposal))
            .collect();
        Ok(())
    }

    /// A sentence read with the packs' words: "<machine> <words> <machine>", either way round.
    pub(super) fn link_draft(&self, sentence: &str) -> Result<api::LinkDraftView, api::Error> {
        if sentence.len() > self.screens.sentence_bytes || sentence.chars().any(char::is_control) {
            return Err(api::Error::InvalidRequest);
        }
        let p = self.prepared()?;
        let text = format!(" {} ", sentence.trim().trim_end_matches('.').to_lowercase());
        let machine = |name: &str| -> Result<api::PlantNode, api::Error> {
            let name = name.trim();
            let name = name.strip_suffix(" is").unwrap_or(name);
            let name = name.strip_prefix("the ").unwrap_or(name).trim();
            let mut found = p
                .nodes
                .keys()
                .filter_map(|id| self.machine(&p, id))
                .filter(|node| node.label.eq_ignore_ascii_case(name));
            let first = found.next().ok_or(api::Error::NotFound)?;
            if found.next().is_some() {
                return Err(api::Error::Conflict);
            }
            Ok(first.clone())
        };
        let mut words: Vec<(String, &str, bool)> = Vec::new();
        let kinds = p.context.links();
        for (id, kind) in &kinds {
            words.push((kind.forward.to_lowercase(), id, false));
            words.push((kind.back.to_lowercase(), id, true));
        }
        // The longest words first: "is fed by" before "fed by".
        words.sort_by_key(|(w, _, _)| std::cmp::Reverse(w.len()));
        for (word, id, back) in words {
            let Some((left, right)) = text.split_once(&format!(" {word} ")) else {
                continue;
            };
            let (first, second) = (machine(left)?, machine(right)?);
            let (from, to) = if back {
                (second, first)
            } else {
                (first, second)
            };
            if from.id == to.id {
                return Err(api::Error::InvalidRequest);
            }
            return Ok(api::LinkDraftView {
                from,
                relation: id.to_owned(),
                word: kinds[id].forward.clone(),
                to,
            });
        }
        Err(api::Error::InvalidRequest)
    }

    /// A person's why: plain text within the hub's bound for a reason.
    fn check_why(&self, why: &str) -> Result<(), api::Error> {
        let bounds = kyubi_context_hub::Settings::for_config(&self.config)
            .map_err(|_| api::Error::Unavailable)?
            .bounds;
        let why = why.trim();
        if why.is_empty() || why.len() > bounds.reason_bytes || why.chars().any(char::is_control) {
            return Err(api::Error::InvalidRequest);
        }
        Ok(())
    }

    /// Check a relationship change on the proposals it was made on; nothing is kept yet.
    pub(super) fn review_link(
        &self,
        caller: &api::Caller,
        digest: &api::Digest,
        change: &api::RelationshipChange,
    ) -> Result<api::ReviewResult, api::Error> {
        let person = caller.person.as_ref().ok_or(api::Error::Unauthorized)?;
        let p = self.prepared()?;
        let LinkReview {
            pending: held,
            bytes,
            ..
        } = self.proposals(&p)?;
        if &self.links_digest(&p, &bytes)? != digest {
            return Err(api::Error::Conflict);
        }
        match change {
            api::RelationshipChange::ProposeRelationship {
                from,
                relation,
                to,
                why,
            } => {
                // Only the relations the packs declare: an undeclared kind is refused.
                if !p.context.links().contains_key(relation) {
                    return Err(api::Error::InvalidRequest);
                }
                self.check_why(why)?;
                let (Some(_), Some(_)) = (self.machine(&p, from), self.machine(&p, to)) else {
                    return Err(api::Error::NotFound);
                };
                if from == to {
                    return Err(api::Error::InvalidRequest);
                }
                let (a, b) = (&p.paths[from], &p.paths[to]);
                let waiting = held
                    .iter()
                    .any(|x| &x.relation == relation && &x.from == a && &x.to == b);
                let confirmed = self
                    .confirmed_links()?
                    .iter()
                    .any(|x| &x.relation == relation && &x.from == a && &x.to == b);
                if waiting || confirmed {
                    return Err(api::Error::Conflict);
                }
                if held.len() >= self.screens.link_proposals {
                    return Err(api::Error::Budget);
                }
            }
            api::RelationshipChange::RemoveRelationship {
                from,
                relation,
                to,
                why,
            } => {
                self.check_why(why)?;
                let (Some(_), Some(_)) = (self.machine(&p, from), self.machine(&p, to)) else {
                    return Err(api::Error::NotFound);
                };
                let (a, b) = (&p.paths[from], &p.paths[to]);
                // Only a confirmed relation can be removed, and only once at a time.
                if !self
                    .confirmed_links()?
                    .iter()
                    .any(|x| &x.relation == relation && &x.from == a && &x.to == b)
                {
                    return Err(api::Error::NotFound);
                }
                if held
                    .iter()
                    .any(|x| &x.relation == relation && &x.from == a && &x.to == b)
                {
                    return Err(api::Error::Conflict);
                }
                if held.len() >= self.screens.link_proposals {
                    return Err(api::Error::Budget);
                }
            }
            api::RelationshipChange::DecideRelationship {
                proposal,
                approve,
                because,
            } => {
                let found = held
                    .iter()
                    .find(|x| x.id == proposal.as_str())
                    .ok_or(api::Error::NotFound)?;
                match (approve, because) {
                    (false, Some(because)) => {
                        refusal(found, because, person.as_str(), (self.now)().get())?;
                    }
                    (true, Some(_)) => return Err(api::Error::InvalidRequest),
                    _ => {}
                }
            }
        }
        let mut hasher = Sha256::new();
        hasher.update(digest.0.as_bytes());
        hasher.update(person.as_str().as_bytes());
        hasher.update(serde_json::to_vec(change).map_err(|_| api::Error::InvalidRequest)?);
        hasher.update((self.now)().get().to_be_bytes());
        let key: [u8; 32] = hasher.finalize().into();
        self.pend(
            key,
            caller,
            api::Group::Context,
            Work::Link {
                change: change.clone(),
                digest: *digest,
            },
        )
    }

    /// Keep a reviewed relationship change: a proposal waits; an approval is sealed in the hub
    /// and joins the confirmed set; a turn-down leaves nothing but its access record.
    pub(super) fn apply_link(
        &self,
        change: &api::RelationshipChange,
        digest: &api::Digest,
        by: &str,
    ) -> Result<(), api::Error> {
        let p = self.prepared()?;
        let LinkReview {
            pending: mut held,
            bytes,
            mut reviewed,
        } = self.proposals(&p)?;
        if &self.links_digest(&p, &bytes)? != digest {
            return Err(api::Error::Conflict);
        }
        let now = (self.now)().get();
        let mut approval = None;
        match change {
            api::RelationshipChange::ProposeRelationship {
                from,
                relation,
                to,
                why,
            }
            | api::RelationshipChange::RemoveRelationship {
                from,
                relation,
                to,
                why,
            } => {
                let remove = matches!(change, api::RelationshipChange::RemoveRelationship { .. });
                let (from, to) = (
                    p.paths.get(from).ok_or(api::Error::NotFound)?.clone(),
                    p.paths.get(to).ok_or(api::Error::NotFound)?.clone(),
                );
                let id = kyubi_fs::hex::encode(
                    &Sha256::digest(format!(
                        "{relation}\t{}\t{}\t{by}\t{now}\t{remove}",
                        key(&from),
                        key(&to)
                    ))[..12],
                );
                held.push(Proposal {
                    id: format!("l{id}"),
                    relation: relation.clone(),
                    from,
                    to,
                    why: why.trim().to_owned(),
                    by: by.to_owned(),
                    at_ms: now,
                    remove,
                    document: None,
                });
            }
            api::RelationshipChange::DecideRelationship {
                proposal,
                approve,
                because,
            } => {
                let at = held
                    .iter()
                    .position(|x| x.id == proposal.as_str())
                    .ok_or(api::Error::NotFound)?;
                let decided = held.remove(at);
                if let (false, Some(because)) = (approve, because) {
                    // Turned down with a reason: sealed as the person's evidence, like an
                    // approval, so the refusal is signed and a later answer can replace it.
                    let answer = refusal(&decided, because, by, now)?;
                    let mut reasons = vec![format!("reason {}", because.reason)];
                    reasons.extend(because.note.clone());
                    reasons.push(format!("proposed by {}", decided.by));
                    self.hub_submit_all(vec![Evidence {
                        subject: subject(&decided.relation, &decided.from, &decided.to),
                        claim: ClaimKind::Relation,
                        value: REFUSED.to_owned(),
                        source: Source::Person,
                        weight: 1.0,
                        reasons,
                        at_ms: answer.at_ms,
                        by: Some(answer.by),
                    }])?;
                }
                if decided.id.starts_with('d') {
                    reviewed.insert(decided.id.clone());
                }
                if *approve {
                    approval = Some(decided);
                }
            }
        }
        held.retain(|proposal| !proposal.id.starts_with('d'));
        let text = serde_json::to_vec_pretty(&SavedProposals {
            manual: held,
            reviewed,
        })
        .map_err(|_| api::Error::Unavailable)?;
        if text.len() > self.read_limit() {
            return Err(api::Error::Budget);
        }
        if let Some(decided) = approval {
            let previous = self.confirmed_links()?;
            self.hub_submit_all(vec![Evidence {
                subject: subject(&decided.relation, &decided.from, &decided.to),
                claim: ClaimKind::Relation,
                value: if decided.remove { REMOVED } else { CONFIRMED }.to_owned(),
                source: Source::Person,
                weight: 1.0,
                reasons: vec![decided.why.clone(), format!("proposed by {}", decided.by)],
                at_ms: now,
                by: Some(by.to_owned()),
            }])?;
            self.keep_confirmed(&previous, now)?;
        }
        kyubi_collector::files::save(&self.proposals_file(), &text).map_err(|e| {
            tracing::warn!("the waiting relations could not be kept: {e:#}");
            api::Error::Unavailable
        })
    }
}
