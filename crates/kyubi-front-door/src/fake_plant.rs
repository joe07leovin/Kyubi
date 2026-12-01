//! A simulated plant behind the slice-1 screen views: one running and one stopped source, one
//! reading or gap per tag, unsure tags with guesses, look-alikes and one that needs a
//! correction, a plant tree of what was confirmed, and a mapping that confirm, correct and
//! confirm-look-alikes really change. Fixture words only; no real engine, file or device.
use kyubi_engine_api::*;
use sha2::{Digest as _, Sha256};
use std::collections::BTreeSet;
use std::{
    collections::BTreeMap,
    num::{NonZeroU64, NonZeroUsize},
    sync::Mutex,
};

/// Fixture numbers, from config/front-door-fake.toml.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlantSettings {
    pub at_ms: i64,
    pub refresh_ms: NonZeroU64,
    pub page_items: NonZeroUsize,
    pub stale_after_ms: NonZeroU64,
    /// How long a page waits for one change's job before it says the change did not finish.
    pub change_wait_ms: NonZeroU64,
    /// Values a name-position card shows before "Show all".
    pub card_values: NonZeroUsize,
    /// How long a new fault's notice stays in the top bar.
    pub notice_ms: NonZeroU64,
    /// Tags placed at once above which the person confirms how many (Site › Tags).
    pub confirm_tags: NonZeroUsize,
    pub review_ms: NonZeroU64,
    pub unsure_tags: NonZeroUsize,
    pub jobs: NonZeroUsize,
    pub cell_bytes: NonZeroUsize,
}

const DEVICE: &str = "simulated-source";
const NEEDS_CORRECTION: &str = "LIC100";
/// Simulated evidence kinds, strongest first: id, label, whether a shift must have been seen.
const EVIDENCE: [(&str, &str, bool); 2] = [
    ("requested-start", "Started on request and seen", true),
    ("drawing", "Matches a drawing", false),
];
const COLUMNS: [(&str, &str); 3] = [
    ("equipment", "Machine"),
    ("signal", "Signal"),
    ("area", "Area"),
];

#[derive(Debug, Clone)]
struct Tag {
    tag: TagRef,
    name: String,
    cells: BTreeMap<String, String>,
    confirmed: bool,
    /// The simulated behaviour proposal is sure.
    sure: bool,
    /// A person turned the proposal down, with this reason.
    rejected: Option<String>,
    /// Confirmed before; work on the machine asks for a new look.
    doubted: bool,
}

impl Tag {
    fn shape(&self) -> String {
        self.name.chars().filter(|c| !c.is_ascii_digit()).collect()
    }
    fn problems(&self) -> Vec<String> {
        COLUMNS
            .iter()
            .filter(|(c, _)| self.cells.get(*c).is_none_or(String::is_empty))
            .map(|(c, _)| format!("`{c}`: required value is empty"))
            .collect()
    }
    fn meaning(&self) -> String {
        let cell = |c: &str| self.cells.get(c).cloned().unwrap_or_default();
        format!(
            "simulated-site/{}/{}/{}",
            cell("area"),
            cell("equipment"),
            cell("signal")
        )
    }
}

struct State {
    languages: crate::fake_language::Languages,
    version: u64,
    tags: Vec<Tag>,
    reviews: BTreeMap<[u8; 32], (Caller, MappingEdit, u64, i64)>,
    setup: SetupDraft,
    setup_reviews: BTreeMap<[u8; 32], (Caller, SetupEdit, Digest, Option<JobHandle>)>,
    /// Whole-site Ask jobs the simulator issued: owner, sentence and the plan it drafted.
    site_asks: BTreeMap<u64, (Caller, String, String)>,
    next_site_ask: u64,
    /// The plan items already applied, per job.
    site_ask_spent: BTreeSet<(String, String)>,
    /// Schema packs a person uploaded (their texts), offered beside the shipped ones.
    company_schemas: Vec<String>,
    /// Contract changes applied to the simulated outputs.
    contracts: crate::fake_contracts::Edits,
    /// Inbound contracts signed for the simulated sources.
    source_contracts: crate::fake_source_contracts::Sources,
    jobs: BTreeMap<Name, (Caller, Progress)>,
    next_job: u64,
    /// Decisions on the EXAMPLE documents: version → (confirmed, by).
    documents: BTreeMap<String, (bool, String)>,
    /// Reviewed document decisions: key → (caller, version, confirmed, view digest).
    document_reviews: BTreeMap<[u8; 32], (Caller, String, bool, Digest)>,
    /// Kinds a person set, by machine id (EXAMPLE).
    kinds: BTreeMap<String, String>,
    /// Machines whose proposed kind a person declined.
    kinds_declined: BTreeSet<String>,
    /// Declines waiting to be applied: who, the machine, the proposals' digest.
    kind_reviews: BTreeMap<[u8; 32], (Caller, String, Digest)>,
    /// Site rules proposed from kinds, decided: letter code → confirmed.
    kind_rules: BTreeMap<String, bool>,
    /// Rule decisions waiting to be applied: who, the code, confirmed, the proposals' digest.
    kind_rule_reviews: BTreeMap<[u8; 32], (Caller, String, bool, Digest)>,
    /// The simulated writes: what waits, what ended; changed by the writes port.
    writes: WritesView,
    /// The person the waiting simulated policy change adds.
    approvals: crate::fake_approvals::Pending,
    write_reviews: BTreeMap<[u8; 32], (Caller, WriteChangeRequest)>,
    learning: LearningView,
    learning_reviews: BTreeMap<[u8; 32], (Caller, LearningChangeRequest)>,
    /// Site › Tags: the EXAMPLE tags placed so far, by (source, address), with their place.
    placed: BTreeMap<(String, String), Vec<String>>,
    /// Relations between the simulated machines.
    links: crate::fake_links::Links,
}

/// One tag a placing places: (source, address) and its place, level by level.
type Placing = ((String, String), Vec<String>);

/// The simulated tags still to name, grouped as the engine groups them: Sure, Likely (by name
/// pattern when two or more agree, else by machine), Unknown (biggest machine first).
struct FakeGroups {
    sure: Vec<usize>,
    likely: Vec<(String, GroupBy, String, String, Vec<usize>)>,
    unknown: Vec<usize>,
}

fn star(name: &str) -> String {
    let mut out = String::new();
    let mut digits = false;
    for c in name.chars() {
        if c.is_ascii_digit() {
            if !digits {
                out.push('*');
            }
            digits = true;
        } else {
            out.push(c);
            digits = false;
        }
    }
    out
}

fn fake_groups(state: &State) -> FakeGroups {
    let open: Vec<usize> = (0..state.tags.len())
        .filter(|i| !state.tags[*i].confirmed)
        .collect();
    let named = |i: &usize| {
        let t = &state.tags[*i];
        t.rejected.is_none() && t.problems().is_empty()
    };
    let sure: Vec<usize> = open
        .iter()
        .copied()
        .filter(|i| named(i) && state.tags[*i].sure)
        .collect();
    let mut by_pattern: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for i in open
        .iter()
        .copied()
        .filter(|i| named(i) && !state.tags[*i].sure)
    {
        let t = &state.tags[i];
        let signal = t.cells.get("signal").cloned().unwrap_or_default();
        by_pattern
            .entry((star(&t.name), star(&signal)))
            .or_default()
            .push(i);
    }
    let mut likely = vec![];
    let mut by_machine: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for ((name, signal), rows) in by_pattern {
        if rows.len() > 1 {
            likely.push((
                format!("p:{name}\u{2192}{signal}"),
                GroupBy::Pattern,
                name,
                signal,
                rows,
            ));
        } else {
            for i in rows {
                let machine = state.tags[i]
                    .cells
                    .get("equipment")
                    .cloned()
                    .unwrap_or_default();
                by_machine.entry(machine).or_default().push(i);
            }
        }
    }
    for (machine, rows) in by_machine {
        likely.push((
            format!("m:{machine}"),
            GroupBy::Machine,
            machine,
            String::new(),
            rows,
        ));
    }
    likely.sort_by(|a, b| b.4.len().cmp(&a.4.len()).then_with(|| a.0.cmp(&b.0)));
    let mut unknown: Vec<usize> = open.into_iter().filter(|i| !named(i)).collect();
    let machine = |i: &usize| {
        state.tags[*i]
            .cells
            .get("equipment")
            .cloned()
            .unwrap_or_default()
    };
    let size = |i: &usize| unknown_size(state, &machine(i));
    unknown.sort_by(|a, b| {
        size(b)
            .cmp(&size(a))
            .then_with(|| state.tags[*a].name.cmp(&state.tags[*b].name))
    });
    FakeGroups {
        sure,
        likely,
        unknown,
    }
}

fn unknown_size(state: &State, machine: &str) -> u64 {
    state
        .tags
        .iter()
        .filter(|t| {
            !t.confirmed
                && (t.rejected.is_some() || !t.problems().is_empty())
                && t.cells.get("equipment").map_or("", String::as_str) == machine
        })
        .count() as u64
}

fn group_digest(state: &State, rows: &[usize]) -> Digest {
    let mut tags: Vec<String> = rows
        .iter()
        .map(|&i| {
            format!(
                "{}\t{}",
                state.tags[i].tag.device, state.tags[i].tag.address
            )
        })
        .collect();
    tags.sort();
    digest(tags.join("\n").as_bytes())
}

fn name_group(
    state: &State,
    key: String,
    by: GroupBy,
    label: String,
    proposed: String,
    rows: &[usize],
) -> NameGroup {
    NameGroup {
        key,
        by,
        label,
        proposed,
        count: rows.len() as u64,
        preview: rows
            .iter()
            .take(5)
            .map(|&i| NamePreview {
                tag: state.tags[i].tag.clone(),
                name: state.tags[i].name.clone(),
                proposed: state.tags[i]
                    .cells
                    .get("signal")
                    .cloned()
                    .unwrap_or_default(),
            })
            .collect(),
        digest: group_digest(state, rows),
    }
}

pub(crate) struct Plant {
    settings: PlantSettings,
    state: Mutex<State>,
    /// Site › Tags: the EXAMPLE schema's levels, the ways to confirm, the syntax settings.
    tag_levels: Vec<ColumnView>,
    /// The place levels in order, the measured one last (the EXAMPLE schema's).
    tag_hierarchy: Vec<String>,
    tag_evidence: Vec<EvidenceView>,
    syntax: kyubi_syntax::Settings,
}

/// The EXAMPLE documents: name, kind, version, pages.
const EXAMPLE_DOCUMENTS: [(&str, &str, &str, u32); 3] = [
    (
        "pumping-a1.dexpi.xml",
        "dexpi",
        "6f1e0c3b9a2d4e5f7a8b9c0d1e2f3a4b5c6d7e8f9a0b1c2d3e4f5a6b7c8d9e0f",
        1,
    ),
    (
        "p101-datasheet.pdf",
        "datasheet",
        "0a9b8c7d6e5f4a3b2c1d0e9f8a7b6c5d4e3f2a1b0c9d8e7f6a5b4c3d2e1f0a9b",
        2,
    ),
    (crate::fake_plc::NAME, "plc", crate::fake_plc::VERSION, 0),
];
/// The simulated gateway's policy digest (EXAMPLE).
const SIMULATED_POLICY: &str = "5eed000000000000000000000000000000000000000000000000000000000001";

fn simulated_request_id(key: &[u8; 32]) -> String {
    format!("w-{}", kyubi_fs::hex::encode(&key[..6]))
}

/// The simulated approval policy's digest in force (zeros before the first version).
fn simulated_approval(writes: &WritesView) -> String {
    writes
        .approvals
        .as_ref()
        .and_then(|a| a.digest.clone())
        .unwrap_or_else(|| kyubi_fs::hex::encode(&[0; 32]))
}

fn digest(bytes: &[u8]) -> Digest {
    Digest(kyubi_core::Hash32::from_bytes(Sha256::digest(bytes).into()))
}

fn page<T: Clone>(
    items: &[T],
    after: Option<&Name>,
    limit: NonZeroUsize,
) -> Result<Page<T>, Error> {
    let start = match after {
        None => 0,
        Some(n) => n
            .as_str()
            .parse::<usize>()
            .ok()
            .filter(|n| *n <= items.len())
            .ok_or(Error::NotFound)?,
    };
    let end = start.saturating_add(limit.get()).min(items.len());
    Ok(Page {
        items: items[start..end].to_vec(),
        next: (end < items.len())
            .then(|| Name::new(end.to_string()))
            .transpose()?,
    })
}

impl Plant {
    pub(crate) fn new(settings: PlantSettings) -> Self {
        let cells = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        let mut tags = vec![Tag {
            tag: TagRef {
                device: DEVICE.into(),
                address: "D:10".into(),
            },
            name: NEEDS_CORRECTION.into(),
            cells: cells(&[("signal", "level")]),
            confirmed: false,
            sure: false,
            rejected: None,
            doubted: false,
        }];
        for i in 1..settings.unsure_tags.get() {
            tags.push(Tag {
                tag: TagRef {
                    device: DEVICE.into(),
                    address: format!("D:{}", 100 + i),
                },
                name: format!("TT{}_PV", 100 + i),
                cells: cells(&[
                    ("area", "press-hall"),
                    ("equipment", "press-1"),
                    ("signal", &format!("temperature-{i}")),
                ]),
                confirmed: false,
                sure: i % 2 == 0,
                rejected: None,
                doubted: false,
            });
        }
        Self {
            tag_hierarchy: crate::fake_tags::LEVELS
                .iter()
                .map(|(id, _)| (*id).to_owned())
                .collect(),
            tag_levels: crate::fake_tags::LEVELS
                .iter()
                .map(|(c, h)| ColumnView {
                    column: (*c).into(),
                    header: (*h).into(),
                })
                .collect(),
            tag_evidence: EVIDENCE
                .iter()
                .map(|(id, label, needs_shift)| EvidenceView {
                    id: (*id).into(),
                    label: (*label).into(),
                    needs_shift: *needs_shift,
                })
                .collect(),
            syntax: kyubi_syntax::Settings::shipped(),
            state: Mutex::new(State {
                version: 1,
                tags,
                reviews: BTreeMap::new(),
                setup: SetupDraft::default(),
                setup_reviews: BTreeMap::new(),
                site_asks: BTreeMap::new(),
                next_site_ask: 1,
                site_ask_spent: BTreeSet::new(),
                company_schemas: Vec::new(),
                contracts: crate::fake_contracts::Edits::default(),
                source_contracts: crate::fake_source_contracts::Sources::default(),
                jobs: BTreeMap::new(),
                next_job: 1,
                documents: BTreeMap::new(),
                document_reviews: BTreeMap::new(),
                kinds: BTreeMap::new(),
                kinds_declined: BTreeSet::new(),
                kind_reviews: BTreeMap::new(),
                kind_rules: BTreeMap::new(),
                kind_rule_reviews: BTreeMap::new(),
                languages: Default::default(),
                learning: Self::learning(settings.at_ms),
                learning_reviews: BTreeMap::new(),
                writes: Self::writes(settings.at_ms),
                approvals: crate::fake_approvals::Pending::default(),
                write_reviews: BTreeMap::new(),
                placed: BTreeMap::new(),
                links: crate::fake_links::Links::default(),
            }),
            settings,
        }
    }

