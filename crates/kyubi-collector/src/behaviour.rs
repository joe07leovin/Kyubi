//! Naming from behaviour at the composition root: the profiler is fed by the same log follower
//! that keeps the latest readings, the packs are read from the folders the settings name, and
//! a mapping row becomes a proposal or an honest unknown for the page and the command line.
use anyhow::Context as _;
use kyubi_context::{
    behaviour::{
        Observed,
        name_state::{self, Change, Minimum, Name, NameState},
        pattern_pack::Patterns,
        unit_pack::Units,
        weigh::{Answer, Proposal, Trust, Unknown, prior},
    },
    mapping_evidence::EvidenceWeights,
    mapping_rules::{MappingStatus, RawMappingRow},
    naming_pack::Selection,
};
use kyubi_core::Envelope;
use kyubi_profiler::{Profiler, propose};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::SystemTime,
};

/// Extra mapping cells that carry a name's state with the row, so the stored mapping a sealed
/// mapping change points at holds each confirmation with its evidence kind.
pub mod cell {
    /// The name's state (unconfirmed, confirmed, waiting for a new look).
    pub const STATE: &str = "name_state";
    /// The kind of evidence the confirmation rests on.
    pub const EVIDENCE: &str = "name_evidence";
    /// Why the name was sent back or rejected, in words.
    pub const REASON: &str = "name_reason";
    /// The behaviour baseline kept at confirmation, for drift checks.
    pub const BASELINE: &str = "name_baseline";
    /// The pack rules that supported the name.
    pub const RULES: &str = "name_rules";
}

/// `naming-evidence.toml` as written.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    profiler: kyubi_profiler::Settings,
    #[serde(default)]
    minimum_evidence: Minimum,
    #[serde(default)]
    patterns: Selection,
    #[serde(default)]
    units: Selection,
    #[serde(default)]
    confirm: Confirm,
}

/// How the Tag names screen groups proposals (`[confirm]`).
#[derive(serde::Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
struct Confirm {
    /// The evidence kind a placing by the naming pattern a person confirmed carries when the
    /// person names none (Site › Tags, Place); from the pattern packs' list. Absent: the
    /// shipped file's.
    #[serde(default)]
    placing: Option<String>,
    /// A proposal's share of the evidence at or above this is Sure (Accept all); absent: the
    /// pattern pack's high mark.
    #[serde(default)]
    sure_at: Option<f64>,
    /// Tags in one sealed part; absent: the shipped file's.
    #[serde(default)]
    tags_per_part: Option<usize>,
    /// Parts of one confirmation; absent: the shipped file's.
    #[serde(default)]
    max_parts: Option<usize>,
    /// Longest device, address or label; absent: the shipped file's.
    #[serde(default)]
    text_bytes: Option<usize>,
}

/// The shipped naming-evidence file: the defaults of what a site's file leaves out.
const SHIPPED: &str = include_str!("../../../config/naming-evidence.toml");

type Signature = Vec<(PathBuf, Option<SystemTime>, u64)>;

struct State {
    profiler: Profiler,
    patterns: Arc<Patterns>,
    units: Units,
    signature: Signature,
    /// Counts up at every pack swap, so derived data is rebuilt.
    generation: u64,
    told_full: bool,
    told_broken: bool,
}

/// What the schema calls the cells behaviour speaks about; empty with no naming pack.
#[derive(Debug, Clone, Default)]
pub struct Columns {
    /// The machine.
    pub object: String,
    /// The machine type.
    pub class: String,
    /// The measure.
    pub property: String,
}

/// One row's answer, ready for a view or an edit.
pub struct Tagged {
    /// The weighed answer.
    pub proposal: Proposal,
    /// Proposed cells that do not contradict what the row already holds.
    pub cells: BTreeMap<String, String>,
    /// A row guess and a behaviour proposal disagree: `(column, row's value, proposed)`.
    pub clash: Option<(String, String, String)>,
    /// The name's state, with live doubts applied.
    pub name: Name,
    /// When the tag last shifted.
    pub shifted_at_ms: Option<i64>,
    /// The measurements, for a confirmation's baseline.
    pub observed: Option<Observed>,
}

