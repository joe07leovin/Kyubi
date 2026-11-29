//! The site's rule book: a read side of the rule records sealed in the site's definitions log
//! (kyubi-rules-contract owns the kinds). Nothing is kept beside the log: the book is replayed
//! from the records each time it is read, and every change is checked on the view it was made
//! on, then sealed as a record.
//!
//! Kyubi does not run rules yet. A rule's state is what was approved (running or paused); its
//! cards' `now`, `firing` and `would_have_fired` stay empty until the rules runtime reports
//! them, and Git stays empty until Git sync exists.

use kyubi_core::{Hash32, LogId, LogKind, Record};
use kyubi_engine_api as api;
use kyubi_rules_contract::rules::{
    BindingDefinition, Bytes, MAX_ASKED_BYTES, RuleDecision, RuleDefinition, RuleId, RuleOffer,
    RuleProposal, RuleRunState, RuleTests, RulesRecord, SiteId, binding_hash, definition_hash,
    tests_digest,
};
use kyubi_rules_lang::{
    document::{Document, Kind, Limits},
    pack::Pack,
};
use kyubi_wal::{LogMode, WalConfig, WalReader};
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

/// The rules pack shipped with Kyubi: how a rule version is read back for a person.
const PACK: &[u8] = include_bytes!("../../../rules-packs/default/pack.json");

/// The site's definitions log folder: beside the state store, as the mapping history is.
pub(crate) fn dir(config: &Path) -> PathBuf {
    kyubi_collector::definitions_log::dir(config)
}

fn unavailable(error: impl std::fmt::Display) -> api::Error {
    tracing::warn!("rule book: {error}");
    api::Error::Unavailable
}

fn log(config: &Path) -> Result<(PathBuf, WalConfig), api::Error> {
    let edge = kyubi_collector::channels::Channels::load(config)
        .and_then(|c| c.edge_id(None))
        .map_err(unavailable)?;
    let dir = dir(config);
    let wal = kyubi_collector::at_rest::chosen(WalConfig::builder(
        &dir,
        LogId {
            edge,
            kind: LogKind::Definitions,
        },
        LogMode::Sealing,
        Arc::new(kyubi_collector::log_view::NoAlarms),
    ))
    .build()
    .map_err(unavailable)?;
    Ok((dir, wal))
}

/// The rules pack shipped with Kyubi, for the runtime host.
///
/// # Errors
/// The shipped pack does not read (a build fault).
pub(crate) fn shipped_pack() -> anyhow::Result<Pack> {
    Ok(Pack::parse(PACK, PACK.len())?)
}

fn pack() -> Result<Pack, api::Error> {
    Pack::parse(PACK, PACK.len()).map_err(unavailable)
}

