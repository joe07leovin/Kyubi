//! Evidence for the context hub: what a producer (the syntax engine's naming pattern, the maths
//! profiler, the document engine, learning) or a person claims about one subject (a tag or an
//! asset): its placement, type, unit or a relation, with a weight and the reasons. Producers only
//! submit evidence through [`EvidencePort`]; the hub alone folds it into the model's decisions.
//! Sealed as named kinds (`ContextEvidence`, `ContextDecision`), owned here.
use kyubi_core::{DecodeError, Decoder, Encoder};

/// Kind of subject a claim is about; sealed as code 0 tag, 1 asset, 2 link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SubjectKind {
    /// One tag of a source (`device<TAB>address`).
    Tag,
    /// One asset of the model (its path).
    Asset,
    /// A relation between two machines (`first<TAB>second`, each its model path).
    Link,
}

/// The subject of a claim.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Subject {
    /// Tag, asset or link; decides the format of `id`.
    pub kind: SubjectKind,
    /// Tag `device<TAB>address`, asset model path, or link `first<TAB>second`; at most the hub's `text_bytes`.
    pub id: String,
}

/// Kind of claim; sealed as its index in `ClaimKind::ALL`, so that order is part of the record format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClaimKind {
    /// Where it sits in the model (levels joined with `/`).
    Placement,
    /// What it is (a machine type, a measure).
    Type,
    /// Its unit.
    Unit,
    /// A relation to another subject (`<relation>:<other>`).
    Relation,
}

/// Producer of a claim; sealed as its index in `Source::ALL`, so that order is part of the record format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    /// The syntax engine (a naming pattern).
    Syntax,
    /// The maths profiler (how the values behave).
    Maths,
    /// The document engine (drawings, datasheets).
    Documents,
    /// Learning (relations between signals).
    Learning,
    /// A person: always wins.
    Person,
}

impl Source {
    /// Every source, in code order.
    pub const ALL: [Self; 5] = [
        Self::Syntax,
        Self::Maths,
        Self::Documents,
        Self::Learning,
        Self::Person,
    ];
    /// Lower-case key used in hub settings `weights` and the screen API; `parse` reads it back.
    pub fn name(self) -> &'static str {
        match self {
            Self::Syntax => "syntax",
            Self::Maths => "maths",
            Self::Documents => "documents",
            Self::Learning => "learning",
            Self::Person => "person",
        }
    }
    /// The source of a name, if it is one.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

impl ClaimKind {
    /// Every claim kind, in code order.
    pub const ALL: [Self; 4] = [Self::Placement, Self::Type, Self::Unit, Self::Relation];
    /// Lower-case name the screen API shows for the claim; `parse` reads it back.
    pub fn name(self) -> &'static str {
        match self {
            Self::Placement => "placement",
            Self::Type => "type",
            Self::Unit => "unit",
            Self::Relation => "relation",
        }
    }
    /// The claim kind of a name, if it is one.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// One claim about one subject from one source.
#[derive(Debug, Clone, PartialEq)]
pub struct Evidence {
    /// Tag, asset or link the claim is about.
    pub subject: Subject,
    /// Which claim of the subject; the hub decides each subject and claim kind separately.
    pub claim: ClaimKind,
    /// Non-empty plain text in the claim kind's form (`/`-joined placement, type, unit, `<relation>:<other>`).
    pub value: String,
    /// Producer of the claim; `Person` must set `by` and always wins, others are weighed by hub settings.
    pub source: Source,
    /// How strongly (finite, at least 0; a person's weight is not compared).
    pub weight: f64,
    /// Why, in words.
    pub reasons: Vec<String>,
    /// When, ms since the epoch.
    pub at_ms: i64,
    /// The person, for a person's claim.
    pub by: Option<String>,
}

/// Bounds evidence is checked against (the hub's settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// Longest subject id or value, bytes.
    pub text_bytes: usize,
    /// Most reasons.
    pub reasons: usize,
    /// Longest reason, bytes.
    pub reason_bytes: usize,
}

fn plain(text: &str, most: usize) -> bool {
    !text.trim().is_empty()
        && text.len() <= most
        && !text.chars().any(|c| c.is_control() && c != '\t')
}