/// The profiler, its packs and settings for one configuration.
pub struct Behaviour {
    patterns: Selection,
    units: Selection,
    confirm: Confirm,
    minimum: Minimum,
    budget: std::num::NonZeroUsize,
    state: Mutex<State>,
}

fn resolve(base: &Path, selection: &Selection) -> Selection {
    Selection {
        directory: selection.directory.as_ref().map(|d| {
            if d.is_absolute() {
                d.clone()
            } else {
                base.join(d)
            }
        }),
        packs: selection.packs.clone(),
    }
}

fn signature(selections: [&Selection; 2]) -> Signature {
    let mut out = Signature::new();
    for selection in selections {
        let Some(directory) = selection
            .directory
            .as_ref()
            .filter(|_| !selection.packs.is_empty())
        else {
            continue;
        };
        if let Ok(entries) = std::fs::read_dir(directory) {
            for entry in entries.flatten() {
                let meta = entry.metadata().ok();
                out.push((
                    entry.path(),
                    meta.as_ref().and_then(|m| m.modified().ok()),
                    meta.map_or(0, |m| m.len()),
                ));
            }
        }
    }
    out.sort();
    out
}

/// The name state a row carries. A row confirmed before these cells existed is confirmed.
pub fn stored(row: &RawMappingRow) -> Name {
    let confirmed = MappingStatus::parse(&row.status) == Some(MappingStatus::Confirmed);
    let state = match NameState::parse(row.cell(cell::STATE)) {
        NameState::Unknown | NameState::Proposed if confirmed => NameState::Confirmed,
        NameState::Confirmed if !confirmed => NameState::Unknown,
        other => other,
    };
    Name {
        state,
        evidence: row.cell(cell::EVIDENCE).to_owned(),
        reason: row.cell(cell::REASON).to_owned(),
        baseline: serde_json::from_str(row.cell(cell::BASELINE)).unwrap_or_default(),
    }
}

fn store(row: &mut RawMappingRow, name: &Name, rules: Option<&[String]>) {
    // A plain Yes with nothing to record stays exactly what a workbook Yes is.
    if name.state == NameState::Confirmed
        && name.evidence.is_empty()
        && name.baseline.is_empty()
        && rules.is_none_or(<[String]>::is_empty)
        && row.cell(cell::STATE).is_empty()
    {
        return;
    }
    row.set_extra(cell::STATE, name.state.code().to_owned());
    row.set_extra(cell::EVIDENCE, name.evidence.clone());
    row.set_extra(cell::REASON, name.reason.clone());
    row.set_extra(
        cell::BASELINE,
        if name.baseline.is_empty() {
            String::new()
        } else {
            serde_json::to_string(&name.baseline).unwrap_or_default()
        },
    );
    if let Some(rules) = rules {
        row.set_extra(cell::RULES, rules.join(" "));
    }
}

/// Whether a confirmed row waits for a new look.
pub fn doubted(row: &RawMappingRow) -> bool {
    NameState::parse(row.cell(cell::STATE)) == NameState::ToReconfirm
}

