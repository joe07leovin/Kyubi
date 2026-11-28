//! The decision engine (docs/designs/decision-engine.md). Kyubi proposes; a person answers. One
//! answer shape for every kind of proposal: yes, no with a reason, "it is this instead" with the
//! right value, or not sure. Which answers and reasons each kind takes, and what each reason does,
//! are data (`context/decisions/reasons.toml`). This crate checks an answer against that data,
//! keeps what was decided, and says how much each proposing rule is to be trusted.
//!
//! It names no feature and opens no log: a caller seals the [`Decision`] through the existing
//! review and apply port and hands the sealed decisions back to [`Decided::fold`]. Applying a
//! "yes" or a correction to the model stays with the feature that proposed it.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Why an answer is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// No such kind of proposal in the reasons data.
    #[error("no kind of proposal named {0}")]
    UnknownKind(String),
    /// This kind of proposal does not take this answer.
    #[error("{kind} does not take the answer {answer}")]
    AnswerNotTaken {
        /// The kind of proposal.
        kind: String,
        /// The answer given.
        answer: &'static str,
    },
    /// The reason is not one of this kind's.
    #[error("{kind} has no reason {reason}")]
    UnknownReason {
        /// The kind of proposal.
        kind: String,
        /// The reason given.
        reason: String,
    },
    /// The reason asks for the right value and none was given, or a value was given to an
    /// answer that takes none.
    #[error("{0}")]
    Value(&'static str),
    /// Empty, too long, or holding control characters.
    #[error("{0} is empty, too long or holds control characters")]
    Text(&'static str),
    /// A bulk answer covering more rows than a person is allowed to answer at once.
    #[error("one answer may cover at most {0} rows")]
    Bulk(usize),
    /// The reasons data itself is wrong.
    #[error("the reasons data: {0}")]
    Data(String),
}

/// What a reason does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// The same proposal for the same subject is not made again.
    NeverAgain,
    /// The rule that made the proposal was wrong: it loses trust.
    LowerTrust,
    /// The person gives the right value.
    AskValue,
    /// Left out of evidence for now; trust is not touched.
    LeaveOut,
}

/// The four answers, as the data names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerKind {
    /// Yes.
    Yes,
    /// No, with a reason.
    No,
    /// It is this instead.
    Instead,
    /// Not sure; for someone else.
    NotSure,
}