    /// Back to the plant it started as: every edit, review, job and decision forgotten.
    pub(crate) fn reset(&self) -> Result<(), Error> {
        let fresh = Self::new(self.settings)
            .state
            .into_inner()
            .map_err(|_| Error::Unavailable)?;
        *self.state.lock().map_err(|_| Error::Unavailable)? = fresh;
        Ok(())
    }

    fn view(state: &State) -> Digest {
        digest(&state.version.to_be_bytes())
    }

    fn profile(enabled: bool, tags: usize) -> ConnectionView {
        ConnectionView {
            adapter: "simulated-adapter".into(),
            version: "1.0.0".into(),
            protocol: "Simulator".into(),
            address: Some("127.0.0.1".into()),
            tags: tags as u64,
            enabled,
            presentation: Some(Self::presentation(true)),
        }
    }
    /// The simulated packages' own picture and tags (EXAMPLE data, as a package brings it).
    fn presentation(reads: bool) -> Presentation {
        Presentation {
            icon: if reads {
                vec!["M3 3.5h10v9H3z".into(), "M5.5 6h5M5.5 8h5M5.5 10h3".into()]
            } else {
                vec![
                    "M2.5 8h8".into(),
                    "M8 5l3 3-3 3".into(),
                    "M12.5 3.5v9".into(),
                ]
            },
            tags: fake_tags(reads),
            group: Some(fake_group(reads)),
        }
    }
    fn overview(&self, state: &State) -> SiteOverview {
        SiteOverview { command_help: BTreeMap::from([("install".into(), "Usage: kyubi adapters install <DIRECTORY> --confirm <DIGEST> --trust-code".into()), ("source".into(), "Usage: kyubi connections template <FILE> --adapter <ADAPTER> --version <VERSION> --id <ID>".into())]), site: Some(SiteView { id: "simulated-site".into(), label: "Simulated site".into(), purpose: "Packaging".into() }), collector: "simulated-edge".into(), runtimes: 1,
            needs_naming: state.tags.iter().filter(|tag| !tag.confirmed).count() as u64,
            named: state.tags.iter().filter(|tag| tag.confirmed).count() as u64, assets: u64::from(state.tags.iter().any(|tag| tag.confirmed)), missing: state.tags.iter().filter(|tag| !tag.confirmed).count() as u64 + 1,
            log_bytes: Some(1048576), capacity_bytes: Some(1073741824), storage_at_ms: Some(self.settings.at_ms), intake_paused_since_ms: None, reserve_bytes: Some(1073741824), set_aside_values: None,
            outputs: vec![DestinationView { id: "simulated-output".into(), profile: Self::profile(false, 0), state: None, cause: None, at_ms: None, backlog: None, down_since_ms: None }], outputs_not_shown: 0 }
    }

    /// Simulated history for the plant's tags, with the real read side's refusals and shape:
    /// buckets of a whole number of 10 s, one series per signal asked, a smooth curve per tag.
    fn trend(
        state: &State,
        signals: &[kyubi_engine_api::SignalRef],
        from_ms: i64,
        to_ms: i64,
        points: std::num::NonZeroUsize,
    ) -> Result<LookReply, Error> {
        use kyubi_engine_api::{TrendBucket, TrendSeries, TrendView};
        // The same limits as the real trend read side: the shipped config/trend.toml.
        let limits = trend_limits();
        let most = |key: &str| {
            limits
                .get(key)
                .and_then(toml::Value::as_integer)
                .unwrap_or(0)
        };
        if signals.is_empty() || to_ms <= from_ms {
            return Err(Error::InvalidRequest);
        }
        if i64::try_from(signals.len()).unwrap_or(i64::MAX) > most("max_signals_per_query")
            || i64::try_from(points.get()).unwrap_or(i64::MAX) > most("max_points")
            || to_ms.saturating_sub(from_ms)
                > most("max_range_days").saturating_mul(24 * 60 * 60 * 1000)
        {
            return Err(Error::Budget);
        }
        let mut series = Vec::with_capacity(signals.len());
        for signal in signals {
            let recorded: Vec<_> = state
                .learning
                .packs
                .iter()
                .flat_map(|p| &p.ranges)
                .filter_map(|r| r.display.as_ref())
                .flat_map(|d| &d.outside)
                .filter(|s| {
                    s.source.as_ref() == Some(&signal.source)
                        && s.address.as_ref() == Some(&signal.address)
                })
                .collect();
            if !recorded.is_empty() {
                let buckets = recorded
                    .into_iter()
                    .filter(|s| s.at_ms >= from_ms && s.at_ms < to_ms)
                    .take(points.get())
                    .map(|s| TrendBucket(s.at_ms, s.value, s.value, s.value, s.value, 1))
                    .collect();
                series.push(TrendSeries {
                    signal: signal.clone(),
                    width_ms: 1,
                    buckets,
                });
                continue;
            }
            let index = state
                .tags
                .iter()
                .position(|t| signal.source == DEVICE && t.tag.address == signal.address)
                .ok_or(Error::NotFound)?;
            let span = to_ms - from_ms;
            let width = (span / points.get() as i64).max(10_000) / 10_000 * 10_000;
            let first = from_ms.div_euclid(width);
            let last = (to_ms - 1).div_euclid(width);
            let base = 20.0 + index as f64;
            let buckets = (first..=last)
                .map(|n| {
                    let start = n * width;
                    let wave = ((start / 60_000) as f64 / 30.0 + index as f64).sin() * 2.0;
                    let avg = base + wave;
                    TrendBucket(start, avg - 0.5, avg + 0.5, avg, avg + 0.1, 6)
                })
                .collect();
            series.push(TrendSeries {
                signal: signal.clone(),
                width_ms: width,
                buckets,
            });
        }
        Ok(LookReply::Trend(TrendView { series }))
    }