impl Behaviour {
    /// `naming-evidence.toml` beside the configuration, else the shipped one (which selects
    /// no pack: behaviour then answers unknown for every tag).
    ///
    /// # Errors
    /// The file or a selected pack is not valid.
    pub fn load(config: &Path) -> anyhow::Result<Arc<Self>> {
        let base = config
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .to_owned();
        let path = base.join("naming-evidence.toml");
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => SHIPPED.to_owned(),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        let file: File =
            toml::from_str(&text).with_context(|| format!("{} is not valid", path.display()))?;
        let budget = crate::settings::bootstrap().runtime.runtime_input_max_bytes;
        let (pattern_selection, unit_selection) =
            (resolve(&base, &file.patterns), resolve(&base, &file.units));
        let patterns = Arc::new(
            Patterns::load(&pattern_selection, budget)
                .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?,
        );
        let units = Units::load(&unit_selection, budget)
            .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
        for kind in std::iter::once(&file.minimum_evidence.any)
            .chain(file.minimum_evidence.by_type.values())
            .filter(|k| !k.is_empty())
        {
            anyhow::ensure!(
                patterns.is_empty() || patterns.strength(kind).is_some(),
                "{}: minimum evidence `{kind}` is not an evidence kind of the pattern packs",
                path.display()
            );
        }
        let mut file = file;
        let shipped: File = toml::from_str(SHIPPED).context("the shipped naming-evidence.toml")?;
        let c = &mut file.confirm;
        c.placing = c.placing.take().or(shipped.confirm.placing);
        if let Some(kind) = c.placing.as_deref().filter(|k| !k.is_empty()) {
            anyhow::ensure!(
                patterns.is_empty() || patterns.strength(kind).is_some(),
                "{}: [confirm] placing `{kind}` is not an evidence kind of the pattern packs",
                path.display()
            );
        }
        c.tags_per_part = c.tags_per_part.or(shipped.confirm.tags_per_part);
        c.max_parts = c.max_parts.or(shipped.confirm.max_parts);
        c.text_bytes = c.text_bytes.or(shipped.confirm.text_bytes);
        anyhow::ensure!(
            [c.tags_per_part, c.max_parts, c.text_bytes]
                .iter()
                .all(|v| v.is_some_and(|v| v > 0)),
            "{}: [confirm] tags_per_part, max_parts and text_bytes are whole numbers above 0",
            path.display()
        );
        if let Some(at) = file.confirm.sure_at {
            anyhow::ensure!(
                at > 0.0 && at <= 1.0,
                "{}: [confirm] sure_at is a share of the evidence, above 0 and at most 1",
                path.display()
            );
        }
        let profiler = Profiler::new(file.profiler, patterns.clone())
            .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
        Ok(Arc::new(Self {
            state: Mutex::new(State {
                profiler,
                signature: signature([&pattern_selection, &unit_selection]),
                patterns,
                units,
                generation: 0,
                told_full: false,
                told_broken: false,
            }),
            patterns: pattern_selection,
            units: unit_selection,
            confirm: file.confirm,
            minimum: file.minimum_evidence,
            budget,
        }))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Profile sealed records, in seal order. A full budget is said once, not per reading.
    pub fn feed<'a>(&self, envelopes: impl IntoIterator<Item = &'a Envelope>) {
        let mut state = self.state();
        for envelope in envelopes {
            kyubi_profiler::read::feed(&mut state.profiler, envelope);
        }
        let health = state.profiler.health();
        if !state.told_full && (health.not_profiled > 0 || health.rungs_refused > 0) {
            state.told_full = true;
            tracing::warn!(
                tags = health.tags,
                bytes = health.bytes,
                "the value profiler's memory budget is full; further tags are read and sealed \
                 as always but not profiled (naming-evidence.toml, memory_bytes)"
            );
        }
    }

    /// Swap in changed packs without a restart. A pack that does not load is said once and the
    /// packs in use stay.
    pub fn refresh(&self) {
        let now = signature([&self.patterns, &self.units]);
        let mut state = self.state();
        if now == state.signature {
            return;
        }
        state.signature = now;
        let loaded = Patterns::load(&self.patterns, self.budget)
            .and_then(|p| Ok((p, Units::load(&self.units, self.budget)?)));
        match loaded {
            Ok((patterns, units)) => {
                let patterns = Arc::new(patterns);
                state.profiler.swap(patterns.clone());
                (state.patterns, state.units) = (patterns, units);
                state.generation += 1;
                state.told_broken = false;
                tracing::info!("pattern and unit packs changed; now in use");
            }
            Err(error) => {
                if !state.told_broken {
                    tracing::warn!("changed pattern or unit packs were not taken: {error}");
                }
                state.told_broken = true;
            }
        }
    }