impl Evidence {
    /// Within `bounds`, plain text, a finite weight of at least 0, a person named when a person
    /// claims it.
    ///
    /// # Errors
    /// What is wrong, in words.
    pub fn check_within(&self, bounds: Bounds) -> Result<(), String> {
        if !plain(&self.subject.id, bounds.text_bytes) || !plain(&self.value, bounds.text_bytes) {
            return Err(format!(
                "subject and value are plain text of at most {} bytes",
                bounds.text_bytes
            ));
        }
        if !self.weight.is_finite() || self.weight < 0.0 {
            return Err("a weight is a finite number of at least 0".into());
        }
        if self.reasons.len() > bounds.reasons
            || self.reasons.iter().any(|r| !plain(r, bounds.reason_bytes))
        {
            return Err(format!(
                "at most {} reasons of at most {} bytes each",
                bounds.reasons, bounds.reason_bytes
            ));
        }
        if (self.source == Source::Person) != self.by.is_some() {
            return Err("a person's claim names the person; no other claim does".into());
        }
        if self
            .by
            .as_deref()
            .is_some_and(|b| !plain(b, bounds.text_bytes))
        {
            return Err("the person's name is plain text".into());
        }
        Ok(())
    }
}

fn unknown(field: &'static str, code: u8) -> DecodeError {
    DecodeError::UnknownCode { field, code }
}

fn subject_kind(code: u8) -> Result<SubjectKind, DecodeError> {
    match code {
        0 => Ok(SubjectKind::Tag),
        1 => Ok(SubjectKind::Asset),
        2 => Ok(SubjectKind::Link),
        _ => Err(unknown("subject kind", code)),
    }
}

fn claim_kind(code: u8) -> Result<ClaimKind, DecodeError> {
    ClaimKind::ALL
        .get(usize::from(code))
        .copied()
        .ok_or_else(|| unknown("claim kind", code))
}

fn source(code: u8) -> Result<Source, DecodeError> {
    Source::ALL
        .get(usize::from(code))
        .copied()
        .ok_or_else(|| unknown("evidence source", code))
}

fn encode_subject(subject: &Subject, enc: &mut Encoder) {
    enc.u8(match subject.kind {
        SubjectKind::Tag => 0,
        SubjectKind::Asset => 1,
        SubjectKind::Link => 2,
    })
    .text(&subject.id);
}

fn decode_subject(dec: &mut Decoder<'_>) -> Result<Subject, DecodeError> {
    Ok(Subject {
        kind: subject_kind(dec.u8()?)?,
        id: dec.text()?.to_owned(),
    })
}

fn code<T: PartialEq>(all: &[T], value: &T) -> u8 {
    u8::try_from(all.iter().position(|x| x == value).unwrap_or(0)).unwrap_or(0)
}

impl kyubi_core::RecordKind for Evidence {
    const NAMES: &'static [&'static str] = &["ContextEvidence"];
    fn name(&self) -> &'static str {
        "ContextEvidence"
    }
    fn encode_body(&self, enc: &mut Encoder) {
        encode_subject(&self.subject, enc);
        enc.u8(code(&ClaimKind::ALL, &self.claim))
            .text(&self.value)
            .u8(code(&Source::ALL, &self.source))
            .u64(self.weight.to_bits())
            .u32(u32::try_from(self.reasons.len()).unwrap_or(u32::MAX));
        for reason in &self.reasons {
            enc.text(reason);
        }
        enc.i64(self.at_ms);
        match &self.by {
            Some(by) => enc.option_tag(true).text(by),
            None => enc.option_tag(false),
        };
    }
    fn decode_body(_: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let subject = decode_subject(dec)?;
        let claim = claim_kind(dec.u8()?)?;
        let value = dec.text()?.to_owned();
        let source = source(dec.u8()?)?;
        let weight = f64::from_bits(dec.u64()?);
        let n = dec.u32()?;
        let mut reasons = Vec::new();
        for _ in 0..n {
            reasons.push(dec.text()?.to_owned());
        }
        let at_ms = dec.i64()?;
        let by = if dec.option_tag()? {
            Some(dec.text()?.to_owned())
        } else {
            None
        };
        Ok(Self {
            subject,
            claim,
            value,
            source,
            weight,
            reasons,
            at_ms,
            by,
        })
    }
    fn check(&self) -> Result<(), String> {
        if self.subject.id.is_empty()
            || self.value.is_empty()
            || !self.weight.is_finite()
            || self.weight < 0.0
        {
            return Err(
                "evidence names its subject and value and has a finite weight of at least 0".into(),
            );
        }
        Ok(())
    }
}

