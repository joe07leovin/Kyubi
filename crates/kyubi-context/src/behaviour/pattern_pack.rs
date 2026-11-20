//! The pattern pack: shapes, thresholds, rungs, event orders, group rules, evidence kinds and
//! every word a person reads. Bounded TOML, selected explicitly; no selection means no rules.
use crate::naming_pack::Selection;
use serde::Deserialize;
use std::{collections::BTreeMap, num::NonZeroUsize};

/// One test of a measured number; both bounds are inclusive and an absent number fails.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Condition {
    /// Name of the number, as the read side publishes it.
    pub number: String,
    /// Smallest value that passes.
    pub min: Option<f64>,
    /// Largest value that passes.
    pub max: Option<f64>,
}

/// What a matching rule says about one cell value: weight for and against.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Support {
    /// Schema column the value belongs to.
    pub field: String,
    /// The value supported or opposed.
    pub value: String,
    /// Weight for the value.
    pub yes: f64,
    /// Weight against the value.
    pub no: f64,
}

/// A value pattern: when every condition holds, the supports apply.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shape {
    /// Stable rule identity.
    pub id: String,
    /// The reason a person reads.
    pub why: String,
    /// All must hold.
    pub when: Vec<Condition>,
    /// What the shape speaks for or against.
    pub supports: Vec<Support>,
    /// Behaviour cannot answer for a tag of this shape; the answer is unknown with `why`.
    pub stops: bool,
    /// What a person could do so behaviour can answer; shown with a stopped answer.
    pub ask: String,
}

/// Which tags get the costlier analysis rungs.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rung {
    /// Stable rule identity.
    pub id: String,
    /// All must hold on the floor numbers.
    pub when: Vec<Condition>,
    /// Frequencies to follow, in hertz.
    pub track_hz: Vec<f64>,
    /// Also run the full sweep.
    pub sweep: bool,
}

/// The value range a cell value normally lives in.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Range {
    /// Schema column.
    pub field: String,
    /// The value the range belongs to.
    pub value: String,
    /// Lowest normal reading.
    pub min: f64,
    /// Highest normal reading.
    pub max: f64,
}

/// One step of an event order: a tag whose leading candidate is this value shifts next.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Step {
    /// Schema column of the candidate.
    pub field: String,
    /// Candidate value of the tag that shifts at this step.
    pub value: String,
    /// Longest wait after the step before, in milliseconds.
    pub within_ms: i64,
}

/// A known order in which the tags of one machine react.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EventOrder {
    /// Stable rule identity.
    pub id: String,
    /// The reason a person reads; `{order}` lists the tags in the order seen.
    pub why: String,
    /// Steps in order; at least two.
    pub steps: Vec<Step>,
    /// What a completed order says about every tag that took part.
    pub supports: Vec<Support>,
    /// Extra weight for each tag's own step value.
    pub step_yes: f64,
}

/// What a tag takes from confirmed tags it moves with.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GroupRule {
    /// Stable rule identity.
    pub id: String,
    /// The reason a person reads; `{other}` names the tag it moves with.
    pub why: String,
    /// Columns copied from the confirmed tag as supported values.
    pub inherits: Vec<String>,
    /// Weight for each inherited value.
    pub yes: f64,
}

/// One way a name can be confirmed. The pack lists them strongest first.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EvidenceKind {
    /// Stable identity stored with a confirmation.
    pub id: String,
    /// What a person reads.
    pub label: String,
    /// A shift must have been seen on the tag after the person was asked; checked by the host.
    pub needs_shift: bool,
}

/// Numbers that tune the mechanisms. Zero switches a mechanism off.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Thresholds {
    /// Readings before a tag's shape is judged and its rung assigned.
    pub warmup_samples: u64,
    /// Shift detector slack, in standard deviations.
    pub shift_slack: f64,
    /// Shift detector limit, in standard deviations; zero detects nothing.
    pub shift_limit: f64,
    /// A tag whose changes go one way at least this often is watched for shifts of its pace
    /// (how fast it counts) instead of its level; zero watches every tag by its level.
    pub one_way_share: f64,
    /// Two shifts this close, in milliseconds, count as moving together.
    pub together_ms: i64,
    /// Share of shifts that must coincide for "moves with".
    pub moves_with: f64,
    /// Largest candidate group compared; a larger one is not compared at all.
    pub group_max: usize,
    /// Relative tolerance for "the same" and for a unit ratio.
    pub tolerance: f64,
    /// Lowest share at which a value is proposed.
    pub propose_at: f64,
    /// Share from which a proposal counts as sure.
    pub high_at: f64,
    /// Two values closer than this, both proposable, are a conflict.
    pub conflict_margin: f64,
    /// Weight against a value whose normal range the readings leave.
    pub out_of_range_no: f64,
    /// Relative change of a confirmed tag's numbers that asks for a new confirmation.
    pub drift: f64,
}