    /// The evidence kinds of the packs in use, strongest first.
    pub fn evidence(&self) -> Vec<kyubi_engine_api::EvidenceView> {
        self.state()
            .patterns
            .data()
            .evidence
            .iter()
            .map(|e| kyubi_engine_api::EvidenceView {
                id: e.id.clone(),
                label: e.label.clone(),
                needs_shift: e.needs_shift,
            })
            .collect()
    }

    /// The pack's words for work done on a machine.
    pub fn maintenance(&self) -> String {
        self.state().patterns.data().wording.maintenance.clone()
    }

    /// Counts up at every pack swap.
    pub fn generation(&self) -> u64 {
        self.state().generation
    }

    /// Answers for the rows at `wanted`, in order. Each is weighed together with the rows of
    /// its candidate group and with nothing else.
    pub fn tagged(
        &self,
        rows: &[RawMappingRow],
        wanted: &[usize],
        columns: &Columns,
        weights: &EvidenceWeights,
        now_ms: i64,
    ) -> Vec<Tagged> {
        let state = self.state();
        let patterns = &state.patterns;
        let pack = patterns.data();
        // Cells behaviour may speak about or lean on; a person's cells are known, a pre-fill
        // guess is not.
        let mut fields: BTreeSet<&str> = [&columns.object, &columns.class, &columns.property]
            .into_iter()
            .chain(
                pack.shapes
                    .iter()
                    .flat_map(|s| &s.supports)
                    .map(|s| &s.field),
            )
            .chain(
                pack.events
                    .iter()
                    .flat_map(|e| &e.supports)
                    .map(|s| &s.field),
            )
            .chain(pack.events.iter().flat_map(|e| &e.steps).map(|s| &s.field))
            .chain(pack.groups.iter().flat_map(|g| &g.inherits))
            .chain([&pack.unit_field])
            .map(String::as_str)
            .collect();
        fields.remove("");
        let tag = |row: &RawMappingRow| propose::Tag {
            device: row.device.clone(),
            address: row.address.clone(),
            name: row.source_name().to_owned(),
            known: fields
                .iter()
                .filter(|f| !row.cell(f).is_empty() && !row.is_guess(f))
                .map(|f| ((*f).to_owned(), row.cell(f).to_owned()))
                .collect(),
        };
        let key =
            |row: &RawMappingRow| patterns.group_key(&row.device, &row.address, row.source_name());
        // The wanted rows and, for each, the other rows of its group: never all against all.
        let mut picked: Vec<usize> = wanted.to_vec();
        let groups: BTreeSet<String> = wanted
            .iter()
            .map(|&i| key(&rows[i]))
            .filter(|k| !k.is_empty())
            .collect();
        if !groups.is_empty() {
            let mut mates: HashMap<String, Vec<usize>> = HashMap::new();
            for (i, row) in rows.iter().enumerate() {
                let k = key(row);
                if groups.contains(&k) {
                    mates.entry(k).or_default().push(i);
                }
            }
            let asked: BTreeSet<usize> = wanted.iter().copied().collect();
            for members in mates
                .values()
                .filter(|m| m.len() <= pack.thresholds.group_max)
            {
                picked.extend(members.iter().filter(|i| !asked.contains(i)));
            }
        }
        let tags: Vec<propose::Tag> = picked.iter().map(|&i| tag(&rows[i])).collect();
        let prior = prior(weights, &columns.class, &columns.property);
        let trust = trust(rows);
        let proposals = propose::propose(
            &state.profiler,
            patterns,
            &state.units,
            &tags,
            &prior,
            &trust,
            now_ms,
        );
        proposals
            .into_iter()
            .zip(&picked)
            .take(wanted.len())
            .map(|(proposal, &i)| {
                let row = &rows[i];
                let observed = state.profiler.observed(&row.device, &row.address, now_ms);
                let mut cells = BTreeMap::new();
                let mut clash = None;
                if let Answer::Proposed {
                    cells: proposed, ..
                } = &proposal.answer
                {
                    for (column, value) in proposed {
                        let held = row.cell(column);
                        if held.is_empty() {
                            cells.insert(column.clone(), value.clone());
                        } else if !held.eq_ignore_ascii_case(value) && clash.is_none() {
                            clash = Some((column.clone(), held.to_owned(), value.clone()));
                        }
                    }
                }
                let mut name = stored(row);
                // Live doubts: a confirmed name whose tag drifted, or that has a unit question.
                let doubt = observed
                    .as_ref()
                    .and_then(|o| name_state::drifted(patterns, &name, o))
                    .or_else(|| proposal.questions.first().cloned());
                if let Some(reason) = doubt
                    && let Ok(next) = name_state::step(
                        &name,
                        Change::Doubt { reason: &reason },
                        patterns,
                        &self.minimum,
                    )
                {
                    name = next;
                }
                if !matches!(
                    name.state,
                    NameState::Confirmed | NameState::ToReconfirm | NameState::Rejected
                ) {
                    name.state =
                        if (!cells.is_empty() && clash.is_none()) || !row.guessed.is_empty() {
                            NameState::Proposed
                        } else {
                            NameState::Unknown
                        };
                }
                Tagged {
                    shifted_at_ms: observed
                        .as_ref()
                        .and_then(|o| o.onsets.last())
                        .map(|o| o.at_ms),
                    proposal,
                    cells,
                    clash,
                    name,
                    observed,
                }
            })
            .collect()
    }