    fn unsure_tag(state: &State, tag: &Tag, at_ms: i64) -> UnsureTag {
        let look_alikes = state
            .tags
            .iter()
            .filter(|t| !t.confirmed && t.shape() == tag.shape())
            .count();
        let representative = state
            .tags
            .iter()
            .find(|t| !t.confirmed && t.shape() == tag.shape())
            .unwrap_or(tag);
        UnsureTag {
            cohort: representative.tag.clone(),
            tag: tag.tag.clone(),
            name: tag.name.clone(),
            guess: COLUMNS
                .iter()
                .filter_map(|(c, h)| {
                    tag.cells.get(*c).map(|v| CellView {
                        column: (*h).into(),
                        value: v.clone(),
                    })
                })
                .collect(),
            confidence: if !tag.problems().is_empty() {
                "Low"
            } else if tag.sure {
                "High"
            } else {
                "Medium"
            }
            .into(),
            reason: match (&tag.rejected, tag.doubted, tag.problems().is_empty()) {
                (Some(reason), ..) => reason.clone(),
                (None, true, _) => "simulated: work was done on this machine".into(),
                (None, false, false) => "simulated: it has not changed since reading began".into(),
                (None, false, true) => {
                    "simulated: the name looks like a temperature transmitter".into()
                }
            },
            look_alikes: look_alikes.saturating_sub(1) as u64,
            problems: tag.problems(),
            state: match (&tag.rejected, tag.doubted, tag.problems().is_empty()) {
                (Some(_), ..) => "rejected",
                (None, true, _) => "to_reconfirm",
                (None, false, true) => "proposed",
                (None, false, false) => "unknown",
            }
            .into(),
            machine: tag.cells.get("equipment").cloned().unwrap_or_default(),
            proposed: if tag.problems().is_empty() && tag.rejected.is_none() {
                format!(
                    "{} {}",
                    tag.cells.get("equipment").map_or("", String::as_str),
                    tag.cells.get("signal").map_or("", String::as_str)
                )
            } else {
                String::new()
            },
            unknown: if tag.problems().is_empty() {
                ""
            } else {
                "stopped"
            }
            .into(),
            ask: if tag.problems().is_empty() {
                String::new()
            } else {
                "Start it, or change it by hand, and Kyubi will watch what moves.".into()
            },
            questions: Vec::new(),
            shifted_at_ms: tag.problems().is_empty().then_some(at_ms),
            unmatched: if tag.problems().is_empty() {
                String::new()
            } else {
                let parts: Vec<&str> = tag
                    .name
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|p| !p.is_empty())
                    .collect();
                parts
                    .iter()
                    .find(|part| !tag.cells.values().any(|v| v.eq_ignore_ascii_case(part)))
                    .or_else(|| parts.first())
                    .map_or_else(String::new, |p| (*p).to_owned())
            },
            missing: COLUMNS
                .iter()
                .filter(|(c, _)| tag.cells.get(*c).is_none_or(String::is_empty))
                .map(|(_, h)| (*h).to_owned())
                .collect(),
        }
    }

    /// The slice-1 views; other queries stay with the caller.
    pub(crate) fn look(&self, query: &LookQuery, budget: ReadBudget) -> Result<LookReply, Error> {
        if query.limit().is_some_and(|l| l > budget.items) {
            return Err(Error::Budget);
        }
        let state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let at = self.settings.at_ms;
        match query {
            LookQuery::LanguagePacks {} => {
                let mut view = state.languages.packs()?;
                view.set_outputs(state.contracts.languages());
                Ok(LookReply::LanguagePacks(view))
            }
            LookQuery::LanguageTerms(query) => {
                Ok(LookReply::LanguageTerms(state.languages.page(query)?))
            }
            LookQuery::Words {
                after,
                limit,
                known,
            } => {
                #[derive(serde::Deserialize)]
                struct Words {
                    language: Option<String>,
                    words: Vec<kyubi_engine_api::WordView>,
                }
                let all: Words = serde_json::from_str(include_str!("../../../testdata/words.json"))
                    .map_err(|_| Error::Unavailable)?;
                Ok(LookReply::Words(
                    kyubi_engine_api::WordsView::whole(all.language, all.words).page(
                        *after,
                        *limit,
                        known.as_deref(),
                    ),
                ))
            }
            LookQuery::LanguageTerm { language, id } => Ok(LookReply::LanguageTerm(
                state.languages.exact(language, *id)?,
            )),
            LookQuery::OutputContracts {} => {
                crate::fake_contracts::edited(&state.contracts).map(|mut view| {
                    // The simulated engine holds its paused outputs from the plant's start.
                    for output in &mut view.outputs {
                        output.paused_since_ms = output.paused.as_ref().map(|_| at);
                    }
                    LookReply::OutputContracts(view)
                })
            }
            LookQuery::SourceContracts {} => {
                let items = Self::named(&state, at);
                let pattern = self.read_pattern(&state, &items)?;
                state
                    .source_contracts
                    .view(&items, &pattern)
                    .map(LookReply::SourceContracts)
            }
            LookQuery::SourceCameIn { source } => {
                let items = Self::named(&state, at);
                let pattern = self.read_pattern(&state, &items)?;
                state
                    .source_contracts
                    .came_in(&items, &pattern, source, crate::fake_contracts::wall_ms())
                    .map(LookReply::SourceCameIn)
            }
            LookQuery::OutputArrived { output, after } => {
                crate::fake_contracts::arrived(output, after.as_deref())
                    .map(LookReply::OutputArrived)
            }
            LookQuery::OutputPreview { output, lines } => {
                crate::fake_contracts::preview(&state.contracts, output, lines)
                    .map(LookReply::OutputPreview)
            }
            LookQuery::Screens {} => Ok(LookReply::Screens(ScreenSettings {
                refresh_ms: self.settings.refresh_ms,
                page_items: self.settings.page_items.min(budget.items),
                stale_after_ms: self.settings.stale_after_ms,
                change_wait_ms: self.settings.change_wait_ms,
                card_values: self.settings.card_values,
                calls_at_once: budget.calls,
                notice_ms: self.settings.notice_ms,
                confirm_tags: self.settings.confirm_tags,
            })),
            LookQuery::Sources {} => Ok(LookReply::Sources(SourcesView {
                overview: self.overview(&state),
                at_ms: at,
                sampled_ms: Some(at),
                not_shown: 0,
                sources: vec![
                    SourceView {
                        profile: Some(Self::profile(true, state.tags.len())),
                        source: DEVICE.into(),
                        state: SourceState::Up,
                        cause: None,
                        down_since_ms: None,
                        last_received_ms: Some(at),
                        next_try_ms: None,
                        received: state.tags.len() as u64,
                    },
                    SourceView {
                        profile: Some(Self::profile(true, 1)),
                        source: "simulated-stopped".into(),
                        state: SourceState::Retrying,
                        cause: Some("simulated: connection refused".into()),
                        down_since_ms: Some(at),
                        last_received_ms: None,
                        next_try_ms: Some(at.saturating_add(5000)),
                        received: 0,
                    },
                ],
            })),
            LookQuery::Readings {
                source,
                after,
                limit,
            } => {
                let mut items: Vec<ReadingView> = state
                    .tags
                    .iter()
                    .enumerate()
                    .map(|(i, t)| ReadingView {
                        source: Some(DEVICE.into()),
                        address: Some(t.tag.address.to_string()),
                        point: format!("{DEVICE} {}", t.tag.address),
                        meaning: t.confirmed.then(|| t.meaning()),
                        value: Some((20 + i).to_string()),
                        unit: t.confirmed.then(|| "degC".into()),
                        quality: Some("good".into()),
                        at_ms: Some(at),
                        gap: None,
                        unconfirmed: !t.confirmed,
                        parts: vec![DEVICE.into(), t.tag.address.to_string()],
                    })
                    .collect();
                items.push(ReadingView {
                    source: Some("simulated-stopped".into()),
                    address: Some("D:1".into()),
                    point: "simulated-stopped D:1".into(),
                    meaning: None,
                    value: None,
                    unit: None,
                    quality: None,
                    at_ms: Some(at),
                    gap: Some(GapView {
                        cause: "disconnected".into(),
                        last_seen_ms: at.saturating_sub(60_000),
                    }),
                    unconfirmed: true,
                    parts: vec!["simulated-stopped".into(), "D:1".into()],
                });
                items.retain(|reading| {
                    source
                        .as_ref()
                        .is_none_or(|source| reading.source.as_ref() == Some(source))
                });
                Ok(LookReply::Readings(ReadingsView {
                    total: items.len() as u64,
                    not_tracked: 0,
                    page: page(&items, after.as_ref(), *limit)?,
                    replaying: None,
                }))
            }
            LookQuery::Plant {
                parent,
                after,
                limit,
            } => {
                let confirmed: Vec<&Tag> = state.tags.iter().filter(|t| t.confirmed).collect();
                let node = |id: &str,
                            level: Option<&str>,
                            label: String,
                            children: usize|
                 -> Result<PlantNode, Error> {
                    Ok(PlantNode {
                        measures: if level.is_none() {
                            1
                        } else {
                            confirmed.len() as u64
                        },
                        id: Name::new(id)?,
                        level: level.map(str::to_owned),
                        label,
                        class: None,
                        children: children as u64,
                    })
                };
                let children = match parent.as_ref().map(Name::as_str) {
                    None if confirmed.is_empty() => vec![],
                    None => vec![node("site", Some("site"), "simulated-site".into(), 1)?],
                    Some("site") => vec![node(
                        "machine",
                        Some("machine"),
                        "press-1".into(),
                        confirmed.len(),
                    )?],
                    Some("machine") => confirmed
                        .iter()
                        .enumerate()
                        .map(|(i, t)| {
                            node(
                                &format!("signal-{i}"),
                                None,
                                t.cells.get("signal").cloned().unwrap_or_default(),
                                0,
                            )
                        })
                        .collect::<Result<_, _>>()?,
                    Some(_) => return Err(Error::NotFound),
                };
                Ok(LookReply::Plant(PlantView {
                    view: Self::view(&state),
                    unmapped: Unmapped {
                        declined: 0,
                        not_sure: (state.tags.len() - confirmed.len()) as u64,
                        not_in_mapping: 0,
                    },
                    page: page(&children, after.as_ref(), *limit)?,
                }))
            }
            LookQuery::TagPattern {
                pattern,
                show,
                search,
                after,
                limit,
            } => {
                let items = Self::named(&state, at);
                let mut ask = self.tags_ask(
                    &state,
                    None,
                    *show,
                    search.as_deref(),
                    after.as_ref(),
                    *limit,
                );
                let first;
                let sent = match pattern {
                    Some(sent) => sent,
                    None => {
                        first = self.read_pattern(&state, &items)?;
                        &first
                    }
                };
                ask.pattern = Some(sent);
                Ok(LookReply::TagPattern(crate::tag_pattern::view(
                    &items, &ask,
                )?))
            }
            LookQuery::Unsure { after, limit } => {
                let tags: Vec<UnsureTag> = state
                    .tags
                    .iter()
                    .filter(|t| !t.confirmed)
                    .map(|t| Self::unsure_tag(&state, t, self.settings.at_ms))
                    .collect();
                Ok(LookReply::Unsure(UnsureView {
                    view: Self::view(&state),
                    columns: COLUMNS
                        .iter()
                        .map(|(c, h)| ColumnView {
                            column: (*c).into(),
                            header: (*h).into(),
                        })
                        .collect(),
                    evidence: EVIDENCE
                        .iter()
                        .map(|(id, label, needs_shift)| EvidenceView {
                            id: (*id).into(),
                            label: (*label).into(),
                            needs_shift: *needs_shift,
                        })
                        .collect(),
                    total: tags.len() as u64,
                    page: page(&tags, after.as_ref(), *limit)?,
                }))
            }
            LookQuery::NameGroups { limit } => {
                let g = fake_groups(&state);
                Ok(LookReply::NameGroups(NameGroupsView {
                    view: Self::view(&state),
                    sure_at_percent: 80,
                    sure: name_group(
                        &state,
                        "sure".into(),
                        GroupBy::Sure,
                        String::new(),
                        String::new(),
                        &g.sure,
                    ),
                    likely: g
                        .likely
                        .iter()
                        .take(limit.get())
                        .map(|(key, by, label, proposed, rows)| {
                            name_group(
                                &state,
                                key.clone(),
                                *by,
                                label.clone(),
                                proposed.clone(),
                                rows,
                            )
                        })
                        .collect(),
                    likely_not_shown: g.likely.len().saturating_sub(limit.get()) as u64,
                    unknown: g
                        .unknown
                        .iter()
                        .take(limit.get())
                        .map(|&i| {
                            let t = &state.tags[i];
                            let machine = t.cells.get("equipment").cloned().unwrap_or_default();
                            UnknownName {
                                missing: COLUMNS
                                    .iter()
                                    .filter(|(col, _)| {
                                        t.cells.get(*col).is_none_or(String::is_empty)
                                    })
                                    .map(|(_, label)| label.to_string())
                                    .collect(),
                                tag: t.tag.clone(),
                                name: t.name.clone(),
                                machine_tags: unknown_size(&state, &machine),
                                machine,
                                reason: t
                                    .rejected
                                    .clone()
                                    .unwrap_or_else(|| t.problems().join("; ")),
                            }
                        })
                        .collect(),
                    unknown_total: g.unknown.len() as u64,
                }))
            }
            LookQuery::Machines { after, limit } => {
                let confirmed = state.tags.iter().filter(|tag| tag.confirmed).count();
                let machines = if confirmed == 0 {
                    vec![]
                } else {
                    vec![MachineView {
                        node: PlantNode {
                            id: Name::new("machine")?,
                            level: Some("machine".into()),
                            label: "press-1".into(),
                            class: Some("press".into()),
                            children: confirmed as u64,
                            measures: confirmed as u64,
                        },
                        place: "press-hall".into(),
                        schema: "simulator-schema".into(),
                        kind: Some("press".into()),
                        requirements: vec!["press must have temperature".into()],
                        sources: vec![DEVICE.into()],
                        last: None,
                        presence: Presence::Undeclared,
                    }]
                };
                Ok(LookReply::Machines(MachinesView {
                    view: Self::view(&state),
                    total: machines.len() as u64,
                    places: u64::from(!machines.is_empty()),
                    page: page(&machines, after.as_ref(), *limit)?,
                }))
            }
            LookQuery::Relationships { machine } => {
                let confirmed: Vec<_> = state.tags.iter().filter(|tag| tag.confirmed).collect();
                if machine.as_str() != "machine" || confirmed.is_empty() {
                    return Err(Error::NotFound);
                }
                let node = |id: &str,
                            label: &str,
                            level: &str,
                            class: Option<&str>|
                 -> Result<PlantNode, Error> {
                    Ok(PlantNode {
                        id: Name::new(id)?,
                        level: Some(level.into()),
                        label: label.into(),
                        class: class.map(Into::into),
                        children: 0,
                        measures: 0,
                    })
                };
                let tag = confirmed[0];
                let rule = |effect, measure: &str, found: bool| KindRuleView {
                    effect,
                    measures: vec![measure.into()],
                    sentence: format!(
                        "press {} {measure}",
                        match effect {
                            KindRuleEffect::Must => "must have",
                            KindRuleEffect::Usual => "usually has",
                            KindRuleEffect::Can => "can have",
                            KindRuleEffect::MustNot => "must not have",
                        }
                    ),
                    kind: "press".into(),
                    found: if found {
                        vec![RuleSignal {
                            tag: TagRef {
                                device: DEVICE.into(),
                                address: tag.tag.address.to_string(),
                            },
                            name: format!("{DEVICE} {}", tag.tag.address),
                            unit: Some("degC".into()),
                        }]
                    } else {
                        vec![]
                    },
                };
                let mut view = RelationshipsView {
                    machine: node("machine", "press-1", "machine", Some("press"))?,
                    schema: "simulator-schema".into(),
                    is_a: vec!["press".into(), "machine".into()],
                    part_of: vec![node("site", "press-hall", "area", None)?],
                    has_part: vec![node(
                        "press-1-hydraulics",
                        "hydraulics",
                        "machine",
                        Some("hydraulic unit"),
                    )?],
                    has_part_not_shown: 0,
                    links_out: Vec::new(),
                    links_in: Vec::new(),
                    link_kinds: Vec::new(),
                    proposed: Vec::new(),
                    rules: vec![
                        rule(KindRuleEffect::Must, "temperature", true),
                        rule(KindRuleEffect::Must, "pressure", false),
                        rule(KindRuleEffect::Can, "vibration", false),
                        rule(KindRuleEffect::MustNot, "level", false),
                    ],
                    tables: vec![
                        ModelTableView {
                            entity: "asset".into(),
                            columns: vec!["kind".into(), "label".into(), "level".into()],
                            references: vec![],
                        },
                        ModelTableView {
                            entity: "part".into(),
                            columns: vec!["child".into(), "parent".into()],
                            references: vec![
                                ("child".into(), "asset".into()),
                                ("parent".into(), "asset".into()),
                            ],
                        },
                        ModelTableView {
                            entity: "point".into(),
                            columns: vec![
                                "asset".into(),
                                "label".into(),
                                "measure".into(),
                                "unit".into(),
                            ],
                            references: vec![("asset".into(), "asset".into())],
                        },
                        ModelTableView {
                            entity: "flow".into(),
                            columns: vec!["downstream".into(), "upstream".into()],
                            references: vec![
                                ("downstream".into(), "asset".into()),
                                ("upstream".into(), "asset".into()),
                            ],
                        },
                    ],
                    broader: Vec::new(),
                    evidenced_kinds: Vec::new(),
                    kinds: state
                        .kinds
                        .values()
                        .cloned()
                        .chain(["press", "pump", "tank"].map(String::from))
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .collect(),
                    outputs: vec![ModelOutputView {
                        id: "simulated-output".into(),
                        table: Some("plant".into()),
                        layout: "context".into(),
                        register: Some("plant_point_register".into()),
                        // A view per kind a person set: what a SQL output on the model keeps.
                        kind_views: state
                            .kinds
                            .values()
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .map(|k| (k.clone(), format!("plant_kind_{}", k.replace(' ', "_"))))
                            .collect(),
                    }],
                };
                state.links.fill(machine.as_str(), &mut view)?;
                // Its kind is the one a person set (EXAMPLE: none until then).
                view.machine.class = state.kinds.get(machine.as_str()).cloned();
                Ok(LookReply::Relationships(Box::new(view)))
            }
            LookQuery::KindProposals {} => Err(Error::Unsupported),
            // EXAMPLE: the drawing engine runs in the real engine only.
            LookQuery::DocumentDrawing { .. } => Err(Error::Unsupported),
            LookQuery::LinkProposals {} => Ok(LookReply::LinkProposals(
                state.links.proposals(budget.items.get())?,
            )),
            LookQuery::LinkDraft { sentence } => Ok(LookReply::LinkDraft(Box::new(
                crate::fake_links::Links::draft(sentence)?,
            ))),
            LookQuery::Measures {
                parent,
                after,
                limit,
            } => {
                let selected = parent.as_str();
                let confirmed: Vec<_> = state
                    .tags
                    .iter()
                    .enumerate()
                    .filter(|(_, tag)| tag.confirmed)
                    .collect();
                let leaf = confirmed
                    .iter()
                    .enumerate()
                    .find(|(index, _)| selected == format!("signal-{index}"))
                    .map(|(_, tag)| *tag);
                if (selected == "machine" && confirmed.is_empty())
                    || (!matches!(selected, "site" | "machine") && leaf.is_none())
                {
                    return Err(Error::NotFound);
                }
                let chosen: Vec<_> = leaf.map_or_else(|| confirmed.clone(), |tag| vec![tag]);
                let node = PlantNode {
                    id: parent.clone(),
                    level: Some(
                        if selected == "site" {
                            "site"
                        } else {
                            "machine"
                        }
                        .into(),
                    ),
                    label: if selected == "site" {
                        "simulated-site"
                    } else {
                        "press-1"
                    }
                    .into(),
                    class: None,
                    children: if leaf.is_some() {
                        0
                    } else {
                        confirmed.len() as u64
                    },
                    measures: chosen.len() as u64,
                };
                let node = if let Some((_, tag)) = leaf {
                    PlantNode {
                        id: parent.clone(),
                        label: tag.cells.get("signal").cloned().unwrap_or_default(),
                        level: None,
                        ..node
                    }
                } else {
                    node
                };
                let items: Vec<_> = chosen
                    .iter()
                    .map(|(i, tag)| MeasureView {
                        tag: tag.tag.clone(),
                        measure: tag
                            .cells
                            .get("signal")
                            .cloned()
                            .unwrap_or_else(|| tag.name.clone()),
                        kind: Some("reading".into()),
                        unit: Some("°C".into()),
                        reading: Some(ReadingView {
                            source: Some(DEVICE.into()),
                            address: Some(tag.tag.address.to_string()),
                            point: format!("{DEVICE} {}", tag.tag.address),
                            meaning: Some(tag.meaning()),
                            value: Some((20 + i).to_string()),
                            unit: Some("°C".into()),
                            quality: Some("good".into()),
                            at_ms: Some(self.settings.at_ms),
                            gap: None,
                            unconfirmed: false,
                            parts: Vec::new(),
                        }),
                    })
                    .collect();
                let containing = if leaf.is_some() {
                    Some(PlantNode {
                        id: Name::new("machine")?,
                        level: Some("machine".into()),
                        label: "press-1".into(),
                        class: None,
                        children: confirmed.len() as u64,
                        measures: confirmed.len() as u64,
                    })
                } else if selected == "machine" {
                    Some(PlantNode {
                        id: Name::new("site")?,
                        level: Some("site".into()),
                        label: "simulated-site".into(),
                        class: None,
                        children: 1,
                        measures: confirmed.len() as u64,
                    })
                } else {
                    None
                };
                Ok(LookReply::Measures(MeasuresView {
                    machine: (selected == "machine").then(|| {
                        Box::new(MachineView {
                            node: node.clone(),
                            place: "press-hall".into(),
                            schema: "simulator-schema".into(),
                            kind: Some("press".into()),
                            requirements: vec!["press must have temperature".into()],
                            sources: vec![DEVICE.into()],
                            last: None,
                            presence: Presence::Undeclared,
                        })
                    }),
                    view: Self::view(&state),
                    node,
                    parent: containing,
                    total: items.len() as u64,
                    page: page(&items, after.as_ref(), *limit)?,
                }))
            }
            LookQuery::UnknownWords { after, limit } => {
                let words = [UnknownWord {
                    column: "Machine type".into(),
                    word: "glorbinator".into(),
                }];
                page(&words, after.as_ref(), *limit).map(LookReply::UnknownWords)
            }
            LookQuery::SetupChoices {} => Ok(LookReply::SetupChoices(Self::choices(
                &state.company_schemas,
            ))),
            LookQuery::SchemaCheck { text } => Ok(LookReply::SchemaCheck(Self::schema_check(
                &state.company_schemas,
                text,
            ))),
            // The shipped packs, previewed exactly as the engine previews them (same crate).
            LookQuery::SchemaPreview { pack, levels, site } => kyubi_schema_choices::preview(
                &Self::schema_dir(),
                &state.company_schemas,
                pack,
                levels.as_deref(),
                site.as_deref(),
                &std::collections::BTreeMap::new(),
                std::num::NonZeroUsize::new(1 << 20).unwrap_or(std::num::NonZeroUsize::MIN),
            )
            .map(LookReply::SchemaPreview)
            .map_err(|_| Error::InvalidRequest),
            LookQuery::Flows {} => Ok(LookReply::Flows(self.flows())),
            LookQuery::Learning {} => Ok(LookReply::Learning(state.learning.clone())),
            LookQuery::Writes {} => Ok(LookReply::Writes(state.writes.clone())),
            LookQuery::MachineKindProposals { limit } => {
                Ok(LookReply::MachineKindProposals(crate::fake_kinds::view(
                    &state.kinds,
                    &state.kinds_declined,
                    &state.kind_rules,
                    Self::view(&state),
                    limit.get(),
                )?))
            }
            LookQuery::DocumentFile {
                version,
                search,
                after,
                limit,
            } => {
                let all = Self::documents(&state, self.settings.at_ms, None, *limit);
                let document = all
                    .documents
                    .into_iter()
                    .find(|d| &d.version == version && d.kind == "plc")
                    .ok_or(Error::NotFound)?;
                Ok(LookReply::DocumentFile(crate::fake_plc::file(
                    document,
                    search.as_deref(),
                    *after,
                    limit.get(),
                    crate::fake_links::plant_machine,
                )))
            }
            LookQuery::Documents { search, limit } => Ok(LookReply::Documents(Self::documents(
                &state,
                self.settings.at_ms,
                search.as_deref(),
                *limit,
            ))),
            // The simulated plant's health guard (EXAMPLE): every watch fine, nothing shed.
            LookQuery::Guard {} => Ok(LookReply::Guard(kyubi_engine_api::GuardView {
                running: true,
                watches: ["memory", "cpu", "disk"]
                    .into_iter()
                    .map(|watch| kyubi_engine_api::GuardWatch {
                        watch: watch.into(),
                        said: "ok".into(),
                        measured: None,
                        at_ms: self.settings.at_ms - 3_600_000,
                    })
                    .collect(),
                actions: Vec::new(),
                not_shown: 0,
            })),
            LookQuery::Kept {} => Ok(LookReply::Kept(KeptView {
                records: 48_213,
                kinds: vec![
                    KeptKind {
                        kind: "RawPayload".into(),
                        records: 48_120,
                    },
                    KeptKind {
                        kind: "SourceLifecycle".into(),
                        records: 61,
                    },
                    KeptKind {
                        kind: "DataGap".into(),
                        records: 32,
                    },
                ],
                head: Some(KeptHead {
                    id: 48_213,
                    hash: "9f2c4e7a1b0d3c5e8f6a2b4d7c9e1f3a5b7d9c2e4f6a8b0c1d3e5f7a9b2c4d6e".into(),
                }),
                check: ChainCheck::Holds { from: 1 },
            })),
            LookQuery::Trend {
                signals,
                from_ms,
                to_ms,
                points,
            } => Self::trend(&state, signals, *from_ms, *to_ms, *points),
            LookQuery::SetupDraft {} => Ok(LookReply::SetupDraft(SetupDraftView {
                active: None,
                view: Self::setup_view(&state)?,
                draft: state.setup.clone(),
            })),
            _ => Err(Error::Unsupported),
        }
    }

    fn review_document(
        &self,
        caller: &Caller,
        change: &ContextChange,
        version: String,
        confirmed: bool,
    ) -> Result<ReviewResult, Error> {
        if change.edit.is_some() {
            return Err(Error::InvalidRequest);
        }
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let view = Self::document_digest(&state, &version).ok_or(Error::NotFound)?;
        if change.candidate.digest != view {
            return Err(Error::Conflict);
        }
        if state.document_reviews.len() >= self.settings.jobs.get() {
            return Err(Error::TryLater);
        }
        let mut hasher = Sha256::new();
        hasher.update(view.0.as_bytes());
        hasher.update(serde_json::to_vec(caller).map_err(|_| Error::InvalidRequest)?);
        hasher.update([u8::from(confirmed)]);
        let key: [u8; 32] = hasher.finalize().into();
        state
            .document_reviews
            .insert(key, (caller.clone(), version, confirmed, view));
        Ok(ReviewResult::Ready(Review {
            digest: Digest(kyubi_core::Hash32::from_bytes(key)),
            expires_at_ms: self
                .settings
                .at_ms
                .saturating_add(i64::try_from(self.settings.review_ms.get()).unwrap_or(i64::MAX)),
            approval_required: false,
            signing: None,
            command_id: None,
        }))
    }

    /// The view digest of one EXAMPLE document: its version and decision.
    fn document_digest(state: &State, version: &str) -> Option<Digest> {
        EXAMPLE_DOCUMENTS.iter().find(|d| d.2 == version)?;
        let decision = state.documents.get(version);
        Some(digest(format!("{version} {decision:?}").as_bytes()))
    }

    /// The simulated plant's documents (EXAMPLE): a DEXPI file and a pump datasheet.
    fn documents(
        state: &State,
        at: i64,
        search: Option<&str>,
        limit: NonZeroUsize,
    ) -> DocumentsView {
        let finding = |kind: &str,
                       subject: &str,
                       value: &str,
                       page: u32,
                       place: &str,
                       sure: &str,
                       how: &str| {
            DocumentFindingView {
                kind: kind.into(),
                subject: subject.into(),
                value: value.into(),
                page,
                place: place.into(),
                sure: sure.into(),
                how: how.into(),
                relation: None,
                meaning: None,
            }
        };
        let documents: Vec<DocumentView> = EXAMPLE_DOCUMENTS
            .iter()
            .enumerate()
            .map(|(i, (name, kind, version, pages))| {
                let mut findings = if *kind == "plc" {
                    crate::fake_plc::findings()
                } else if *kind == "dexpi" {
                    vec![
                        finding(
                            "machine",
                            "P-101",
                            "CentrifugalPump",
                            0,
                            "Equipment EQ-P101",
                            "high",
                            "dexpi",
                        ),
                        finding(
                            "machine",
                            "T-100",
                            "Tank",
                            0,
                            "Equipment EQ-T100",
                            "high",
                            "dexpi",
                        ),
                        finding(
                            "instrument",
                            "FT-7",
                            "FlowMeasurement",
                            0,
                            "ProcessInstrumentationFunction PI-FT7",
                            "high",
                            "dexpi",
                        ),
                        finding(
                            "connection",
                            "T-100",
                            "P-101",
                            0,
                            "PipingNetworkSegment PS-1",
                            "high",
                            "dexpi",
                        ),
                    ]
                } else {
                    vec![
                        finding(
                            "type",
                            "P-101",
                            "Centrifugal pump, end suction",
                            1,
                            "line 3",
                            "medium",
                            "rules",
                        ),
                        finding(
                            "range",
                            "P-101",
                            "flow 0 to 120 m3/h",
                            1,
                            "line 5",
                            "medium",
                            "rules",
                        ),
                        finding(
                            "alarm",
                            "P-101",
                            "high temperature 80 °C",
                            2,
                            "line 5",
                            "medium",
                            "rules",
                        ),
                    ]
                };
                DocumentView {
                    name: (*name).into(),
                    kind: (*kind).into(),
                    version: (*version).into(),
                    versions: 1,
                    pages: *pages,
                    bytes: 2_048,
                    at_ms: at - 3_600_000 * i64::try_from(i + 1).unwrap_or(1),
                    links: vec!["machine:P-101".into(), "site:A1".into()],
                    proposed: if *kind == "plc" {
                        vec![
                            "machine:press-1".into(),
                            "machine:feed-pump".into(),
                            "machine:oil-tank".into(),
                        ]
                    } else {
                        vec![format!("kind:{kind}"), "area:Pumping station".into()]
                    },
                    not_shown: findings.len().saturating_sub(limit.get()) as u64,
                    findings: {
                        findings.truncate(limit.get());
                        findings
                    },
                    decision: state.documents.get(*version).map(|(confirmed, by)| {
                        DocumentDecisionView {
                            confirmed: *confirmed,
                            by: by.clone(),
                            at_ms: at,
                        }
                    }),
                    digest: Self::document_digest(state, version).unwrap_or(digest(b"")),
                }
            })
            .take(limit.get())
            .collect();
        let passages = match search {
            Some(words) if words.to_lowercase().contains("alarm") => vec![DocumentPassageView {
                name: EXAMPLE_DOCUMENTS[1].0.into(),
                version: EXAMPLE_DOCUMENTS[1].2.into(),
                page: 2,
                text: "Motor and protection\nSpeed 740 to 1480 rpm\nBearing temperature 0 to 90 °C\nHigh temperature alarm at 80 °C\nLow flow alarm at 12 m3/h".into(),
                score: 412,
            }],
            _ => vec![],
        };
        DocumentsView {
            documents,
            not_shown: 0,
            passages,
            refused: vec![RefusedDocument {
                name: "scan-210b.pdf".into(),
                reason: "the PDF has no text layer (a scan); not read".into(),
            }],
            model: "hashed-ngram".into(),
            indexed: 14,
            index_bytes: 26_880,
        }
    }

    /// The simulated plant's writes (EXAMPLE): one point, one request waiting, two writes.
    fn writes(at: i64) -> WritesView {
        WritesView {
            points: vec![WritablePoint {
                alias: "speed-sp".into(),
                source: DEVICE.into(),
                address: "D:200".into(),
                minimum: Number(-100.0),
                maximum: Number(100.0),
                max_step: Number(10.0),
                ttl_ms: 600_000,
                business: false,
                unit: Some("%".into()),
                owner: Some(PointOwnership::Kyubi),
                deadband: None,
                fence: None,
                you_commission: false,
            }],
            approvers: 1,
            waiting: vec![WaitingWrite {
                id: "w-3".into(),
                source: DEVICE.into(),
                address: "D:200".into(),
                value: Number(45.0),
                by: "consumer-a".into(),
                at_ms: at - 120_000,
                expires_ms: at + 480_000,
                reason: "Next batch runs faster".into(),
                fields: Vec::new(),
                signed_by: Vec::new(),
                unit: Some("%".into()),
            }],
            last: vec![
                LastWrite {
                    id: "w-2".into(),
                    source: Some(DEVICE.into()),
                    address: Some("D:200".into()),
                    value: Some(Number(40.0)),
                    outcome: WriteOutcome::Confirmed,
                    at_ms: at - 3_600_000,
                    receipt: None,
                },
                LastWrite {
                    id: "w-1".into(),
                    source: Some(DEVICE.into()),
                    address: Some("D:200".into()),
                    value: Some(Number(120.0)),
                    outcome: WriteOutcome::Rejected,
                    at_ms: at - 7_200_000,
                    receipt: None,
                },
            ],
            not_kept: 0,
            policy: Some(SIMULATED_POLICY.into()),
            you_request: false,
            you_approve: false,
            approvals: Some(crate::fake_approvals::start(&["speed-sp".into()])),
            holds: Vec::new(),
        }
    }

    /// The simulated writes as `person` sees them.
    pub(crate) fn writes_for(&self, person: Option<&str>) -> Result<LookReply, Error> {
        let state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let mut view = state.writes.clone();
        crate::fake_approvals::seen_by(&mut view, person);
        Ok(LookReply::Writes(view))
    }

    /// The simulated plant's learning (EXAMPLE): a drive's normal ranges per state, a pump
    /// curve, and an energy model with one version approved and one waiting.
    fn learning(at: i64) -> LearningView {
        const DAY: i64 = 86_400_000;
        let range =
            |input: &str, unit: &str, state: i64, mean: f64, spread: f64, low: f64, high: f64| {
                LearnedRange {
                    display: Some(RangeDisplay {
                        unit: Some(unit.into()),
                        state_label: Some(if state == 0 { "Stopped" } else { "Running" }.into()),
                        outside: if input == "frequency" && state == 1 {
                            vec![
                                OutsideReading {
                                    machine: Some("VSD-1".into()),
                                    source: Some(DEVICE.into()),
                                    address: Some("VSD-1.frequency".into()),
                                    prior: Some([49.1, 50.8]),
                                    agrees: None,
                                    fault: None,
                                    seq: 801,
                                    at_ms: at - 6000,
                                    value: 51.3,
                                },
                                OutsideReading {
                                    machine: Some("VSD-1".into()),
                                    source: Some(DEVICE.into()),
                                    address: Some("VSD-1.frequency".into()),
                                    prior: Some([49.1, 50.8]),
                                    agrees: None,
                                    fault: None,
                                    seq: 802,
                                    at_ms: at - 4000,
                                    value: 51.5,
                                },
                                OutsideReading {
                                    machine: Some("VSD-1".into()),
                                    source: Some(DEVICE.into()),
                                    address: Some("VSD-1.frequency".into()),
                                    prior: Some([49.1, 50.8]),
                                    agrees: None,
                                    fault: None,
                                    seq: 803,
                                    at_ms: at - 2000,
                                    value: 51.6,
                                },
                            ]
                        } else {
                            vec![]
                        },
                    }),
                    input: input.into(),
                    state,
                    count: 1_200,
                    mean,
                    spread,
                    low,
                    high,
                }
            };
        let version = |n: u32, fit: f64, decision: Option<ModelDecisionView>| ModelVersionView {
            id: format!("{:032x}", 0x5ee_u128 + u128::from(n)),
            version: n,
            parameters: 3,
            held_out_fit: fit,
            held_out_loss: 1.0 - fit,
            held_out: 2_000,
            from_ms: at - 14 * DAY,
            to_ms: at - i64::from(3 - n) * DAY,
            decision,
        };
        let pack = |id: &str, label: &str, description: &str, kind: &str, inputs: &[&str]| {
            LearningPackView {
                id: id.into(),
                label: label.into(),
                description: description.into(),
                kind: kind.into(),
                inputs: inputs.iter().map(|s| (*s).to_owned()).collect(),
                state: None,
                target: None,
                ranges: vec![],
                outside: 0,
                curve: None,
                samples: 0,
                versions: vec![],
                last_run: None,
            }
        };
        LearningView {
            view: digest(b"simulated-learning"),
            packs: vec![
                LearningPackView {
                    state: Some("state".into()),
                    ranges: vec![
                        range("frequency", "Hz", 0, 0.1, 0.1, 0.0, 0.4),
                        range("frequency", "Hz", 1, 49.8, 0.4, 48.7, 51.6),
                        range("current", "A", 0, 0.3, 0.1, 0.1, 0.5),
                        range("current", "A", 1, 12.4, 0.9, 10.2, 14.7),
                    ],
                    outside: 3,
                    samples: 4_800,
                    ..pack(
                        "drive-behaviour",
                        "Drive behaviour",
                        "Normal or not, per operating state: frequency and current of each drive.",
                        "normal-range",
                        &["frequency", "current"],
                    )
                },
                LearningPackView {
                    target: Some("flow".into()),
                    samples: 4_320,
                    curve: Some(LearnedCurve {
                        units: Some(["rpm".into(), "m³/h".into()]),
                        a: 1.0,
                        b: 0.0,
                        c: 0.02,
                        r2: 0.98,
                        samples: 4_320,
                        bins: (0..10)
                            .map(|i| {
                                let x = f64::from(i) * 5.0 + 2.5;
                                (x, 0.02 * x * x + 1.0, 432)
                            })
                            .collect(),
                    }),
                    ..pack(
                        "pump-curve",
                        "Pump curve",
                        "Flow against speed for each pump; a reading off the curve is worth a look.",
                        "relation-curve",
                        &["speed"],
                    )
                },
                LearningPackView {
                    target: Some("power".into()),
                    samples: 5_000,
                    versions: vec![
                        version(
                            1,
                            0.97,
                            Some(ModelDecisionView {
                                approved: true,
                                by: "j.engineer".into(),
                                at_ms: at - 2 * DAY,
                            }),
                        ),
                        version(2, 0.99, None),
                    ],
                    last_run: Some(TrainingRunView {
                        started_ms: at - DAY,
                        finished_ms: at - DAY + 1_800,
                        samples: 5_000,
                        epochs: 200,
                        first_loss: 0.41,
                        last_loss: 0.012,
                    }),
                    ..pack(
                        "energy-per-machine",
                        "Energy per machine",
                        "Expected power from speed and load; the difference is energy to explain.",
                        "linear",
                        &["speed", "load"],
                    )
                },
            ],
        }
    }

    fn learning_reading<'a>(
        view: &'a mut LearningView,
        change: &LearningChangeRequest,
    ) -> Result<&'a mut OutsideReading, Error> {
        if change.candidate.digest != view.view {
            return Err(Error::Conflict);
        }
        let (LearningResource::Pack, LearningChange::Answer { seq, .. }) =
            (change.resource, &change.change)
        else {
            return Err(Error::Unsupported);
        };
        let sample = view
            .packs
            .iter_mut()
            .find(|p| p.id == change.candidate.id.as_str())
            .into_iter()
            .flat_map(|p| &mut p.ranges)
            .filter_map(|r| r.display.as_mut())
            .flat_map(|d| &mut d.outside)
            .find(|s| s.seq == *seq)
            .ok_or(Error::NotFound)?;
        if sample.fault.is_some() {
            return Err(Error::Conflict);
        }
        Ok(sample)
    }

    pub(crate) fn learning_review(
        &self,
        caller: &Caller,
        change: &LearningChangeRequest,
    ) -> Result<ReviewResult, Error> {
        caller.person.as_ref().ok_or(Error::Unauthorized)?;
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        Self::learning_reading(&mut state.learning, change)?;
        if state.learning_reviews.len() >= self.settings.jobs.get() {
            return Err(Error::TryLater);
        }
        let key = digest(
            &serde_json::to_vec(&(caller, change, state.next_job))
                .map_err(|_| Error::InvalidRequest)?,
        );
        state
            .learning_reviews
            .insert(*key.0.as_bytes(), (caller.clone(), change.clone()));
        Ok(ReviewResult::Ready(Review {
            digest: key,
            expires_at_ms: self
                .settings
                .at_ms
                .saturating_add(i64::try_from(self.settings.review_ms.get()).unwrap_or(i64::MAX)),
            approval_required: false,
            signing: None,
            command_id: None,
        }))
    }

    pub(crate) fn learning_apply(
        &self,
        caller: &Caller,
        reviewed: &Apply,
    ) -> Result<JobHandle, Error> {
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let key = reviewed.digest.0.as_bytes();
        let Some((owner, change)) = state.learning_reviews.get(key) else {
            return Err(Error::UnknownReview);
        };
        if owner != caller || !reviewed.approvals.is_empty() {
            return Err(Error::UnknownReview);
        }
        let change = change.clone();
        state.learning_reviews.remove(key);
        Self::learning_reading(&mut state.learning, &change)?;
        let job = self.job(&mut state, caller)?;
        if let LearningChange::Answer { fault, .. } = change.change {
            Self::learning_reading(&mut state.learning, &change)?.fault = Some(fault);
        }
        state.learning.view = reviewed.digest;
        Ok(job)
    }

    /// Ask for, approve or refuse a simulated write: checked like the gateway's screen intake.
    pub(crate) fn write_review(
        &self,
        caller: &Caller,
        change: &WriteChangeRequest,
    ) -> Result<ReviewResult, Error> {
        let person = caller.person.as_ref().ok_or(Error::Unauthorized)?.as_str();
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        if state.write_reviews.len() >= self.settings.jobs.get() {
            return Err(Error::TryLater);
        }
        let mut hasher = Sha256::new();
        hasher.update(serde_json::to_vec(&(caller, change)).map_err(|_| Error::InvalidRequest)?);
        hasher.update(state.next_job.to_be_bytes());
        hasher.update((state.write_reviews.len() as u64).to_be_bytes());
        let key: [u8; 32] = hasher.finalize().into();
        let writes = &state.writes;
        let signing = match &change.change {
            WriteChange::Request {
                point,
                value,
                reason,
                ..
            } => {
                if change.candidate.digest.0.to_string() != SIMULATED_POLICY {
                    return Err(Error::Conflict);
                }
                let found = writes
                    .points
                    .iter()
                    .find(|p| &p.alias == point && change.candidate.id.as_str() == point)
                    .ok_or(Error::NotFound)?;
                // The simulated point holds an Int16.
                if value.0.fract() != 0.0
                    || !(f64::from(i16::MIN)..=f64::from(i16::MAX)).contains(&value.0)
                    || reason.trim().is_empty()
                {
                    return Err(Error::InvalidRequest);
                }
                Some(crate::fake_approvals::write_signing(
                    writes,
                    person,
                    &key,
                    Signed::Write {
                        action: WriteAction::Request,
                        id: simulated_request_id(&key),
                        point: point.clone(),
                        encoding: "i16be".into(),
                        value: *value,
                        parameters: None,
                        unit: found.unit.clone(),
                        by: person.into(),
                        issued_at_ms: self.settings.at_ms,
                        expires_at_ms: self
                            .settings
                            .at_ms
                            .saturating_add(i64::try_from(found.ttl_ms).unwrap_or(0)),
                        gateway_policy: SIMULATED_POLICY.into(),
                        approval_policy: simulated_approval(writes),
                    },
                )?)
            }
            WriteChange::Approve { id } | WriteChange::Refuse { id } => {
                if change.candidate.digest.0.to_string() != SIMULATED_POLICY {
                    return Err(Error::Conflict);
                }
                if change.candidate.id.as_str() != id {
                    return Err(Error::InvalidRequest);
                }
                let waiting = writes
                    .waiting
                    .iter()
                    .find(|w| &w.id == id)
                    .ok_or(Error::NotFound)?;
                let point = writes
                    .points
                    .iter()
                    .find(|p| p.source == waiting.source && p.address == waiting.address)
                    .ok_or(Error::NotFound)?;
                Some(crate::fake_approvals::write_signing(
                    writes,
                    person,
                    &key,
                    Signed::Write {
                        action: if matches!(change.change, WriteChange::Approve { .. }) {
                            WriteAction::Approve
                        } else {
                            WriteAction::Refuse
                        },
                        id: waiting.id.clone(),
                        point: point.alias.clone(),
                        encoding: if waiting.fields.is_empty() {
                            "i16be".into()
                        } else {
                            "json".into()
                        },
                        value: waiting.value,
                        // The simulated business fields, as a sealed object would carry them.
                        parameters: (!waiting.fields.is_empty()).then(|| {
                            SealedBytes::Text(
                                serde_json::Value::Object(
                                    waiting
                                        .fields
                                        .iter()
                                        .map(|f| (f.name.clone(), f.value.clone().into()))
                                        .collect(),
                                )
                                .to_string(),
                            )
                        }),
                        unit: point.unit.clone(),
                        by: waiting.by.clone(),
                        issued_at_ms: waiting.at_ms,
                        expires_at_ms: waiting.expires_ms,
                        gateway_policy: SIMULATED_POLICY.into(),
                        approval_policy: simulated_approval(writes),
                    },
                )?)
            }
            other => {
                if change.candidate.id.as_str() != "approvals" {
                    return Err(Error::InvalidRequest);
                }
                crate::fake_approvals::review(writes, &state.approvals, person, other, &key)?
            }
        };
        state
            .write_reviews
            .insert(key, (caller.clone(), change.clone()));
        Ok(ReviewResult::Ready(Review {
            digest: Digest(kyubi_core::Hash32::from_bytes(key)),
            expires_at_ms: self
                .settings
                .at_ms
                .saturating_add(i64::try_from(self.settings.review_ms.get()).unwrap_or(i64::MAX)),
            approval_required: false,
            signing: signing.map(Box::new),
            command_id: match &change.change {
                WriteChange::Request { .. } => Some(simulated_request_id(&key)),
                WriteChange::Approve { id } | WriteChange::Refuse { id } => Some(id.clone()),
                _ => None,
            },
        }))
    }

    pub(crate) fn write_apply(
        &self,
        caller: &Caller,
        reviewed: &Apply,
    ) -> Result<JobHandle, Error> {
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let key = *reviewed.digest.0.as_bytes();
        match state.write_reviews.get(&key) {
            Some((owner, _)) if owner == caller && reviewed.approvals.is_empty() => {}
            _ => return Err(Error::UnknownReview),
        }
        let (_, change) = state
            .write_reviews
            .remove(&key)
            .ok_or(Error::UnknownReview)?;
        let person = caller
            .person
            .as_ref()
            .ok_or(Error::Unauthorized)?
            .as_str()
            .to_owned();
        // Every change but dropping a waiting policy change takes the person's key.
        let answer = reviewed.signature.as_ref();
        match &change.change {
            WriteChange::Request { .. }
            | WriteChange::Approve { .. }
            | WriteChange::Refuse { .. } => {
                crate::fake_approvals::signed(
                    &state.writes,
                    &state.approvals,
                    &person,
                    &key,
                    answer,
                )?;
            }
            other => {
                let State {
                    writes, approvals, ..
                } = &mut *state;
                crate::fake_approvals::apply(writes, approvals, &person, other, &key, answer)?;
                return self.job(&mut state, caller);
            }
        }
        let stopped = state.writes.approvals.as_ref().is_some_and(|a| a.stopped);
        let at = self.settings.at_ms;
        let writes = &mut state.writes;
        let ended = |writes: &mut WritesView, id: &str, outcome: WriteOutcome| {
            let asked = writes.waiting.iter().position(|w| w.id == id);
            let target = asked.map(|i| writes.waiting.remove(i));
            writes.last.insert(
                0,
                LastWrite {
                    id: id.to_owned(),
                    source: target.as_ref().map(|w| w.source.clone()),
                    address: target.as_ref().map(|w| w.address.clone()),
                    value: target.as_ref().map(|w| w.value),
                    outcome,
                    at_ms: at,
                    receipt: None,
                },
            );
        };
        match change.change {
            WriteChange::Request {
                point,
                value,
                reason,
                replace,
            } => {
                let found = writes
                    .points
                    .iter()
                    .find(|p| p.alias == point)
                    .cloned()
                    .ok_or(Error::NotFound)?;
                let busy = writes
                    .waiting
                    .iter()
                    .find(|w| w.source == found.source && w.address == found.address)
                    .map(|w| w.id.clone());
                let id = simulated_request_id(&key);
                match busy {
                    Some(old) if replace => ended(writes, &old, WriteOutcome::Cancelled),
                    Some(_) => {
                        ended(writes, &id, WriteOutcome::Rejected);
                        return self.job(&mut state, caller);
                    }
                    None => {}
                }
                writes.waiting.push(WaitingWrite {
                    id,
                    source: found.source,
                    address: found.address,
                    value,
                    by: person,
                    at_ms: at,
                    expires_ms: at.saturating_add(i64::try_from(found.ttl_ms).unwrap_or(0)),
                    reason,
                    fields: Vec::new(),
                    signed_by: Vec::new(),
                    unit: found.unit.clone(),
                });
            }
            WriteChange::Approve { id } => {
                let own = writes.waiting.iter().any(|w| w.id == id && w.by == person);
                // While the kill switch stops writes, an approved write is not sent.
                if stopped {
                    ended(writes, &id, WriteOutcome::NotSent);
                } else if own {
                    // A person never approves their own request: refused, as the gateway seals it.
                    ended(writes, &id, WriteOutcome::Rejected);
                } else {
                    ended(writes, &id, WriteOutcome::Confirmed);
                }
            }
            WriteChange::Refuse { id } => ended(writes, &id, WriteOutcome::Rejected),
            _ => return Err(Error::InvalidRequest),
        }
        self.job(&mut state, caller)
    }

    fn job(&self, state: &mut State, caller: &Caller) -> Result<JobHandle, Error> {
        if state.jobs.len() >= self.settings.jobs.get() {
            return Err(Error::TryLater);
        }
        let id = Name::new(format!("simulated-change-{}", state.next_job))?;
        state.next_job += 1;
        state.jobs.insert(
            id.clone(),
            (caller.clone(), Progress::Complete { result: None }),
        );
        Ok(JobHandle { id })
    }

    /// The simulated plant's flow: the running source reads, the stopped one does not.
    fn flows(&self) -> FlowsView {
        let at = self.settings.at_ms;
        const MINUTE: i64 = 60_000;
        FlowsView {
            at_ms: at,
            sources: vec![
                SourceFlowView {
                    source: DEVICE.into(),
                    window_readings: 600,
                    window_s: 60,
                    reconnects_24h: 1,
                    gaps_24h: 1,
                    missing_ms_24h: 42_000,
                    connected_since_ms: Some(at - 95 * MINUTE),
                    last_reading_ms: Some(at - 1_000),
                },
                SourceFlowView {
                    source: "simulated-stopped".into(),
                    window_readings: 0,
                    window_s: 60,
                    reconnects_24h: 0,
                    gaps_24h: 1,
                    missing_ms_24h: 0,
                    connected_since_ms: None,
                    last_reading_ms: Some(at - 30 * MINUTE),
                },
            ],
            outputs: vec![OutputFlowView {
                output: "simulated-output".into(),
                records_per_second: None,
                acknowledged: None,
                sends: OutputSends {
                    shapes: vec!["kokonoe-json".into()],
                    targets: vec![SendTarget {
                        label: "Topic".into(),
                        value: "plant/simulated-site".into(),
                    }],
                    batch_records: None,
                },
            }],
            not_tracked: 0,
        }
    }

    /// The EXAMPLE tags with what has been placed.
    fn named(state: &State, at_ms: i64) -> Vec<crate::tag_pattern::Item> {
        let mut items = crate::fake_tags::items(at_ms);
        for item in &mut items {
            if let Some(place) = state
                .placed
                .get(&(item.tag.device.clone(), item.tag.address.clone()))
            {
                item.placed = true;
                item.cells = crate::fake_tags::LEVELS
                    .iter()
                    .zip(place)
                    .map(|((level, _), value)| ((*level).to_owned(), value.clone()))
                    .collect();
            }
        }
        items
    }

    /// The pattern Site › Tags shows before a person changes it: read from the names, with the
    /// meanings the simulator suggests.
    fn read_pattern(
        &self,
        state: &State,
        items: &[crate::tag_pattern::Item],
    ) -> Result<NamePattern, Error> {
        let ask = self.tags_ask(state, None, TagShow::All, None, None, NonZeroUsize::MIN);
        let mut read = crate::tag_pattern::view(items, &ask)?.pattern;
        crate::fake_tags::suggested(&mut read);
        Ok(read)
    }

    fn tags_ask<'a>(
        &'a self,
        state: &State,
        pattern: Option<&'a NamePattern>,
        show: TagShow,
        search: Option<&'a str>,
        after: Option<&'a Name>,
        limit: NonZeroUsize,
    ) -> crate::tag_pattern::Ask<'a> {
        crate::tag_pattern::Ask {
            pattern,
            show,
            search,
            after,
            limit,
            levels: &self.tag_levels,
            profile: None,
            evidence: &self.tag_evidence,
            settings: &self.syntax,
            view: Self::view(state),
            hierarchy: &self.tag_hierarchy,
            measure: &crate::fake_tags::measure,
            needed: &[],
            site_wide: &[],
        }
    }

    /// What a placing places: each tag with its place, checked as the engine checks it.
    fn placing(&self, state: &State, edit: &MappingEdit) -> Result<Vec<Placing>, Error> {
        let items = Self::named(state, self.settings.at_ms);
        match edit {
            MappingEdit::Place {
                pattern,
                tags,
                count,
                digest: shown,
                cells,
                evidence: kind,
                fix_past_from,
            } => {
                if fix_past_from.is_some_and(|from| from > self.settings.at_ms) {
                    return Err(Error::InvalidRequest);
                }
                if !kind.is_empty() && !EVIDENCE.iter().any(|e| e.0 == kind) {
                    return Err(Error::InvalidRequest);
                }
                let pattern = crate::tag_pattern::pattern(pattern, &self.syntax)?;
                if cells
                    .keys()
                    .any(|c| !crate::fake_tags::LEVELS.iter().any(|(k, _)| k == c))
                    || cells
                        .values()
                        .any(|v| v.trim().is_empty() || v.chars().any(char::is_control))
                {
                    return Err(Error::InvalidRequest);
                }
                let chosen: Vec<&crate::tag_pattern::Item> = if tags.is_empty() {
                    crate::tag_pattern::fitting(&items, &pattern)
                } else {
                    tags.iter()
                        .map(|t| {
                            items
                                .iter()
                                .find(|i| &i.tag == t && !i.placed)
                                .ok_or(Error::NotFound)
                        })
                        .collect::<Result<_, _>>()?
                };
                // Exactly the tags shown, or nothing.
                if chosen.is_empty()
                    || chosen.len() as u64 != *count
                    || &crate::tag_pattern::digest(chosen.iter().map(|i| &i.tag)) != shown
                {
                    return Err(Error::Conflict);
                }
                chosen
                    .into_iter()
                    .map(|i| {
                        let place = if !cells.is_empty() {
                            crate::fake_tags::LEVELS
                                .iter()
                                .filter_map(|(k, _)| cells.get(*k).cloned())
                                .collect()
                        } else {
                            match pattern.place(&i.name) {
                                Ok(at) => at.into_iter().map(|(_, m)| m).collect(),
                                Err(_) if !i.place.is_empty() => i.place.clone(),
                                Err(_) => return Err(Error::InvalidRequest),
                            }
                        };
                        Ok(((i.tag.device.clone(), i.tag.address.clone()), place))
                    })
                    .collect()
            }
            MappingEdit::Unplace { tags } => {
                let undone: Vec<_> = tags
                    .iter()
                    .filter_map(|t| {
                        let key = (t.device.clone(), t.address.clone());
                        state.placed.contains_key(&key).then_some((key, Vec::new()))
                    })
                    .collect();
                if undone.is_empty() {
                    return Err(Error::NotFound);
                }
                Ok(undone)
            }
            _ => Ok(Vec::new()),
        }
    }

    fn edited(&self, state: &State, edit: &MappingEdit) -> Result<Vec<usize>, Error> {
        let find = |tag: &TagRef| {
            state
                .tags
                .iter()
                .position(|t| &t.tag == tag && !t.confirmed)
                .ok_or(Error::NotFound)
        };
        // A confirmation carries a listed evidence kind; one that needs a shift is accepted
        // only when the tag moved after the person was asked.
        let evidence = |kind: &str, asked: Option<i64>| match EVIDENCE.iter().find(|e| e.0 == kind)
        {
            Some((_, _, true)) if asked.is_none_or(|at| at > self.settings.at_ms) => {
                Err(Error::InvalidRequest)
            }
            Some(_) => Ok(()),
            None => Err(Error::InvalidRequest),
        };
        let of_machine =
            |machine: &str, tag: &Tag| tag.cells.get("equipment").is_some_and(|m| m == machine);
        match edit {
            MappingEdit::Place { .. } | MappingEdit::Unplace { .. } => {
                self.placing(state, edit)?;
                Ok(Vec::new())
            }
            MappingEdit::Confirm {
                tag,
                evidence: kind,
                asked_at_ms,
            } => {
                evidence(kind, *asked_at_ms)?;
                let at = find(tag)?;
                if !state.tags[at].problems().is_empty() {
                    return Err(Error::InvalidRequest);
                }
                Ok(vec![at])
            }
            MappingEdit::Correct {
                tag,
                cells,
                evidence: kind,
            } => {
                evidence(kind, None)?;
                if cells.keys().any(|c| !COLUMNS.iter().any(|(k, _)| k == c))
                    || cells.values().any(|v| v.chars().any(char::is_control))
                {
                    return Err(Error::InvalidRequest);
                }
                let at = find(tag)?;
                let mut after = state.tags[at].clone();
                after.cells.extend(cells.clone());
                if !after.problems().is_empty() {
                    return Err(Error::InvalidRequest);
                }
                Ok(vec![at])
            }
            MappingEdit::ConfirmLookAlikes {
                tag,
                evidence: kind,
            } => {
                evidence(kind, None)?;
                let at = find(tag)?;
                let shape = state.tags[at].shape();
                let all: Vec<usize> = (0..state.tags.len())
                    .filter(|i| !state.tags[*i].confirmed && state.tags[*i].shape() == shape)
                    .collect();
                if all.iter().any(|i| !state.tags[*i].problems().is_empty()) {
                    return Err(Error::InvalidRequest);
                }
                Ok(all)
            }
            MappingEdit::SetKind {
                machine,
                kind,
                evidence: how,
            } => {
                evidence(how, None)?;
                if !crate::fake_kinds::KINDS.contains(&kind.as_str()) {
                    return Err(Reason::KindUnknown.into());
                }
                // Every tag of the machine gets the kind, confirmed, as the engine does.
                let node =
                    crate::fake_links::plant_node(machine.as_str()).ok_or(Error::NotFound)?;
                Ok((0..state.tags.len())
                    .filter(|i| {
                        let tag = &state.tags[*i];
                        tag.rejected.is_none() && of_machine(&node.label, tag)
                    })
                    .collect())
            }
            MappingEdit::ConfirmSure {
                machine,
                evidence: kind,
            } => {
                evidence(kind, None)?;
                let all: Vec<usize> = (0..state.tags.len())
                    .filter(|i| {
                        let tag = &state.tags[*i];
                        !tag.confirmed
                            && tag.sure
                            && tag.rejected.is_none()
                            && of_machine(machine, tag)
                            && tag.problems().is_empty()
                    })
                    .collect();
                if all.is_empty() {
                    return Err(Error::NotFound);
                }
                Ok(all)
            }
            MappingEdit::ConfirmGroup {
                key,
                count,
                digest: shown,
                evidence: kind,
                fix_past_from,
            } => {
                evidence(kind, None)?;
                if fix_past_from.is_some_and(|from| from > self.settings.at_ms) {
                    return Err(Error::InvalidRequest);
                }
                let g = fake_groups(state);
                let rows = if key == "sure" {
                    g.sure
                } else {
                    g.likely
                        .into_iter()
                        .find(|l| &l.0 == key)
                        .map(|l| l.4)
                        .ok_or(Error::Conflict)?
                };
                if rows.is_empty()
                    || rows.len() as u64 != *count
                    || &group_digest(state, &rows) != shown
                {
                    return Err(Error::Conflict);
                }
                Ok(rows)
            }
            MappingEdit::Reject { tag, reason } => {
                if reason.trim().is_empty() || reason.chars().any(char::is_control) {
                    return Err(Error::InvalidRequest);
                }
                Ok(vec![find(tag)?])
            }
            MappingEdit::Maintenance { machine } => {
                let all: Vec<usize> = (0..state.tags.len())
                    .filter(|i| state.tags[*i].confirmed && of_machine(machine, &state.tags[*i]))
                    .collect();
                if all.is_empty() {
                    return Err(Error::NotFound);
                }
                Ok(all)
            }
        }
    }

    pub(crate) fn review(
        &self,
        caller: &Caller,
        change: &ContextChange,
    ) -> Result<ReviewResult, Error> {
        caller.person.as_ref().ok_or(Error::Unauthorized)?;
        if let Some(decision) = change.language_decision()? {
            return self
                .state
                .lock()
                .map_err(|_| Error::Unavailable)?
                .languages
                .review(caller, change.candidate.digest, decision, self.settings);
        }
        if let Some(relationship) = &change.relationship {
            let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
            let key = state.links.review(caller, change, relationship)?;
            return Ok(ReviewResult::Ready(Review {
                digest: Digest(kyubi_core::Hash32::from_bytes(key)),
                expires_at_ms: self.settings.at_ms.saturating_add(
                    i64::try_from(self.settings.review_ms.get()).unwrap_or(i64::MAX),
                ),
                approval_required: false,
                signing: None,
                command_id: None,
            }));
        }
        if let Some((version, confirmed)) = change.document_decision() {
            return self.review_document(caller, change, version, confirmed);
        }
        if let Some((code, confirmed)) = change.kind_rule_decision() {
            let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
            if change.edit.is_some() {
                return Err(Error::InvalidRequest);
            }
            if change.candidate.digest
                != crate::fake_kinds::digest(&state.kinds, &state.kinds_declined, &state.kind_rules)
            {
                return Err(Error::Conflict);
            }
            if !crate::fake_kinds::rules(&state.kinds, &state.kind_rules)
                .iter()
                .any(|r| r.contains == code)
            {
                return Err(Error::NotFound);
            }
            let mut hasher = Sha256::new();
            hasher.update(code.as_bytes());
            hasher.update((state.kind_rule_reviews.len() as u64).to_be_bytes());
            hasher.update(serde_json::to_vec(caller).map_err(|_| Error::InvalidRequest)?);
            let key: [u8; 32] = hasher.finalize().into();
            let digest = change.candidate.digest;
            state
                .kind_rule_reviews
                .insert(key, (caller.clone(), code, confirmed, digest));
            return Ok(ReviewResult::Ready(Review {
                digest: Digest(kyubi_core::Hash32::from_bytes(key)),
                expires_at_ms: self.settings.at_ms.saturating_add(
                    i64::try_from(self.settings.review_ms.get()).unwrap_or(i64::MAX),
                ),
                approval_required: false,
                signing: None,
                command_id: None,
            }));
        }
        if let Some(machine) = change.kind_decline() {
            let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
            if change.edit.is_some() {
                return Err(Error::InvalidRequest);
            }
            if change.candidate.digest
                != crate::fake_kinds::digest(&state.kinds, &state.kinds_declined, &state.kind_rules)
            {
                return Err(Error::Conflict);
            }
            let waiting = crate::fake_kinds::view(
                &state.kinds,
                &state.kinds_declined,
                &state.kind_rules,
                Self::view(&state),
                usize::MAX,
            )?;
            if !waiting
                .items
                .iter()
                .any(|p| p.machine.id == machine && p.best.is_some())
            {
                return Err(Error::NotFound);
            }
            let mut hasher = Sha256::new();
            hasher.update(machine.as_str().as_bytes());
            hasher.update((state.kind_reviews.len() as u64).to_be_bytes());
            hasher.update(serde_json::to_vec(caller).map_err(|_| Error::InvalidRequest)?);
            let key: [u8; 32] = hasher.finalize().into();
            let digest = change.candidate.digest;
            state
                .kind_reviews
                .insert(key, (caller.clone(), machine.as_str().to_owned(), digest));
            return Ok(ReviewResult::Ready(Review {
                digest: Digest(kyubi_core::Hash32::from_bytes(key)),
                expires_at_ms: self.settings.at_ms.saturating_add(
                    i64::try_from(self.settings.review_ms.get()).unwrap_or(i64::MAX),
                ),
                approval_required: false,
                signing: None,
                command_id: None,
            }));
        }
        let edit = change.edit.as_ref().ok_or(Error::Unsupported)?;
        if change.resource != ContextResource::Mapping || change.candidate.id.as_str() != "mapping"
        {
            return Err(Error::NotFound);
        }
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        if change.candidate.digest != Self::view(&state) {
            return Err(Error::Conflict);
        }
        self.edited(&state, edit)?;
        let mut hasher = Sha256::new();
        hasher.update(state.version.to_be_bytes());
        hasher.update(serde_json::to_vec(&(caller, edit)).map_err(|_| Error::InvalidRequest)?);
        hasher.update((state.reviews.len() as u64).to_be_bytes());
        let key: [u8; 32] = hasher.finalize().into();
        let expires = self
            .settings
            .at_ms
            .saturating_add(i64::try_from(self.settings.review_ms.get()).unwrap_or(i64::MAX));
        if state.reviews.len() >= self.settings.jobs.get() {
            return Err(Error::TryLater);
        }
        let version = state.version;
        state
            .reviews
            .insert(key, (caller.clone(), edit.clone(), version, expires));
        Ok(ReviewResult::Ready(Review {
            digest: Digest(kyubi_core::Hash32::from_bytes(key)),
            expires_at_ms: expires,
            approval_required: false,
            signing: None,
            command_id: None,
        }))
    }

    pub(crate) fn apply(&self, caller: &Caller, reviewed: &Apply) -> Result<JobHandle, Error> {
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let key = *reviewed.digest.0.as_bytes();
        let at_ms = self.settings.at_ms;
        if let Some(progress) = state.languages.apply(caller, reviewed, at_ms)? {
            let id = Name::new(format!("simulated-change-{}", state.next_job))?;
            state.next_job += 1;
            state.jobs.insert(id.clone(), (caller.clone(), progress));
            return Ok(JobHandle { id });
        }
        if reviewed.approvals.is_empty()
            && let Some(progress) = state.links.apply(caller, &key, at_ms)
        {
            let id = Name::new(format!("simulated-change-{}", state.next_job))?;
            state.next_job += 1;
            state.jobs.insert(id.clone(), (caller.clone(), progress));
            return Ok(JobHandle { id });
        }
        if let Some((owner, code, confirmed, digest)) = state.kind_rule_reviews.get(&key).cloned() {
            if &owner != caller || !reviewed.approvals.is_empty() {
                return Err(Error::UnknownReview);
            }
            state.kind_rule_reviews.remove(&key);
            let progress = if crate::fake_kinds::digest(
                &state.kinds,
                &state.kinds_declined,
                &state.kind_rules,
            ) == digest
            {
                state.kind_rules.insert(code, confirmed);
                Progress::Complete { result: None }
            } else {
                Progress::Failed {
                    error: Error::Conflict,
                }
            };
            let id = Name::new(format!("simulated-change-{}", state.next_job))?;
            state.next_job += 1;
            state.jobs.insert(id.clone(), (caller.clone(), progress));
            return Ok(JobHandle { id });
        }
        if let Some((owner, machine, digest)) = state.kind_reviews.get(&key).cloned() {
            if &owner != caller || !reviewed.approvals.is_empty() {
                return Err(Error::UnknownReview);
            }
            state.kind_reviews.remove(&key);
            let progress = if crate::fake_kinds::digest(
                &state.kinds,
                &state.kinds_declined,
                &state.kind_rules,
            ) == digest
            {
                state.kinds_declined.insert(machine);
                Progress::Complete { result: None }
            } else {
                Progress::Failed {
                    error: Error::Conflict,
                }
            };
            let id = Name::new(format!("simulated-change-{}", state.next_job))?;
            state.next_job += 1;
            state.jobs.insert(id.clone(), (caller.clone(), progress));
            return Ok(JobHandle { id });
        }
        if let Some((owner, version, confirmed, view)) = state.document_reviews.get(&key).cloned() {
            if &owner != caller || !reviewed.approvals.is_empty() {
                return Err(Error::UnknownReview);
            }
            state.document_reviews.remove(&key);
            let progress = if Self::document_digest(&state, &version) == Some(view) {
                let by = owner.person.as_ref().map_or("", |p| p.as_str()).to_owned();
                state.documents.insert(version, (confirmed, by));
                Progress::Complete { result: None }
            } else {
                Progress::Failed {
                    error: Error::Conflict,
                }
            };
            let id = Name::new(format!("simulated-change-{}", state.next_job))?;
            state.next_job += 1;
            state.jobs.insert(id.clone(), (caller.clone(), progress));
            return Ok(JobHandle { id });
        }
        match state.reviews.get(&key) {
            Some((owner, ..)) if owner == caller && reviewed.approvals.is_empty() => {}
            _ => return Err(Error::UnknownReview),
        }
        let (_, edit, version, _) = state.reviews.remove(&key).ok_or(Error::UnknownReview)?;
        if state.jobs.len() >= self.settings.jobs.get() {
            return Err(Error::TryLater);
        }
        let progress = if version != state.version {
            Progress::Failed {
                error: Error::Conflict,
            }
        } else {
            let touched = self.edited(&state, &edit)?;
            for (key, place) in self.placing(&state, &edit)? {
                if matches!(edit, MappingEdit::Unplace { .. }) {
                    state.placed.remove(&key);
                } else {
                    state.placed.insert(key, place);
                }
            }
            if let MappingEdit::SetKind { machine, kind, .. } = &edit {
                state
                    .kinds
                    .insert(machine.as_str().to_owned(), kind.clone());
            }
            if let MappingEdit::Correct { cells, .. } = &edit
                && let Some(&at) = touched.first()
            {
                state.tags[at].cells.extend(cells.clone());
            }
            for at in touched {
                let tag = &mut state.tags[at];
                match &edit {
                    MappingEdit::Reject { reason, .. } => {
                        tag.rejected = Some(reason.trim().to_owned());
                    }
                    MappingEdit::Maintenance { .. } => {
                        (tag.confirmed, tag.doubted) = (false, true);
                    }
                    _ => (tag.confirmed, tag.doubted, tag.rejected) = (true, false, None),
                }
            }
            state.version += 1;
            Progress::Complete { result: None }
        };
        let id = Name::new(format!("simulated-change-{}", state.next_job))?;
        state.next_job += 1;
        state.jobs.insert(id.clone(), (caller.clone(), progress));
        Ok(JobHandle { id })
    }

    /// The shipped schema packs of the repository.
    fn schema_dir() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/schema")
    }

    /// An uploaded pack checked exactly as the engine checks it (same crate).
    fn schema_check(company: &[String], text: &str) -> SchemaCheck {
        match kyubi_schema_choices::check_upload(
            &Self::schema_dir(),
            company,
            text,
            std::num::NonZeroUsize::new(1 << 20).unwrap_or(std::num::NonZeroUsize::MIN),
        ) {
            Ok(id) => SchemaCheck {
                id: Some(id),
                problem: None,
            },
            Err(problem) => SchemaCheck {
                id: None,
                problem: Some(problem),
            },
        }
    }

    /// Fixture schema packs; fixture words only.
    fn site_ask_held(state: &State, id: &str) -> bool {
        id.strip_prefix("simulated-site-ask-")
            .and_then(|n| n.parse::<u64>().ok())
            .is_some_and(|n| state.site_asks.contains_key(&n))
    }

    /// The edit is one the caller's own simulated Ask job proposed and not yet applied.
    fn check_site_ask(
        state: &State,
        caller: &Caller,
        job: &JobHandle,
        edit: &SetupEdit,
    ) -> Result<(), Error> {
        let (_, _, plan) = job
            .id
            .as_str()
            .strip_prefix("simulated-site-ask-")
            .and_then(|n| n.parse::<u64>().ok())
            .and_then(|n| state.site_asks.get(&n))
            .filter(|(owner, ..)| owner == caller)
            .ok_or(Error::NotFound)?;
        if !SitePlan::parse(plan)?.permits(edit) {
            return Err(Error::Refused(Reason::SetupValueInvalid));
        }
        let item = SitePlan::item(edit).ok_or(Error::Refused(Reason::SetupValueInvalid))?;
        if state
            .site_ask_spent
            .contains(&(job.id.as_str().to_owned(), item))
        {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    /// A simulated whole-site Ask: the offered choices the sentence names (an id in the words)
    /// and a site name in double quotes. It is a keyword reader, the simulator's stand-in for a
    /// model; the engine's own check of what a plan may propose is the real one.
    pub(crate) fn site_ask_start(
        &self,
        caller: &Caller,
        sentence: &str,
    ) -> Result<JobHandle, Error> {
        let sentence = sentence.trim();
        if sentence.is_empty() || sentence.chars().any(char::is_control) {
            return Err(Error::InvalidRequest);
        }
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let choices = Self::choices(&state.company_schemas);
        let said = sentence.to_lowercase();
        let named = |id: &str| said.contains(&id.to_lowercase());
        let adapters = |direction: Direction| {
            choices
                .adapters
                .iter()
                .filter(|a| a.direction == direction && named(&a.id))
                .map(|a| a.id.clone())
                .collect::<Vec<_>>()
        };
        let plan = SitePlan {
            name: sentence
                .split('"')
                .nth(1)
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_owned),
            template: choices
                .templates
                .iter()
                .find(|t| named(&t.id))
                .map(|t| t.id.clone()),
            schema: choices
                .schemas
                .iter()
                .find(|s| named(&s.id))
                .map(|s| s.id.clone()),
            sources: adapters(Direction::In),
            outputs: adapters(Direction::Out),
        };
        let text = serde_json::to_string(&plan).map_err(|_| Error::Unavailable)?;
        while state.site_asks.len() >= self.settings.jobs.get() {
            let Some(oldest) = state.site_asks.keys().next().copied() else {
                break;
            };
            state.site_asks.remove(&oldest);
        }
        let n = state.next_site_ask;
        state.next_site_ask += 1;
        state
            .site_asks
            .insert(n, (caller.clone(), sentence.to_owned(), text));
        Ok(JobHandle {
            id: Name::new(format!("simulated-site-ask-{n}"))?,
        })
    }

    /// The simulated Ask's draft: ready at once, its text the plan.
    pub(crate) fn site_ask_draft(
        &self,
        caller: &Caller,
        job: &JobHandle,
    ) -> Result<SchemaDraftView, Error> {
        let state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let (_, sentence, plan) = job
            .id
            .as_str()
            .strip_prefix("simulated-site-ask-")
            .and_then(|n| n.parse::<u64>().ok())
            .and_then(|n| state.site_asks.get(&n))
            .filter(|(owner, ..)| owner == caller)
            .ok_or(Error::NotFound)?;
        Ok(SchemaDraftView {
            sentence: sentence.clone(),
            state: AskState::Ready,
            text: Some(plan.clone()),
            provider: Some("Simulated".into()),
            elapsed_ms: 0,
            problem: None,
        })
    }

    fn choices(company: &[String]) -> SetupChoices {
        SetupChoices {
            // The shipped schema packs, built exactly as the engine builds them (same cards); none when the repository's packs are not beside it.
            schemas: kyubi_schema_choices::choices(
                &Self::schema_dir(),
                company,
                &[],
                None,
                &std::collections::BTreeMap::new(),
                // A pack file is read up to 1 MiB; every shipped pack is offered.
                std::num::NonZeroUsize::new(1 << 20).unwrap_or(std::num::NonZeroUsize::MIN),
                usize::MAX,
            )
            .unwrap_or_default(),
            adapters: [
                (
                    Direction::In,
                    "simulated-reader",
                    "Simulated reader",
                    "Reads the simulated press over its address and port.",
                ),
                (
                    Direction::Out,
                    "simulated-sender",
                    "Simulated sender",
                    "Sends sealed readings to the simulated broker.",
                ),
            ]
            .into_iter()
            .map(|(direction, id, label, description)| AdapterChoice {
                direction,
                id: id.into(),
                version: "1.0.0".into(),
                setup: Self::fixture_setup(id, label, description).with_essentials(),
                presentation: Some(Self::presentation(direction == Direction::In)),
            })
            .collect(),
            collector: Some("simulated-edge".into()),
            templates: Self::templates(),
        }
    }

    /// The shipped site templates, read from context/templates as the engine reads them (the
    /// fake reads the files directly; their checks are the engine's, tested there).
    #[allow(clippy::expect_used, reason = "shipped data")]
    fn templates() -> Vec<TemplateChoice> {
        let folder =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/templates");
        let mut files: Vec<_> = std::fs::read_dir(folder)
            .map(|entries| entries.filter_map(|e| e.ok().map(|e| e.path())).collect())
            .unwrap_or_default();
        files.sort();
        files
            .iter()
            .filter_map(|path| {
                let value: toml::Table =
                    toml::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
                let text = |key: &str| value.get(key).and_then(|v| v.as_str()).map(str::to_owned);
                let list = |v: Option<&toml::Value>| -> Vec<String> {
                    v.and_then(|v| v.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(str::to_owned))
                                .collect()
                        })
                        .unwrap_or_default()
                };
                let tables = |key: &str| {
                    value
                        .get(key)
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default()
                };
                Some(TemplateChoice {
                    id: text("id")?,
                    label: text("label")?,
                    description: text("description")?,
                    card: value.get("card").map(|card| Presentation {
                        icon: list(card.get("icon")),
                        tags: list(card.get("tags")),
                        group: None,
                    }),
                    schema: text("schema"),
                    machine_kinds: tables("machine_kinds")
                        .iter()
                        .map(|k| TemplateKind {
                            name: k
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .into(),
                            measures: list(k.get("measures")),
                        })
                        .collect(),
                    sources: list(value.get("sources")),
                    outputs: list(value.get("outputs")),
                    rules: tables("rules")
                        .iter()
                        .map(|r| StarterRule {
                            name: r
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .into(),
                            sentence: r
                                .get("sentence")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .into(),
                        })
                        .collect(),
                    stack: list(value.get("stack")),
                    samples: list(value.get("samples")),
                })
            })
            .collect()
    }

    /// Fixture setup fields: an address, a port, topic filters (a list) and a password reference.
    #[allow(clippy::expect_used, reason = "fixed fixture data")]
    fn fixture_setup(
        id: &str,
        label: &str,
        description: &str,
    ) -> kyubi_adapter_contract::connection_setup::SetupAdapter {
        serde_json::from_value(serde_json::json!({
            "id": id, "label": label, "description": description, "actions": [],
            "fields": [
                {"id": "host", "label": "Address", "help": "The device's address on the plant network.", "required": true, "max_bytes": 64, "kind": {"type": "text"}, "default": "127.0.0.1"},
                {"id": "port", "label": "Port", "help": "", "required": true, "max_bytes": 5, "kind": {"type": "unsigned", "min": 1, "max": 65535, "unit": ""}, "default": "5020"},
                {"id": "topics", "label": "Topic filters", "help": "JSON array; never # or $SYS", "required": false, "max_bytes": 512, "kind": {"type": "list", "element": "string", "unique": true}, "default": "[\"plant/#\"]"},
                {"id": "password", "label": "Password", "help": "Kept in Kyubi's secret store; never shown again.", "required": false, "max_bytes": 128, "kind": {"type": "reference"}}
            ]
        }))
        .expect("valid fixture setup")
    }

    /// Fixture browse: four points, as the simulated press declares them.
    #[allow(clippy::expect_used, reason = "fixed fixture data")]
    fn fixture_points() -> Vec<FoundPoint> {
        ["D:100", "D:101", "D:102", "M:7"]
            .into_iter()
            .map(|address| FoundPoint {
                channel: serde_json::from_value(serde_json::json!({"protocol": {"namespace": "simulated"}, "address": address, "encoding": "u16be"}))
                    .expect("valid fixture channel"),
                name: None,
                group: Some(if address.starts_with('M') { "Bits" } else { "Words" }.into()),
                path: vec![if address.starts_with('M') { "Bits" } else { "Words" }.into()],
                details: [("latest".to_owned(), if address.starts_with('M') { "true" } else { "1250" }.to_owned())]
                    .into(),
            })
            .collect()
    }

    fn setup_view(state: &State) -> Result<Digest, Error> {
        Ok(digest(
            &serde_json::to_vec(&state.setup).map_err(|_| Error::Unavailable)?,
        ))
    }

    /// The simulated set-up draft: the same edit rules as the engine, held in memory.
    pub(crate) fn setup_review(
        &self,
        caller: &Caller,
        change: &SetupChange,
    ) -> Result<ReviewResult, Error> {
        let person = caller.person.as_ref().ok_or(Error::Unauthorized)?;
        let edit = change.edit.as_ref().ok_or(Error::Unsupported)?;
        if change.resource != SetupResource::Draft || change.candidate.id.as_str() != "setup-draft"
        {
            return Err(Error::NotFound);
        }
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let view = Self::setup_view(&state)?;
        if change.candidate.digest != view {
            return Err(Error::Conflict);
        }
        if let Some(job) = &change.ask {
            edit.ask_review_step()?;
            Self::check_site_ask(&state, caller, job, edit)?;
        }
        if let SetupEdit::Schema { pack } = edit
            && !Self::choices(&state.company_schemas)
                .schemas
                .iter()
                .any(|s| &s.id == pack)
        {
            return Err(Error::NotFound);
        }
        // An uploaded pack is checked as the engine checks it; the edit is choosing it.
        let chosen = match edit {
            SetupEdit::SchemaUpload { text } => SetupEdit::Schema {
                pack: Self::schema_check(&state.company_schemas, text)
                    .id
                    .ok_or(Error::InvalidRequest)?,
            },
            other => other.clone(),
        };
        match &chosen {
            // Contract changes are checked when applied, against the contract in force.
            SetupEdit::ContractLine { .. }
            | SetupEdit::ContractLines { .. }
            | SetupEdit::ContractProposal { .. }
            | SetupEdit::ContractLanguage { .. }
            | SetupEdit::ContractTable { .. } => {}
            SetupEdit::SourceContractLine { source, .. }
            | SetupEdit::SourceContractLines { source, .. }
            | SetupEdit::SourceContractProposal { source, .. } => {
                let items = Self::named(&state, self.settings.at_ms);
                if !state.source_contracts.has(&items, source) {
                    return Err(Error::NotFound);
                }
            }
            _ => {
                let mut next = state.setup.edited(
                    &chosen,
                    person,
                    self.settings.at_ms,
                    self.settings.cell_bytes,
                    &Self::choices(&state.company_schemas).adapters,
                )?;
                if change.ask.is_some() {
                    next.mark_ask_edit(edit, &state.setup)?;
                }
            }
        }
        if state.setup_reviews.len() >= self.settings.jobs.get() {
            return Err(Error::TryLater);
        }
        let mut hasher = Sha256::new();
        hasher.update(view.0.as_bytes());
        hasher.update(
            serde_json::to_vec(&(caller, edit, &change.ask)).map_err(|_| Error::InvalidRequest)?,
        );
        hasher.update((state.setup_reviews.len() as u64).to_be_bytes());
        let key: [u8; 32] = hasher.finalize().into();
        state.setup_reviews.insert(
            key,
            (caller.clone(), edit.clone(), view, change.ask.clone()),
        );
        Ok(ReviewResult::Ready(Review {
            digest: Digest(kyubi_core::Hash32::from_bytes(key)),
            expires_at_ms: self
                .settings
                .at_ms
                .saturating_add(i64::try_from(self.settings.review_ms.get()).unwrap_or(i64::MAX)),
            approval_required: false,
            signing: None,
            command_id: None,
        }))
    }

    pub(crate) fn setup_apply(
        &self,
        caller: &Caller,
        reviewed: &Apply,
    ) -> Result<JobHandle, Error> {
        let mut state = self.state.lock().map_err(|_| Error::Unavailable)?;
        let key = *reviewed.digest.0.as_bytes();
        match state.setup_reviews.get(&key) {
            Some((owner, ..)) if owner == caller && reviewed.approvals.is_empty() => {}
            _ => return Err(Error::UnknownReview),
        }
        if state.jobs.len() >= self.settings.jobs.get() {
            return Err(Error::TryLater);
        }
        let (_, edit, view, ask) = state
            .setup_reviews
            .remove(&key)
            .ok_or(Error::UnknownReview)?;
        let from_ask = ask.is_some();
        let person = caller.person.as_ref().ok_or(Error::Unauthorized)?;
        // The Ask job's proposal is checked now and taken once it is going to be applied.
        let claimed = match &ask {
            Some(job) => Self::check_site_ask(&state, caller, job, &edit),
            None => Ok(()),
        };
        let progress = if let Err(error) = claimed {
            Progress::Failed { error }
        } else if view != Self::setup_view(&state)? {
            Progress::Failed {
                error: Error::Conflict,
            }
        } else {
            Self::claim_site_ask(&mut state, ask.as_ref(), &edit)?;
            let applied = (|| -> Result<Progress, Error> {
                #[cfg(test)]
                if tests_fail_after_claim::get() {
                    return Err(Error::Unavailable);
                }
                if matches!(
                    edit,
                    SetupEdit::SourceContractLine { .. }
                        | SetupEdit::SourceContractLines { .. }
                        | SetupEdit::SourceContractProposal { .. }
                ) {
                    // Applied as the engine applies it: reviewed against the contract in force.
                    let items = Self::named(&state, self.settings.at_ms);
                    let pattern = self.read_pattern(&state, &items)?;
                    match state
                        .source_contracts
                        .edit(&items, &pattern, &edit, person.as_str())
                    {
                        Ok(()) => Ok(Progress::Complete { result: None }),
                        Err(error) => Ok(Progress::Failed { error }),
                    }
                } else {
                    state.setup = match &edit {
                        // A simulated device: it answers on 127.0.0.1 only.
                        SetupEdit::Browse { id } => {
                            state.setup.browsed(id, Self::fixture_points())?
                        }
                        SetupEdit::Test { id } => {
                            let host = state
                                .setup
                                .connection(id)
                                .and_then(|c| c.values.get("host").cloned());
                            let ok = host.as_deref() == Some("127.0.0.1");
                            state.setup.tested(
                                id,
                                DraftTest {
                                    at_ms: self.settings.at_ms,
                                    ok,
                                    cause: (!ok)
                                        .then(|| "connect failed: connection refused".into()),
                                    // The simulated refusal is about the address.
                                    field: (!ok).then(|| "host".into()),
                                    settings: Self::setup_view(&state)?,
                                    preview: if ok {
                                        ["D:100", "D:101"]
                                            .into_iter()
                                            .map(|address| kyubi_engine_api::SeenReading {
                                                address: address.into(),
                                                value: "1250".into(),
                                                at_ms: self.settings.at_ms,
                                            })
                                            .collect()
                                    } else {
                                        vec![]
                                    },
                                },
                            )?
                        }
                        SetupEdit::Sign {} => {
                            state.setup.edited(
                                &edit,
                                person,
                                self.settings.at_ms,
                                self.settings.cell_bytes,
                                &Self::choices(&state.company_schemas).adapters,
                            )?;
                            state.setup.signing(DraftSign {
                                by: person.as_str().to_owned(),
                                at_ms: self.settings.at_ms,
                                ok: true,
                                cause: None,
                            })
                        }
                        SetupEdit::ContractLine {
                            output,
                            field,
                            part,
                        } => {
                            state.contracts.line(output, field, part.as_deref());
                            state.setup.clone()
                        }
                        SetupEdit::ContractLanguage { output, language } => {
                            state.contracts.language(output, language.as_deref())?;
                            state.setup.clone()
                        }
                        SetupEdit::ContractTable {
                            output,
                            table,
                            name,
                        } => {
                            state.contracts.table(output, table, name)?;
                            state.setup.clone()
                        }
                        SetupEdit::ContractLines { output, lines } => {
                            if lines.is_empty() {
                                return Err(Error::InvalidRequest);
                            }
                            state.contracts.lines(output, lines)?;
                            state.setup.clone()
                        }
                        SetupEdit::ContractProposal { output } => {
                            state.contracts.proposal(output);
                            state.setup.clone()
                        }
                        SetupEdit::SchemaUpload { text } => {
                            let pack = Self::schema_check(&state.company_schemas, text)
                                .id
                                .ok_or(Error::Conflict)?;
                            state.company_schemas.push(text.clone());
                            state.setup.edited(
                                &SetupEdit::Schema { pack },
                                person,
                                self.settings.at_ms,
                                self.settings.cell_bytes,
                                &Self::choices(&state.company_schemas).adapters,
                            )?
                        }
                        _ => {
                            let mut next = state.setup.edited(
                                &edit,
                                person,
                                self.settings.at_ms,
                                self.settings.cell_bytes,
                                &Self::choices(&state.company_schemas).adapters,
                            )?;
                            if from_ask {
                                next.mark_ask_edit(&edit, &state.setup)?;
                            }
                            next
                        }
                    };
                    Ok(Progress::Complete { result: None })
                }
            })();
            // A proposal that was not applied is not spent.
            if !matches!(applied, Ok(Progress::Complete { .. })) {
                Self::release_site_ask(&mut state, ask.as_ref(), &edit);
            }
            applied?
        };
        let id = Name::new(format!("simulated-change-{}", state.next_job))?;
        state.next_job += 1;
        state.jobs.insert(id.clone(), (caller.clone(), progress));
        Ok(JobHandle { id })
    }

    /// Take the Ask proposal's item, dropping items of jobs no longer held.
    fn claim_site_ask(
        state: &mut State,
        ask: Option<&JobHandle>,
        edit: &SetupEdit,
    ) -> Result<(), Error> {
        let Some(job) = ask else { return Ok(()) };
        let held: BTreeSet<String> = state
            .site_ask_spent
            .iter()
            .map(|(id, _)| id.clone())
            .filter(|id| Self::site_ask_held(state, id))
            .collect();
        state.site_ask_spent.retain(|(id, _)| held.contains(id));
        let item = SitePlan::item(edit).ok_or(Error::Refused(Reason::SetupValueInvalid))?;
        state
            .site_ask_spent
            .insert((job.id.as_str().to_owned(), item));
        Ok(())
    }

    /// Give the item back when the edit was not applied.
    fn release_site_ask(state: &mut State, ask: Option<&JobHandle>, edit: &SetupEdit) {
        if let (Some(job), Some(item)) = (ask, SitePlan::item(edit)) {
            state
                .site_ask_spent
                .remove(&(job.id.as_str().to_owned(), item));
        }
    }

    pub(crate) fn progress(&self, caller: &Caller, job: &JobHandle) -> Option<Progress> {
        let state = self.state.lock().ok()?;
        state
            .jobs
            .get(&job.id)
            .filter(|(owner, _)| owner == caller)
            .map(|(_, p)| p.clone())
    }
}