/// The bounds of a rule document read back: the site's own expression depth (its rules
/// runtime settings, else the shipped ones), the same the engine runs with.
fn limits(config: &Path) -> Limits {
    Limits {
        bytes: kyubi_collector::settings::bootstrap()
            .runtime
            .runtime_input_max_bytes
            .get(),
        depth: crate::runtime::settings(config).policy.expression_depth,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    Ask,
    File,
}

#[derive(Debug, Clone)]
struct Version {
    canonical: Vec<u8>,
    origin: Origin,
    asked: Option<api::RuleAsked>,
    approved_by: Option<String>,
    discarded: bool,
    at_ms: i64,
    /// Its tests as sealed (canonical JSON); empty when it has none.
    tests: Vec<u8>,
}

impl Version {
    fn waiting(&self) -> bool {
        self.approved_by.is_none() && !self.discarded
    }
}

#[derive(Debug, Default)]
struct Entry {
    versions: BTreeMap<u32, Version>,
    running: Option<u32>,
    /// Where the running version's definition was sealed: (record, chain hash).
    defined_at: Option<(u64, [u8; 32])>,
    paused: bool,
    since_ms: Option<i64>,
    /// Kyubi holds it until these tags exist (a pause of its own, sealed); empty when not held.
    held_for: Vec<String>,
    offered: BTreeSet<String>,
    /// A binding to this site is sealed (the engine runs the rule here).
    bound: bool,
    /// Over the hashes of this rule's records, in order.
    digest: Sha256,
}

impl Entry {
    fn view(&self) -> api::Digest {
        api::Digest(Hash32::from_bytes(self.digest.clone().finalize().into()))
    }
    fn waiting(&self) -> Option<u32> {
        self.versions
            .iter()
            .rev()
            .find(|(_, v)| v.waiting())
            .map(|(n, _)| *n)
    }
    fn state(&self) -> api::RuleState {
        match self.running {
            Some(_) if self.paused && !self.held_for.is_empty() => api::RuleState::Waiting,
            Some(_) if self.paused => api::RuleState::Paused,
            Some(_) => api::RuleState::Running,
            None => api::RuleState::Draft,
        }
    }
    /// The version a person sees first: the running one, else the newest waiting one.
    fn shown(&self) -> Option<(u32, &Version)> {
        self.running
            .or_else(|| self.waiting())
            .and_then(|n| self.versions.get(&n).map(|v| (n, v)))
    }
}

/// The book as replayed from the log.
#[derive(Debug)]
pub(crate) struct Book {
    /// The site's bounds on rule documents, read once with the book.
    limits: Limits,
    /// The log's last record hash; zero for an empty log.
    head: [u8; 32],
    /// This site in the engine's spelling; None when the edge id cannot be spelled so.
    site: Option<SiteId>,
    rules: BTreeMap<String, Entry>,
    /// The configuration the book was read for: tests run against its site.
    config: PathBuf,
}

impl Book {
    /// Replay the site's definitions log; an absent log is an empty book. A record that is not
    /// a rules record, or a damaged one, is refused, never guessed.
    pub(crate) fn read(config: &Path) -> Result<Self, api::Error> {
        let (dir, wal) = log(config)?;
        let mut book = Self {
            limits: limits(config),
            head: [0; 32],
            site: kyubi_collector::channels::Channels::load(config)
                .and_then(|c| c.edge_id(None))
                .ok()
                .and_then(|edge| crate::runtime::plans::site(edge.as_str())),
            rules: BTreeMap::new(),
            config: config.to_owned(),
        };
        if !dir.exists() {
            return Ok(book);
        }
        let reader = WalReader::open_detached(wal).map_err(unavailable)?;
        let page = crate::runtime::reads(config).page();
        let mut after = None;
        loop {
            let rows = reader
                .rows_since_blocking(after, page)
                .map_err(unavailable)?;
            let Some(last) = rows.last() else { break };
            after = Some(last.id());
            for row in &rows {
                let record = row
                    .record()
                    .open::<RulesRecord>()
                    .ok_or_else(|| {
                        unavailable("a record in the definitions log is not a rule record")
                    })?
                    .map_err(unavailable)?;
                book.fold(record, row.id().get(), row.hash());
            }
        }
        Ok(book)
    }

    fn fold(&mut self, record: RulesRecord, seq: u64, hash: &Hash32) {
        self.head = *hash.as_bytes();
        let id = match &record {
            RulesRecord::RuleDefinition(v) => v.rule_id.as_str(),
            RulesRecord::RuleProposal(v) => v.rule_id.as_str(),
            RulesRecord::RuleDecision(v) => v.rule_id.as_str(),
            RulesRecord::RuleRunState(v) => v.rule_id.as_str(),
            RulesRecord::RuleOffer(v) => v.rule_id.as_str(),
            RulesRecord::BindingDefinition(v) => v.rule_id.as_str(),
            RulesRecord::RuleTests(v) => v.rule_id.as_str(),
            _ => return,
        };
        let entry = self.rules.entry(id.to_owned()).or_default();
        entry.digest.update(hash.as_bytes());
        match record {
            RulesRecord::RuleDefinition(v) => {
                // An approved or restored version is defined for the engine; a version the
                // book does not know came from a rule file.
                entry.versions.entry(v.version).or_insert_with(|| Version {
                    canonical: v.canonical.0,
                    origin: Origin::File,
                    asked: None,
                    approved_by: Some(v.author),
                    discarded: false,
                    at_ms: 0,
                    tests: Vec::new(),
                });
                entry.running = Some(v.version);
                entry.defined_at = Some((seq, *hash.as_bytes()));
            }
            RulesRecord::BindingDefinition(_) => entry.bound = true,
            RulesRecord::RuleProposal(v) => {
                entry.versions.insert(
                    v.version,
                    Version {
                        canonical: v.canonical.0,
                        origin: Origin::Ask,
                        asked: Some(api::RuleAsked {
                            sentence: v.asked,
                            by: v.asked_by,
                            at_ms: v.at_ms,
                        }),
                        approved_by: None,
                        discarded: false,
                        at_ms: v.at_ms,
                        tests: Vec::new(),
                    },
                );
            }
            // A waiting version's tests, in place of its earlier ones; an approved version's
            // tests went into its definition and stay.
            RulesRecord::RuleTests(v) => {
                if let Some(version) = entry.versions.get_mut(&v.version)
                    && version.waiting()
                {
                    version.tests = v.canonical.0;
                }
            }
            RulesRecord::RuleDecision(v) => {
                if let Some(version) = entry.versions.get_mut(&v.version) {
                    if v.approved {
                        version.approved_by = Some(v.by);
                    } else {
                        version.discarded = true;
                    }
                }
            }
            RulesRecord::RuleRunState(v) => {
                entry.running = Some(v.running);
                entry.paused = v.paused;
                entry.since_ms = Some(v.at_ms);
                entry.held_for = held_for(&v);
            }
            RulesRecord::RuleOffer(v) => {
                entry
                    .offered
                    .extend(v.sites.iter().map(|s| s.as_str().to_owned()));
            }
            _ => {}
        }
    }

    fn view(&self) -> api::Digest {
        api::Digest(Hash32::from_bytes(self.head))
    }

    fn summary(
        &self,
        id: &str,
        entry: &Entry,
        pack: &Pack,
        live: Option<&crate::runtime::live::Live>,
    ) -> api::RuleSummary {
        let read = entry
            .shown()
            .and_then(|(_, v)| read(&v.canonical, pack, self.limits));
        // Firing only while it runs here: the runtime's latest results for it say so.
        let firing = entry.state() == api::RuleState::Running && live.is_some_and(|l| l.firing());
        api::RuleSummary {
            id: id.to_owned(),
            name: read
                .as_ref()
                .and_then(|r| r["about"].as_str())
                .unwrap_or(id)
                .to_owned(),
            state: if firing {
                api::RuleState::Firing
            } else {
                entry.state()
            },
            since_ms: if firing {
                live.and_then(|l| l.since_ms)
            } else {
                entry.since_ms
            },
            summary: read.as_ref().map_or_else(unreadable, |r| {
                crate::rules_ask::summary(r, pack, self.limits.depth)
            }),
            cross_site: read.as_ref().is_some_and(|r| r.get("cross_site").is_some()),
            waiting: entry.running.is_some() && entry.waiting().is_some(),
            waiting_for: entry.held_for.clone(),
        }
    }

    pub(crate) fn rules(&self, config: &Path, items: usize) -> Result<api::RulesView, api::Error> {
        let pack = pack()?;
        let live = crate::runtime::live::read(config);
        Ok(api::RulesView {
            view: self.view(),
            items: self
                .rules
                .iter()
                .take(items)
                .map(|(id, entry)| self.summary(id, entry, &pack, live.get(id)))
                .collect(),
        })
    }

    pub(crate) fn rule(&self, config: &Path, id: &str) -> Result<api::RuleView, api::Error> {
        let entry = self.rules.get(id).ok_or(api::Error::NotFound)?;
        let pack = pack()?;
        let (number, shown) = entry.shown().ok_or(api::Error::NotFound)?;
        let document = read(&shown.canonical, &pack, self.limits);
        let mut shown_cards = document
            .as_ref()
            .map(|r| cards(r, self.limits.depth))
            .unwrap_or_default();
        let lives = crate::runtime::live::read(config);
        let live = lives
            .get(id)
            .filter(|_| entry.state() == api::RuleState::Running);
        if let Some(live) = live.filter(|l| !l.truth.is_empty()) {
            let (met, of) = (live.met(), live.truth.len());
            let now = match (met, of) {
                (0, 1) => "not met".to_owned(),
                (_, 1) => "met".to_owned(),
                _ => format!("met for {met} of {of}"),
            };
            for card in &mut shown_cards.when {
                card.now = Some(now.clone());
                card.state = if met > 0 {
                    api::CardState::Met
                } else {
                    api::CardState::NotMet
                };
            }
            if let Some(first) = shown_cards.then.first_mut() {
                first.state = if met > 0 {
                    api::CardState::Done
                } else {
                    api::CardState::Idle
                };
            }
        }
        let site = kyubi_collector::channels::Channels::load(config)
            .and_then(|c| c.edge_id(None))
            .map(|e| e.to_string())
            .map_err(unavailable)?;
        let proposed = entry.running.and_then(|_| {
            let waiting = entry.waiting()?;
            let new = entry.versions.get(&waiting)?;
            let before = shown_cards.clone();
            let after = read(&new.canonical, &pack, self.limits)
                .map(|r| cards(&r, self.limits.depth))
                .unwrap_or_default();
            let (before, after) = diff(&before, &after);
            Some(api::RuleProposed {
                version: waiting,
                asked: new
                    .asked
                    .as_ref()
                    .map(|a| a.sentence.clone())
                    .unwrap_or_default(),
                before,
                after,
            })
        });
        let refused = lives.get(id).and_then(|l| l.refused.clone());
        let mut sites = vec![api::RuleSiteFit {
            site: site.clone(),
            box_name: site.clone(),
            this_site: true,
            fits: refused.is_none(),
            note: refused.clone().unwrap_or_else(|| {
                document
                    .as_ref()
                    .map(|r| readings(r).join(", "))
                    .unwrap_or_default()
            }),
            state: match entry.state() {
                _ if refused.is_some() => "can't run yet".into(),
                api::RuleState::Waiting => format!("{WAITING_FOR}{}", entry.held_for.join(", ")),
                api::RuleState::Paused => "paused".into(),
                api::RuleState::Draft => "waiting for approval".into(),
                _ => "running".into(),
            },
        }];
        sites.extend(entry.offered.iter().map(|other| api::RuleSiteFit {
            site: other.clone(),
            box_name: String::new(),
            this_site: false,
            fits: false,
            note: "offered; it is checked there when that site takes it".into(),
            state: "offered".into(),
        }));
        Ok(api::RuleView {
            view: entry.view(),
            rule: self.summary(id, entry, &pack, live),
            site,
            origin: match shown.origin {
                Origin::Ask => api::RuleOrigin::Ask,
                Origin::File => api::RuleOrigin::File,
            },
            version: number,
            approved_by: shown.approved_by.clone(),
            asked: shown.asked.clone(),
            when: shown_cards.when,
            only_if: shown_cards.only_if,
            then: shown_cards.then,
            tests: crate::runtime::trial::run(
                config,
                id,
                &shown.canonical,
                &crate::runtime::trial::parse(&shown.tests),
            ),
            would_have_fired: (entry.state() == api::RuleState::Draft)
                .then(|| crate::runtime::live::would_have_fired(config, id, &shown.canonical))
                .flatten()
                .map(|(days, at_ms)| api::WouldHaveFired { days, at_ms }),
            proposed,
            versions: entry
                .versions
                .iter()
                .rev()
                .map(|(n, v)| api::RuleVersion {
                    version: *n,
                    summary: read(&v.canonical, &pack, self.limits).map_or_else(unreadable, |r| {
                        crate::rules_ask::summary(&r, &pack, self.limits.depth)
                    }),
                    asked_by: v.asked.as_ref().map(|a| a.by.clone()),
                    approved_by: v.approved_by.clone(),
                    commit: None,
                    at_ms: v.at_ms,
                    running: entry.running == Some(*n),
                    from_git: false,
                })
                .collect(),
            git: None,
            file: Some(api::RuleFile {
                path: format!("rules/{id}.yaml"),
                text: String::from_utf8_lossy(&shown.canonical).into_owned(),
            }),
            sites,
        })
    }

    /// Check `change` by `person`; true when another person must approve it. Writes nothing.
    pub(crate) fn check(
        &self,
        person: &str,
        change: &api::RuleChangeRequest,
    ) -> Result<bool, api::Error> {
        let id = change.candidate.id.as_str();
        RuleId::new(id).map_err(|_| api::Error::from(api::Reason::RuleNameInvalid))?;
        let entry = self.rules.get(id).ok_or(api::Error::NotFound)?;
        if change.candidate.digest != entry.view() && change.candidate.digest != self.view() {
            return Err(api::Error::Conflict);
        }
        let version = |n: &u32| entry.versions.get(n).ok_or(api::Error::NotFound);
        match &change.change {
            api::RuleChange::Pause {} if entry.running.is_some() && !entry.paused => Ok(false),
            api::RuleChange::Resume {} if entry.running.is_some() && entry.paused => Ok(false),
            api::RuleChange::Pause {} | api::RuleChange::Resume {} => {
                Err(api::Error::from(api::Reason::RuleState))
            }
            api::RuleChange::Send { version: n } => {
                let v = version(n)?;
                if !v.waiting() {
                    return Err(api::Error::from(api::Reason::RuleState));
                }
                // A version that cannot run on this site is not approved.
                let site = self
                    .site
                    .as_ref()
                    .ok_or(api::Error::from(api::Reason::NoSite))?;
                let checked = crate::runtime::plans::check(
                    &[(id.to_owned(), v.canonical.clone())],
                    site,
                    &pack()?,
                    &crate::runtime::Settings::shipped().policy,
                );
                if let Some(reason) = checked.refused.get(id) {
                    tracing::info!("rule {id} version {n} cannot run here: {reason}");
                    return Err(api::Error::from(api::Reason::RuleCannotRunHere));
                }
                // A version whose tests do not all pass is not approved.
                let tests = crate::runtime::trial::parse(&v.tests);
                if !crate::runtime::trial::passed(&crate::runtime::trial::run(
                    &self.config,
                    id,
                    &v.canonical,
                    &tests,
                )) {
                    tracing::info!("rule {id} version {n}: its tests do not all pass");
                    return Err(api::Error::from(api::Reason::RuleTestsFail));
                }
                Ok(v.asked.as_ref().is_some_and(|a| a.by == person))
            }
            api::RuleChange::Discard { version: n } => {
                if version(n)?.waiting() {
                    Ok(false)
                } else {
                    Err(api::Error::from(api::Reason::RuleState))
                }
            }
            api::RuleChange::Restore { version: n } => {
                if version(n)?.approved_by.is_some() && entry.running != Some(*n) {
                    Ok(false)
                } else {
                    Err(api::Error::from(api::Reason::RuleState))
                }
            }
            api::RuleChange::Tests { version: n, tests } => {
                if !version(n)?.waiting() {
                    return Err(api::Error::from(api::Reason::RuleState));
                }
                crate::runtime::trial::check(tests, crate::runtime::settings(&self.config).tests)?;
                // Kept with the version; the person who approves it approves them.
                Ok(false)
            }
            api::RuleChange::Offer { sites } => {
                if entry.running.is_none() || sites.is_empty() {
                    return Err(api::Error::from(api::Reason::SitesInvalid));
                }
                let mut seen = BTreeSet::new();
                for site in sites {
                    SiteId::new(site.as_str())
                        .map_err(|_| api::Error::from(api::Reason::SitesInvalid))?;
                    if site.trim() != site
                        || site.chars().any(char::is_control)
                        || !seen.insert(site)
                    {
                        return Err(api::Error::from(api::Reason::SitesInvalid));
                    }
                }
                Ok(false)
            }
        }
    }

    /// The records that make `change`.
    fn records(
        &self,
        person: &str,
        change: &api::RuleChangeRequest,
        at_ms: i64,
    ) -> Result<Vec<RulesRecord>, api::Error> {
        let id = change.candidate.id.as_str();
        let entry = self.rules.get(id).ok_or(api::Error::NotFound)?;
        let rule_id =
            || RuleId::new(id).map_err(|_| api::Error::from(api::Reason::RuleNameInvalid));
        let run = |running: u32, paused: bool, reason: &str| -> Result<RulesRecord, api::Error> {
            Ok(RulesRecord::RuleRunState(RuleRunState {
                rule_id: rule_id()?,
                running,
                paused,
                by: person.into(),
                reason: reason.into(),
                at_ms,
            }))
        };
        let decide =
            |version: u32, approved: bool, reason: &str| -> Result<RulesRecord, api::Error> {
                Ok(RulesRecord::RuleDecision(RuleDecision {
                    rule_id: rule_id()?,
                    version,
                    approved,
                    by: person.into(),
                    reason: reason.into(),
                    at_ms,
                }))
            };
        let running = entry
            .running
            .ok_or(api::Error::from(api::Reason::RuleState));
        // The engine's definitions of `version`: the rule, and the first time, its binding here.
        let define = |version: u32, reason: &str| -> Result<Vec<RulesRecord>, api::Error> {
            let v = entry.versions.get(&version).ok_or(api::Error::NotFound)?;
            let mut out = vec![RulesRecord::RuleDefinition(RuleDefinition {
                rule_id: rule_id()?,
                version,
                previous: entry
                    .running
                    .and_then(|r| entry.versions.get(&r))
                    .map(|r| definition_hash(&r.canonical)),
                canonical: Bytes(v.canonical.clone()),
                def_hash: definition_hash(&v.canonical),
                tests_digest: tests_digest(&v.tests),
                author: person.into(),
                reason: reason.into(),
            })];
            if !entry.bound {
                let site = self
                    .site
                    .clone()
                    .ok_or(api::Error::from(api::Reason::NoSite))?;
                let text = crate::runtime::plans::binding(id, 1, &site);
                let canonical = Document::parse(Kind::Binding, &text, self.limits, &pack()?)
                    .and_then(|d| d.canonical_yaml())
                    .map_err(|_| api::Error::from(api::Reason::RuleTextInvalid))?;
                out.push(RulesRecord::BindingDefinition(BindingDefinition {
                    site,
                    rule_id: rule_id()?,
                    version: 1,
                    previous: None,
                    def_hash: binding_hash(&canonical),
                    canonical: Bytes(canonical),
                    author: person.into(),
                    reason: reason.into(),
                }));
            }
            Ok(out)
        };
        Ok(match &change.change {
            api::RuleChange::Pause {} => vec![run(running?, true, "pause")?],
            api::RuleChange::Resume {} => vec![run(running?, false, "resume")?],
            api::RuleChange::Send { version } => {
                let mut out = vec![decide(*version, true, "approved")?];
                out.extend(define(*version, "approved")?);
                out.push(run(*version, false, "approved")?);
                out
            }
            api::RuleChange::Discard { version } => vec![decide(*version, false, "discarded")?],
            api::RuleChange::Restore { version } => {
                let mut out = define(*version, "restore")?;
                out.push(run(*version, entry.paused, "restore")?);
                out
            }
            api::RuleChange::Tests { version, tests } => {
                let canonical = crate::runtime::trial::canonical(tests)?;
                vec![RulesRecord::RuleTests(RuleTests {
                    rule_id: rule_id()?,
                    version: *version,
                    tests_digest: tests_digest(&canonical),
                    canonical: Bytes(canonical),
                    by: person.into(),
                    at_ms,
                })]
            }
            api::RuleChange::Offer { sites } => {
                let mut sites = sites
                    .iter()
                    .map(|s| {
                        SiteId::new(s.as_str())
                            .map_err(|_| api::Error::from(api::Reason::SitesInvalid))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                sites.sort_by(|a, b| a.as_str().cmp(b.as_str()));
                vec![RulesRecord::RuleOffer(RuleOffer {
                    rule_id: rule_id()?,
                    version: running?,
                    sites,
                    by: person.into(),
                    at_ms,
                })]
            }
        })
    }
}

/// Who seals the run state when Kyubi itself holds or starts a rule.
const HELD_BY: &str = "kyubi";
/// How a hold's reason begins; the tags follow, comma separated.
const WAITING_FOR: &str = "waiting for ";

/// The tags a run state holds the rule for: Kyubi's own pause, read from its reason.
fn held_for(state: &RuleRunState) -> Vec<String> {
    if !state.paused || state.by != HELD_BY {
        return Vec::new();
    }
    state
        .reason
        .strip_prefix(WAITING_FOR)
        .map(|names| {
            names
                .split(", ")
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn unreadable() -> String {
    "Kyubi cannot read this version with its rules pack".into()
}

/// A version's document, or None when it does not read back with the shipped pack.
fn read(canonical: &[u8], pack: &Pack, limits: Limits) -> Option<Value> {
    let text = std::str::from_utf8(canonical).ok()?;
    Document::parse(Kind::Rule, text, limits, pack)
        .ok()
        .map(|d| d.value().clone())
}

/// The readings a rule uses, in plant words.
fn readings(rule: &Value) -> Vec<String> {
    rule["inputs"]
        .as_object()
        .into_iter()
        .flat_map(|inputs| inputs.values())
        .filter_map(|input| {
            let measure = input["measure"].as_str()?;
            let path: Vec<&str> = input["path"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|part| *part != "part")
                .collect();
            Some(if path.is_empty() {
                measure.to_owned()
            } else {
                format!("{} {measure}", path.join(" "))
            })
        })
        .collect()
}

#[derive(Debug, Clone, Default)]
struct Cards {
    when: Vec<api::RuleCard>,
    only_if: Vec<api::RuleCard>,
    then: Vec<api::RuleCard>,
}

fn card(text: String, detail: Option<String>) -> api::RuleCard {
    api::RuleCard {
        text,
        detail,
        now: None,
        state: api::CardState::Idle,
    }
}

/// When / Only if / Do as a person reads them.
fn cards(rule: &Value, depth: usize) -> Cards {
    let scope = rule["scope"]
        .get("for_each")
        .unwrap_or(&rule["scope"]["across"]);
    let detail = Some(readings(rule).join(", ")).filter(|d| !d.is_empty());
    let result = &rule["result"];
    let when = result["condition"]
        .as_str()
        .or_else(|| result["value"].as_str())
        .map(|c| card(crate::rules_ask::describe(c, rule, depth), detail.clone()))
        .into_iter()
        .collect();
    let only_if = scope["where"]
        .as_str()
        .map(|w| card(crate::rules_ask::describe(w, rule, depth), None))
        .into_iter()
        .collect();
    let outcome = match result["kind"].as_str() {
        Some("value") => "calculate a value",
        Some("event") => "report an event",
        Some("alarm") => "raise an alarm",
        _ => "raise a flag",
    };
    let name = result["name"].as_str().unwrap_or_default();
    let mut then = vec![card(
        if name.is_empty() {
            outcome.to_owned()
        } else {
            format!("{outcome}: {name}")
        },
        None,
    )];
    then.extend(
        rule["actions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|action| {
                let (operation, args) = action["do"].as_object()?.iter().next()?;
                Some(card(
                    format!("propose {}", operation.replace('_', " ")),
                    args["target"].as_str().map(str::to_owned),
                ))
            }),
    );
    Cards {
        when,
        only_if,
        then,
    }
}

/// The running version's card lines beside the proposed version's, slot by slot.
fn diff(before: &Cards, after: &Cards) -> (Vec<api::RuleDiffLine>, Vec<api::RuleDiffLine>) {
    let (mut old, mut new) = (Vec::new(), Vec::new());
    for (b, a) in [
        (&before.when, &after.when),
        (&before.only_if, &after.only_if),
        (&before.then, &after.then),
    ] {
        for at in 0..b.len().max(a.len()) {
            let line = |c: &api::RuleCard, change, was| api::RuleDiffLine {
                change,
                text: c.text.clone(),
                detail: c.detail.clone(),
                was,
            };
            match (b.get(at), a.get(at)) {
                (Some(x), Some(y)) if x.text == y.text => {
                    old.push(line(x, api::DiffChange::Same, None));
                    new.push(line(y, api::DiffChange::Same, None));
                }
                (Some(x), Some(y)) => {
                    old.push(line(x, api::DiffChange::Changed, None));
                    new.push(line(y, api::DiffChange::Changed, Some(x.text.clone())));
                }
                (Some(x), None) => old.push(line(x, api::DiffChange::Removed, None)),
                (None, Some(y)) => new.push(line(y, api::DiffChange::Added, None)),
                (None, None) => {}
            }
        }
    }
    (old, new)
}

/// The records as the log takes them.
fn records(records: Vec<RulesRecord>) -> Result<Vec<Record>, api::Error> {
    records
        .into_iter()
        // shape: a record the log cannot take (Kyubi's own; never a person's input).
        .map(|r| r.into_record().map_err(|_| api::Error::InvalidRequest))
        .collect()
}

impl Book {
    /// The running version of every rule, as promotion exports it: its canonical text and where
    /// its definition was sealed in `log` (`<edge>/definitions`).
    pub(crate) fn promotion_entries(&self, log: &str) -> Vec<kyubi_promotion::export::Entry> {
        self.rules
            .iter()
            .filter_map(|(id, entry)| {
                let version = entry.running?;
                let (record, chain) = entry.defined_at?;
                let canonical =
                    String::from_utf8(entry.versions.get(&version)?.canonical.clone()).ok()?;
                Some(kyubi_promotion::export::Entry {
                    kind: kyubi_promotion::file::Kind::Rule,
                    id: id.clone(),
                    version,
                    canonical,
                    sealed: kyubi_promotion::file::Sealed {
                        log: log.to_owned(),
                        record,
                        chain: kyubi_fs::hex::encode(&chain),
                    },
                })
            })
            .collect()
    }
}

/// `kyubi rules export <tree>`: the running rules as signed files in the working tree, with the
/// site's export key (made the first time; its public half is printed for the trust lists).
///
/// # Errors
/// The book, the key or the tree cannot be read or written, or the export is over budget.
pub(crate) fn export(config: &Path, tree: &Path) -> anyhow::Result<()> {
    let book = Book::read(config).map_err(|e| anyhow::anyhow!("the rule book: {e:?}"))?;
    let edge = kyubi_collector::channels::Channels::load(config)?.edge_id(None)?;
    let key_path = kyubi_collector::state::dir(config)
        .join("promotion")
        .join("export-key");
    let key = kyubi_promotion::key::load_or_make(&key_path)?;
    let public = kyubi_promotion::key::public_of(&key.pkcs8)?;
    let bounds = crate::runtime::promotion(config);
    let budget = kyubi_promotion::export::Budget {
        files: bounds.files.get(),
        bytes: bounds.bytes.get(),
    };
    let log = format!("{edge}/definitions");
    // Contracts and the schemas they were signed on go out with the rules, through the one
    // exporter: same signed files, same key, same budget. A contract that cannot go out is
    // said and left; it never stops the rules.
    let mut entries = book.promotion_entries(&log);
    match contract_entries(config, &log) {
        Ok((contracts, left)) => {
            entries.extend(contracts);
            for (output, why) in left {
                println!("contract of {output} not exported: {why}");
            }
        }
        Err(e) => println!("contracts not exported: {e:#}"),
    }
    let done = kyubi_promotion::export::export(tree, entries, &key, budget)?;
    for path in &done.written {
        println!("wrote {path}");
    }
    println!(
        "{} written, {} unchanged; signed by key {} (public {})",
        done.written.len(),
        done.unchanged,
        key.id,
        kyubi_fs::hex::encode(&public)
    );
    Ok(())
}

/// Every running output contract and the schema it was signed on, as promotion exports them.
#[expect(
    clippy::type_complexity,
    reason = "the entries and what was left out, with why"
)]
fn contract_entries(
    config: &Path,
    log: &str,
) -> anyhow::Result<(Vec<kyubi_promotion::export::Entry>, Vec<(String, String)>)> {
    let settings = kyubi_collector::output_contracts::mapping_settings()?;
    let sealed = |(record, chain): (u64, [u8; 32])| kyubi_promotion::file::Sealed {
        log: log.to_owned(),
        record,
        chain: kyubi_fs::hex::encode(&chain),
    };
    let mut entries = Vec::new();
    let (running, left) = kyubi_collector::output_contracts::replay(config, &settings)?.running();
    for running in running {
        entries.push(kyubi_promotion::export::Entry {
            kind: kyubi_promotion::file::Kind::Contract,
            id: running.output.clone(),
            version: running.version,
            canonical: running.contract,
            sealed: sealed(running.contract_sealed),
        });
        entries.push(kyubi_promotion::export::Entry {
            kind: kyubi_promotion::file::Kind::Schema,
            id: running.schema.0,
            version: running.schema.1,
            canonical: running.schema_canonical,
            sealed: sealed(running.schema_sealed),
        });
    }
    Ok((entries, left))
}

/// A rule's change in plain words: its cards (For each, When, Only if, Do) before and after.
struct RuleWords {
    pack: Pack,
    limits: Limits,
}

impl kyubi_promotion::check::Explain for RuleWords {
    fn explain(
        &self,
        _kind: kyubi_promotion::file::Kind,
        before: Option<&str>,
        after: &str,
    ) -> Result<Vec<String>, String> {
        let words = |text: &str| -> Result<Vec<String>, String> {
            let rule = Document::parse(Kind::Rule, text, self.limits, &self.pack)
                .map_err(|e| e.to_string())?
                .value()
                .clone();
            let cards = cards(&rule, self.limits.depth);
            let mut lines = Vec::new();
            for (name, group) in [
                ("When", &cards.when),
                ("Only if", &cards.only_if),
                ("Do", &cards.then),
            ] {
                lines.extend(group.iter().map(|c| format!("{name}: {}", c.text)));
            }
            Ok(lines)
        };
        let now = words(after)?;
        let was = before
            .map(words)
            .transpose()
            .unwrap_or_default()
            .unwrap_or_default();
        if was.is_empty() {
            return Ok(now.into_iter().map(|l| format!("new: {l}")).collect());
        }
        Ok(now
            .iter()
            .filter(|l| !was.contains(l))
            .map(|l| format!("now: {l}"))
            .chain(
                was.iter()
                    .filter(|l| !now.contains(l))
                    .map(|l| format!("was: {l}")),
            )
            .collect())
    }
}

/// `kyubi rules promote-check <from> <to>`: what promoting the rules of the working tree `from`
/// into `to` changes, in plain words, every file checked against `to`'s trust list. Fails when
/// anything cannot be promoted.
///
/// # Errors
/// A tree or the trust list cannot be read, or something cannot be promoted.
pub(crate) fn promote_check(config: &Path, from: &Path, to: &Path) -> anyhow::Result<()> {
    let strict = kyubi_strict::Limits::shipped();
    let trust_path = to.join(kyubi_promotion::trust::FILE);
    let trust = kyubi_promotion::trust::read(
        &std::fs::read_to_string(&trust_path)
            .map_err(|e| anyhow::anyhow!("{}: {e}", trust_path.display()))?,
        strict,
    )
    .map_err(|e| anyhow::anyhow!("{}: {e}", trust_path.display()))?;
    let words = RuleWords {
        pack: pack().map_err(|e| anyhow::anyhow!("the rules pack: {e:?}"))?,
        limits: limits(config),
    };
    let report = kyubi_promotion::check::check(
        from,
        to,
        &trust,
        strict,
        &words,
        kyubi_promotion::check::Budget {
            files: crate::runtime::promotion(config).files.get(),
        },
    )?;
    for change in &report.changes {
        let (now, was) = change.versions;
        let version = |v: Option<u32>| v.map_or("none".to_owned(), |v| v.to_string());
        println!(
            "{} ({} -> {}){}",
            change.path,
            version(was),
            version(now),
            if change.passes {
                ""
            } else {
                ": CANNOT BE PROMOTED"
            }
        );
        for line in &change.words {
            println!("  {line}");
        }
    }
    for (path, why) in &report.refused {
        println!("{path}: REFUSED: {why}");
    }
    anyhow::ensure!(report.passes(), "the promotion does not pass");
    println!("{} changes, all may be promoted", report.changes.len());
    Ok(())
}

/// `kyubi rules drift <tree>`: the running rules against the environment's tree (its trust list
/// at its root). Prints each rule's state; nothing is applied. Fails when a person must decide
/// one (behind, or changed outside review), so a schedule can raise it.
///
/// # Errors
/// The book, the tree or its trust list cannot be read, or a rule needs a decision.
pub(crate) fn drift(config: &Path, tree: &Path) -> anyhow::Result<()> {
    let strict = kyubi_strict::Limits::shipped();
    let trust_path = tree.join(kyubi_promotion::trust::FILE);
    let trust = kyubi_promotion::trust::read(
        &std::fs::read_to_string(&trust_path)
            .map_err(|e| anyhow::anyhow!("{}: {e}", trust_path.display()))?,
        strict,
    )
    .map_err(|e| anyhow::anyhow!("{}: {e}", trust_path.display()))?;
    let book = Book::read(config).map_err(|e| anyhow::anyhow!("the rule book: {e:?}"))?;
    let edge = kyubi_collector::channels::Channels::load(config)?.edge_id(None)?;
    let running = book.promotion_entries(&format!("{edge}/definitions"));
    let found = kyubi_promotion::drift::drift(
        kyubi_promotion::file::Kind::Rule,
        &running,
        tree,
        &trust,
        strict,
        crate::runtime::promotion(config).files.get(),
    )?;
    for item in &found {
        let mark = if item.needs_a_decision() {
            "DECIDE"
        } else {
            "ok"
        };
        println!("{mark}: {}", item.words);
    }
    let decide = found.iter().filter(|d| d.needs_a_decision()).count();
    anyhow::ensure!(decide == 0, "{decide} rules need a decision");
    Ok(())
}

/// Who a version offered by central was asked by, in the book.
const CENTRAL: &str = "central";

/// What became of a version offered by central on this site.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Received {
    /// Sealed as a waiting version: a Decision for a person here.
    Waiting(String, u32),
    /// The same offer already waits (or was decided) here as this version: the same Decision.
    Already(String, u32),
}

/// `kyubi rules receive <file>`: a rule version central offers this site, as a signed definition
/// file. Checked against the site's trust list for central, re-parsed, and sealed as a waiting
/// version: nothing runs until a person here sends it (the rule book's review). The site's
/// binding of the rule (its own points and values) is not in the file and stays as it is.
///
/// # Errors
/// The trust list or the file cannot be read, the file is refused, or the site already holds as
/// many waiting offers as it may.
pub(crate) fn receive(config: &Path, file: &Path, at_ms: i64) -> anyhow::Result<Received> {
    receive_within(
        config,
        file,
        at_ms,
        crate::runtime::promotion(config).waiting_from_central.get(),
    )
}

fn receive_within(config: &Path, file: &Path, at_ms: i64, most: usize) -> anyhow::Result<Received> {
    let strict = kyubi_strict::Limits::shipped();
    let trust_path = kyubi_collector::state::dir(config)
        .join("promotion")
        .join("central-trust.yaml");
    let trust = kyubi_promotion::trust::read(
        &std::fs::read_to_string(&trust_path)
            .map_err(|e| anyhow::anyhow!("{}: {e}", trust_path.display()))?,
        strict,
    )
    .map_err(|e| anyhow::anyhow!("{}: {e}", trust_path.display()))?;
    let text = kyubi_fs::read_bounded(
        file,
        std::num::NonZeroUsize::new(strict.bytes.max(1)).unwrap_or(std::num::NonZeroUsize::MIN),
    )
    .map_err(|e| anyhow::anyhow!("{}: {e}", file.display()))?;
    let text =
        String::from_utf8(text).map_err(|_| anyhow::anyhow!("{}: not text", file.display()))?;
    let definition = kyubi_promotion::file::read(&text, strict, &trust)
        .map_err(|e| anyhow::anyhow!("{}: refused: {e}", file.display()))?;
    anyhow::ensure!(
        definition.kind == kyubi_promotion::file::Kind::Rule,
        "{}: refused: a site receives rules from central, not a {}",
        file.display(),
        definition.kind.as_str()
    );
    let sentence = format!(
        "central offers {} version {} (hash {}, key {})",
        definition.id,
        definition.version,
        &definition.hash[..16.min(definition.hash.len())],
        definition.key
    );
    let book = Book::read(config).map_err(|e| anyhow::anyhow!("the rule book: {e:?}"))?;
    let same = book.rules.get(&definition.id).and_then(|entry| {
        entry
            .versions
            .iter()
            .find(|(_, v)| v.asked.as_ref().is_some_and(|a| a.sentence == sentence))
            .map(|(n, _)| *n)
    });
    if let Some(version) = same {
        return Ok(Received::Already(definition.id, version));
    }
    let waiting = book
        .rules
        .values()
        .flat_map(|e| e.versions.values())
        .filter(|v| v.waiting() && v.asked.as_ref().is_some_and(|a| a.by == CENTRAL))
        .count();
    anyhow::ensure!(
        waiting < most,
        "this site already holds {waiting} offers from central waiting for a decision; \
         decide some before more are received"
    );
    let log = kyubi_collector::definitions_log::Writing::definitions(config);
    let (id, version) = kyubi_base::role::RuleBook::propose(
        &Kept,
        &log,
        CENTRAL,
        &sentence,
        definition.canonical.as_bytes(),
        at_ms,
    )
    .map_err(|e| anyhow::anyhow!("{}: refused: {e:?}", file.display()))?;
    Ok(Received::Waiting(id, version))
}

/// The rules role's rule book port.
pub(crate) struct Kept;

impl kyubi_base::role::RuleBook for Kept {
    fn rules(&self, config: &Path, items: usize) -> Result<api::RulesView, api::Error> {
        Book::read(config)?.rules(config, items)
    }

    fn rule(&self, config: &Path, id: &str) -> Result<api::RuleView, api::Error> {
        Book::read(config)?.rule(config, id)
    }

    fn check(
        &self,
        config: &Path,
        person: &str,
        change: &api::RuleChangeRequest,
    ) -> Result<bool, api::Error> {
        Book::read(config)?.check(person, change)
    }

    fn record(
        &self,
        log: &kyubi_collector::definitions_log::Writing,
        person: &str,
        change: &api::RuleChangeRequest,
        at_ms: i64,
    ) -> Result<(), api::Error> {
        log.seal_if(
            || {
                let book = Book::read(log.config())?;
                if book.check(person, change)? {
                    return Err(api::Error::ApprovalRequired);
                }
                Ok((records(book.records(person, change, at_ms)?)?, ()))
            },
            unavailable,
        )
    }

    fn moment(
        &self,
        config: &Path,
        from_ms: i64,
        to_ms: i64,
    ) -> Result<api::RuleMomentView, api::Error> {
        crate::runtime::trial::moment(config, from_ms, to_ms)
    }

    fn hold(
        &self,
        log: &kyubi_collector::definitions_log::Writing,
        rule: &str,
        waiting_for: &[String],
        at_ms: i64,
    ) -> Result<bool, api::Error> {
        let rule_id =
            RuleId::new(rule).map_err(|_| api::Error::from(api::Reason::RuleNameInvalid))?;
        if waiting_for
            .iter()
            .any(|n| n.is_empty() || n.contains(", ") || n.chars().any(char::is_control))
        {
            return Err(api::Error::from(api::Reason::ValueNotPlain));
        }
        // `None`: nothing to seal (no change); `Some`: refused.
        let sealed = log.seal_if(
            || {
                let book = Book::read(log.config()).map_err(Some)?;
                let entry = book.rules.get(rule).ok_or(Some(api::Error::NotFound))?;
                let running = entry
                    .running
                    .ok_or(Some(api::Error::from(api::Reason::RuleState)))?;
                let held = !entry.held_for.is_empty();
                let state = if waiting_for.is_empty() {
                    // Only Kyubi's own hold is lifted here; a person's pause stays theirs.
                    if !held {
                        return Err(None);
                    }
                    RuleRunState {
                        rule_id,
                        running,
                        paused: false,
                        by: HELD_BY.into(),
                        reason: format!("started: {} now in the model", entry.held_for.join(", ")),
                        at_ms,
                    }
                } else {
                    // A person's pause is not turned into a hold; the same hold is not sealed twice.
                    if (entry.paused && !held) || entry.held_for == waiting_for {
                        return Err(None);
                    }
                    RuleRunState {
                        rule_id,
                        running,
                        paused: true,
                        by: HELD_BY.into(),
                        reason: format!("{WAITING_FOR}{}", waiting_for.join(", ")),
                        at_ms,
                    }
                };
                Ok((
                    records(vec![RulesRecord::RuleRunState(state)]).map_err(Some)?,
                    (),
                ))
            },
            |e| Some(unavailable(e)),
        );
        match sealed {
            Ok(()) => Ok(true),
            Err(None) => Ok(false),
            Err(Some(e)) => Err(e),
        }
    }

    fn propose(
        &self,
        log: &kyubi_collector::definitions_log::Writing,
        person: &str,
        sentence: &str,
        file: &[u8],
        at_ms: i64,
    ) -> Result<(String, u32), api::Error> {
        if sentence.len() > MAX_ASKED_BYTES {
            return Err(api::Error::from(api::Reason::TooLong));
        }
        let text = std::str::from_utf8(file)
            .map_err(|_| api::Error::from(api::Reason::RuleTextInvalid))?;
        let document = Document::parse(Kind::Rule, text, limits(log.config()), &pack()?)
            .map_err(|_| api::Error::from(api::Reason::RuleTextInvalid))?;
        let id = document.value()["id"]
            .as_str()
            .ok_or(api::Error::from(api::Reason::RuleTextInvalid))?
            .to_owned();
        let rule_id =
            RuleId::new(id.as_str()).map_err(|_| api::Error::from(api::Reason::RuleNameInvalid))?;
        log.seal_if(
            || {
                let book = Book::read(log.config())?;
                let version = book
                    .rules
                    .get(&id)
                    .and_then(|e| e.versions.keys().next_back().copied())
                    .unwrap_or(0)
                    .checked_add(1)
                    .ok_or(api::Error::from(api::Reason::RuleTextInvalid))?;
                // The document carries the book's version, so the engine's definition and the book
                // agree on it.
                let mut value = document.value().clone();
                value["version"] = serde_json::json!(version);
                let canonical = serde_json::to_string(&value)
                    .ok()
                    .and_then(|json| {
                        Document::from_json(Kind::Rule, &json, limits(log.config()), &pack().ok()?)
                            .ok()
                    })
                    .and_then(|d| d.canonical_yaml().ok())
                    .ok_or(api::Error::from(api::Reason::RuleTextInvalid))?;
                let proposal = records(vec![RulesRecord::RuleProposal(RuleProposal {
                    rule_id,
                    version,
                    def_hash: definition_hash(&canonical),
                    canonical: Bytes(canonical),
                    asked: sentence.into(),
                    asked_by: person.into(),
                    at_ms,
                })])?;
                Ok((proposal, (id, version)))
            },
            unavailable,
        )
    }
}

/// The shipped pack, for tests elsewhere in the role.
#[cfg(test)]
pub(crate) fn tests_pack() -> Pack {
    Pack::parse(PACK, PACK.len()).unwrap()
}

#[cfg(test)]
#[path = "book_tests.rs"]
mod tests;