/// Words for the answers behaviour cannot give by rule. Placeholders are filled by the engine.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wording {
    /// No rule matched.
    pub no_clue: String,
    /// Clues disagree; `{field}`, `{a}` and `{b}`.
    pub conflict: String,
    /// The readings are outside every normal range of the pack.
    pub out_of_range: String,
    /// The clues are too weak to propose anything.
    pub weak: String,
    /// Two tags behave the same; `{other}`.
    pub identical: String,
    /// A steady ratio suggests another unit; `{other}`, `{unit}` and `{other_unit}`.
    pub unit_question: String,
    /// A confirmed tag no longer behaves as when confirmed; `{number}`.
    pub drift: String,
    /// Work was done on the machine since the confirmation.
    pub maintenance: String,
}

/// A pattern pack as written.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pack {
    /// Stable identifier, independent of filename.
    pub id: String,
    /// Tuning numbers.
    pub thresholds: Thresholds,
    /// Expression whose first capture is a tag's address block.
    pub address_block: String,
    /// Expression whose first capture is a tag's name stem.
    pub name_stem: String,
    /// Proposed name; `{column}` is replaced by that cell, empty parts are dropped.
    pub name: String,
    /// Numbers compared for "the same" and for drift.
    pub compare: Vec<String>,
    /// Number holding a tag's spread, for the unit ratio.
    pub spread: String,
    /// Number holding a tag's lowest reading, for the normal ranges.
    pub low: String,
    /// Number holding a tag's highest reading, for the normal ranges.
    pub high: String,
    /// Column holding the measure, for the unit ratio.
    pub unit_field: String,
    /// Value patterns.
    pub shapes: Vec<Shape>,
    /// Rung assignment.
    pub rungs: Vec<Rung>,
    /// Normal ranges.
    pub ranges: Vec<Range>,
    /// Event orders.
    pub events: Vec<EventOrder>,
    /// Group rules.
    pub groups: Vec<GroupRule>,
    /// Evidence kinds, strongest first.
    pub evidence: Vec<EvidenceKind>,
    /// Words.
    pub wording: Wording,
}

/// Validated, captured pattern data. The default holds no rule and answers nothing.
#[derive(Clone, Debug, Default)]
pub struct Patterns {
    pack: Pack,
    block: Option<regex::Regex>,
    stem: Option<regex::Regex>,
}

impl PartialEq for Patterns {
    fn eq(&self, other: &Self) -> bool {
        self.pack == other.pack
    }
}

fn finite(values: &[f64]) -> bool {
    values.iter().all(|v| v.is_finite() && *v >= 0.0)
}

impl Patterns {
    /// The captured rules.
    pub fn data(&self) -> &Pack {
        &self.pack
    }

    /// Whether any rule is loaded.
    pub fn is_empty(&self) -> bool {
        self.pack.id.is_empty()
    }

    /// Discover bounded regular files and select explicitly; later packs add rules and replace
    /// rules, thresholds and words they restate. Unknown identifiers fail closed.
    ///
    /// # Errors
    /// The folder cannot be read within its budget, or a pack is malformed or contradictory.
    pub fn load(selection: &Selection, budget: NonZeroUsize) -> Result<Self, String> {
        if selection.packs.is_empty() {
            return Ok(Self::default());
        }
        let directory = selection
            .directory
            .as_deref()
            .ok_or("pattern packs are selected without a folder")?;
        let mut catalog = BTreeMap::new();
        for text in crate::pack_files::read(directory, budget, "pattern")? {
            let pack: Pack = toml::from_str(&text).map_err(|_| "invalid pattern declaration")?;
            if pack.id.is_empty() || catalog.insert(pack.id.clone(), pack).is_some() {
                return Err("empty or duplicate pattern identifier".into());
            }
        }
        let mut chosen = Vec::new();
        for id in &selection.packs {
            if chosen.iter().any(|p: &Pack| &p.id == id) {
                return Err("duplicate pattern selection".into());
            }
            chosen.push(catalog.get(id).ok_or("unknown pattern pack")?.clone());
        }
        Self::from_packs(chosen)
    }