/// Test hook: makes an apply fail after its Ask item was claimed.
#[cfg(test)]
mod tests_fail_after_claim {
    use std::cell::Cell;

    thread_local!(static FAIL: Cell<bool> = const { Cell::new(false) });

    pub(super) fn get() -> bool {
        FAIL.with(Cell::get)
    }

    pub(super) fn set(on: bool) {
        FAIL.with(|f| f.set(on));
    }
}

/// The simulated plant's card tags, from its data file.
fn fake_group(reads: bool) -> String {
    #[derive(serde::Deserialize)]
    struct Groups {
        reads_group: String,
        writes_group: String,
    }
    // A bundled, reviewed file: a parse failure shows no group rather than failing the demo.
    toml::from_str::<Groups>(include_str!("fake_plant_tags.toml"))
        .map(|g| if reads { g.reads_group } else { g.writes_group })
        .unwrap_or_default()
}

fn fake_tags(reads: bool) -> Vec<String> {
    #[derive(serde::Deserialize)]
    struct Tags {
        reads: Vec<String>,
        writes: Vec<String>,
    }
    // A bundled, reviewed file: a parse failure shows no tags rather than failing the demo.
    toml::from_str::<Tags>(include_str!("fake_plant_tags.toml"))
        .map(|tags| if reads { tags.reads } else { tags.writes })
        .unwrap_or_default()
}

