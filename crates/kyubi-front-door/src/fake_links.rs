//! The simulated plant's relations between machines (EXAMPLE): the pack declares one relation,
//! "feeds" / "fed by"; a person proposes one, it waits, and approving it makes it confirmed.
//! Fixture words only; nothing is sealed.
use kyubi_engine_api::*;
use sha2::{Digest as _, Sha256};

/// The simulated machines a relation can name: id, label, kind.
const MACHINES: [(&str, &str, &str); 3] = [
    ("machine", "press-1", "press"),
    ("feed-pump", "feed-pump", "pump"),
    ("oil-tank", "oil-tank", "tank"),
];
const RELATION: &str = "feeds";
const FORWARD: &str = "feeds";
const BACK: &str = "fed by";

/// What the simulated plant holds about relations.
#[derive(Default)]
pub(crate) struct Links {
    /// What waits for a person.
    waiting: Vec<Waiting>,
    /// Confirmed: from, to.
    confirmed: Vec<(String, String)>,
    reviews: std::collections::BTreeMap<[u8; 32], (Caller, RelationshipChange)>,
    next: u64,
}

/// One relation waiting for a person: an addition, or the removal of a confirmed one.
#[derive(Debug, Clone)]
struct Waiting {
    id: String,
    from: String,
    to: String,
    why: String,
    by: String,
    at_ms: i64,
    remove: bool,
}

fn node(id: &str) -> Result<PlantNode, Error> {
    let (id, label, class) = MACHINES.iter().find(|m| m.0 == id).ok_or(Error::NotFound)?;
    Ok(PlantNode {
        id: Name::new(*id)?,
        level: Some("machine".into()),
        label: (*label).into(),
        class: Some((*class).into()),
        children: 0,
        measures: 0,
    })
}