impl AnswerKind {
    const fn word(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
            Self::Instead => "instead",
            Self::NotSure => "not_sure",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReasonData {
    id: String,
    effects: Vec<Effect>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct KindData {
    answers: Vec<AnswerKind>,
    reasons: Vec<ReasonData>,
}

/// Bounds on what one answer may carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Longest note, in bytes.
    pub note_bytes: usize,
    /// Longest corrected value, in bytes.
    pub value_bytes: usize,
    /// Most rows one bulk answer covers.
    pub bulk: usize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Data {
    limits: Limits,
    proposals: BTreeMap<String, KindData>,
}

/// One kind of proposal: the answers it takes and what each of its reasons does.
type Kind = (BTreeSet<AnswerKind>, BTreeMap<String, BTreeSet<Effect>>);

/// The reasons data, checked: what each kind of proposal takes.
#[derive(Debug, Clone)]
pub struct Reasons {
    limits: Limits,
    kinds: BTreeMap<String, Kind>,
}

impl Reasons {
    /// Read and check the reasons data.
    pub fn parse(text: &str) -> Result<Self, Refused> {
        let data: Data = toml::from_str(text).map_err(|e| Refused::Data(e.to_string()))?;
        let mut kinds = BTreeMap::new();
        for (kind, spec) in data.proposals {
            if !word(&kind) {
                return Err(Refused::Data(format!("a kind's name: {kind:?}")));
            }
            let answers: BTreeSet<_> = spec.answers.into_iter().collect();
            let mut reasons = BTreeMap::new();
            for reason in spec.reasons {
                if !word(&reason.id) {
                    return Err(Refused::Data(format!(
                        "{kind}: a reason's id {:?}",
                        reason.id
                    )));
                }
                let effects: BTreeSet<_> = reason.effects.into_iter().collect();
                if effects.contains(&Effect::AskValue) && !answers.contains(&AnswerKind::Instead) {
                    return Err(Refused::Data(format!(
                        "{kind}: {} asks for a value but the kind does not take instead",
                        reason.id
                    )));
                }
                if reasons.insert(reason.id.clone(), effects).is_some() {
                    return Err(Refused::Data(format!("{kind}: reason {} twice", reason.id)));
                }
            }
            if answers
                .iter()
                .any(|a| matches!(a, AnswerKind::No | AnswerKind::Instead))
                && reasons.is_empty()
            {
                return Err(Refused::Data(format!(
                    "{kind}: no and instead need reasons"
                )));
            }
            kinds.insert(kind, (answers, reasons));
        }
        Ok(Self {
            limits: data.limits,
            kinds,
        })
    }

    /// The bounds the data sets.
    pub const fn limits(&self) -> Limits {
        self.limits
    }

    /// What a reason does, for a kind of proposal.
    pub fn effects(&self, kind: &str, reason: &str) -> Option<&BTreeSet<Effect>> {
        self.kinds.get(kind)?.1.get(reason)
    }

    /// Check one answer against this kind's data and make the decision to seal.
    pub fn decide(
        &self,
        proposal: Proposal,
        answer: Answer,
        by: &str,
        at_ms: i64,
    ) -> Result<Decision, Refused> {
        let (answers, reasons) = self
            .kinds
            .get(&proposal.kind)
            .ok_or_else(|| Refused::UnknownKind(proposal.kind.clone()))?;
        let given = answer.kind();
        if !answers.contains(&given) {
            return Err(Refused::AnswerNotTaken {
                kind: proposal.kind.clone(),
                answer: given.word(),
            });
        }
        text(&proposal.subject, self.limits.value_bytes, "the subject")?;
        text(&proposal.proposed, self.limits.value_bytes, "the proposal").or_else(|e| {
            if proposal.proposed.is_empty() {
                Ok(())
            } else {
                Err(e)
            }
        })?;
        text(&proposal.rule, self.limits.value_bytes, "the rule").or_else(|e| {
            if proposal.rule.is_empty() {
                Ok(())
            } else {
                Err(e)
            }
        })?;
        text(by, self.limits.value_bytes, "who answered")?;
        match &answer {
            Answer::Yes | Answer::NotSure { .. } => {}
            Answer::No { reason, note } | Answer::Instead { reason, note, .. } => {
                let effects = reasons.get(reason).ok_or_else(|| Refused::UnknownReason {
                    kind: proposal.kind.clone(),
                    reason: reason.clone(),
                })?;
                if let Some(note) = note {
                    text(note, self.limits.note_bytes, "the note")?;
                }
                let asks = effects.contains(&Effect::AskValue);
                match (&answer, asks) {
                    (Answer::Instead { value, .. }, _) => {
                        text(value, self.limits.value_bytes, "the right value")?;
                        if *value == proposal.proposed {
                            return Err(Refused::Value("the right value is what was proposed"));
                        }
                    }
                    (Answer::No { .. }, true) => {
                        return Err(Refused::Value(
                            "this reason asks for the right value: answer instead",
                        ));
                    }
                    _ => {}
                }
            }
        }
        if let Answer::NotSure { to: Some(to) } = &answer {
            text(to, self.limits.value_bytes, "who it is for")?;
        }
        Ok(Decision {
            proposal,
            answer,
            by: by.to_owned(),
            at_ms,
        })
    }

    /// One answer to many proposals a person reviewed together: each gets its own decision, all
    /// or none. More rows than the bulk limit are refused, never cut.
    pub fn decide_all(
        &self,
        proposals: Vec<Proposal>,
        answer: &Answer,
        by: &str,
        at_ms: i64,
    ) -> Result<Vec<Decision>, Refused> {
        if proposals.len() > self.limits.bulk {
            return Err(Refused::Bulk(self.limits.bulk));
        }
        proposals
            .into_iter()
            .map(|proposal| self.decide(proposal, answer.clone(), by, at_ms))
            .collect()
    }
}

fn word(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn text(value: &str, most: usize, what: &'static str) -> Result<(), Refused> {
    if value.trim().is_empty() || value.len() > most || value.chars().any(char::is_control) {
        return Err(Refused::Text(what));
    }
    Ok(())
}

/// What Kyubi proposed, as the feature that proposed it names it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    /// The kind of proposal (a table of the reasons data).
    pub kind: String,
    /// What it is about, in the feature's own identity (a tag, an item, a link).
    pub subject: String,
    /// What was proposed for it, as the feature writes it.
    pub proposed: String,
    /// The rule that proposed it, for trust; empty when no rule is to be weighed.
    pub rule: String,
}

/// A person's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "answer")]
pub enum Answer {
    /// Yes.
    Yes,
    /// No, with one of the kind's reasons.
    No {
        /// The reason's id.
        reason: String,
        /// Anything the reason does not say.
        note: Option<String>,
    },
    /// It is this instead.
    Instead {
        /// The right value, as the feature writes it.
        value: String,
        /// Why the proposal was wrong.
        reason: String,
        /// Anything the reason does not say.
        note: Option<String>,
    },
    /// Not sure: for someone else.
    NotSure {
        /// Who it is for, if anyone in particular.
        to: Option<String>,
    },
}

impl Answer {
    /// Which of the four this is.
    pub const fn kind(&self) -> AnswerKind {
        match self {
            Self::Yes => AnswerKind::Yes,
            Self::No { .. } => AnswerKind::No,
            Self::Instead { .. } => AnswerKind::Instead,
            Self::NotSure { .. } => AnswerKind::NotSure,
        }
    }
}

/// One decision, to be sealed by the caller and never edited. A later decision on the same
/// proposal replaces it in [`Decided`]; the earlier one stays in the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    /// What was answered.
    pub proposal: Proposal,
    /// The answer.
    pub answer: Answer,
    /// Who answered.
    pub by: String,
    /// When, in milliseconds since the Unix epoch.
    pub at_ms: i64,
}

/// How much one rule's proposals are kept.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Trust {
    /// Answered yes.
    pub kept: u32,
    /// Answered no or instead for a reason that says the rule was wrong.
    pub wrong: u32,
}

impl Trust {
    /// Kept against wrong, with one of each assumed so a new rule starts trusted but not sure.
    pub fn reliability(self) -> f64 {
        f64::from(self.kept + 1) / f64::from(self.kept + self.wrong + 1)
    }
}

/// What the sealed decisions add up to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Decided {
    latest: BTreeMap<(String, String, String), Decision>,
    trust: BTreeMap<String, Trust>,
    never: BTreeSet<(String, String, String)>,
}