/// The shipped trend settings' `[limits]` table.
fn trend_limits() -> toml::Table {
    toml::from_str::<toml::Table>(include_str!("../../../config/trend.toml"))
        .ok()
        .and_then(|t| t.get("limits").and_then(toml::Value::as_table).cloned())
        .unwrap_or_default()
}

#[cfg(test)]
mod site_ask_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::num::{NonZeroU64, NonZeroUsize};

    fn plant() -> Plant {
        Plant::new(PlantSettings {
            at_ms: 1_800_000_000_000,
            refresh_ms: NonZeroU64::new(1000).unwrap(),
            page_items: NonZeroUsize::new(100).unwrap(),
            stale_after_ms: NonZeroU64::new(60_000).unwrap(),
            change_wait_ms: NonZeroU64::new(1000).unwrap(),
            card_values: NonZeroUsize::new(12).unwrap(),
            notice_ms: NonZeroU64::new(8000).unwrap(),
            confirm_tags: NonZeroUsize::new(100).unwrap(),
            review_ms: NonZeroU64::new(60_000).unwrap(),
            unsure_tags: NonZeroUsize::new(8).unwrap(),
            jobs: NonZeroUsize::new(16).unwrap(),
            cell_bytes: NonZeroUsize::new(256).unwrap(),
        })
    }

    fn alice() -> Caller {
        Caller {
            person: Some(Name::new("alice").unwrap()),
            role: Some(Name::new("operator").unwrap()),
        }
    }

    fn review(plant: &Plant, ask: Option<&JobHandle>, name: &str) -> Result<Digest, Error> {
        let digest = Plant::setup_view(&plant.state.lock().unwrap()).unwrap();
        let change = SetupChange {
            ask: ask.cloned(),
            resource: SetupResource::Draft,
            candidate: Artifact {
                id: Name::new("setup-draft").unwrap(),
                digest,
            },
            edit: Some(SetupEdit::SiteName { name: name.into() }),
        };
        match plant.setup_review(&alice(), &change)? {
            ReviewResult::Ready(review) => Ok(review.digest),
            _ => Err(Error::Unavailable),
        }
    }

    fn apply(plant: &Plant, digest: Digest) -> Progress {
        let job = plant
            .setup_apply(
                &alice(),
                &Apply {
                    digest,
                    approvals: vec![],
                    signature: None,
                },
            )
            .unwrap();
        plant.progress(&alice(), &job).unwrap()
    }

    #[test]
    fn an_ask_edit_whose_apply_fails_after_it_was_claimed_is_given_back() {
        let plant = plant();
        let job = plant.site_ask_start(&alice(), "call it \"East\"").unwrap();
        let digest = review(&plant, Some(&job), "East").unwrap();
        tests_fail_after_claim::set(true);
        let failed = plant.setup_apply(
            &alice(),
            &Apply {
                digest,
                approvals: vec![],
                signature: None,
            },
        );
        tests_fail_after_claim::set(false);
        assert_eq!(failed.err(), Some(Error::Unavailable));
        // The item was given back: the same edit is reviewed and applied.
        let again = review(&plant, Some(&job), "East").unwrap();
        assert!(matches!(apply(&plant, again), Progress::Complete { .. }));
    }

    #[test]
    fn a_stale_ask_edit_is_not_spent_and_can_be_applied_again() {
        let plant = plant();
        let job = plant.site_ask_start(&alice(), "call it \"East\"").unwrap();
        let stale = review(&plant, Some(&job), "East").unwrap();
        // Another edit changes the draft after the review was made.
        let other = review(&plant, None, "Other").unwrap();
        assert!(matches!(apply(&plant, other), Progress::Complete { .. }));
        assert!(matches!(
            apply(&plant, stale),
            Progress::Failed {
                error: Error::Conflict
            }
        ));
        // The proposal was not spent: the same edit is reviewed and applied again.
        let again = review(&plant, Some(&job), "East").unwrap();
        assert!(matches!(apply(&plant, again), Progress::Complete { .. }));
        // Applied once: now it is spent.
        assert_eq!(review(&plant, Some(&job), "East"), Err(Error::Conflict));
    }
}