/// How the hub stands on one claim of one subject.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// The evidence agrees well enough.
    Decided,
    /// Two values are too close: a person decides (Decisions).
    Conflict,
    /// A person confirmed it.
    Confirmed,
}

impl Standing {
    /// Lower-case name the screen API shows for the standing.
    pub fn name(self) -> &'static str {
        match self {
            Self::Decided => "decided",
            Self::Conflict => "conflict",
            Self::Confirmed => "confirmed",
        }
    }
}

/// The hub's decision on one claim of one subject, sealed when it changes, with why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    /// Subject the decision is about, the same identity its evidence used.
    pub subject: Subject,
    /// Claim kind decided; one decision stands per subject and claim kind.
    pub claim: ClaimKind,
    /// The value decided (for a conflict, the leading one).
    pub value: String,
    /// Decided by weight, in conflict for a person to settle, or confirmed by a person.
    pub standing: Standing,
    /// Why, in words: which sources said what, with what weight.
    pub why: String,
}

impl kyubi_core::RecordKind for Decision {
    const NAMES: &'static [&'static str] = &["ContextDecision"];
    fn name(&self) -> &'static str {
        "ContextDecision"
    }
    fn encode_body(&self, enc: &mut Encoder) {
        encode_subject(&self.subject, enc);
        enc.u8(code(&ClaimKind::ALL, &self.claim))
            .text(&self.value)
            .u8(match self.standing {
                Standing::Decided => 0,
                Standing::Conflict => 1,
                Standing::Confirmed => 2,
            });
        enc.text(&self.why);
    }
    fn decode_body(_: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let subject = decode_subject(dec)?;
        let claim = claim_kind(dec.u8()?)?;
        let value = dec.text()?.to_owned();
        let standing = match dec.u8()? {
            0 => Standing::Decided,
            1 => Standing::Conflict,
            2 => Standing::Confirmed,
            other => return Err(unknown("standing", other)),
        };
        Ok(Self {
            subject,
            claim,
            value,
            standing,
            why: dec.text()?.to_owned(),
        })
    }
    fn check(&self) -> Result<(), String> {
        if self.subject.id.is_empty() || self.value.is_empty() {
            return Err("a decision names its subject and value".into());
        }
        Ok(())
    }
}

/// Where producers submit evidence; the composition root wires each producer to the hub
/// through an adapter (producers never call the hub or each other).
pub trait EvidencePort: Send + Sync {
    /// Submit one claim.
    ///
    /// # Errors
    /// The hub refused it, with the reason.
    fn submit(&self, evidence: Evidence) -> Result<(), String>;
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a test fails loudly")]
    use super::*;
    use kyubi_core::Record;

    #[test]
    fn evidence_and_decisions_seal_and_read_back() {
        let evidence = Evidence {
            subject: Subject {
                kind: SubjectKind::Tag,
                id: "plc\tDB10.0".into(),
            },
            claim: ClaimKind::Placement,
            value: "Dublin/Packing 2/Pump 101/speed".into(),
            source: Source::Person,
            weight: 1.0,
            reasons: vec!["placed on Site › Tags".into()],
            at_ms: 5,
            by: Some("engineer".into()),
        };
        let back: Evidence = Record::of(&evidence).unwrap().open().unwrap().unwrap();
        assert_eq!(back, evidence);
        let decision = Decision {
            subject: evidence.subject.clone(),
            claim: ClaimKind::Unit,
            value: "rpm".into(),
            standing: Standing::Conflict,
            why: "w".into(),
        };
        let back: Decision = Record::of(&decision).unwrap().open().unwrap().unwrap();
        assert_eq!(back, decision);
        let bounds = Bounds {
            text_bytes: 64,
            reasons: 2,
            reason_bytes: 32,
        };
        assert!(evidence.check_within(bounds).is_ok());
        assert!(
            Evidence {
                weight: f64::NAN,
                ..evidence.clone()
            }
            .check_within(bounds)
            .is_err()
        );
        assert!(
            Evidence {
                reasons: vec!["x".repeat(33)],
                ..evidence.clone()
            }
            .check_within(bounds)
            .is_err()
        );
        assert!(
            Evidence {
                by: None,
                ..evidence.clone()
            }
            .check_within(bounds)
            .is_err()
        );
        assert!(
            Record::of(&Evidence {
                weight: f64::INFINITY,
                ..evidence
            })
            .is_err()
        );
    }
}