    /// Merge packs in precedence order and validate the result.
    ///
    /// # Errors
    /// A number is not finite, an expression does not compile, or a rule has no identity.
    pub fn from_packs(packs: Vec<Pack>) -> Result<Self, String> {
        let mut merged = Pack::default();
        for pack in packs {
            if merged.id.is_empty() {
                merged = pack;
                continue;
            }
            fn replace<T: Clone>(old: &mut Vec<T>, new: &[T], id: impl Fn(&T) -> &str) {
                for item in new {
                    match old.iter_mut().find(|o| id(o) == id(item)) {
                        Some(slot) => *slot = item.clone(),
                        None => old.push(item.clone()),
                    }
                }
            }
            replace(&mut merged.shapes, &pack.shapes, |s| &s.id);
            replace(&mut merged.rungs, &pack.rungs, |s| &s.id);
            replace(&mut merged.events, &pack.events, |s| &s.id);
            replace(&mut merged.groups, &pack.groups, |s| &s.id);
            merged.ranges.extend(pack.ranges);
            if !pack.evidence.is_empty() {
                merged.evidence = pack.evidence;
            }
            if pack.thresholds != Thresholds::default() {
                merged.thresholds = pack.thresholds;
            }
            if pack.wording != Wording::default() {
                merged.wording = pack.wording;
            }
            if !pack.compare.is_empty() {
                merged.compare = pack.compare;
            }
            for (old, new) in [
                (&mut merged.address_block, pack.address_block),
                (&mut merged.name_stem, pack.name_stem),
                (&mut merged.name, pack.name),
                (&mut merged.spread, pack.spread),
                (&mut merged.low, pack.low),
                (&mut merged.high, pack.high),
                (&mut merged.unit_field, pack.unit_field),
            ] {
                if !new.is_empty() {
                    *old = new;
                }
            }
        }
        let t = &merged.thresholds;
        let supports = merged
            .shapes
            .iter()
            .flat_map(|s| &s.supports)
            .chain(merged.events.iter().flat_map(|e| &e.supports));
        if !finite(&[
            t.shift_slack,
            t.shift_limit,
            t.moves_with,
            t.tolerance,
            t.propose_at,
            t.high_at,
            t.conflict_margin,
            t.out_of_range_no,
            t.drift,
            t.one_way_share,
        ]) || t.propose_at > 1.0
            || t.one_way_share > 1.0
            || t.high_at > 1.0
            || t.moves_with > 1.0
            || t.together_ms < 0
            || supports
                .clone()
                .any(|s| !finite(&[s.yes, s.no]) || s.field.is_empty() || s.value.is_empty())
            || merged
                .ranges
                .iter()
                .any(|r| !r.min.is_finite() || !r.max.is_finite() || r.min > r.max)
            || merged
                .rungs
                .iter()
                .any(|r| r.track_hz.iter().any(|hz| !hz.is_finite() || *hz <= 0.0))
            || merged
                .events
                .iter()
                .any(|e| e.steps.len() < 2 || !finite(&[e.step_yes]))
            || merged.groups.iter().any(|g| !finite(&[g.yes]))
        {
            return Err("pattern pack numbers must be finite, positive and in range".into());
        }
        let conditions = merged
            .shapes
            .iter()
            .flat_map(|s| &s.when)
            .chain(merged.rungs.iter().flat_map(|r| &r.when));
        if conditions.clone().any(|c| {
            c.number.is_empty()
                || c.min.is_some_and(|v| !v.is_finite())
                || c.max.is_some_and(|v| !v.is_finite())
        }) || merged.shapes.iter().any(|s| s.id.is_empty())
            || merged.rungs.iter().any(|s| s.id.is_empty())
            || merged.events.iter().any(|s| s.id.is_empty())
            || merged.groups.iter().any(|s| s.id.is_empty())
            || merged.evidence.iter().any(|s| s.id.is_empty())
        {
            return Err("pattern pack rules need an identity and finite bounds".into());
        }
        let compile = |text: &str| {
            if text.is_empty() {
                return Ok(None);
            }
            regex::RegexBuilder::new(text)
                .size_limit(1 << 16)
                .build()
                .map(Some)
                .map_err(|_| "invalid pattern pack expression".to_owned())
        };
        Ok(Self {
            block: compile(&merged.address_block)?,
            stem: compile(&merged.name_stem)?,
            pack: merged,
        })
    }

    /// Candidate group of a tag: same device, same address block, same name stem. Tags are
    /// compared only inside one group. Empty when the pack cuts neither block nor stem.
    pub fn group_key(&self, device: &str, address: &str, name: &str) -> String {
        let cut = |re: &Option<regex::Regex>, text: &str| {
            re.as_ref()
                .and_then(|re| re.captures(text))
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().to_owned())
        };
        match (cut(&self.block, address), cut(&self.stem, name)) {
            (None, None) => String::new(),
            (block, stem) => format!(
                "{device}\u{1f}{}\u{1f}{}",
                block.unwrap_or_default(),
                stem.unwrap_or_default()
            ),
        }
    }

    /// Whether every condition holds on the numbers.
    pub fn holds(when: &[Condition], observed: &super::Observed) -> bool {
        when.iter().all(|c| {
            observed.number(&c.number).is_some_and(|v| {
                c.min.is_none_or(|min| v >= min) && c.max.is_none_or(|max| v <= max)
            })
        })
    }

    /// Frequencies to follow and whether to sweep, from the first rung whose conditions hold.
    pub fn rung(&self, observed: &super::Observed) -> Option<&Rung> {
        self.pack
            .rungs
            .iter()
            .find(|r| Self::holds(&r.when, observed))
    }

    /// Strength of an evidence kind: zero is the strongest; unknown kinds have none.
    pub fn strength(&self, kind: &str) -> Option<usize> {
        self.pack.evidence.iter().position(|e| e.id == kind)
    }
}