    /// Confirm a row as a person asked: take the proposed cells it saw, check the evidence
    /// kind against the packs and the machine type's minimum, and store the name's state with
    /// the row.
    ///
    /// # Errors
    /// The evidence kind is unknown or too weak, or it needs a shift that was not seen after
    /// the person was asked.
    pub fn confirm(
        &self,
        row: &mut RawMappingRow,
        tagged: &Tagged,
        take_proposal: bool,
        evidence: &str,
        asked_at_ms: Option<i64>,
        columns: &Columns,
    ) -> Result<(), kyubi_engine_api::Error> {
        use kyubi_engine_api::Error;
        let state = self.state();
        let patterns = &state.patterns;
        if patterns
            .data()
            .evidence
            .iter()
            .any(|e| e.id == evidence && e.needs_shift)
            && !asked_at_ms.is_some_and(|asked| {
                state
                    .profiler
                    .shifted_since(&row.device, &row.address, asked)
                    .is_some()
            })
        {
            return Err(kyubi_engine_api::Reason::EvidenceNotSeen.into());
        }
        if take_proposal {
            if tagged.clash.is_some() {
                return Err(kyubi_engine_api::Reason::ProposalClash.into());
            }
            for (column, value) in &tagged.cells {
                row.set_cell(column, value.clone());
                row.record_guess(column);
            }
        }
        let machine_type = row.cell(&columns.class).trim().to_lowercase();
        let name = name_state::step(
            &stored(row),
            Change::Confirm {
                evidence,
                machine_type: &machine_type,
                baseline: tagged
                    .observed
                    .as_ref()
                    .map(|o| name_state::baseline(patterns, o))
                    .unwrap_or_default(),
            },
            patterns,
            &self.minimum,
        )
        .map_err(refused)?;
        store(
            row,
            &name,
            take_proposal.then_some(tagged.proposal.rules.as_slice()),
        );
        row.status = MappingStatus::Confirmed.as_str().to_owned();
        Ok(())
    }

    /// Turn a proposal down, keeping the reason with the row.
    ///
    /// # Errors
    /// The reason is empty or the name is confirmed.
    pub fn reject(
        &self,
        row: &mut RawMappingRow,
        reason: &str,
    ) -> Result<(), kyubi_engine_api::Error> {
        let state = self.state();
        let name = name_state::step(
            &stored(row),
            Change::Reject { reason },
            &state.patterns,
            &self.minimum,
        )
        .map_err(refused)?;
        store(row, &name, None);
        Ok(())
    }