impl Links {
    /// The simulated model as one graph: the press hall, its machines, the press's hydraulics,
    /// and the relations confirmed so far. `press_signals`: the press's confirmed signals.
    pub(crate) fn graph(&self, press_signals: u64) -> Result<ModelGraphView, Error> {
        let hall = PlantNode {
            id: Name::new("site")?,
            level: Some("area".into()),
            label: "press-hall".into(),
            class: None,
            children: 4,
            measures: 0,
        };
        let hydraulics = PlantNode {
            id: Name::new("press-1-hydraulics")?,
            level: Some("machine".into()),
            label: "hydraulics".into(),
            class: Some("hydraulic unit".into()),
            children: 0,
            measures: 0,
        };
        let mut nodes = vec![GraphNodeView {
            node: hall,
            parent: None,
            signals: 0,
        }];
        for (id, _, _) in MACHINES {
            nodes.push(GraphNodeView {
                node: node(id)?,
                parent: Some(Name::new("site")?),
                signals: if id == "machine" { press_signals } else { 2 },
            });
        }
        nodes.push(GraphNodeView {
            node: hydraulics,
            parent: Some(Name::new("machine")?),
            signals: 1,
        });
        let links = self
            .confirmed
            .iter()
            .map(|(from, to)| {
                Ok(GraphLinkView {
                    from: Name::new(from)?,
                    relation: RELATION.into(),
                    word: FORWARD.into(),
                    to: Name::new(to)?,
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(ModelGraphView {
            nodes,
            nodes_not_shown: 0,
            links,
        })
    }

    /// The relation the simulated pack declares between machines.
    pub(crate) fn kinds() -> Vec<LinkKindView> {
        vec![LinkKindView {
            id: RELATION.into(),
            forward: FORWARD.into(),
            back: BACK.into(),
        }]
    }

    pub(crate) fn digest(&self) -> Digest {
        let text = format!("{:?} {:?}", self.waiting, self.confirmed);
        Digest(kyubi_core::Hash32::from_bytes(
            Sha256::digest(text.as_bytes()).into(),
        ))
    }

    fn view(&self, w: &Waiting) -> Result<LinkProposalView, Error> {
        Ok(LinkProposalView {
            id: Name::new(w.id.clone())?,
            from: node(&w.from)?,
            relation: RELATION.into(),
            word: FORWARD.into(),
            to: node(&w.to)?,
            why: w.why.clone(),
            by: w.by.clone(),
            at_ms: w.at_ms,
            remove: w.remove,
        })
    }

    /// Fill one machine's relations in its view.
    pub(crate) fn fill(&self, machine: &str, view: &mut RelationshipsView) -> Result<(), Error> {
        for (from, to) in &self.confirmed {
            if from == machine {
                view.links_out.push(LinkedNode {
                    relation: RELATION.into(),
                    word: FORWARD.into(),
                    node: node(to)?,
                });
            }
            if to == machine {
                view.links_in.push(LinkedNode {
                    relation: RELATION.into(),
                    word: BACK.into(),
                    node: node(from)?,
                });
            }
        }
        view.link_kinds = vec![LinkKindView {
            id: RELATION.into(),
            forward: FORWARD.into(),
            back: BACK.into(),
        }];
        view.proposed = self
            .waiting
            .iter()
            .filter(|w| w.from == machine || w.to == machine)
            .map(|w| self.view(w))
            .collect::<Result<_, _>>()?;
        Ok(())
    }

    pub(crate) fn proposals(&self, limit: usize) -> Result<LinkProposalsView, Error> {
        Ok(LinkProposalsView {
            items: self
                .waiting
                .iter()
                .take(limit)
                .map(|w| self.view(w))
                .collect::<Result<_, _>>()?,
            total: self.waiting.len() as u64,
            digest: self.digest(),
        })
    }

    /// "<machine> feeds <machine>" or "<machine> is fed by <machine>".
    pub(crate) fn draft(sentence: &str) -> Result<LinkDraftView, Error> {
        let text = format!(" {} ", sentence.trim().trim_end_matches('.').to_lowercase());
        let find = |name: &str| {
            let name = name.trim();
            let name = name.strip_prefix("the ").unwrap_or(name).trim();
            MACHINES
                .iter()
                .find(|m| m.1.eq_ignore_ascii_case(name))
                .map(|m| m.0)
                .ok_or(Error::NotFound)
        };
        for (word, back) in [(format!(" {BACK} "), true), (format!(" {FORWARD} "), false)] {
            if let Some((left, right)) = text.split_once(&word) {
                let (a, b) = (find(left.trim_end_matches(" is"))?, find(right)?);
                let (from, to) = if back { (b, a) } else { (a, b) };
                if from == to {
                    return Err(Error::InvalidRequest);
                }
                return Ok(LinkDraftView {
                    from: node(from)?,
                    relation: RELATION.into(),
                    word: FORWARD.into(),
                    to: node(to)?,
                });
            }
        }
        Err(Error::InvalidRequest)
    }

    pub(crate) fn review(
        &mut self,
        caller: &Caller,
        change: &ContextChange,
        change_of: &RelationshipChange,
    ) -> Result<[u8; 32], Error> {
        if change.edit.is_some()
            || change.resource != ContextResource::Model
            || change.candidate.id.as_str() != "relationships"
        {
            return Err(Error::InvalidRequest);
        }
        if change.candidate.digest != self.digest() {
            return Err(Error::Conflict);
        }
        match change_of {
            RelationshipChange::ProposeRelationship {
                from,
                relation,
                to,
                why,
            } => {
                if relation != RELATION || why.trim().is_empty() || from == to {
                    return Err(Error::InvalidRequest);
                }
                node(from.as_str())?;
                node(to.as_str())?;
                if self
                    .confirmed
                    .iter()
                    .any(|c| c.0 == from.as_str() && c.1 == to.as_str())
                    || self
                        .waiting
                        .iter()
                        .any(|w| w.from == from.as_str() && w.to == to.as_str())
                {
                    return Err(Error::Conflict);
                }
            }
            RelationshipChange::RemoveRelationship {
                from,
                relation,
                to,
                why,
            } => {
                if relation != RELATION || why.trim().is_empty() {
                    return Err(Error::InvalidRequest);
                }
                if !self
                    .confirmed
                    .iter()
                    .any(|c| c.0 == from.as_str() && c.1 == to.as_str())
                {
                    return Err(Error::NotFound);
                }
                if self
                    .waiting
                    .iter()
                    .any(|w| w.from == from.as_str() && w.to == to.as_str())
                {
                    return Err(Error::Conflict);
                }
            }
            RelationshipChange::DecideRelationship { proposal, .. } => {
                if !self.waiting.iter().any(|w| w.id == proposal.as_str()) {
                    return Err(Error::NotFound);
                }
            }
        }
        let mut hasher = Sha256::new();
        hasher.update(serde_json::to_vec(&(caller, change_of)).map_err(|_| Error::InvalidRequest)?);
        hasher.update(self.next.to_be_bytes());
        self.next += 1;
        let key: [u8; 32] = hasher.finalize().into();
        self.reviews
            .insert(key, (caller.clone(), change_of.clone()));
        Ok(key)
    }

    /// Apply a reviewed change; None when the key is not one of these reviews.
    pub(crate) fn apply(
        &mut self,
        caller: &Caller,
        key: &[u8; 32],
        at_ms: i64,
    ) -> Option<Progress> {
        let (owner, change) = self.reviews.get(key).cloned()?;
        if &owner != caller {
            return None;
        }
        self.reviews.remove(key);
        let remove = matches!(change, RelationshipChange::RemoveRelationship { .. });
        match change {
            RelationshipChange::ProposeRelationship { from, to, why, .. }
            | RelationshipChange::RemoveRelationship { from, to, why, .. } => {
                self.next += 1;
                self.waiting.push(Waiting {
                    id: format!("proposal-{}", self.next),
                    from: from.as_str().into(),
                    to: to.as_str().into(),
                    why: why.trim().into(),
                    by: owner.person.as_ref().map_or("", |p| p.as_str()).to_owned(),
                    at_ms,
                    remove,
                });
            }
            RelationshipChange::DecideRelationship { proposal, approve } => {
                if let Some(at) = self.waiting.iter().position(|w| w.id == proposal.as_str()) {
                    let w = self.waiting.remove(at);
                    if approve && w.remove {
                        self.confirmed.retain(|c| !(c.0 == w.from && c.1 == w.to));
                    } else if approve {
                        self.confirmed.push((w.from, w.to));
                    }
                }
            }
        }
        Some(Progress::Complete { result: None })
    }
}