impl Decided {
    /// Read sealed decisions in log order. The same decisions always give the same state.
    pub fn fold<'a>(reasons: &Reasons, decisions: impl IntoIterator<Item = &'a Decision>) -> Self {
        let mut out = Self::default();
        for decision in decisions {
            let p = &decision.proposal;
            let key = (p.kind.clone(), p.subject.clone(), p.proposed.clone());
            let effects = match &decision.answer {
                Answer::No { reason, .. } | Answer::Instead { reason, .. } => reasons
                    .effects(&p.kind, reason)
                    .cloned()
                    .unwrap_or_default(),
                Answer::Yes | Answer::NotSure { .. } => BTreeSet::new(),
            };
            if !p.rule.is_empty() {
                let trust = out.trust.entry(p.rule.clone()).or_default();
                match decision.answer {
                    Answer::Yes => trust.kept = trust.kept.saturating_add(1),
                    _ if effects.contains(&Effect::LowerTrust) => {
                        trust.wrong = trust.wrong.saturating_add(1);
                    }
                    _ => {}
                }
            }
            if effects.contains(&Effect::NeverAgain) {
                out.never.insert(key.clone());
            } else {
                out.never.remove(&key);
            }
            out.latest.insert(key, decision.clone());
        }
        out
    }

    /// The latest answer to a proposal, if any.
    pub fn answer(&self, proposal: &Proposal) -> Option<&Decision> {
        self.latest.get(&(
            proposal.kind.clone(),
            proposal.subject.clone(),
            proposal.proposed.clone(),
        ))
    }

    /// Whether this proposal is not to be made again.
    pub fn never_again(&self, proposal: &Proposal) -> bool {
        self.never.contains(&(
            proposal.kind.clone(),
            proposal.subject.clone(),
            proposal.proposed.clone(),
        ))
    }

    /// How much a rule's proposals are kept.
    pub fn trust(&self, rule: &str) -> Trust {
        self.trust.get(rule).copied().unwrap_or_default()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