    /// Work was done on the row's machine: a confirmed name waits for a new look.
    pub fn doubt(&self, row: &mut RawMappingRow, reason: &str) {
        let state = self.state();
        if let Ok(name) = name_state::step(
            &stored(row),
            Change::Doubt { reason },
            &state.patterns,
            &self.minimum,
        ) {
            store(row, &name, None);
        }
    }
}

/// How often people kept or corrected what each rule proposed, from the confirmed rows: a
/// proposed cell that still holds its recorded guess was kept, a changed one was corrected.
fn trust(rows: &[RawMappingRow]) -> Trust {
    let mut trust = Trust::new();
    for row in rows {
        let rules = row.cell(cell::RULES);
        if rules.is_empty() || MappingStatus::parse(&row.status) != Some(MappingStatus::Confirmed) {
            continue;
        }
        let guessed: Vec<&str> = row
            .guessed
            .split(';')
            .filter_map(|pair| pair.split_once('=').map(|(column, _)| column))
            .collect();
        let kept = !guessed.is_empty() && guessed.iter().all(|column| row.is_guess(column));
        for rule in rules.split(' ').filter(|r| !r.is_empty()) {
            let entry = trust.entry(rule.to_owned()).or_insert((0, 0));
            if kept {
                entry.0 += 1;
            } else {
                entry.1 += 1;
            }
        }
    }
    trust
}

/// The words and code a view shows for one row.
pub struct Shown {
    /// Confidence word.
    pub confidence: String,
    /// Why, in words.
    pub reason: String,
    /// Unknown code, or empty.
    pub unknown: String,
}

/// Put the row's own pre-fill and the behaviour answer into one plain statement. A name guess
/// and a behaviour proposal that disagree are a conflict, never a silent winner.
pub fn shown(row: &RawMappingRow, tagged: &Tagged, patterns_conflict: &str) -> Shown {
    let join = |a: &str, b: &str| {
        [a, b]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ")
    };
    if matches!(
        tagged.name.state,
        NameState::ToReconfirm | NameState::Rejected
    ) {
        return Shown {
            confidence: row.confidence.clone(),
            reason: tagged.name.reason.clone(),
            unknown: String::new(),
        };
    }
    if let Some((column, held, proposed)) = &tagged.clash {
        return Shown {
            confidence: kyubi_context::mapping_confidence::Confidence::Low
                .as_str()
                .into(),
            reason: patterns_conflict
                .replace("{field}", column)
                .replace("{a}", held)
                .replace("{b}", proposed),
            unknown: Unknown::Conflict.code().into(),
        };
    }
    match &tagged.proposal.answer {
        Answer::Proposed { confidence, .. } if !tagged.cells.is_empty() => Shown {
            confidence: confidence.as_str().into(),
            reason: join(&tagged.proposal.why, &row.confidence_reason),
            unknown: String::new(),
        },
        Answer::Proposed { .. } => Shown {
            confidence: row.confidence.clone(),
            reason: join(&row.confidence_reason, &tagged.proposal.why),
            unknown: String::new(),
        },
        // The pre-fill's own proposal stands; behaviour only adds what it could not tell.
        Answer::Unknown(kind) if !row.guessed.is_empty() => Shown {
            confidence: row.confidence.clone(),
            reason: match kind {
                Unknown::NoClue | Unknown::Weak => row.confidence_reason.clone(),
                _ => join(&row.confidence_reason, &tagged.proposal.why),
            },
            unknown: String::new(),
        },
        Answer::Unknown(kind) => Shown {
            confidence: kyubi_context::mapping_confidence::Confidence::Low
                .as_str()
                .into(),
            reason: join(&tagged.proposal.why, ""),
            unknown: kind.code().into(),
        },
    }
}

impl Behaviour {
    /// How one confirmation is sealed (`[confirm]` tags_per_part, max_parts, text_bytes).
    pub fn part_limits(&self) -> kyubi_context::names_confirmed::PartLimits {
        let c = &self.confirm;
        kyubi_context::names_confirmed::PartLimits {
            tags_per_part: c.tags_per_part.unwrap_or(1),
            max_parts: c.max_parts.unwrap_or(1),
            text_bytes: c.text_bytes.unwrap_or(1),
        }
    }

    /// The evidence a placing carries when the person names none: `evidence` itself when given,
    /// else the site's `[confirm] placing` when the loaded packs know it, else none.
    pub fn placing_evidence<'a>(&'a self, evidence: &'a str) -> &'a str {
        if !evidence.is_empty() {
            return evidence;
        }
        match self.confirm.placing.as_deref() {
            Some(kind) if self.state().patterns.strength(kind).is_some() => kind,
            _ => "",
        }
    }

    /// The share of the evidence at or above which a proposal is Sure: the site's `[confirm]
    /// sure_at`, else the pattern pack's high mark.
    pub fn sure_at(&self) -> f64 {
        self.confirm.sure_at.unwrap_or_else(|| {
            self.state
                .lock()
                .map(|s| s.patterns.data().thresholds.high_at)
                .unwrap_or(1.0)
        })
    }

    /// The pack's words for clues that disagree.
    pub fn conflict_words(&self) -> String {
        self.state().patterns.data().wording.conflict.clone()
    }
}

/// The schema's cell names and the engine's weights for a mapping, as the views use them.
pub fn context(
    channels: &crate::channels::Channels,
    schema: &kyubi_context::mapping_schema::MappingSchema,
    rows: &[RawMappingRow],
) -> (Columns, EvidenceWeights) {
    let targets = &schema.namer().data().targets;
    let ontology = crate::ontology::selected(channels.ontology.as_ref());
    let exceptions = kyubi_context::mapping_evidence::check_equipment_rules(&ontology, rows);
    let weights = EvidenceWeights::recompute(
        &ontology,
        &[kyubi_context::mapping_evidence::SiteEvidenceInput {
            site: "",
            rows,
            exceptions: &exceptions,
        }],
        schema.evidence().site_cap,
        schema.evidence().shrinkage_gamma,
    );
    (
        Columns {
            object: targets.object.clone(),
            class: targets.class.clone(),
            property: targets.property.clone(),
        },
        weights,
    )
}

/// `names behaviour`: read the sealed log through the profiler and print, per mapped tag, what
/// behaviour proposes or why it does not. With an answer key (`device,address,column,value`
/// lines) each keyed tag is marked right, wrong or unknown and the three are counted.
///
/// # Errors
/// The settings, the mapping, the log or the key cannot be read.
pub fn report(
    config: &Path,
    key: Option<&Path>,
    out: &mut dyn std::io::Write,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<()> {
    let behaviour = Behaviour::load(config)?;
    let policy = crate::settings::effective(config)?;
    let channels = crate::workspace::load(config)?;
    let schema = channels.context.mapping_schema()?;
    let held = crate::mapping_bundle::current(&crate::state::store(config))?;
    let bytes = kyubi_fs::read_bounded(&held.mapping, policy.runtime.runtime_input_max_bytes)
        .context("cannot read the stored mapping")?;
    let rows = kyubi_mapping_csv::read_mapping_with(&schema, &bytes)?;
    let reader = crate::log_view::open_with_policy(
        &crate::log_view::log_dir(config, None),
        policy.storage,
        owners,
    )?;
    let page = kyubi_core::Limit::new(4096)?;
    let (mut after, mut latest, mut read) = (None, 0_i64, 0_u64);
    loop {
        let envelopes = reader.rows_since_blocking(after, page)?;
        let Some(last) = envelopes.last() else { break };
        after = Some(last.id());
        read += envelopes.len() as u64;
        for envelope in &envelopes {
            if let kyubi_core::Record::RawPayload(reading) = envelope.record() {
                latest = latest.max(reading.t_origin.unwrap_or(reading.t_wall).get());
            }
        }
        behaviour.feed(&envelopes);
    }
    let mut answers: BTreeMap<(String, String), BTreeMap<String, String>> = BTreeMap::new();
    if let Some(path) = key {
        let text = kyubi_fs::read_bounded(path, policy.runtime.runtime_input_max_bytes)
            .with_context(|| format!("cannot read {}", path.display()))?;
        let text = String::from_utf8(text).context("the answer key is not UTF-8 text")?;
        for (at, line) in text
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty())
        {
            let parts: Vec<&str> = line.split(',').map(str::trim).collect();
            let [device, address, column, value] = parts[..] else {
                anyhow::bail!(
                    "{} line {}: expected device,address,column,value",
                    path.display(),
                    at + 1
                );
            };
            answers
                .entry((device.to_owned(), address.to_owned()))
                .or_default()
                .insert(column.to_owned(), value.to_owned());
        }
    }
    let (columns, weights) = context(&channels, &schema, &rows);
    let conflict = behaviour.conflict_words();
    let all: Vec<usize> = (0..rows.len()).collect();
    let (mut right, mut wrong, mut unknown) = (0_u64, 0_u64, 0_u64);
    // Text from a source is data: control characters never reach the terminal.
    let safe = |text: &str| text.replace(char::is_control, " ");
    writeln!(
        out,
        "{read} sealed records read; {} mapped tags",
        rows.len()
    )?;
    for chunk in all.chunks(1024) {
        for (&i, tagged) in chunk
            .iter()
            .zip(&behaviour.tagged(&rows, chunk, &columns, &weights, latest))
        {
            let row = &rows[i];
            let shown = shown(row, tagged, &conflict);
            let proposed: Vec<String> = match &tagged.proposal.answer {
                Answer::Proposed { cells, .. } if tagged.clash.is_none() => {
                    cells.iter().map(|(c, v)| format!("{c}={v}")).collect()
                }
                _ => Vec::new(),
            };
            let verdict = answers
                .get(&(row.device.clone(), row.address.clone()))
                .map(|expected| {
                    let cells = match &tagged.proposal.answer {
                        Answer::Proposed { cells, .. } if tagged.clash.is_none() => Some(cells),
                        _ => None,
                    };
                    let said: Vec<_> = expected
                        .iter()
                        .filter_map(|(c, v)| cells?.get(c).map(|p| p.eq_ignore_ascii_case(v)))
                        .collect();
                    if said.is_empty() {
                        unknown += 1;
                        "unknown  "
                    } else if said.iter().all(|ok| *ok) {
                        right += 1;
                        "right    "
                    } else {
                        wrong += 1;
                        "wrong    "
                    }
                })
                .unwrap_or("");
            writeln!(
                out,
                "{verdict}{} {} | {} | {} | {}",
                safe(&row.device),
                safe(row.source_name()),
                if proposed.is_empty() {
                    format!(
                        "unknown ({})",
                        match &tagged.proposal.answer {
                            Answer::Unknown(kind) => kind.code(),
                            Answer::Proposed { .. } => Unknown::Conflict.code(),
                        }
                    )
                } else {
                    safe(&proposed.join(" "))
                },
                if proposed.is_empty() {
                    ""
                } else {
                    shown.confidence.as_str()
                },
                safe(
                    &[tagged.proposal.why.as_str(), tagged.proposal.ask.as_str()]
                        .iter()
                        .chain(
                            tagged
                                .proposal
                                .questions
                                .iter()
                                .map(|q| q.as_str())
                                .collect::<Vec<_>>()
                                .iter()
                        )
                        .filter(|s| !s.is_empty())
                        .copied()
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            )?;
        }
    }
    if key.is_some() {
        writeln!(out, "right {right}, wrong {wrong}, unknown {unknown}")?;
    }
    Ok(())
}

/// A name change the behaviour refuses, as a stated reason.
fn refused(why: kyubi_context::behaviour::name_state::Refused) -> kyubi_engine_api::Error {
    use kyubi_context::behaviour::name_state::Refused;
    match why {
        Refused::Evidence => kyubi_engine_api::Reason::EvidenceUnknown,
        Refused::TooWeak { .. } => kyubi_engine_api::Reason::EvidenceTooWeak,
        Refused::State | Refused::Reason => kyubi_engine_api::Reason::NameState,
    }
    .into()
}
