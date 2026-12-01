//! The front door's engine ports over this engine, built at the composition root so moving the
//! engine out of `kyubi-bin` later changes no caller. Every view reuses what the command line
//! already shows: sources as `kyubi status`, readings as `kyubi read`, the plant tree as
//! `kyubi model show`, unsure tags as the stored pre-fill, unknown words as `mapping import`.
//! A mapping edit is written as a draft and stored by `mapping import` itself (one path).
use std::{
    collections::{BTreeMap, HashMap},
    num::{NonZeroU64, NonZeroUsize},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

use anyhow::{Context as _, anyhow};
use async_trait::async_trait;
use kyubi_adapter_contract::operations::{Freshness, LinkState, StatusRead as _};
use kyubi_context::mapping_rules::{MappingStatus, RawMappingRow};
use kyubi_context_contract::access_audit::AccessAudit;
use kyubi_core::{Envelope, LogId, LogReplay as _, LogStore as _, Record, SeqId, TimestampMs};
use kyubi_engine_api as api;
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use sha2::{Digest as _, Sha256};

#[path = "front_door_revision.rs"]
mod revision;

fn unavailable_mapping(error: anyhow::Error) -> api::Error {
    tracing::warn!("screens cannot read the mapping: {error:#}");
    api::Error::Unavailable
}

/// The engine's clock, injected so tests can pin it.
pub(crate) type Clock = fn() -> TimestampMs;

/// Screen numbers and the engine's own bounds for the door; data, never code.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Screens {
    /// How often a page asks again.
    pub refresh_ms: NonZeroU64,
    /// Items a page asks for at once.
    pub page_items: NonZeroUsize,
    /// No reading for this long shows a source as stale.
    pub stale_after_ms: NonZeroU64,
    /// How long a page waits for one change's job before it says the change did not finish.
    pub change_wait_ms: NonZeroU64,
    /// Values a name-position card shows before "Show all".
    pub card_values: NonZeroUsize,
    /// How long a new fault's notice stays in the top bar before it folds into the bell.
    pub notice_ms: NonZeroU64,
    /// Tags placed at once above which the person confirms how many (Site › Tags).
    pub confirm_tags: NonZeroUsize,
    /// How often the rules Kyubi holds for their tags are checked against the model.
    pub rule_wait_check_ms: NonZeroU64,
    /// Points whose latest reading is kept; more are counted as not tracked.
    pub tracked_points: NonZeroUsize,
    /// Records read back from the log's head at start for latest readings.
    pub scan_records: NonZeroU64,
    /// Records read from the log per step while following it.
    pub follow_records: NonZeroU64,
    /// How often a followed read side's state is kept, so a start reads at most this much of
    /// the log again (audit N11).
    pub resume_keep_ms: NonZeroU64,
    /// How long a review stays valid.
    pub review_ms: NonZeroU64,
    /// Reviews kept at once.
    pub reviews: NonZeroUsize,
    /// Change jobs at once (audit N06): running ones hold their place until they end, so a
    /// change past this many running is refused (try later) before anything of it happens;
    /// finished ones are kept in the places left, the oldest finished going first.
    pub jobs: NonZeroUsize,
    /// Longest value a correction may set.
    pub cell_bytes: NonZeroUsize,
    /// Access records waiting to be sealed.
    pub audit_queue: NonZeroUsize,
    /// Name the mapping history records for a change made on a page.
    pub change_file: String,
    /// The reason kept with tags whose placing was undone (Site › Tags).
    pub placing_undone: String,
    /// Largest package card file read (its picture and tags).
    pub card_bytes: NonZeroUsize,
    /// Tags shown in a name group's preview.
    pub name_preview: usize,
    /// Readings a connection test keeps for its preview (the newest).
    pub preview_readings: usize,
    /// Most paths in one package icon.
    pub icon_paths: NonZeroUsize,
    /// Longest path data in one icon path.
    pub icon_path_bytes: NonZeroUsize,
    /// Longest sentence a person may give Ask for a rule, in bytes.
    #[serde(default = "sentence_bytes")]
    pub sentence_bytes: usize,
    /// How package cards are worded: checked on the shipped cards (tests), not read at run time.
    #[serde(default, rename = "cards")]
    _cards: Option<serde::de::IgnoredAny>,
    /// Rule drafts kept at once; the oldest finished one makes room.
    #[serde(default = "drafts")]
    pub drafts: usize,
    /// Relations between machines waiting for a person at once; more are refused until some
    /// are decided.
    #[serde(default = "link_proposals")]
    pub link_proposals: usize,
    /// Points a connection's browse found that go to Ask with a set-up field.
    #[serde(default = "found")]
    pub found: usize,
    /// Package fields that name where an output's messages go (topic, table).
    pub send_fields: Vec<String>,
    pub flows: kyubi_screen_reads::FlowSettings,
    /// Bytes read from one folder of site templates.
    pub template_bytes: NonZeroUsize,
    /// Site templates in one folder.
    pub templates: NonZeroUsize,
    /// Items in any one list of a template.
    pub template_items: usize,
    /// Characters of any one text of a template.
    pub template_chars: usize,
    /// The write gateway's settings file, beside the configuration or absolute; empty: none.
    pub gateway: String,
    pub writes: kyubi_screen_reads::WriteSettings,
    /// Model versions the learning engine keeps per pack (older ones stay sealed).
    pub learning_versions: NonZeroUsize,
    /// The write gateway's inbox folder (its folder intake's `folder`), beside the
    /// configuration or absolute; empty: writes cannot be asked for from the screens.
    #[serde(default)]
    pub write_inbox: String,
    /// Most tags one package shows.
    pub tags: NonZeroUsize,
    /// Longest tag, in characters.
    pub tag_chars: NonZeroUsize,
    /// Longest card description, in characters (the first run's package cards).
    #[serde(default = "description_chars")]
    pub description_chars: NonZeroUsize,
    /// Optional explicit site assignment, independent of schema level names.
    #[serde(default)]
    pub site: Option<api::SiteView>,
}

/// The write gateway's declared points and write log, when the screens settings name its file
/// and it can be read; a file that cannot be read is logged and shows no writes.
fn gateway_declared(
    config: &Path,
    screens: &Screens,
) -> Option<(PathBuf, kyubi_config::gateway::Declared)> {
    if screens.gateway.trim().is_empty() {
        return None;
    }
    let path = beside(config, &screens.gateway);
    let limit = kyubi_collector::settings::effective(config)
        .ok()?
        .runtime
        .runtime_input_max_bytes;
    match kyubi_config::gateway::declared(&path, limit) {
        Ok(declared) => Some((path, declared)),
        Err(e) => {
            tracing::warn!("the write gateway's points are not shown: {e}");
            None
        }
    }
}

/// Today's defaults of the Ask settings in screens.toml (a site's older copy may not name them).
fn sentence_bytes() -> usize {
    1024
}
fn description_chars() -> NonZeroUsize {
    NonZeroUsize::MIN.saturating_add(119)
}
fn drafts() -> usize {
    16
}
fn link_proposals() -> usize {
    256
}
fn found() -> usize {
    200
}

pub(crate) fn beside(config: &Path, name: &str) -> PathBuf {
    config
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .join(name)
}

impl Screens {
    /// `screens.toml` beside the configuration, else the shipped one.
    ///
    /// # Errors
    /// The file cannot be read or is not valid.
    pub(crate) fn load(config: &Path) -> anyhow::Result<Self> {
        let path = beside(config, "screens.toml");
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                include_str!("../../../config/screens.toml").to_owned()
            }
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        let screens: Self =
            toml::from_str(&text).with_context(|| format!("{} is not valid", path.display()))?;
        if screens.change_file.is_empty()
            || !screens
                .change_file
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            || !screens.change_file.ends_with(".csv")
        {
            return Err(anyhow!(
                "{}: change_file must be a plain file name ending in .csv",
                path.display()
            ));
        }
        Ok(screens)
    }
}

/// The door's settings when `kyubi run` should open it: `front-door.toml` beside the
/// configuration with `enabled = true`; login always required. On this computer's own address
/// it is plain; on any other address it is encrypted (`[tls]`) and someone must be able to
/// sign in: a token identity, or the admin the first run made on this computer.
///
/// # Errors
/// The file is not valid, it is enabled without login, or for another address without
/// encryption or before anyone can sign in.
pub(crate) fn door_settings(
    config: &Path,
) -> anyhow::Result<Option<kyubi_front_door::settings::Settings>> {
    let path = beside(config, "front-door.toml");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    let settings: kyubi_front_door::settings::Settings =
        toml::from_str(&text).with_context(|| format!("{} is not valid", path.display()))?;
    if !settings.enabled {
        return Ok(None);
    }
    if !settings.login_required {
        return Err(anyhow!(
            "{}: the web front door needs login_required = true",
            path.display()
        ));
    }
    if !settings.bind.ip().is_loopback() {
        if settings.tls.is_none() {
            return Err(anyhow!(
                "{}: an address other than this computer's own (127.0.0.1) needs encryption: add [tls] with certificate and private_key_reference, or bind 127.0.0.1",
                path.display()
            ));
        }
        if settings.identities.is_empty() && settings.admin_role.is_none() {
            return Err(anyhow!(
                "{}: nobody could sign in from another computer: name an identity, or set admin_role and make the first admin on this computer",
                path.display()
            ));
        }
        settings
            .validate()
            .map_err(|e| anyhow!("{}: {e}", path.display()))?;
        // The browser set-up (a one-time code, no login yet) is never offered to other
        // computers: the first admin is made on this one.
        let admin_made = || {
            matches!(
                crate::first_run::first_run(config).step(),
                Ok(kyubi_security::first_run::Step::Done)
            )
        };
        if settings.identities.is_empty() && !admin_made() {
            return Err(anyhow!(
                "{}: make the first admin on this computer first (bind 127.0.0.1, `kyubi first-run start`), then open the door to other computers",
                path.display()
            ));
        }
    }
    Ok(Some(settings))
}

fn sha(bytes: &[u8]) -> api::Digest {
    api::Digest(kyubi_core::Hash32::from_bytes(Sha256::digest(bytes).into()))
}

fn offset(after: Option<&api::Name>, len: usize) -> Result<usize, api::Error> {
    match after {
        None => Ok(0),
        Some(name) => name
            .as_str()
            .parse::<usize>()
            .ok()
            .filter(|n| *n <= len)
            .ok_or(api::Error::NotFound),
    }
}

fn page<T: Clone>(
    items: &[T],
    after: Option<&api::Name>,
    limit: NonZeroUsize,
) -> Result<api::Page<T>, api::Error> {
    let start = offset(after, items.len())?;
    let end = start.saturating_add(limit.get()).min(items.len());
    let next = if end < items.len() {
        Some(api::Name::new(end.to_string())?)
    } else {
        None
    };
    Ok(api::Page {
        items: items.get(start..end).unwrap_or_default().to_vec(),
        next,
    })
}

/// A tag's shape: its name with every run of digits replaced, so `TT101_PV` and `TT102_PV` match.
fn shape(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut digits = false;
    for c in name.chars() {
        if c.is_ascii_digit() {
            if !digits {
                out.push('#');
            }
            digits = true;
        } else {
            out.push(c);
            digits = false;
        }
    }
    out
}

/// A name as a pattern: every run of digits becomes `*`, so `VSD12_SPEED` reads `VSD*_SPEED`.
fn pattern(name: &str) -> String {
    shape(name).replace('#', "*")
}

/// Rows still to name, grouped to confirm many at once.
struct Grouped {
    /// Proposals at or above the Sure mark.
    sure: Vec<usize>,
    /// Likely groups: key, how, label, shared proposal, rows. Largest first.
    likely: Vec<(String, api::GroupBy, String, String, Vec<usize>)>,
    /// No proposal: rows with their machine's size, biggest machine first.
    unknown: Vec<(usize, u64)>,
    /// Each grouped row's proposal (the name it would get) and machine; unknown rows' reasons.
    proposed: HashMap<usize, String>,
    machine: HashMap<usize, String>,
    reason: HashMap<usize, String>,
}

/// Digest of exactly the tags `rows` hold, in a stable order.
fn tags_digest(p: &Prepared, rows: &[usize]) -> api::Digest {
    let mut tags: Vec<String> = rows
        .iter()
        .map(|&i| format!("{}\t{}", p.rows[i].device, p.rows[i].address))
        .collect();
    tags.sort();
    sha(tags.join("\n").as_bytes())
}

fn guessed_columns(row: &RawMappingRow) -> Vec<String> {
    row.guessed
        .split(';')
        .filter_map(|pair| pair.split_once('=').map(|(c, _)| c.trim().to_owned()))
        .filter(|c| !c.is_empty())
        .collect()
}

/// The stored mapping prepared for the screens; rebuilt when its bytes change.
struct Prepared {
    identity: api::Digest,
    /// The pack folders its configuration reads (part of its identity).
    folders: Vec<std::path::PathBuf>,
    /// The site's dictionary, for what Site › Tags reads in a value.
    ontology: kyubi_context::mapping_ontology::Ontology,
    /// The one site dictionary (signed words applied), shared; none when its words cannot be
    /// read (never a partial site vocabulary).
    dictionary: Option<Arc<kyubi_context::dictionary_pack::Dictionary>>,
    /// Every meaning labelled by the site's policy, versioned; the words read pages through it.
    /// Why not, when the site's words cannot be read.
    meaning_words: Result<api::WordsView, String>,
    view: api::Digest,
    base: String,
    rows: Vec<RawMappingRow>,
    unsure: Vec<usize>,
    look_alikes: HashMap<(String, Vec<String>), Vec<usize>>,
    problems: HashMap<usize, Vec<String>>,
    missing: HashMap<usize, Vec<String>>,
    columns: Vec<api::ColumnView>,
    tree: HashMap<Option<api::Name>, Vec<api::PlantNode>>,
    unmapped: api::Unmapped,
    words: Vec<api::UnknownWord>,
    machines: Vec<api::MachineView>,
    bindings: HashMap<api::Name, Vec<usize>>,
    nodes: HashMap<api::Name, (api::PlantNode, Option<api::PlantNode>)>,
    /// Each node's path in the model, the identity a relation between machines is kept by.
    paths: Paths,
    /// What the engine already knows about measures on machine types, for weighing behaviour.
    weights: kyubi_context::mapping_evidence::EvidenceWeights,
    /// The schema's names for the cells behaviour speaks about.
    naming: kyubi_collector::behaviour::Columns,
    /// The context engine and configured channels the import's check uses.
    context: kyubi_context::schema_pack::Engine,
    configured: Vec<kyubi_core::SourceChannel>,
    /// Installed output identifiers whose signed contracts can select label languages.
    outputs: Vec<String>,
    /// The count of changes the open declarations were read at: a later count rebuilds.
    declared_changes: u64,
    /// What every mapped thing shares from the top, for placing a declared item.
    shared: BTreeMap<String, String>,
    /// The machines tags are mapped to, as an item link names a machine.
    measured: std::collections::HashSet<String>,
}

/// A row a person still has to look at: not answered yet, or confirmed and waiting for a new
/// look. Its readings are kept and sealed either way.
fn is_unsure(row: &RawMappingRow) -> bool {
    kyubi_collector::behaviour::doubted(row)
        || !matches!(
            MappingStatus::parse(&row.status),
            Some(MappingStatus::Confirmed | MappingStatus::Ignore)
        )
}

fn node_id(path: &str) -> Result<api::Name, api::Error> {
    let hash = Sha256::digest(path.as_bytes());
    api::Name::new(format!("n{}", kyubi_fs::hex::encode(&hash[..12])))
}

/// Each node's path in the model, as (level, segment) pairs from the outermost.
type Paths = HashMap<api::Name, Vec<(String, String)>>;

fn flatten(
    parent: Option<api::Name>,
    path: &str,
    levels: &[(String, String)],
    nodes: &BTreeMap<String, kyubi_base::model_show::Node>,
    tree: &mut HashMap<Option<api::Name>, Vec<api::PlantNode>>,
    paths: &mut Paths,
) -> Result<(), api::Error> {
    let mut level = Vec::with_capacity(nodes.len());
    for (key, node) in nodes {
        let here = format!("{path}/{key}");
        let id = node_id(&here)?;
        let mut at = levels.to_vec();
        at.push(node.level.clone());
        let mut signals = Vec::with_capacity(node.details.len());
        for (at, detail) in node.details.iter().enumerate() {
            signals.push(api::PlantNode {
                measures: 1,
                id: node_id(&format!("{here}#{at}"))?,
                level: None,
                label: detail.clone(),
                class: None,
                children: 0,
            });
        }
        level.push(api::PlantNode {
            measures: node.bindings.len() as u64,
            id: id.clone(),
            level: Some(node.level.0.clone()),
            label: node.level.1.clone(),
            class: node.class.clone().filter(|c| !c.is_empty()),
            children: (node.children.len() + signals.len()) as u64,
        });
        flatten(Some(id.clone()), &here, &at, &node.children, tree, paths)?;
        paths.insert(id.clone(), at);
        tree.entry(Some(id)).or_default().extend(signals);
    }
    tree.insert(parent, level);
    Ok(())
}

fn prepare(
    config: &Path,
    demo: bool,
    channels: kyubi_collector::channels::Channels,
    bytes: &[u8],
    base: String,
    (identity, view): (api::Digest, api::Digest),
    // What the documents say, and the screens' site words.
    (said, site_words): (
        &crate::front_door_documents::Said,
        &kyubi_collector::site_language::SiteWordsCache,
    ),
) -> anyhow::Result<Prepared> {
    let schema = channels.context.mapping_schema()?;
    let rows = if bytes.is_empty() {
        Vec::new()
    } else {
        kyubi_mapping_csv::read_mapping_with(&schema, bytes)?
    };
    let mut unsure: Vec<usize> = (0..rows.len()).filter(|i| is_unsure(&rows[*i])).collect();
    unsure.sort_by(|a, b| {
        (&rows[*a].device, rows[*a].source_name()).cmp(&(&rows[*b].device, rows[*b].source_name()))
    });
    let mut look_alikes: HashMap<(String, Vec<String>), Vec<usize>> = HashMap::new();
    for &i in &unsure {
        let row = &rows[i];
        look_alikes
            .entry((shape(row.source_name()), guessed_columns(row)))
            .or_default()
            .push(i);
    }
    let columns = schema
        .edit_fields()
        .iter()
        .map(|c| api::ColumnView {
            column: c.clone(),
            header: schema.label(c).to_owned(),
        })
        .collect();
    let configured = kyubi_base::mapping_import::configured_channels(&channels, demo)?;
    // Each unsure row as if answered Yes alone: what would the import's check still refuse?
    let mut problems = HashMap::new();
    let mut missing = HashMap::new();
    for &i in &unsure {
        let mut row = rows[i].clone();
        row.status = MappingStatus::Confirmed.as_str().to_owned();
        if let Err(found) =
            kyubi_context::context_mapping::check(&channels.context, &configured, &[row])
        {
            missing.insert(
                i,
                found
                    .iter()
                    .filter_map(|problem| {
                        use kyubi_context::MappingProblemKind as K;
                        match &problem.kind {
                            K::Empty { field } => Some(schema.label(field).to_owned()),
                            K::Context { field, reason } if reason.contains("required") => {
                                Some(schema.label(field).to_owned())
                            }
                            _ => None,
                        }
                    })
                    .collect(),
            );
            problems.insert(
                i,
                found
                    .iter()
                    .map(|p| plain_problem(&p.kind, &schema))
                    .collect(),
            );
        }
    }
    let stored = kyubi_base::mapping_view::Stored { rows: rows.clone() };
    let mut model =
        kyubi_base::model_show::Model::build(&stored, &configured, None, &channels.context)?;
    // The tree is what the tags map to plus what the sources declared; where a declared item
    // sits by default is under what the mapped machines share.
    let shared = declared::shared(&model.nodes);
    let mut named = declared::for_model(&said.declared, channels.ontology.as_ref());
    named.extend(declared::matched(&model.nodes, &said.matched));
    model.declare(&named);
    let mut presence = HashMap::new();
    declared::presence("", &model.nodes, &mut presence).map_err(|e| anyhow!("{e}"))?;
    let mut tree = HashMap::new();
    let mut paths = HashMap::new();
    flatten(None, "", &[], &model.nodes, &mut tree, &mut paths).map_err(|e| anyhow!("{e}"))?;
    let mut bindings = HashMap::new();
    views::bindings("", &model.nodes, &rows, &mut bindings).map_err(|e| anyhow!("{e}"))?;
    let flat_nodes: HashMap<_, _> = tree
        .values()
        .flatten()
        .map(|node| (node.id.clone(), node.clone()))
        .collect();
    let mut nodes = HashMap::new();
    for (parent, children) in &tree {
        let parent_node = parent.as_ref().and_then(|id| flat_nodes.get(id)).cloned();
        for node in children {
            nodes.insert(node.id.clone(), (node.clone(), parent_node.clone()));
        }
    }
    let machines = views::machine_inventory(&nodes, &channels, &bindings, &rows, &presence);
    let measured = machines
        .iter()
        .filter(|machine| machine.presence != api::Presence::DeclaredOnly)
        .filter_map(|machine| paths.get(&machine.node.id))
        .map(|path| kyubi_documents::declared::owner(path))
        .collect();
    let ontology = kyubi_collector::ontology::selected(channels.ontology.as_ref());
    let check = kyubi_context::mapping_ontology::check_ontology(&ontology, &rows);
    let words = check
        .proposals
        .iter()
        .map(|(field, word)| api::UnknownWord {
            column: schema.label(field.column()).to_owned(),
            word: word.clone(),
        })
        .collect();
    let (naming, weights) = kyubi_collector::behaviour::context(&channels, &schema, &rows);
    let folders = channels.pack_folders(config);
    // The one site dictionary (signed words applied), built once per workspace revision and
    // shared. Words that cannot be read refuse only what needs them, with why; the model opens.
    let (dictionary, meaning_words) = match channels.site_words(config, site_words) {
        Ok(Some(site)) => (
            Some(site.dictionary.clone()),
            Ok(site.labels.words(&site.dictionary)),
        ),
        Ok(None) => (None, Ok(api::WordsView::whole(None, Vec::new()))),
        Err(why) => {
            tracing::warn!("{why}");
            (None, Err(why))
        }
    };
    Ok(Prepared {
        identity,
        folders,
        dictionary,
        meaning_words,
        ontology: ontology.clone(),
        context: channels.context.clone(),
        configured: configured.clone(),
        outputs: channels
            .installed
            .connections
            .iter()
            .filter(|c| c.resource == kyubi_adapter_contract::adapter::ResourceKind::Sink)
            .map(|c| c.id.clone())
            .collect(),
        weights,
        naming,
        view,
        base,
        rows,
        unsure,
        look_alikes,
        problems,
        missing,
        columns,
        tree,
        unmapped: api::Unmapped {
            declined: model.declined as u64,
            not_sure: model.not_sure as u64,
            not_in_mapping: model.not_in_mapping as u64,
        },
        words,
        machines,
        bindings,
        nodes,
        paths,
        declared_changes: said.changes,
        shared,
        measured,
    })
}

/// Seals every access decision in the `<edge>/access` log, in order, on its own thread.
struct AccessLog {
    queue: Mutex<Option<mpsc::SyncSender<QueuedRecord>>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// A reader of the writer the thread holds: up to the verified tail its open recovered, not
    /// only up to `ACKED` (the people service's start-up check reads the last people record).
    reader: Option<kyubi_wal::WalReader>,
    /// Ends (its sender is dropped) once the log is closed: a test waits for that event, not for
    /// being the one whose drop closes it (another thread may hold the ports a moment longer).
    #[cfg(test)]
    closed: Mutex<Option<mpsc::Receiver<()>>>,
}

/// An access decision on its way to the access log, with who waits for it to be sealed.
type AccessEntry = (AccessAudit, Option<tokio::sync::oneshot::Sender<bool>>);

/// What the access log's thread seals: an access decision, or a change to who can sign in (its
/// position is sent back, for the command to print).
enum QueuedRecord {
    Access(AccessEntry),
    People(
        kyubi_security::people::PeopleChange,
        mpsc::Sender<Option<u64>>,
    ),
}

impl AccessLog {
    fn send(&self, entry: AccessEntry) -> Result<(), api::Error> {
        self.queue_record(QueuedRecord::Access(entry))
    }

    fn queue_record(&self, entry: QueuedRecord) -> Result<(), api::Error> {
        self.queue
            .lock()
            .map_err(|_| api::Error::AuditUnavailable)?
            .as_ref()
            .ok_or(api::Error::AuditUnavailable)?
            .try_send(entry)
            .map_err(|_| api::Error::AuditUnavailable)
    }

    /// Seal what is queued and close the log before returning; later decisions are refused
    /// (audit unavailable). Whoever holds the ports, and on whichever thread they go.
    fn stop(&self) {
        drop(self.queue.lock().ok().and_then(|mut queue| queue.take()));
        let thread = self.thread.lock().ok().and_then(|mut thread| thread.take());
        if let Some(thread) = thread
            && thread.thread().id() != std::thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

/// When the access log goes, its thread seals what is queued and closes the log before the
/// drop returns: no decision is left half way and no thread outlives its owner.
impl Drop for AccessLog {
    fn drop(&mut self) {
        self.stop();
    }
}

impl AccessLog {
    fn start(
        dir: PathBuf,
        edge: kyubi_core::EdgeId,
        capacity: usize,
        owners: kyubi_core::KindOwners,
    ) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("cannot create the access log folder {}", dir.display()))?;
        let config = kyubi_collector::at_rest::chosen(
            WalConfig::builder(
                &dir,
                LogId::access(edge),
                LogMode::Sealing,
                Arc::new(kyubi_collector::log_view::NoAlarms),
            )
            .owners(owners),
        )
        .build()
        .map_err(|e| anyhow!("{e}"))?;
        let (queue, entries) = mpsc::sync_channel::<QueuedRecord>(capacity);
        let (opened, ready) = mpsc::sync_channel(1);
        let (closing, closed) = mpsc::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("kyubi-access-log".into())
            .spawn(move || {
                let _closing = closing;
                let runtime = match tokio::runtime::Builder::new_current_thread().build() {
                    Ok(runtime) => runtime,
                    Err(e) => {
                        let _ = opened.send(Err(anyhow!("cannot start the access log: {e}")));
                        return;
                    }
                };
                runtime.block_on(async move {
                    let mut wal = match WalWriter::<Sealing>::open(config).await {
                        Ok(wal) => wal,
                        Err(e) => {
                            let _ = opened.send(Err(anyhow!("cannot open the access log: {e}")));
                            return;
                        }
                    };
                    let _ = opened.send(Ok(wal.reader()));
                    while let Ok(queued) = entries.recv() {
                        match queued {
                            QueuedRecord::Access((entry, done)) => {
                                let sealed = match Record::of(&entry) {
                                    Ok(record) => wal.append(vec![record]).await.is_ok(),
                                    Err(_) => false,
                                };
                                if !sealed {
                                    tracing::warn!("an access record could not be sealed");
                                }
                                if let Some(done) = done {
                                    let _ = done.send(sealed);
                                }
                            }
                            QueuedRecord::People(change, done) => {
                                let position = match Record::of(&change) {
                                    Ok(record) => wal
                                        .append(vec![record])
                                        .await
                                        .ok()
                                        .and_then(|rows| rows.last().map(|r| r.id().get())),
                                    Err(_) => None,
                                };
                                if position.is_none() {
                                    tracing::warn!("a people record could not be sealed");
                                }
                                let _ = done.send(position);
                            }
                        }
                    }
                    let _ = wal.close().await;
                });
            })?;
        let reader = ready
            .recv()
            .map_err(|_| anyhow!("the access log did not start"))??;
        #[cfg(not(test))]
        drop(closed);
        Ok(Self {
            queue: Mutex::new(Some(queue)),
            thread: Mutex::new(Some(thread)),
            reader: Some(reader),
            #[cfg(test)]
            closed: Mutex::new(Some(closed)),
        })
    }

    /// The event of the log being closed (test only), taken once.
    #[cfg(test)]
    fn closed(&self) -> Option<mpsc::Receiver<()>> {
        self.closed.lock().ok()?.take()
    }

    fn entry(now: TimestampMs, audit: &api::Audit) -> AccessAudit {
        fn word(value: impl serde::Serialize) -> String {
            serde_json::to_value(value)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_else(|| "unknown".to_owned())
        }
        AccessAudit {
            at: now,
            person: audit.caller.person.as_ref().map(|n| n.as_str().to_owned()),
            role: audit.caller.role.as_ref().map(|n| n.as_str().to_owned()),
            group: audit.group.as_ref().map(word),
            phase: word(audit.phase),
            outcome: match &audit.decision {
                api::AuditDecision::ChangeRequested => "change_requested".to_owned(),
                api::AuditDecision::Refused { error } => format!("refused.{}", word(error)),
            },
        }
    }
}

/// Latest record per point, following the log on its own thread.
struct Tracker {
    points: RwLock<BTreeMap<String, Envelope>>,
    not_tracked: AtomicU64,
    names: RwLock<Arc<kyubi_collector::log_view::Names>>,
    /// How far the log has been read back since this start (audit N11).
    replay: Replay,
}

/// How far a follower has read the log back since its start: from `begun` to `at`, of `head`.
#[derive(Default)]
struct Replay {
    begun: AtomicU64,
    at: AtomicU64,
    head: AtomicU64,
    current: std::sync::atomic::AtomicBool,
}

impl Replay {
    /// None once current; else records read of records to read.
    fn view(&self) -> Option<api::ReplayView> {
        if self.current.load(Ordering::Acquire) {
            return None;
        }
        let begun = self.begun.load(Ordering::Relaxed);
        let at = self.at.load(Ordering::Relaxed).max(begun);
        let head = self.head.load(Ordering::Relaxed).max(at);
        Some(api::ReplayView {
            read: at - begun,
            of: head - begun,
        })
    }
}

impl Tracker {
    fn start(
        config: PathBuf,
        screens: &Screens,
        behaviour: Arc<kyubi_collector::behaviour::Behaviour>,
        demo: bool,
        stop: mpsc::Receiver<()>,
        owners: kyubi_core::KindOwners,
    ) -> anyhow::Result<Arc<Self>> {
        // The built-in demo plant's tags count as configured here too, as they do for the
        // mapping the same door prepares; otherwise their confirmed names never reach a reading.
        let load_names = move |config: &Path| match kyubi_collector::workspace::load(config) {
            Ok(mut channels) if demo => {
                if let Ok(catalog) =
                    kyubi_base::mapping_import::configured_channels(&channels, true)
                {
                    channels.mapping_catalog = Some(catalog);
                }
                kyubi_collector::log_view::Names::from_channels(config, &channels)
            }
            _ => kyubi_collector::log_view::Names::load(config),
        };
        let tracker = Arc::new(Self {
            points: RwLock::new(BTreeMap::new()),
            not_tracked: AtomicU64::new(0),
            names: RwLock::new(Arc::new(load_names(&config))),
            replay: Replay::default(),
        });
        let policy = kyubi_collector::settings::effective(&config)?;
        let dir = kyubi_collector::log_view::log_dir(&config, None);
        let store = kyubi_collector::state::store(&config);
        let (refresh, scan, step, tracked) = (
            Duration::from_millis(screens.refresh_ms.get()),
            screens.scan_records.get(),
            kyubi_core::Limit::new(
                u32::try_from(screens.follow_records.get()).unwrap_or(u32::MAX),
            )?,
            screens.tracked_points.get(),
        );
        let worker = tracker.clone();
        std::thread::Builder::new()
            .name("kyubi-latest".into())
            .spawn(move || {
                let mut reader = None;
                let mut after: Option<Option<SeqId>> = None;
                let mut digest = kyubi_collector::mapping_commit::head_digest(&store).ok();
                loop {
                    if reader.is_none() {
                        reader = kyubi_collector::log_view::open_with_policy(
                            &dir,
                            policy.storage,
                            &owners,
                        )
                        .ok();
                    }
                    let now_digest = kyubi_collector::mapping_commit::head_digest(&store).ok();
                    if now_digest != digest {
                        digest = now_digest;
                        let names = Arc::new(load_names(&config));
                        if let Ok(mut held) = worker.names.write() {
                            *held = names;
                        }
                    }
                    let mut caught_up = true;
                    if let Some(reader) = &reader {
                        let start = *after.get_or_insert_with(|| {
                            let start = reader
                                .head()
                                .and_then(|h| SeqId::new(h.id().get().saturating_sub(scan)).ok());
                            worker
                                .replay
                                .begun
                                .store(start.map_or(0, SeqId::get), Ordering::Relaxed);
                            start
                        });
                        let head = reader.head().map_or(0, |h| h.id().get());
                        worker.replay.head.store(head, Ordering::Relaxed);
                        if let Ok(rows) = reader.rows_since_blocking(start, step) {
                            caught_up = (rows.len() as u64) < u64::from(step.get());
                            // The value profiler reads the same sealed records, in the same
                            // order: one read, no second collection path.
                            behaviour.feed(&rows);
                            let names = worker
                                .names
                                .read()
                                .map(|n| n.clone())
                                .unwrap_or_else(|e| e.into_inner().clone());
                            if let Ok(mut points) = worker.points.write() {
                                for envelope in rows {
                                    // Only the current-value cache is projected. The feed above
                                    // still receives original evidence and its input counts.
                                    let envelope=match kyubi_observation_contract::into_reading_view(envelope) {
                                        Ok(value)=>value,
                                        Err(error)=>{
                                            worker.replay.current.store(false,Ordering::Release);
                                            tracing::error!(%error,"current observation could not be opened; replay stopped");
                                            return;
                                        }
                                    };
                                    after = Some(Some(envelope.id()));
                                    let is_point = matches!(
                                        envelope.record(),
                                        Record::RawPayload(_) | Record::DataGap(_)
                                    );
                                    let Some(point) =
                                        is_point.then(|| names.point_of(&envelope)).flatten()
                                    else {
                                        continue;
                                    };
                                    if points.len() >= tracked && !points.contains_key(&point) {
                                        worker.not_tracked.fetch_add(1, Ordering::Relaxed);
                                        continue;
                                    }
                                    points.insert(point, envelope);
                                }
                            }
                        }
                    }
                    if let Some(Some(at)) = after {
                        worker.replay.at.store(at.get(), Ordering::Relaxed);
                    }
                    // Current once a step found nothing more than it read (or there is no
                    // log yet): only then do the readings stand for now.
                    if caught_up {
                        worker.replay.current.store(true, Ordering::Release);
                    }
                    if caught_up {
                        behaviour.refresh();
                        match stop.recv_timeout(refresh) {
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                            _ => break,
                        }
                    } else if !matches!(stop.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                        break;
                    }
                }
            })?;
        Ok(tracker)
    }
}

struct Pending {
    caller: api::Caller,
    /// The group the review was made in; a digest is never applied through another one.
    group: api::Group,
    work: Work,
    expires: i64,
}

enum Work {
    Language {
        revision: api::Digest,
        decision: api::LanguageDecision,
    },
    /// A mapping draft file, stored by `mapping import`; for a group confirmation, what to seal
    /// before it.
    Mapping(PathBuf, Option<Confirmed>, api::Digest),
    /// A set-up draft edit, made on the draft with this digest.
    Setup {
        /// The whole-site Ask job whose proposal this edit applies (checked at review).
        ask: Option<api::JobHandle>,
        base: api::Digest,
        edit: api::SetupEdit,
        /// An uploaded schema pack (its id and text), kept when the edit is applied.
        upload: Option<(String, String)>,
    },
    /// A schema change, checked on the schemas view with this digest.
    Schema {
        view: [u8; 32],
        id: String,
        put: Option<String>,
    },
    /// Ask's provider, chosen on the site settings with this digest; the key is held only until
    /// the change is applied or expires.
    AskSetup {
        view: [u8; 32],
        provider: api::AskProvider,
        key: Option<api::SecretText>,
    },
    /// A person's decision on a register proposal, or a pack kept from the confirmed ones.
    Register {
        decision: api::RegisterDecision,
        edit: Option<api::RegisterEdit>,
    },
    /// A person's decision on a document version's findings, made on this view.
    Document {
        version: String,
        confirmed: bool,
        view: api::Digest,
    },
    /// A person confirms or declines a site rule proposed from confirmed kinds.
    KindRule {
        code: String,
        kind: String,
        from: Vec<String>,
        confirmed: bool,
    },
    /// A person declines a machine's proposed kind (by its model path) on this evidence.
    KindDecline {
        path: String,
        kind: String,
        fingerprint: String,
    },
    /// A rule change, checked on the view it names.
    Rule {
        change: api::RuleChangeRequest,
        /// The person sends a version they asked for: another person must approve it.
        approval_required: bool,
    },
    /// A learning change (train, approve, refuse), checked again on the view it names.
    Learning(api::LearningChangeRequest),
    /// A relation between two machines proposed or decided, checked on the proposals with this
    /// digest.
    Link {
        change: api::RelationshipChange,
        digest: api::Digest,
    },
    /// A write command for the gateway's inbox (left under the review's digest), and what
    /// the person's key signs before it is left: purpose, subject, the approval policy it
    /// was made under.
    Write {
        command: kyubi_adapter_contract::adapter_write::InboxCommand,
        sign: (
            kyubi_security::approval::digest::Purpose,
            [u8; 32],
            [u8; 32],
        ),
    },
    /// A key, policy or kill-switch step waiting for the person's key.
    Approvals(approvals::Step),
}

impl Work {
    /// Remove what the review left on disk.
    fn discard(&self) {
        if let Self::Mapping(draft, ..) = self {
            let _ = std::fs::remove_dir_all(draft.parent().unwrap_or(draft));
        }
    }
}

/// A group confirmation, sealed (`NamesConfirmed`) in the mapping log just before its change.
struct Confirmed {
    group: String,
    tags: Vec<(String, String)>,
    fix_past_from: Option<i64>,
}

/// Live doubts as last found: mapping view, pack generation, when, rows.
type Doubts = (api::Digest, u64, i64, Arc<Vec<usize>>);

/// The real engine behind the door's Look, Context, Jobs and audit ports.
pub(crate) struct Ports {
    pub(crate) vocabulary: Option<kyubi_collector::site_vocabulary::Vocabulary>,
    me: std::sync::Weak<Ports>,
    /// Record kind owners, built once at the composition root.
    owners: kyubi_core::KindOwners,
    config: PathBuf,
    /// The built-in demo plant's tags count as configured, as `mapping import --demo-plant`.
    demo: bool,
    screens: Screens,
    now: Clock,
    tracker: Arc<Tracker>,
    /// The trend read side (downsampled history per signal).
    trend: Arc<crate::front_door_trend::TrendSide>,
    /// The screens' other read sides on the raw log (flows).
    reads: Arc<crate::front_door_reads::ScreenReads>,
    /// The document engine: documents read into evidence, the passage index.
    documents: Arc<crate::front_door_documents::DocumentSide>,
    _reads_stop: mpsc::SyncSender<()>,
    behaviour: Arc<kyubi_collector::behaviour::Behaviour>,
    /// Confirmed rows whose behaviour asks for a new look, found at most once per stale
    /// period: mapping view, pack generation, when, rows.
    doubts: Mutex<Option<Doubts>>,
    _stop: mpsc::SyncSender<()>,
    _trend_stop: mpsc::SyncSender<()>,
    access: AccessLog,
    /// The site dictionaries the screens built, one per workspace revision.
    words: kyubi_collector::site_language::SiteWordsCache,
    /// The mapping preparation and the rule-wait check: each upgrades the ports while it works,
    /// so the stop signals them (the sender goes) and joins them.
    workers: Mutex<Vec<std::thread::JoinHandle<()>>>,
    workers_stop: Mutex<Option<mpsc::SyncSender<()>>>,
    /// The preparation worker's steps taken (test only).
    #[cfg(test)]
    prepare_steps: std::sync::atomic::AtomicUsize,
    prepared: Mutex<Option<Arc<Prepared>>>,
    /// The context hub, rebuilt from its sealed log when first asked for.
    hub: Mutex<Option<hub::HubHost>>,
    /// The model's names for the syntax engine, by the mapping view they were built from.
    syntax: Mutex<Option<(api::Digest, Arc<kyubi_syntax::Model>)>>,
    /// Items the looks have visited (points, mapping rows): the work they did, counted so a
    /// test bounds it by the site's size, never by this machine's speed.
    visited: AtomicU64,
    reviews: Mutex<BTreeMap<[u8; 32], Pending>>,
    /// Change jobs (audit N06): running ones hold their place until they end, finished ones are
    /// kept in what is left, the oldest finished going first.
    jobs: Mutex<Jobs>,
    next_job: AtomicU64,
    /// One writer of the set-up draft at a time: its digest check and store are one step.
    setup_draft: Mutex<()>,
    /// The site's rule book, when the rules role is installed.
    rule_book: Mutex<Option<Arc<dyn kyubi_base::role::RuleBook>>>,
    /// What the installed roles brought (workbook formats for the mapping checks).
    roles: Arc<kyubi_base::role::RolePorts>,
    /// The site's definitions log, one writer at a time (shared with the rules role).
    definitions: Arc<kyubi_collector::definitions_log::Writing>,
    /// The site's learning log, one writer at a time.
    learning: Arc<kyubi_collector::definitions_log::Writing>,
    /// Packages' checked pictures and tags, read once per package digest.
    presentations: crate::presentation::Cache,
    /// One writer of the uploads folder at a time.
    uploads: Mutex<()>,
    /// Who signed a set-up whose points could not be offered to name yet (the mapping was busy);
    /// the check of held rules tries again until they are.
    naming_pending: Mutex<Option<String>>,
    /// The packages that came with the program and the last install of some.
    packages: packages_port::Packages,
    /// The whole-site Ask jobs and what was applied from them, once Ask is on.
    site_asks: std::sync::OnceLock<Arc<crate::site_setup_ask::SiteAsks>>,
}

impl Ports {
    /// Seal one change to who can sign in, in the access log, and say where it went. Waits
    /// for the log: a change whose record is not sealed is not made.
    pub(crate) fn seal_people(&self, change: &kyubi_security::people::PeopleChange) -> Option<u64> {
        let (done, wait) = mpsc::channel();
        self.access
            .queue_record(QueuedRecord::People(change.clone(), done))
            .ok()?;
        wait.recv().ok().flatten()
    }

    /// A reader of the access log's writer: up to the verified tail, not only up to `ACKED`.
    pub(crate) fn access_reader(&self) -> Option<kyubi_wal::WalReader> {
        self.access.reader.clone()
    }

    /// Start the latest-reading follower and the access log for this configuration.
    ///
    /// # Errors
    /// The settings, the edge identity or the access log cannot be opened.
    pub(crate) fn start(
        context: &kyubi_base::role::Context,
        now: Clock,
    ) -> anyhow::Result<Arc<Self>> {
        Self::start_with(context, now, false)
    }

    /// The same, optionally over the built-in demo plant's tags.
    ///
    /// # Errors
    /// As [`Self::start`].
    pub(crate) fn start_with(
        context: &kyubi_base::role::Context,
        now: Clock,
        demo: bool,
    ) -> anyhow::Result<Arc<Self>> {
        Self::start_with_access(context, now, demo, AccessLog::start, || {})
    }

    /// Construct the access port before workers can borrow the completed front door.
    fn start_with_access(
        context: &kyubi_base::role::Context,
        now: Clock,
        demo: bool,
        access: impl FnOnce(
            PathBuf,
            kyubi_core::EdgeId,
            usize,
            kyubi_core::KindOwners,
        ) -> anyhow::Result<AccessLog>,
        before_preparing: impl FnOnce() + Send + 'static,
    ) -> anyhow::Result<Arc<Self>> {
        let (config, owners) = (context.config.as_path(), &context.owners);
        let screens = Screens::load(config)?;
        let channels = kyubi_collector::workspace::load(config)?;
        let edge = channels.edge_id(None)?;
        let raw_log = LogId::raw(edge.clone());
        let documents = crate::front_door_documents::DocumentSide::start(
            config,
            edge.clone(),
            Duration::from_millis(screens.refresh_ms.get()),
            kyubi_core::Limit::new(
                u32::try_from(screens.follow_records.get()).unwrap_or(u32::MAX),
            )?,
            now,
        )?;
        let access = access(
            kyubi_collector::state::dir(config).join("access-log"),
            edge,
            screens.audit_queue.get(),
            owners.clone(),
        )?;
        let (stop, stopped) = mpsc::sync_channel(1);
        let behaviour = kyubi_collector::behaviour::Behaviour::load(config)?;
        let tracker = Tracker::start(
            config.to_owned(),
            &screens,
            behaviour.clone(),
            demo,
            stopped,
            owners.clone(),
        )?;
        let (trend_stop, trend_stopped) = mpsc::sync_channel(1);
        let trend = crate::front_door_trend::TrendSide::start(
            config,
            Duration::from_millis(screens.refresh_ms.get()),
            kyubi_core::Limit::new(
                u32::try_from(screens.follow_records.get()).unwrap_or(u32::MAX),
            )?,
            Duration::from_millis(screens.resume_keep_ms.get()),
            trend_stopped,
            owners,
        )?;
        let (reads_stop, reads_stopped) = mpsc::sync_channel(1);
        let reads = crate::front_door_reads::ScreenReads::start(
            config,
            raw_log,
            gateway_declared(config, &screens).map(|(_, declared)| declared.write_dir),
            &screens,
            reads_stopped,
            owners,
        )?;
        let vocabulary = channels.site_vocabulary.clone();
        let (workers_stop, workers_stopped) = mpsc::sync_channel::<()>(1);
        let ports = Arc::new_cyclic(|me| Self {
            vocabulary,
            me: me.clone(),
            config: config.to_owned(),
            demo,
            screens,
            now,
            tracker,
            trend,
            reads,
            documents,
            _reads_stop: reads_stop,
            behaviour,
            doubts: Mutex::new(None),
            _stop: stop,
            _trend_stop: trend_stop,
            access,
            words: kyubi_collector::site_language::SiteWordsCache::default(),
            workers: Mutex::new(Vec::new()),
            workers_stop: Mutex::new(Some(workers_stop)),
            #[cfg(test)]
            prepare_steps: std::sync::atomic::AtomicUsize::new(0),
            prepared: Mutex::new(None),
            hub: Mutex::new(None),
            syntax: Mutex::new(None),
            visited: AtomicU64::new(0),
            reviews: Mutex::new(BTreeMap::new()),
            jobs: Mutex::new(Jobs::default()),
            owners: owners.clone(),
            next_job: AtomicU64::new(1),
            setup_draft: Mutex::new(()),
            rule_book: Mutex::new(context.ports.rule_book().ok()),
            roles: context.ports.clone(),
            definitions: context.definitions.clone(),
            learning: context.learning.clone(),
            presentations: crate::presentation::Cache::default(),
            uploads: Mutex::new(()),
            naming_pending: Mutex::new(None),
            packages: packages_port::Packages::default(),
            site_asks: std::sync::OnceLock::new(),
        });
        // Prepare the stored mapping once off the request path, so the first screen to open
        // does not pay for reading and checking every row. A request that arrives earlier
        // waits on the same lock and gets the same result; a later mapping change rebuilds.
        let warm = Arc::downgrade(&ports);
        let preparing = std::thread::Builder::new()
            .name("screens-prepare".into())
            .spawn(move || {
                // Whatever the composition runs first (nothing; a test holds the worker here).
                before_preparing();
                // Each step looks at the stop first: a stop ends the worker between steps, so
                // the stop's join waits for one step at most, never for the rest.
                let Some(ports) = warm.upgrade() else {
                    return;
                };
                // Sources set up before this start whose points were never offered to name
                // (the demo plant's points are the demo's own, never added).
                if !ports.demo
                    && ports.step()
                    && let Err(e) = ports.name_candidates(ENGINE)
                {
                    tracing::warn!("the points to name were not added: {e:#}");
                }
                if ports.step() {
                    let _ = ports.prepared();
                }
                // A decision sealed before a stop whose declarations were not yet sealed is
                // completed now. Each declaration is dated and signed by its own document's
                // decision, so this start adds no claim of its own.
                if ports.step()
                    && let Err(e) = ports.declare_items(ENGINE, (ports.now)().get())
                {
                    tracing::warn!("the documents' items were not brought in line: {e:?}");
                }
                // A drawing confirmed before its pipes were approved with it has them approved
                // now, signed and dated by the person who confirmed it.
                if ports.step()
                    && let Err(e) = ports.approve_confirmed_drawings()
                {
                    tracing::warn!("the confirmed drawings' pipes were not approved: {e:?}");
                }
            })
            .context("cannot start the screens' mapping preparation")?;
        // Rules held for tags the model does not have yet start on their own once it has them.
        let watch = Arc::downgrade(&ports);
        let every = Duration::from_millis(ports.screens.rule_wait_check_ms.get());
        let waiting = std::thread::Builder::new()
            .name("screens-rule-waits".into())
            .spawn(move || {
                loop {
                    // The stop (or the ports going) ends the wait at once.
                    if workers_stopped.recv_timeout(every) != Err(mpsc::RecvTimeoutError::Timeout) {
                        return;
                    }
                    let Some(ports) = watch.upgrade() else {
                        return;
                    };
                    if let Err(e) = ports.wake_waiting_rules() {
                        tracing::debug!("rules held for their tags not checked: {e:?}");
                    }
                    ports.retry_naming();
                }
            })
            .context("cannot start the check of rules held for their tags")?;
        if let Ok(mut workers) = ports.workers.lock() {
            workers.extend([preparing, waiting]);
        }
        Ok(ports)
    }

    /// Whether the stop has been given: the workers' signal is taken by [`Ports::stop`] before
    /// it joins them.
    fn stopping(&self) -> bool {
        self.workers_stop.lock().map_or(true, |stop| stop.is_none())
    }

    /// Whether the preparation worker may take its next step: not once the stop is given.
    fn step(&self) -> bool {
        let go_on = !self.stopping();
        #[cfg(test)]
        if go_on {
            self.prepare_steps
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        go_on
    }

    /// Stop the engine: its two workers are signalled and joined, then the access log and the
    /// document engine seal what is queued and close their logs, all before this returns and
    /// whoever else still holds the ports (a request). Later writes are refused.
    pub(crate) fn stop(&self) {
        // The workers first: once joined, none holds the ports or writes through them.
        drop(
            self.workers_stop
                .lock()
                .ok()
                .and_then(|mut stop| stop.take()),
        );
        let workers = self
            .workers
            .lock()
            .map(|mut workers| std::mem::take(&mut *workers))
            .unwrap_or_default();
        for worker in workers {
            if worker.thread().id() != std::thread::current().id() {
                let _ = worker.join();
            }
        }
        self.access.stop();
        self.documents.stop();
    }

    /// The door's engine with this engine's ports; groups not built here stay unavailable.
    pub(crate) fn engine(self: &Arc<Self>) -> kyubi_front_door::Engine {
        kyubi_front_door::Engine {
            look: self.clone(),
            audit: self.clone(),
            jobs: Some(self.clone()),
            run: None,
            setup: Some(self.clone()),
            context: Some(self.clone()),
            act: None,
            move_data: None,
            schemas: Some(self.clone()),
            ask_setup: Some(self.clone()),
            ask_uploads: Some(self.clone()),
            ask_schemas: None,
            ask_field: None,
            data: None,
            ask_data: None,
            uploads: Some(self.clone()),
            rules: Some(self.clone()),
            learning: Some(self.clone()),
            writes: Some(self.clone()),
            ask: None,
            link: None,
            link_admin: None,
        }
    }

    /// The model's places and machines a document can be filed to (`<level>:<label>`, and its
    /// label); none until the model is prepared.
    fn filing_targets(&self) -> Vec<(String, String)> {
        self.prepared()
            .map(|p| {
                let mut targets: Vec<_> = p
                    .nodes
                    .values()
                    .filter_map(|(node, _)| {
                        node.level
                            .as_ref()
                            .map(|level| (format!("{level}:{}", node.label), node.label.clone()))
                    })
                    .collect();
                for machine in &p.machines {
                    if let Some(path) = p.paths.get(&machine.node.id) {
                        let owner = path
                            .iter()
                            .map(|(_, segment)| segment.as_str())
                            .collect::<Vec<_>>()
                            .join("/");
                        targets
                            .push((format!("drawing-owner:{owner}"), machine.node.label.clone()));
                    }
                }
                targets.sort();
                targets.dedup();
                targets
            })
            .unwrap_or_default()
    }

    /// One document as a file a person reads, its machines matched to the plant's by name.
    fn document_file(
        &self,
        version: &str,
        search: Option<&str>,
        after: u64,
        limit: usize,
    ) -> Result<api::DocumentFileView, api::Error> {
        // Without a model the file is still read; its machines are just not in the plant yet.
        let p = self.prepared().ok();
        let plant = |instance: &str| {
            let p = p.as_ref()?;
            let m = p
                .machines
                .iter()
                .find(|m| kyubi_documents::program_file::same_name(&m.node.label, instance))?;
            let tags = p
                .bindings
                .get(&m.node.id)
                .into_iter()
                .flatten()
                .filter_map(|&i| p.rows.get(i))
                .map(|r| super::front_door_documents::PlantTag {
                    shown: format!(
                        "{}/{}",
                        m.node.label,
                        if r.signal.is_empty() {
                            &r.tag_name
                        } else {
                            &r.signal
                        }
                    ),
                    tag: r.tag_name.clone(),
                    signal: r.signal.clone(),
                })
                .collect();
            Some((m.node.clone(), tags))
        };
        self.documents.file(
            version,
            search,
            usize::try_from(after).unwrap_or(usize::MAX),
            limit,
            &self.filing_targets(),
            &plant,
        )
    }

    fn prepared(&self) -> Result<Arc<Prepared>, api::Error> {
        let mut cached = self.prepared.lock().map_err(|_| api::Error::Unavailable)?;
        let capture = revision::Capture::open(&self.config).map_err(unavailable_mapping)?;
        let folders = cached.as_ref().map_or(&[][..], |p| p.folders.as_slice());
        let view = capture.identity(folders).map_err(unavailable_mapping)?;
        let changes = self.documents.declared_changes()?;
        if let Some(found) = cached
            .as_ref()
            .filter(|p| p.identity == view && p.declared_changes == changes)
        {
            return Ok(found.clone());
        }
        let said = self.documents.said()?;
        let fresh = Arc::new(
            capture
                .build(&self.config, self.demo, folders, view, &said, &self.words)
                .map_err(unavailable_mapping)?,
        );
        self.visit(fresh.rows.len());
        // The learning engine reads signals by the words of the mapping just read; it starts
        // again only when those change, not for every rebuild (a settings revision).
        let bindings = crate::front_door_learning::bindings(&fresh.rows);
        let before = cached
            .as_ref()
            .map(|p| crate::front_door_learning::bindings(&p.rows));
        *cached = Some(fresh.clone());
        if before.as_ref() != Some(&bindings) {
            self.reads.bind(bindings);
        }
        Ok(fresh)
    }

    pub(crate) fn visit(&self, items: usize) {
        self.visited
            .fetch_add(u64::try_from(items).unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    #[cfg(test)]
    pub(crate) fn visited(&self) -> u64 {
        self.visited.load(Ordering::Relaxed)
    }

    /// Writable points from the gateway's settings, waiting requests and last writes from its
    /// write log. A box without a gateway has none of either.
    fn writes(&self, person: Option<&str>) -> api::WritesView {
        let now = (self.now)().get();
        let declared = gateway_declared(&self.config, &self.screens).map(|(_, d)| d);
        let aliases: Vec<String> = declared
            .as_ref()
            .map(|d| d.points.iter().map(|p| p.alias.clone()).collect())
            .unwrap_or_default();
        // Who may do what is the signed policy's, as the gateway sealed it in its write log.
        let (waiting, last, not_kept, trusted) = self
            .reads
            .with_writes(|w| {
                let waiting = w.writes.waiting(now);
                let trusted = w.trust().map(|trust| {
                    let signed: BTreeMap<String, Vec<String>> = waiting
                        .iter()
                        .map(|r| {
                            let names = trust
                                .signers(&r.id)
                                .iter()
                                .filter(|s| {
                                    s.purpose == kyubi_security::approval::digest::Purpose::Approve
                                })
                                .map(|s| s.person.clone())
                                .collect();
                            (r.id.clone(), names)
                        })
                        .collect();
                    (
                        self.approvals_view(trust, person, &aliases),
                        trust.policy().cloned(),
                        signed,
                        held_points(trust, declared.as_ref(), person),
                        point_fences(trust),
                    )
                });
                (waiting, w.writes.last(), w.writes.not_kept(), trusted)
            })
            .unwrap_or_default();
        let (approvals, in_force, mut signed, holds, fences) = match trusted {
            Some((view, policy, signed, holds, fences)) => {
                (Some(view), policy, signed, holds, fences)
            }
            None => (None, None, BTreeMap::new(), Vec::new(), BTreeMap::new()),
        };
        let unit_of = |source: &str, address: &str| {
            declared.as_ref().and_then(|d| {
                d.points
                    .iter()
                    .find(|p| p.device == source && p.address == address)
                    .and_then(|p| p.unit.clone())
            })
        };
        let me = person.and_then(|p| in_force.as_ref().and_then(|policy| policy.person(p)));
        api::WritesView {
            points: declared
                .as_ref()
                .map(|d| {
                    d.points
                        .iter()
                        .map(|p| api::WritablePoint {
                            alias: p.alias.clone(),
                            source: p.device.clone(),
                            address: p.address.clone(),
                            minimum: p.minimum.into(),
                            maximum: p.maximum.into(),
                            max_step: p.max_step.into(),
                            ttl_ms: u64::from(p.ttl_ms),
                            business: p.datatype == "json",
                            unit: p.unit.clone(),
                            owner: in_force
                                .as_ref()
                                .and_then(|policy| policy.owner_of(&p.alias))
                                .map(|o| ownership_of(&o.owner)),
                            deadband: (p.deadband > 0.0).then(|| p.deadband.into()),
                            fence: fences.get(&p.alias).cloned(),
                            you_commission: me.is_some_and(|me| {
                                !me.keys.is_empty()
                                    && p.datatype != "json"
                                    && in_force
                                        .as_ref()
                                        .and_then(|policy| policy.class_of(&p.alias))
                                        .is_some_and(|c| me.approves.contains(&c.name))
                            }),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            approvers: in_force.as_ref().map_or(0, |p| {
                p.people
                    .iter()
                    .filter(|p| !p.keys.is_empty() && !p.approves.is_empty())
                    .count() as u64
            }),
            waiting: waiting
                .into_iter()
                .map(|w| api::WaitingWrite {
                    unit: unit_of(&w.source, &w.address),
                    signed_by: signed.remove(&w.id).unwrap_or_default(),
                    id: w.id,
                    source: w.source,
                    address: w.address,
                    value: w.value.into(),
                    by: w.by,
                    at_ms: w.at_ms,
                    expires_ms: w.expires_ms,
                    reason: w.reason,
                    fields: w
                        .fields
                        .into_iter()
                        .map(|(name, value)| api::WriteField { name, value })
                        .collect(),
                })
                .collect(),
            last: last
                .into_iter()
                .map(|l| {
                    use kyubi_screen_reads::Outcome as O;
                    let (source, address, value) = match l.target {
                        Some((s, a, v)) => (Some(s), Some(a), Some(v.into())),
                        None => (None, None, None),
                    };
                    let step = |at_ms, actor, sequence| api::WriteReceiptStep {
                        at_ms,
                        actor,
                        value: None,
                        evidence: format!("write #{sequence}"),
                    };
                    let observation =
                        |seen: &kyubi_command_contract::command::CommandObservation| {
                            api::WriteReceiptStep {
                                at_ms: seen.at.get(),
                                actor: None,
                                value: l
                                    .receipt
                                    .encoding
                                    .and_then(|encoding| {
                                        kyubi_command_contract::command::value::number(
                                            encoding, seen.value,
                                        )
                                    })
                                    .map(Into::into),
                                evidence: format!("{} #{}", seen.record.log, seen.record.seq),
                            }
                        };
                    let before = l
                        .receipt
                        .attempted
                        .as_ref()
                        .and_then(|(_, _, baseline)| baseline.as_ref().map(observation));
                    let readback = l.receipt.readback.as_ref().map(observation);
                    let expires_ms = l
                        .receipt
                        .requested
                        .as_ref()
                        .map(|(_, _, expiry, _)| *expiry);
                    let receipt = api::WriteReceipt {
                        requested: l
                            .receipt
                            .requested
                            .map(|(at, actor, _, seq)| step(at, Some(actor), seq)),
                        expires_ms,
                        approved: l
                            .receipt
                            .approved
                            .map(|(at, actor, seq)| step(at, Some(actor), seq)),
                        attempted: l.receipt.attempted.map(|(at, seq, _)| step(at, None, seq)),
                        before,
                        readback,
                        evidence: format!("write #{}", l.sequence),
                    };
                    api::LastWrite {
                        id: l.id,
                        source,
                        address,
                        value,
                        outcome: match l.outcome {
                            O::Rejected => api::WriteOutcome::Rejected,
                            O::Sent => api::WriteOutcome::Sent,
                            O::Refused => api::WriteOutcome::Refused,
                            O::NotSent => api::WriteOutcome::NotSent,
                            O::Uncertain => api::WriteOutcome::Uncertain,
                            O::Confirmed => api::WriteOutcome::Confirmed,
                            O::ManualCheck => api::WriteOutcome::ManualCheck,
                            O::Approved => api::WriteOutcome::Approved,
                            O::Cancelled => api::WriteOutcome::Cancelled,
                            O::Created => api::WriteOutcome::Created,
                            O::Reached => api::WriteOutcome::Reached,
                            O::NotReached => api::WriteOutcome::NotReached,
                        },
                        at_ms: l.at_ms,
                        receipt: Some(receipt),
                    }
                })
                .collect(),
            not_kept,
            policy: declared
                .as_ref()
                .and_then(|d| kyubi_config::gateway::current_policy(&d.write_dir)),
            // A person with a key the signed policy lets ask, or approve some class.
            you_request: me.is_some_and(|p| p.requests && !p.keys.is_empty()),
            you_approve: me.is_some_and(|p| !p.approves.is_empty() && !p.keys.is_empty()),
            approvals: declared.as_ref().and(approvals),
            holds,
        }
    }

    /// The limits a picture and tags keep (screens settings).
    pub(crate) fn card_limits(&self) -> crate::presentation::Limits {
        let s = &self.screens;
        crate::presentation::Limits {
            bytes: s.card_bytes,
            paths: s.icon_paths,
            path_bytes: s.icon_path_bytes,
            tags: s.tags,
            tag_chars: s.tag_chars,
        }
    }

    /// Every installed package's checked picture and tags, by digest.
    pub(crate) fn presentations(
        &self,
        packages: kyubi_adapter_contract::adapter::PackageLimits,
    ) -> HashMap<String, api::Presentation> {
        let s = &self.screens;
        crate::presentation::all(
            &self.config,
            packages,
            &self.presentations,
            crate::presentation::Limits {
                bytes: s.card_bytes,
                paths: s.icon_paths,
                path_bytes: s.icon_path_bytes,
                tags: s.tags,
                tag_chars: s.tag_chars,
            },
        )
    }

    /// Each configured source's flow from the read side, each output's from its own state and
    /// its package's declaration.
    fn flows(&self) -> Result<api::FlowsView, api::Error> {
        let policy = kyubi_collector::settings::effective(&self.config)
            .map_err(|_| api::Error::Unavailable)?;
        let now = (self.now)().get();
        let channels =
            kyubi_collector::workspace::load(&self.config).map_err(|_| api::Error::Unavailable)?;
        let snapshot = kyubi_collector::operations::Backend {
            state: kyubi_collector::state::dir(&self.config),
            max_bytes: policy.runtime.operations_max_bytes.get(),
        }
        .snapshot()
        .ok();
        let packages =
            kyubi_collector::adapter_settings::all_installed(&self.config).unwrap_or_default();
        let connections = &channels.installed.connections;
        let is_output = |c: &&kyubi_adapter_contract::installed_sources::InstalledConnection| {
            c.resource == kyubi_adapter_contract::adapter::ResourceKind::Sink
        };
        let (sources, not_tracked) = self
            .reads
            .with(|sides| {
                let flows = &sides.flows;
                let sources: Vec<_> = flows
                    .views(now)
                    .into_iter()
                    .map(|f| api::SourceFlowView {
                        source: f.source,
                        window_readings: f.window_readings,
                        window_s: f.window_s,
                        reconnects_24h: f.reconnects_24h,
                        gaps_24h: f.gaps_24h,
                        missing_ms_24h: f.missing_ms_24h,
                        connected_since_ms: f.connected_since_ms,
                        last_reading_ms: f.last_reading_ms,
                    })
                    .collect();
                (sources, flows.not_tracked())
            })
            .ok_or(api::Error::Unavailable)?;
        let outputs = connections
            .iter()
            .filter(is_output)
            .map(|c| {
                let face = snapshot
                    .as_ref()
                    .and_then(|s| s.faces.iter().find(|f| f.name == c.id));
                let sizes = face.and_then(|f| f.sizes.as_ref());
                let package = packages.iter().find(|p| {
                    p.manifest.id == c.adapter
                        && p.manifest.version == c.version
                        && p.digest == c.digest
                });
                let targets = package
                    .map(|p| {
                        p.manifest
                            .setup
                            .fields
                            .iter()
                            .filter(|field| {
                                self.screens.send_fields.contains(&field.id)
                                    && !matches!(
                                        field.kind,
                                        kyubi_adapter_contract::connection_setup::SetupValueKind::Reference
                                    )
                            })
                            .filter_map(|field| {
                                c.settings
                                    .values
                                    .get(&field.id)
                                    .map(|value| api::SendTarget {
                                        label: field.label.clone(),
                                        value: value.clone(),
                                    })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                api::OutputFlowView {
                    output: c.id.clone(),
                    records_per_second: sizes.map(|s| s.records_per_second),
                    acknowledged: face.and_then(|f| f.acknowledged.map(kyubi_core::SeqId::get)),
                    sends: api::OutputSends {
                        shapes: package
                            .map(|p| {
                                p.manifest
                                    .compatibility
                                    .serves
                                    .iter()
                                    .map(|served| served.shape.as_str().to_owned())
                                    .collect()
                            })
                            .unwrap_or_default(),
                        targets,
                        batch_records: sizes.map(|s| s.batch_records as u64),
                    },
                }
            })
            .collect();
        Ok(api::FlowsView {
            at_ms: now,
            sources,
            outputs,
            not_tracked,
        })
    }

    fn sources(&self, budget: api::ReadBudget) -> Result<api::SourcesView, api::Error> {
        let policy = kyubi_collector::settings::effective(&self.config)
            .map_err(|_| api::Error::Unavailable)?;
        let now = (self.now)();
        let snapshot = kyubi_collector::operations::Backend {
            state: kyubi_collector::state::dir(&self.config),
            max_bytes: policy.runtime.operations_max_bytes.get(),
        }
        .snapshot();
        let channels =
            kyubi_collector::workspace::load(&self.config).map_err(|_| api::Error::Unavailable)?;
        let shown = self.presentations(policy.packages);
        let profiles = views::profiles(&self.config, &channels, policy.packages, &shown)?;
        let overview = self.overview(snapshot.as_ref().ok(), &channels, &profiles, budget)?;
        let snapshot = snapshot.ok();
        let mut configured = BTreeMap::new();
        for connection in &channels.installed.connections {
            if connection.resource != kyubi_adapter_contract::adapter::ResourceKind::Sink {
                configured.insert(
                    connection.id.clone(),
                    api::SourceView {
                        profile: profiles.get(&connection.id).cloned(),
                        source: connection.id.clone(),
                        state: api::SourceState::Unknown,
                        cause: None,
                        down_since_ms: None,
                        last_received_ms: None,
                        next_try_ms: None,
                        received: 0,
                    },
                );
            }
        }
        let Some(snapshot) = snapshot else {
            let mut sources: Vec<_> = configured.into_values().collect();
            let not_shown = sources.len().saturating_sub(budget.items.get()) as u64;
            sources.truncate(budget.items.get());
            return Ok(api::SourcesView {
                overview,
                at_ms: now.get(),
                sampled_ms: None,
                sources,
                not_shown,
            });
        };
        let fresh = snapshot.freshness(now, Duration::from_millis(policy.ui.freshness_ms.get()))
            == Freshness::Fresh;
        let stale_after = i64::try_from(self.screens.stale_after_ms.get()).unwrap_or(i64::MAX);
        let sources: Vec<_> = snapshot
            .sources
            .iter()
            .map(|s| {
                let down = matches!(
                    s.link.map(|l| l.state),
                    Some(LinkState::Down | LinkState::Closed | LinkState::Failed)
                ) || s.down_since.is_some()
                    || s.diagnostic.is_some();
                let state = if !fresh {
                    api::SourceState::Unknown
                } else if down && s.next_try.is_some() {
                    api::SourceState::Retrying
                } else if down {
                    api::SourceState::Stopped
                } else if s
                    .last_received
                    .is_none_or(|at| now.get().saturating_sub(at.get()) > stale_after)
                {
                    api::SourceState::Stale
                } else {
                    api::SourceState::Up
                };
                api::SourceView {
                    profile: profiles.get(s.device.as_str()).cloned(),
                    source: s.device.to_string(),
                    state,
                    cause: s.diagnostic.clone(),
                    down_since_ms: s.down_since.map(TimestampMs::get),
                    last_received_ms: s.last_received.map(TimestampMs::get),
                    next_try_ms: s.next_try.map(TimestampMs::get),
                    received: s.received_values,
                }
            })
            .collect();
        for source in sources {
            configured.insert(source.source.clone(), source);
        }
        let mut sources: Vec<_> = configured.into_values().collect();
        let shown = budget.items.get().min(sources.len());
        let not_shown = (sources.len() - shown) as u64;
        sources.truncate(shown);
        Ok(api::SourcesView {
            overview,
            at_ms: now.get(),
            sampled_ms: Some(snapshot.at.get()),
            sources,
            not_shown,
        })
    }

    /// Each proposed register's latest reading, from the readings read side (never a second
    /// store): the point whose address, without its leading unit id, is the proposal's, when
    /// exactly one source reads it.
    fn register_readings(&self, view: &mut api::RegisterMapView) -> Result<(), api::Error> {
        let policy = kyubi_collector::settings::effective(&self.config)
            .map_err(|_| api::Error::Unavailable)?;
        // Still reading the log back after a start: no register shows a reading from before the
        // stop as its current one.
        if self.tracker.replay.view().is_some() {
            return Ok(());
        }
        let names = self
            .tracker
            .names
            .read()
            .map_err(|_| api::Error::Unavailable)?
            .clone();
        let points = self
            .tracker
            .points
            .read()
            .map_err(|_| api::Error::Unavailable)?;
        self.visit(points.len());
        for proposal in &mut view.proposals {
            let address = proposal.point.split(' ').next().unwrap_or("");
            let unit = proposal
                .point
                .split(' ')
                .skip_while(|w| *w != "unit")
                .nth(1)
                .map(str::to_owned);
            let matching: Vec<_> = points
                .values()
                .filter(|envelope| {
                    names.channel_of(envelope).is_some_and(|c| {
                        c.address
                            .as_str()
                            .split_once('/')
                            .is_some_and(|(_, rest)| rest == address)
                    })
                })
                .collect();
            let [envelope] = matching.as_slice() else {
                continue;
            };
            let Some(channel) = names.channel_of(envelope) else {
                continue;
            };
            if let Some(l) = names.latest_of(envelope, policy.inspection) {
                proposal.reading = Some(api::RegisterReading {
                    source: channel.device.to_string(),
                    address: channel.address.to_string(),
                    value: l.value,
                    unit: l.unit.or(unit),
                    quality: l.quality,
                    at_ms: l.at_ms,
                });
            }
        }
        Ok(())
    }

    fn readings(
        &self,
        source: Option<&str>,
        after: Option<&api::Name>,
        limit: NonZeroUsize,
    ) -> Result<api::ReadingsView, api::Error> {
        let policy = kyubi_collector::settings::effective(&self.config)
            .map_err(|_| api::Error::Unavailable)?;
        // Still reading the log back after a start: say how far, and show no reading, so values
        // from before the stop never stand as the current ones.
        if let Some(replaying) = self.tracker.replay.view() {
            return Ok(api::ReadingsView {
                total: 0,
                not_tracked: 0,
                page: api::Page {
                    items: Vec::new(),
                    next: None,
                },
                replaying: Some(replaying),
            });
        }
        let names = self
            .tracker
            .names
            .read()
            .map_err(|_| api::Error::Unavailable)?
            .clone();
        let points = self
            .tracker
            .points
            .read()
            .map_err(|_| api::Error::Unavailable)?;
        self.visit(points.len());
        let scoped: Vec<_> = points
            .values()
            .filter(|envelope| {
                source.is_none_or(|source| {
                    names
                        .channel_of(envelope)
                        .is_some_and(|channel| channel.device.as_str() == source)
                })
            })
            .collect();
        let total = scoped.len();
        let start = offset(after, total)?;
        // Where this source's names split, learned from its names (the syntax engine).
        let separator = kyubi_syntax::pattern::separator(
            scoped
                .iter()
                .filter_map(|envelope| names.latest_of(envelope, policy.inspection))
                .map(|l| l.point)
                .collect::<Vec<_>>()
                .iter()
                .map(String::as_str),
        );
        let mut items = Vec::new();
        for envelope in scoped.into_iter().skip(start).take(limit.get()) {
            if let Some(l) = names.latest_of(envelope, policy.inspection) {
                let parts = reading_parts(
                    &l.point,
                    l.meaning.as_deref(),
                    l.unconfirmed,
                    separator.as_deref(),
                );
                items.push(api::ReadingView {
                    source: names
                        .channel_of(envelope)
                        .map(|channel| channel.device.to_string()),
                    address: names
                        .channel_of(envelope)
                        .map(|channel| channel.address.as_str().to_owned()),
                    point: l.point,
                    meaning: l.meaning,
                    value: l.value,
                    unit: l.unit,
                    quality: l.quality,
                    at_ms: l.at_ms,
                    unconfirmed: l.unconfirmed,
                    gap: l.gap.map(|(cause, last_seen_ms)| api::GapView {
                        cause,
                        last_seen_ms,
                    }),
                    parts,
                });
            }
        }
        let end = start + limit.get().min(total - start);
        Ok(api::ReadingsView {
            replaying: None,
            total: total as u64,
            not_tracked: self.tracker.not_tracked.load(Ordering::Relaxed),
            page: api::Page {
                items,
                next: (end < total)
                    .then(|| api::Name::new(end.to_string()))
                    .transpose()?,
            },
        })
    }

    /// Confirmed rows that no longer behave as when confirmed, or that have a unit question.
    /// Only rows confirmed with a baseline are looked at, and at most once per stale period.
    fn live_doubts(&self, p: &Prepared) -> Arc<Vec<usize>> {
        let now = (self.now)().get();
        let generation = self.behaviour.generation();
        let fresh_for = i64::try_from(self.screens.stale_after_ms.get()).unwrap_or(i64::MAX);
        let mut held = self.doubts.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((view, at_generation, at, rows)) = held.as_ref()
            && *view == p.view
            && *at_generation == generation
            && now.saturating_sub(*at) < fresh_for
        {
            return rows.clone();
        }
        let candidates: Vec<usize> = (0..p.rows.len())
            .filter(|i| {
                let row = &p.rows[*i];
                !is_unsure(row)
                    && MappingStatus::parse(&row.status) == Some(MappingStatus::Confirmed)
                    && !row
                        .cell(kyubi_collector::behaviour::cell::BASELINE)
                        .is_empty()
            })
            .collect();
        let mut found = Vec::new();
        for chunk in candidates.chunks(self.screens.page_items.get()) {
            let tagged = self
                .behaviour
                .tagged(&p.rows, chunk, &p.naming, &p.weights, now);
            found.extend(chunk.iter().zip(&tagged).filter_map(|(i, t)| {
                (t.name.state == kyubi_context::behaviour::name_state::NameState::ToReconfirm)
                    .then_some(*i)
            }));
        }
        let found = Arc::new(found);
        *held = Some((p.view, generation, now, found.clone()));
        found
    }

    /// Every row a person still has to look at: the stored ones, then the live doubts.
    fn to_look_at(&self, p: &Prepared) -> Vec<usize> {
        let mut all = p.unsure.clone();
        all.extend(self.live_doubts(p).iter());
        all
    }

    /// Every row still to name, sorted into Sure, Likely groups and Unknown.
    fn grouped(&self, p: &Prepared) -> Grouped {
        let listed = self.to_look_at(p);
        let sure_at = self.behaviour.sure_at();
        let conflict = self.behaviour.conflict_words();
        let now = (self.now)().get();
        let mut out = Grouped {
            sure: vec![],
            likely: vec![],
            unknown: vec![],
            proposed: HashMap::new(),
            machine: HashMap::new(),
            reason: HashMap::new(),
        };
        let mut likely = vec![];
        for chunk in listed.chunks(self.screens.page_items.get()) {
            let tagged = self
                .behaviour
                .tagged(&p.rows, chunk, &p.naming, &p.weights, now);
            for (&i, answer) in chunk.iter().zip(&tagged) {
                let row = &p.rows[i];
                let machine = match row.cell(&p.naming.object) {
                    "" => answer
                        .cells
                        .get(&p.naming.object)
                        .cloned()
                        .unwrap_or_default(),
                    held => held.to_owned(),
                };
                out.machine.insert(i, machine);
                let shown = kyubi_collector::behaviour::shown(row, answer, &conflict);
                let high = kyubi_context::mapping_confidence::Confidence::High.as_str();
                let medium = kyubi_context::mapping_confidence::Confidence::Medium.as_str();
                // What the row would become, and whether that is Sure: behaviour's proposal by
                // its share of the evidence against the site's mark; else the name's own guess
                // (its cells as filled), Sure when rated High, Likely when Medium.
                let proposal = match &answer.proposal.answer {
                    kyubi_context::behaviour::weigh::Answer::Proposed { name, share, .. }
                        if !answer.cells.is_empty() && answer.clash.is_none() =>
                    {
                        Some((name.clone(), *share >= sure_at, true))
                    }
                    _ if answer.clash.is_none()
                        && (shown.confidence == high || shown.confidence == medium) =>
                    {
                        let guess: Vec<&str> = guessed_columns(row)
                            .iter()
                            .map(|c| row.cell(c))
                            .filter(|v| !v.is_empty())
                            .collect();
                        (!guess.is_empty())
                            .then(|| (guess.join(" / "), shown.confidence == high, false))
                    }
                    _ => None,
                };
                let open =
                    answer.name.state == kyubi_context::behaviour::name_state::NameState::Proposed;
                // A proposal that would still leave the row refused by the import's check (a cell
                // it does not fill, such as the machine) needs a person: it waits with Unknown.
                let accepted = |takes: bool| {
                    let mut trial = row.clone();
                    if takes {
                        for (column, value) in &answer.cells {
                            trial.set_cell(column, value.clone());
                        }
                    }
                    trial.status = MappingStatus::Confirmed.as_str().to_owned();
                    kyubi_context::context_mapping::check(&p.context, &p.configured, &[trial])
                        .is_ok()
                };
                match proposal {
                    Some((name, sure, takes)) if open && accepted(takes) => {
                        out.proposed.insert(i, name);
                        if sure {
                            out.sure.push(i);
                        } else {
                            likely.push(i);
                        }
                    }
                    _ => {
                        let why = [shown.reason, shown.unknown]
                            .into_iter()
                            .find(|w| !w.is_empty())
                            .unwrap_or_default();
                        out.reason.insert(i, why);
                        out.unknown.push((i, 0));
                    }
                }
            }
        }
        // Likely: tags whose names share a pattern and whose proposals agree go together; one
        // alone goes with its machine's other proposals.
        let mut by_pattern: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
        for &i in &likely {
            let name = pattern(p.rows[i].source_name());
            let proposed = pattern(out.proposed.get(&i).map_or("", String::as_str));
            by_pattern.entry((name, proposed)).or_default().push(i);
        }
        let mut by_machine: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for ((name, proposed), rows) in by_pattern {
            if rows.len() > 1 {
                out.likely.push((
                    format!("p:{name}\u{2192}{proposed}"),
                    api::GroupBy::Pattern,
                    name,
                    proposed,
                    rows,
                ));
            } else {
                for i in rows {
                    let machine = out.machine.get(&i).cloned().unwrap_or_default();
                    by_machine.entry(machine).or_default().push(i);
                }
            }
        }
        for (machine, rows) in by_machine {
            let first = pattern(out.proposed.get(&rows[0]).map_or("", String::as_str));
            let shared = rows
                .iter()
                .all(|i| pattern(out.proposed.get(i).map_or("", String::as_str)) == first);
            out.likely.push((
                format!("m:{machine}"),
                api::GroupBy::Machine,
                machine,
                if shared { first } else { String::new() },
                rows,
            ));
        }
        out.likely
            .sort_by(|a, b| b.4.len().cmp(&a.4.len()).then_with(|| a.0.cmp(&b.0)));
        // Unknown: one at a time, the machine with most tags still to name first.
        let mut size: HashMap<&str, u64> = HashMap::new();
        for (i, _) in &out.unknown {
            *size
                .entry(out.machine.get(i).map_or("", String::as_str))
                .or_default() += 1;
        }
        let sizes: HashMap<usize, u64> = out
            .unknown
            .iter()
            .map(|(i, _)| (*i, size[out.machine.get(i).map_or("", String::as_str)]))
            .collect();
        for entry in &mut out.unknown {
            entry.1 = sizes[&entry.0];
        }
        let machine_of = |i: &usize| out.machine.get(i).cloned().unwrap_or_default();
        let mut unknown = std::mem::take(&mut out.unknown);
        unknown.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| machine_of(&a.0).cmp(&machine_of(&b.0)))
                .then_with(|| p.rows[a.0].source_name().cmp(p.rows[b.0].source_name()))
        });
        out.unknown = unknown;
        out
    }

    fn name_group(
        &self,
        p: &Prepared,
        g: &Grouped,
        (key, by, label, proposed): (String, api::GroupBy, String, String),
        rows: &[usize],
    ) -> api::NameGroup {
        api::NameGroup {
            key,
            by,
            label,
            proposed,
            count: rows.len() as u64,
            preview: rows
                .iter()
                .take(self.screens.name_preview)
                .map(|&i| api::NamePreview {
                    tag: api::TagRef {
                        device: p.rows[i].device.clone(),
                        address: p.rows[i].address.clone(),
                    },
                    name: p.rows[i].source_name().to_owned(),
                    proposed: g.proposed.get(&i).cloned().unwrap_or_default(),
                })
                .collect(),
            digest: tags_digest(p, rows),
        }
    }

    /// Every tag still to name, grouped: Sure, Likely groups (largest first), Unknown (biggest
    /// machine first), each list at most `limit` long.
    fn name_groups(&self, limit: NonZeroUsize) -> Result<api::NameGroupsView, api::Error> {
        let p = self.prepared()?;
        let g = self.grouped(&p);
        let sure_at = self.behaviour.sure_at();
        Ok(api::NameGroupsView {
            view: p.view,
            // The mark is a share of the evidence, 0 to 1, checked when the settings load.
            sure_at_percent: (sure_at * 100.0).round().clamp(0.0, 100.0) as u8,
            sure: self.name_group(
                &p,
                &g,
                (
                    "sure".into(),
                    api::GroupBy::Sure,
                    String::new(),
                    String::new(),
                ),
                &g.sure,
            ),
            likely: g
                .likely
                .iter()
                .take(limit.get())
                .map(|(key, by, label, proposed, rows)| {
                    self.name_group(
                        &p,
                        &g,
                        (key.clone(), *by, label.clone(), proposed.clone()),
                        rows,
                    )
                })
                .collect(),
            likely_not_shown: g.likely.len().saturating_sub(limit.get()) as u64,
            unknown: g
                .unknown
                .iter()
                .take(limit.get())
                .map(|&(i, size)| api::UnknownName {
                    missing: p.missing.get(&i).cloned().unwrap_or_default(),
                    tag: api::TagRef {
                        device: p.rows[i].device.clone(),
                        address: p.rows[i].address.clone(),
                    },
                    name: p.rows[i].source_name().to_owned(),
                    machine: g.machine.get(&i).cloned().unwrap_or_default(),
                    machine_tags: size,
                    reason: g.reason.get(&i).cloned().unwrap_or_default(),
                })
                .collect(),
            unknown_total: g.unknown.len() as u64,
        })
    }

    fn unsure(
        &self,
        after: Option<&api::Name>,
        limit: NonZeroUsize,
    ) -> Result<api::UnsureView, api::Error> {
        let p = self.prepared()?;
        let schema = kyubi_collector::workspace::load(&self.config)
            .and_then(|c| Ok(c.context.mapping_schema()?))
            .map_err(|_| api::Error::Unavailable)?;
        let listed = self.to_look_at(&p);
        let start = offset(after, listed.len())?;
        let end = start.saturating_add(limit.get()).min(listed.len());
        let wanted = &listed[start..end];
        self.visit(listed.len() + wanted.len());
        let tagged =
            self.behaviour
                .tagged(&p.rows, wanted, &p.naming, &p.weights, (self.now)().get());
        let conflict = self.behaviour.conflict_words();
        let items = wanted
            .iter()
            .zip(&tagged)
            .map(|(&i, tagged)| {
                let row = &p.rows[i];
                let columns = guessed_columns(row);
                let group = p
                    .look_alikes
                    .get(&(shape(row.source_name()), columns.clone()));
                let alikes = group.map_or(0, |v| v.len().saturating_sub(1));
                let representative = group.and_then(|v| v.first()).map_or(row, |i| &p.rows[*i]);
                let shown = kyubi_collector::behaviour::shown(row, tagged, &conflict);
                let proposed = match &tagged.proposal.answer {
                    kyubi_context::behaviour::weigh::Answer::Proposed { name, .. }
                        if !tagged.cells.is_empty() && tagged.clash.is_none() =>
                    {
                        name.clone()
                    }
                    _ => String::new(),
                };
                let machine = match row.cell(&p.naming.object) {
                    "" => tagged
                        .cells
                        .get(&p.naming.object)
                        .cloned()
                        .unwrap_or_default(),
                    held => held.to_owned(),
                };
                // A name the schema's own check refuses is not proposed: it says what is
                // missing instead, and is never offered to confirm.
                let problems = p.problems.get(&i).cloned().unwrap_or_default();
                let (state, unknown) =
                    shown_state(tagged.name.state.code(), &problems, shown.unknown);
                let filled = |field: &str| {
                    !row.cell(field).is_empty()
                        || (tagged.clash.is_none()
                            && tagged.cells.get(field).is_some_and(|v| !v.is_empty()))
                };
                let missing: Vec<String> = schema
                    .namer()
                    .data()
                    .confidence_fields
                    .iter()
                    .filter(|field| schema.namer().declares(field) && !filled(field))
                    .map(|field| schema.label(field).to_owned())
                    .collect();
                let placed: Vec<&str> = columns
                    .iter()
                    .filter(|c| **c != p.naming.object)
                    .map(|c| row.cell(c))
                    .chain(
                        tagged
                            .cells
                            .iter()
                            .filter(|(c, _)| tagged.clash.is_none() && **c != p.naming.object)
                            .map(|(_, v)| v.as_str()),
                    )
                    .collect();
                let unmatched = if missing.is_empty() {
                    String::new()
                } else {
                    unplaced_part(row.source_name(), &placed)
                };
                api::UnsureTag {
                    cohort: api::TagRef {
                        device: representative.device.clone(),
                        address: representative.address.clone(),
                    },
                    tag: api::TagRef {
                        device: row.device.clone(),
                        address: row.address.clone(),
                    },
                    name: row.source_name().to_owned(),
                    guess: columns
                        .iter()
                        .map(|c| (c.as_str(), row.cell(c)))
                        .chain(
                            tagged
                                .cells
                                .iter()
                                .filter(|_| tagged.clash.is_none())
                                .map(|(c, v)| (c.as_str(), v.as_str())),
                        )
                        .map(|(column, value)| api::CellView {
                            column: schema.label(column).to_owned(),
                            value: value.to_owned(),
                        })
                        .collect(),
                    confidence: shown.confidence,
                    reason: shown.reason,
                    look_alikes: alikes as u64,
                    problems: problems.clone(),
                    state,
                    machine,
                    proposed,
                    unknown,
                    ask: tagged.proposal.ask.clone(),
                    questions: tagged.proposal.questions.clone(),
                    shifted_at_ms: tagged.shifted_at_ms,
                    unmatched,
                    missing,
                }
            })
            .collect();
        Ok(api::UnsureView {
            view: p.view,
            columns: p.columns.clone(),
            evidence: self.behaviour.evidence(),
            total: listed.len() as u64,
            page: api::Page {
                items,
                next: (end < listed.len())
                    .then(|| api::Name::new(end.to_string()))
                    .transpose()?,
            },
        })
    }

    fn look_now(
        &self,
        query: api::LookQuery,
        budget: api::ReadBudget,
    ) -> Result<api::LookReply, api::Error> {
        use api::{LookQuery as Q, LookReply as R};
        if query.limit().is_some_and(|l| l > budget.items) {
            return Err(api::Error::Budget);
        }
        match query {
            Q::TagPattern {
                pattern,
                show,
                search,
                after,
                limit,
            } => self
                .tag_pattern(
                    pattern.as_ref(),
                    show,
                    search.as_deref(),
                    after.as_ref(),
                    limit,
                )
                .map(R::TagPattern),
            Q::SyntaxCheck {
                text,
                context,
                cursor,
            } => self.syntax_check(&text, context, cursor).map(R::Syntax),
            Q::Why { subject } => self.why(&subject).map(R::Why),
            Q::EvidenceConflicts { after, limit } => self
                .evidence_conflicts(after.as_ref(), limit)
                .map(R::EvidenceConflicts),
            Q::Guard {} => crate::front_door_guard::view(
                &self.config,
                &self.owners,
                self.screens.scan_records.get(),
                self.screens.page_items.get(),
            )
            .map(R::Guard),
            Q::Trend {
                signals,
                from_ms,
                to_ms,
                points,
            } => self
                .trend
                .look(&signals, from_ms, to_ms, points)
                .map(R::Trend),
            Q::Flows {} => self.flows().map(R::Flows),
            Q::Writes {} => Ok(R::Writes(self.writes(None))),
            Q::Documents { search, limit } => {
                let mut view =
                    self.documents
                        .look(search.as_deref(), limit.get(), &self.filing_targets())?;
                meanings::name(
                    self.prepared()?.dictionary.as_deref(),
                    view.documents.iter_mut().flat_map(|d| &mut d.findings),
                );
                Ok(R::Documents(view))
            }
            Q::MachineKindProposals { limit } => self
                .kind_proposals(limit.get())
                .map(R::MachineKindProposals),
            Q::DocumentDrawing { version } => {
                self.document_drawing(&version).map(R::DocumentDrawing)
            }
            Q::DocumentFile {
                version,
                search,
                after,
                limit,
            } => self
                .document_file(&version, search.as_deref(), after, limit.get())
                .map(R::DocumentFile),
            Q::RegisterMap { limit } => {
                let mut view = self.documents.register_map(limit.get())?;
                self.register_readings(&mut view)?;
                Ok(R::RegisterMap(view))
            }
            Q::Kept {} => self
                .reads
                .with(|sides| {
                    let account = sides.kept.account();
                    api::KeptView {
                        records: account.records,
                        kinds: account
                            .kinds
                            .into_iter()
                            .map(|k| api::KeptKind {
                                kind: k.kind,
                                records: k.records,
                            })
                            .collect(),
                        head: account.head.map(|(id, hash)| api::KeptHead { id, hash }),
                        check: match account.check {
                            kyubi_screen_reads::Check::Empty => api::ChainCheck::Empty,
                            kyubi_screen_reads::Check::Holds { from } => {
                                api::ChainCheck::Holds { from }
                            }
                            kyubi_screen_reads::Check::Broken { at, reason } => {
                                api::ChainCheck::Broken { at, reason }
                            }
                        },
                    }
                })
                .map(R::Kept)
                .ok_or(api::Error::Unavailable),
            Q::Health {} => Ok(R::Health(api::Health {
                state: api::HealthState::Healthy,
                at_ms: (self.now)().get(),
            })),
            Q::LanguagePacks {} => {
                let prepared = self.prepared()?;
                let mut view = crate::language_table::packs(prepared.dictionary.as_deref());
                if let Some(dictionary) = &prepared.dictionary {
                    for pack in &mut view.packs {
                        let site = self.site_language(&prepared, &pack.language)?;
                        crate::language_table::site_coverage(dictionary, pack, site.decisions());
                    }
                }
                if !view.packs.is_empty() && !prepared.outputs.is_empty() {
                    let settings = kyubi_output_mapping::Settings::shipped()
                        .map_err(|_| api::Error::Unavailable)?;
                    let folder = kyubi_collector::output_contracts::folder(&self.config);
                    let state = folder.parent().ok_or(api::Error::Unavailable)?;
                    let mut selections = Vec::new();
                    for output in &prepared.outputs {
                        let signed =
                            kyubi_collector::output_contracts::signed(state, output, &settings)
                                .map_err(|_| api::Error::Unavailable)?;
                        if let Some(contract) = signed {
                            if contract.output != *output
                                || !contract.direction.is_out()
                                || contract.version == 0
                            {
                                return Err(api::Error::Unavailable);
                            }
                            if let Some(language) = contract.language {
                                selections.push((output.as_str(), language));
                            }
                        }
                    }
                    view.set_outputs(
                        selections
                            .iter()
                            .map(|(output, language)| (*output, language.as_str())),
                    );
                }
                Ok(R::LanguagePacks(view))
            }
            Q::Words {
                after,
                limit,
                known,
            } => {
                // Built once per prepared model; a page of it, or nothing when unchanged.
                let prepared = self.prepared()?;
                let words = prepared
                    .meaning_words
                    .as_ref()
                    .map_err(|_| api::Error::Refused(api::Reason::WordsUnreadable))?;
                Ok(R::Words(words.page(after, limit, known.as_deref())))
            }
            Q::LanguageTerms(query) => {
                let prepared = self.prepared()?;
                let site = self.site_language(&prepared, &query.language)?;
                Ok(R::LanguageTerms(crate::language_table::page(
                    &query,
                    site.revision,
                    prepared.dictionary.as_deref(),
                    &kyubi_collector::language_words::Decisions::for_language(
                        &query.language,
                        site.decisions(),
                    ),
                )?))
            }
            Q::LanguageTerm { language, id } => {
                let prepared = self.prepared()?;
                let site = self.site_language(&prepared, &language)?;
                let decisions = kyubi_collector::language_words::Decisions::for_language(
                    &language,
                    site.decisions(),
                );
                let wording = prepared
                    .dictionary
                    .as_ref()
                    .and_then(|d| {
                        kyubi_collector::language_words::exact(d, &language, id, &decisions)
                    })
                    .and_then(|row| row.accepted.or_else(|| row.candidates.into_iter().next()));
                Ok(R::LanguageTerm(api::LanguageTermView {
                    language,
                    id,
                    wording,
                }))
            }
            Q::OutputContracts {} => self.contracts_view().map(R::OutputContracts),
            Q::SourceContracts {} => self.source_contracts_view().map(R::SourceContracts),
            Q::SourceCameIn { source } => self.came_in_view(&source).map(R::SourceCameIn),
            Q::OutputArrived { output, after } => self
                .arrived_view(output.as_str(), after.clone())
                .map(R::OutputArrived),
            Q::OutputPreview { output, lines } => self
                .preview_view(output.as_str(), &lines)
                .map(R::OutputPreview),
            Q::Screens {} => Ok(R::Screens(api::ScreenSettings {
                refresh_ms: self.screens.refresh_ms,
                page_items: self.screens.page_items.min(budget.items),
                stale_after_ms: self.screens.stale_after_ms,
                change_wait_ms: self.screens.change_wait_ms,
                card_values: self.screens.card_values,
                calls_at_once: budget.calls,
                notice_ms: self.screens.notice_ms,
                confirm_tags: self.screens.confirm_tags,
            })),
            Q::Status {} => {
                let policy = kyubi_collector::settings::effective(&self.config)
                    .map_err(|_| api::Error::Unavailable)?;
                let mut snapshot = kyubi_collector::operations::Backend {
                    state: kyubi_collector::state::dir(&self.config),
                    max_bytes: policy.runtime.operations_max_bytes.get(),
                }
                .snapshot()
                .map_err(|_| api::Error::Unavailable)?;
                snapshot.sources.truncate(budget.items.get());
                snapshot.faces.truncate(budget.items.get());
                Ok(R::Status(Box::new(snapshot)))
            }
            Q::Sources {} => self.sources(budget).map(R::Sources),
            Q::Readings {
                source,
                after,
                limit,
            } => self
                .readings(source.as_deref(), after.as_ref(), limit)
                .map(R::Readings),
            Q::Machines { after, limit } => {
                let p = self.prepared()?;
                let mut machines = page(&p.machines, after.as_ref(), limit)?;
                self.newest_readings(&p, &mut machines.items)?;
                Ok(R::Machines(api::MachinesView {
                    view: p.view,
                    total: p.machines.len() as u64,
                    places: p
                        .machines
                        .iter()
                        .filter(|m| !m.place.is_empty())
                        .map(|m| &m.place)
                        .collect::<std::collections::BTreeSet<_>>()
                        .len() as u64,
                    page: machines,
                }))
            }
            Q::Measures {
                parent,
                after,
                limit,
            } => self
                .measures(&parent, after.as_ref(), limit)
                .map(R::Measures),
            Q::KindProposals {} => {
                // A site that keeps no vocabulary of its own has nothing waiting: that is an
                // empty answer, not a missing capability (every screen asks this).
                let Some(site) = self.vocabulary.as_ref() else {
                    return Ok(R::KindProposals(api::KindProposalsView {
                        total: 0,
                        items: Vec::new(),
                    }));
                };
                let (total, items) = site
                    .proposals(budget.items.get().min(self.screens.page_items.get()))
                    .map_err(|_| api::Error::Unavailable)?;
                Ok(R::KindProposals(api::KindProposalsView { total, items }))
            }
            Q::LinkProposals {} => self.link_proposals(budget.items).map(R::LinkProposals),
            Q::LinkDraft { sentence } => self
                .link_draft(&sentence)
                .map(|view| R::LinkDraft(Box::new(view))),
            Q::Relationships { machine } => self
                .relationships(&machine, budget.items)
                .map(|view| R::Relationships(Box::new(view))),
            Q::Plant {
                parent,
                after,
                limit,
            } => {
                let p = self.prepared()?;
                let children = p.tree.get(&parent).ok_or(api::Error::NotFound)?;
                Ok(R::Plant(api::PlantView {
                    view: p.view,
                    unmapped: p.unmapped,
                    page: page(children, after.as_ref(), limit)?,
                }))
            }
            Q::Unsure { after, limit } => self.unsure(after.as_ref(), limit).map(R::Unsure),
            Q::NameGroups { limit } => self.name_groups(limit).map(R::NameGroups),
            Q::UnknownWords { after, limit } => {
                let p = self.prepared()?;
                page(&p.words, after.as_ref(), limit).map(R::UnknownWords)
            }
            Q::SetupDraft {} => self.setup_view().map(R::SetupDraft),
            Q::SetupChoices {} => self.setup_choices(budget).map(R::SetupChoices),
            Q::SchemaPreview { pack, levels, site } => self
                .schema_preview(&pack, levels.as_deref(), site.as_deref())
                .map(R::SchemaPreview),
            Q::AskSetup {} => self.ask_setup_view().map(R::AskSetup),
            Q::SchemaCheck { text } => self.schema_check(&text).map(R::SchemaCheck),
            Q::Packages {} => self.packages_view().map(R::Packages),
            Q::Schemas {} => self.schemas_view().map(R::Schemas),
            Q::Schema { id, after, limit } => self
                .schema_names(id.as_str(), after.as_deref(), limit)
                .map(|v| R::Schema(Box::new(v))),
            Q::SignalNames { signal } => self.signal_names(&signal).map(R::SignalNames),
            Q::Learning {} => self.learning_view().map(R::Learning),
            Q::Rules {} => self
                .book()?
                .rules(&self.config, budget.items.get())
                .map(R::Rules),
            Q::Rule { id } => self
                .book()?
                .rule(&self.config, id.as_str())
                .map(|view| R::Rule(Box::new(view))),
            Q::RuleMoment { from_ms, to_ms } => self
                .book()?
                .moment(&self.config, from_ms, to_ms)
                .map(R::RuleMoment),
            // Sites are the central (Nexo) view; one plant's engine does not answer them.
            // Who is asking is answered by the door itself.
            Q::Viewer {} | Q::Lag {} | Q::Alarms { .. } | Q::ReadLog { .. } | Q::Sites { .. } => {
                Err(api::Error::Unsupported)
            }
        }
    }

    /// Rows after the edit, exactly as a person would leave them in the workbook.
    fn edited(
        &self,
        p: &Prepared,
        edit: &api::MappingEdit,
    ) -> Result<Vec<RawMappingRow>, api::Error> {
        let find = |tag: &api::TagRef| {
            p.rows
                .iter()
                .position(|r| r.device == tag.device && r.address == tag.address)
                .ok_or(api::Error::NotFound)
        };
        let plain = |text: &str| {
            text.len() <= self.screens.cell_bytes.get() && !text.chars().any(char::is_control)
        };
        let now = (self.now)().get();
        let tagged = |at: &[usize]| {
            self.behaviour
                .tagged(&p.rows, at, &p.naming, &p.weights, now)
        };
        let mut rows = p.rows.clone();
        match edit {
            api::MappingEdit::Place {
                fix_past_from: Some(from),
                ..
            } if *from > now => {
                return Err(api::Reason::ValueInvalid.into());
            }
            api::MappingEdit::Place { .. } | api::MappingEdit::Unplace { .. } => {
                self.placed_rows(p, edit, &mut rows)?;
            }
            api::MappingEdit::Confirm {
                tag,
                evidence,
                asked_at_ms,
            } => {
                let at = find(tag)?;
                let answer = tagged(&[at]);
                self.behaviour.confirm(
                    &mut rows[at],
                    &answer[0],
                    true,
                    evidence,
                    *asked_at_ms,
                    &p.naming,
                )?;
            }
            api::MappingEdit::Correct {
                tag,
                cells,
                evidence,
            } => {
                let at = find(tag)?;
                let allowed = &p.columns;
                for (column, value) in cells {
                    if !allowed
                        .iter()
                        .any(|c| c.column.eq_ignore_ascii_case(column))
                    {
                        return Err(api::Reason::LevelNotInSchema.into());
                    }
                    if !plain(value) {
                        return Err(api::Reason::ValueNotPlain.into());
                    }
                    rows[at].set_cell(column, value.clone());
                }
                let answer = tagged(&[at]);
                self.behaviour.confirm(
                    &mut rows[at],
                    &answer[0],
                    false,
                    evidence,
                    None,
                    &p.naming,
                )?;
            }
            api::MappingEdit::ConfirmLookAlikes { tag, evidence } => {
                let at = find(tag)?;
                let row = &p.rows[at];
                if !is_unsure(row) {
                    return Err(api::Reason::NameState.into());
                }
                let key = (shape(row.source_name()), guessed_columns(row));
                let all = p.look_alikes.get(&key).ok_or(api::Error::NotFound)?;
                for (&i, answer) in all.iter().zip(&tagged(all)) {
                    self.behaviour.confirm(
                        &mut rows[i],
                        answer,
                        false,
                        evidence,
                        None,
                        &p.naming,
                    )?;
                }
            }
            api::MappingEdit::SetKind {
                machine,
                kind,
                evidence,
            } => {
                // A kind the packs define, on every tag of a machine of the model.
                if !p.ontology.has_class(kind) {
                    return Err(api::Reason::KindUnknown.into());
                }
                let bound = p.bindings.get(machine).ok_or(api::Error::NotFound)?;
                if bound.is_empty() {
                    return Err(api::Error::NotFound);
                }
                for (&at, answer) in bound.iter().zip(&tagged(bound)) {
                    rows[at].set_cell(&p.naming.class, kind.clone());
                    self.behaviour.confirm(
                        &mut rows[at],
                        answer,
                        false,
                        evidence,
                        None,
                        &p.naming,
                    )?;
                }
            }
            api::MappingEdit::ConfirmSure { machine, evidence } => {
                if machine.is_empty() || !plain(machine) {
                    return Err(api::Reason::ValueNotPlain.into());
                }
                let listed = self.to_look_at(p);
                let high = kyubi_context::mapping_confidence::Confidence::High.as_str();
                let conflict = self.behaviour.conflict_words();
                let mut confirmed = 0_usize;
                for chunk in listed.chunks(self.screens.page_items.get()) {
                    for (&i, answer) in chunk.iter().zip(&tagged(chunk)) {
                        let row = &p.rows[i];
                        let of_machine = match row.cell(&p.naming.object) {
                            "" => answer.cells.get(&p.naming.object).map(String::as_str),
                            held => Some(held),
                        } == Some(machine.as_str());
                        let sure = kyubi_collector::behaviour::shown(row, answer, &conflict)
                            .confidence
                            == high
                            && answer.name.state
                                == kyubi_context::behaviour::name_state::NameState::Proposed;
                        if of_machine && sure {
                            self.behaviour.confirm(
                                &mut rows[i],
                                answer,
                                true,
                                evidence,
                                None,
                                &p.naming,
                            )?;
                            confirmed += 1;
                        }
                    }
                }
                if confirmed == 0 {
                    return Err(api::Error::NotFound);
                }
            }
            api::MappingEdit::ConfirmGroup {
                key,
                count,
                digest,
                evidence,
                fix_past_from,
            } => {
                if let Some(from) = fix_past_from
                    && *from > now
                {
                    return Err(api::Reason::ValueInvalid.into());
                }
                let g = self.grouped(p);
                let members: &[usize] = if key == "sure" {
                    &g.sure
                } else {
                    g.likely
                        .iter()
                        .find(|l| &l.0 == key)
                        .map(|l| l.4.as_slice())
                        .ok_or(api::Error::Conflict)?
                };
                // Exactly the tags shown, or nothing: a group that changed since is refused.
                if members.is_empty()
                    || members.len() as u64 != *count
                    || &tags_digest(p, members) != digest
                {
                    return Err(api::Error::Conflict);
                }
                for chunk in members.chunks(self.screens.page_items.get()) {
                    for (&i, answer) in chunk.iter().zip(&tagged(chunk)) {
                        self.behaviour.confirm(
                            &mut rows[i],
                            answer,
                            true,
                            evidence,
                            None,
                            &p.naming,
                        )?;
                    }
                }
            }
            api::MappingEdit::Reject { tag, reason } => {
                let at = find(tag)?;
                if !plain(reason) {
                    return Err(api::Reason::ValueNotPlain.into());
                }
                self.behaviour.reject(&mut rows[at], reason)?;
            }
            api::MappingEdit::Maintenance { machine } => {
                if machine.is_empty() || !plain(machine) {
                    return Err(api::Reason::ValueNotPlain.into());
                }
                let reason = self.behaviour.maintenance();
                let mut touched = 0_usize;
                for row in rows.iter_mut().filter(|r| {
                    r.cell(&p.naming.object) == machine
                        && MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed)
                        && !kyubi_collector::behaviour::doubted(r)
                }) {
                    self.behaviour.doubt(row, &reason);
                    touched += 1;
                }
                if touched == 0 {
                    return Err(api::Error::NotFound);
                }
            }
        }
        Ok(rows)
    }

    fn draft(
        &self,
        p: &Prepared,
        rows: &[RawMappingRow],
        key: &[u8; 32],
    ) -> anyhow::Result<PathBuf> {
        let schema = p.context.mapping_schema()?;
        let metadata = kyubi_context::mapping_revision::ExportMetadata {
            base_digest: p.base.clone(),
            captured_at: kyubi_collector::log_view::utc_text(
                std::time::UNIX_EPOCH
                    + Duration::from_millis(u64::try_from((self.now)().get()).unwrap_or(0)),
            ),
        };
        let bytes = kyubi_mapping_csv::write_mapping_with_metadata(&schema, rows, Some(&metadata))?;
        let folder = kyubi_fs::hex::encode(key.as_ref());
        let dir = kyubi_collector::state::dir(&self.config)
            .join("front-door-drafts")
            .join(folder);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(&self.screens.change_file);
        kyubi_collector::files::save(&path, &bytes)?;
        Ok(path)
    }

    fn site_language(
        &self,
        prepared: &Prepared,
        tag: &str,
    ) -> Result<kyubi_collector::site_language::SiteLanguage, api::Error> {
        let limit = kyubi_collector::settings::effective(&self.config)
            .map_err(|_| api::Error::Unavailable)?
            .runtime
            .operations_max_bytes;
        let dictionary = prepared.dictionary.as_deref().map_or("", |d| d.id.as_str());
        kyubi_collector::site_language::SiteLanguage::load(
            &kyubi_collector::state::dir(&self.config),
            dictionary,
            tag,
            prepared.identity,
            limit,
        )
    }

    fn language_change(
        &self,
        revision: api::Digest,
        decision: &api::LanguageDecision,
        person: &api::Name,
    ) -> Result<
        (
            kyubi_collector::site_language::SiteLanguage,
            api::SiteWordingDecision,
        ),
        api::Error,
    > {
        let prepared = self.prepared()?;
        if prepared.meaning_words.is_err() {
            return Err(api::Error::Refused(api::Reason::WordsUnreadable));
        }
        let dictionary = prepared.dictionary.as_deref().ok_or(api::Error::NotFound)?;
        let language = decision.language();
        if !dictionary.language_coverage().contains_key(language) {
            return Err(api::Error::NotFound);
        }
        let site = self.site_language(&prepared, language)?;
        if site.revision != revision {
            return Err(api::Error::Conflict);
        }
        let current =
            kyubi_collector::language_words::Decisions::for_language(language, site.decisions());
        let budget = api::ReadBudget {
            items: self.screens.page_items,
            bytes: self.screens.cell_bytes,
            calls: self.screens.jobs,
        };
        let rows = decision.resolve(budget, |id| {
            kyubi_collector::language_words::exact(dictionary, language, id, &current)
        })?;
        // Check 1 (docs/designs/thesaurus.md): a signed word never takes a word another meaning
        // of the same kind already has in this language, nor gives one word to two meanings of
        // a kind within the same decision.
        let refusing = matches!(decision, api::LanguageDecision::LanguageRefuse { .. });
        let batch: Vec<(std::num::NonZeroU32, Vec<String>)> = rows
            .iter()
            .map(|row| {
                (
                    row.id,
                    std::iter::once(row.wording.label.clone())
                        .chain(row.wording.synonyms.iter().cloned())
                        .collect(),
                )
            })
            .collect();
        // shape: a word of only invisible characters (U+3164 HANGUL FILLER) names nothing.
        if !refusing && dictionary.word_names_nothing(language, &batch).is_some() {
            return Err(api::Error::InvalidRequest);
        }
        if !refusing && dictionary.word_taken(language, &batch).is_some() {
            return Err(api::Error::Refused(api::Reason::WordTaken));
        }
        Ok((
            site,
            api::SiteWordingDecision {
                language: language.into(),
                rows,
                signed: api::WordingAcceptance {
                    by: person.as_str().into(),
                    at_ms: (self.now)().get(),
                },
                refused: matches!(decision, api::LanguageDecision::LanguageRefuse { .. }),
            },
        ))
    }

    fn review_now(
        &self,
        caller: &api::Caller,
        change: api::ContextChange,
    ) -> Result<api::ReviewResult, api::Error> {
        let person = caller.person.as_ref().ok_or(api::Error::Unauthorized)?;
        if let Some(decision) = change.language_decision()? {
            let revision = change.candidate.digest;
            self.language_change(revision, decision, person)?;
            let bytes =
                serde_json::to_vec(&("languages", caller, revision, decision, (self.now)().get()))
                    .map_err(|_| api::Error::Unavailable)?;
            return self.pend(
                Sha256::digest(bytes).into(),
                caller,
                api::Group::Context,
                Work::Language {
                    revision,
                    decision: decision.clone(),
                },
            );
        }
        if let Some(decision) = change.register_decision() {
            if change.edit.is_some() {
                // shape: a decision and an edit in one request.
                return Err(api::Error::InvalidRequest);
            }
            self.documents
                .check_register(&decision, change.register.as_ref())?;
            let mut hasher = Sha256::new();
            hasher.update(change.candidate.id.as_str().as_bytes());
            hasher.update(person.as_str().as_bytes());
            if let Some(e) = &change.register {
                hasher.update(e.name.as_bytes());
                hasher.update([0]);
                hasher.update(e.point.as_bytes());
            }
            hasher.update((self.now)().get().to_be_bytes());
            let key: [u8; 32] = hasher.finalize().into();
            return self.pend(
                key,
                caller,
                api::Group::Context,
                Work::Register {
                    decision,
                    edit: change.register,
                },
            );
        }
        if let Some((code, confirmed)) = change.kind_rule_decision() {
            if change.edit.is_some() || change.relationship.is_some() {
                // shape: a rule decision sent with an edit.
                return Err(api::Error::InvalidRequest);
            }
            let work = self.review_kind_rule(&change.candidate.digest, &code, confirmed)?;
            let mut hasher = Sha256::new();
            hasher.update(change.candidate.digest.0.as_bytes());
            hasher.update(code.as_bytes());
            hasher.update([u8::from(confirmed)]);
            hasher.update(person.as_str().as_bytes());
            hasher.update((self.now)().get().to_be_bytes());
            let key: [u8; 32] = hasher.finalize().into();
            return self.pend(key, caller, api::Group::Context, work);
        }
        if let Some(machine) = change.kind_decline() {
            if change.edit.is_some() || change.relationship.is_some() {
                // shape: a decline sent with an edit.
                return Err(api::Error::InvalidRequest);
            }
            let work = self.review_kind_decline(&change.candidate.digest, &machine)?;
            let mut hasher = Sha256::new();
            hasher.update(change.candidate.digest.0.as_bytes());
            hasher.update(machine.as_str().as_bytes());
            hasher.update(person.as_str().as_bytes());
            hasher.update((self.now)().get().to_be_bytes());
            let key: [u8; 32] = hasher.finalize().into();
            return self.pend(key, caller, api::Group::Context, work);
        }
        if let Some((version, confirmed)) = change.document_decision() {
            if change.edit.is_some() {
                // shape: a decision and an edit in one request.
                return Err(api::Error::InvalidRequest);
            }
            let view = self
                .documents
                .view(&version, &self.filing_targets())?
                .ok_or(api::Error::NotFound)?;
            if change.candidate.digest != view {
                return Err(api::Error::Conflict);
            }
            let mut hasher = Sha256::new();
            hasher.update(view.0.as_bytes());
            hasher.update(person.as_str().as_bytes());
            hasher.update([u8::from(confirmed)]);
            hasher.update((self.now)().get().to_be_bytes());
            let key: [u8; 32] = hasher.finalize().into();
            return self.pend(
                key,
                caller,
                api::Group::Context,
                Work::Document {
                    version,
                    confirmed,
                    view,
                },
            );
        }
        if let Some(relationship) = &change.relationship {
            if change.edit.is_some()
                || change.resource != api::ContextResource::Model
                || change.candidate.id.as_str() != "relationships"
            {
                // shape: a relationship sent with another resource or edit.
                return Err(api::Error::InvalidRequest);
            }
            return self.review_link(caller, &change.candidate.digest, relationship);
        }
        let edit = change.edit.as_ref().ok_or(api::Error::Unsupported)?;
        if change.resource != api::ContextResource::Mapping
            || change.candidate.id.as_str() != "mapping"
        {
            return Err(api::Error::NotFound);
        }
        let p = self.prepared()?;
        if change.candidate.digest != p.view {
            return Err(api::Error::Conflict);
        }
        let rows = self.edited(&p, edit)?;
        let mut hasher = Sha256::new();
        hasher.update(p.view.0.as_bytes());
        hasher.update(person.as_str().as_bytes());
        // shape: an edit that cannot be written as JSON.
        hasher.update(serde_json::to_vec(edit).map_err(|_| api::Error::InvalidRequest)?);
        hasher.update((self.now)().get().to_be_bytes());
        let key: [u8; 32] = hasher.finalize().into();
        let draft = self.draft(&p, &rows, &key).map_err(|e| {
            tracing::warn!("a page edit could not be prepared: {e:#}");
            api::Error::Unavailable
        })?;
        // The same checks `mapping check` makes; a failing edit is refused at review.
        let mut problems = Vec::new();
        let checked = kyubi_base::commands::mapping_import::check_with(
            &self.roles,
            &self.config,
            &kyubi_base::cli::MappingCheckArgs {
                file: draft.clone(),
                into: None,
                demo_plant: self.demo,
            },
            &mut std::io::sink(),
            &mut problems,
        );
        if let Err(error) = checked {
            tracing::warn!(
                "a page edit was refused by the mapping check: {error:#}; {}",
                String::from_utf8_lossy(&problems).replace(['\r', '\n'], " ")
            );
            let _ = std::fs::remove_dir_all(draft.parent().unwrap_or(&draft));
            return Err(
                if error
                    .downcast_ref::<kyubi_context_contract::context_audit::MappingApplyError>()
                    .is_some()
                {
                    api::Error::Conflict
                } else {
                    api::Error::Refused(refusal_of(&p.context, &p.configured, &rows))
                },
            );
        }
        let confirmed = match edit {
            api::MappingEdit::ConfirmGroup {
                key: group,
                fix_past_from,
                ..
            } => {
                let g = self.grouped(&p);
                let (label, members) = if group == "sure" {
                    ("Sure".to_owned(), g.sure.clone())
                } else {
                    g.likely
                        .iter()
                        .find(|l| &l.0 == group)
                        .map(|l| {
                            let label = if l.3.is_empty() {
                                l.2.clone()
                            } else {
                                format!("{} \u{2192} {}", l.2, l.3)
                            };
                            (label, l.4.clone())
                        })
                        .ok_or(api::Error::Conflict)?
                };
                let confirmed = Confirmed {
                    group: if label.is_empty() {
                        group.clone()
                    } else {
                        label
                    },
                    tags: members
                        .iter()
                        .map(|&i| (p.rows[i].device.clone(), p.rows[i].address.clone()))
                        .collect(),
                    fix_past_from: *fix_past_from,
                };
                // One confirmation seals at most the site's parts of the site's size, each
                // text within the site's bound (naming-evidence.toml `[confirm]`).
                if !self
                    .behaviour
                    .part_limits()
                    .admits(&confirmed.tags, &confirmed.group)
                {
                    return Err(api::Reason::TooLarge.into());
                }
                Some(confirmed)
            }
            // A placing is sealed as one confirmed group, named by its pattern's levels.
            api::MappingEdit::Place {
                pattern,
                fix_past_from,
                ..
            } => {
                let members = self.placed_rows(&p, edit, &mut p.rows.clone())?;
                let confirmed = Confirmed {
                    group: pattern
                        .positions
                        .iter()
                        .map(|q| {
                            if q.role.is_empty() {
                                "*"
                            } else {
                                q.role.as_str()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(&pattern.separator),
                    tags: members
                        .iter()
                        .map(|&i| (p.rows[i].device.clone(), p.rows[i].address.clone()))
                        .collect(),
                    fix_past_from: *fix_past_from,
                };
                if !self
                    .behaviour
                    .part_limits()
                    .admits(&confirmed.tags, &confirmed.group)
                {
                    return Err(api::Reason::TooLarge.into());
                }
                Some(confirmed)
            }
            _ => None,
        };
        self.pend(
            key,
            caller,
            api::Group::Context,
            Work::Mapping(draft, confirmed, p.view),
        )
    }

    /// Hold a review until it is applied or expires; expired ones are dropped first.
    fn pend(
        &self,
        key: [u8; 32],
        caller: &api::Caller,
        group: api::Group,
        work: Work,
    ) -> Result<api::ReviewResult, api::Error> {
        let now = (self.now)().get();
        let expires =
            now.saturating_add(i64::try_from(self.screens.review_ms.get()).unwrap_or(i64::MAX));
        let mut reviews = self.reviews.lock().map_err(|_| api::Error::Unavailable)?;
        reviews.retain(|_, r| {
            let keep = r.expires > now;
            if !keep {
                r.work.discard();
            }
            keep
        });
        if reviews.len() >= self.screens.reviews.get() {
            work.discard();
            return Err(api::Error::TryLater);
        }
        reviews.insert(
            key,
            Pending {
                caller: caller.clone(),
                group,
                work,
                expires,
            },
        );
        Ok(api::ReviewResult::Ready(api::Review {
            digest: api::Digest(kyubi_core::Hash32::from_bytes(key)),
            expires_at_ms: expires,
            approval_required: false,
            command_id: None,
            signing: None,
        }))
    }

    fn take(
        &self,
        caller: &api::Caller,
        reviewed: &api::Apply,
        group: api::Group,
    ) -> Result<Pending, api::Error> {
        if !reviewed.approvals.is_empty() {
            // shape: approvals sent where none are taken.
            return Err(api::Error::InvalidRequest);
        }
        // A security key's answer is taken only by the writes port's signing steps.
        if reviewed.signature.is_some() && group != api::Group::Act {
            // shape: a key's answer sent where no key signs.
            return Err(api::Error::InvalidRequest);
        }
        let mut reviews = self.reviews.lock().map_err(|_| api::Error::Unavailable)?;
        let key = *reviewed.digest.0.as_bytes();
        // A review made in another group stays where it is, for its own group to apply.
        if reviews.get(&key).is_some_and(|p| p.group != group) {
            return Err(api::Error::UnknownReview);
        }
        let pending = reviews.remove(&key).ok_or(api::Error::UnknownReview)?;
        if pending.caller != *caller || pending.expires <= (self.now)().get() {
            pending.work.discard();
            return Err(api::Error::UnknownReview);
        }
        Ok(pending)
    }

    /// Seal a read's own access record (who, the look group, `outcome`) and wait until it is
    /// sealed: a read that must be on record (a query over the data) runs only after it.
    pub(crate) async fn seal_read(
        &self,
        caller: &api::Caller,
        outcome: &str,
    ) -> Result<(), api::Error> {
        let (done, sealed) = tokio::sync::oneshot::channel();
        let mut entry = AccessLog::entry(
            (self.now)(),
            &api::Audit {
                caller: caller.clone(),
                group: Some(api::Group::Look),
                phase: api::Phase::Read,
                decision: api::AuditDecision::ChangeRequested,
            },
        );
        outcome.clone_into(&mut entry.outcome);
        self.access.send((entry, Some(done)))?;
        if sealed.await.unwrap_or(false) {
            Ok(())
        } else {
            Err(api::Error::AuditUnavailable)
        }
    }

    pub(crate) fn config(&self) -> &Path {
        &self.config
    }

    /// Seal a change's own access record (who, which group, when) and wait until it is sealed.
    async fn seal(&self, caller: &api::Caller, group: api::Group) -> Result<(), api::Error> {
        let (done, sealed) = tokio::sync::oneshot::channel();
        let entry = AccessLog::entry(
            (self.now)(),
            &api::Audit {
                caller: caller.clone(),
                group: Some(group),
                phase: api::Phase::Apply,
                decision: api::AuditDecision::ChangeRequested,
            },
        );
        self.access.send((entry, Some(done)))?;
        if sealed.await.unwrap_or(false) {
            Ok(())
        } else {
            Err(api::Error::AuditUnavailable)
        }
    }

    /// Seal the change's own access record, then run `work` as an engine-owned job that
    /// finishes even if the caller goes away.
    async fn submit(
        &self,
        caller: &api::Caller,
        group: api::Group,
        work: impl FnOnce(&Ports) -> Result<(), api::Error> + Send + 'static,
    ) -> Result<api::JobHandle, api::Error> {
        self.submit_reporting(caller, group, move |me, _| work(me))
            .await
    }

    /// Like `submit`, and the work says how far it got (`Running`, units done so far) while
    /// it runs, so a long test or browse is never a silent wait.
    pub(crate) async fn submit_reporting(
        &self,
        caller: &api::Caller,
        group: api::Group,
        work: impl FnOnce(&Ports, &(dyn Fn(u64) + Sync)) -> Result<(), api::Error> + Send + 'static,
    ) -> Result<api::JobHandle, api::Error> {
        // Admitted before anything is sealed or taken (audit N06): with every place held by a
        // running change, this one is refused and nothing of it happens.
        let id = format!("change-{}", self.next_job.fetch_add(1, Ordering::Relaxed));
        let handle = api::JobHandle {
            id: api::Name::new(id.clone())?,
        };
        self.admit(caller, &id)?;
        let pending = PendingJob {
            ports: self,
            id: Some(handle.id.as_str()),
        };
        let started = async {
            self.seal(caller, group).await?;
            self.me.upgrade().ok_or(api::Error::Unavailable)
        };
        let me = started.await?;
        let owner = caller.clone();
        tokio::task::spawn_blocking(move || {
            let report = |completed: u64| {
                me.finish(
                    &owner,
                    &id,
                    api::Progress::Running {
                        completed,
                        total: None,
                    },
                );
            };
            let progress = match work(&me, &report) {
                Ok(()) => api::Progress::Complete { result: None },
                Err(error) => api::Progress::Failed { error },
            };
            me.finish(&owner, &id, progress);
        });
        pending.transferred();
        Ok(handle)
    }

    /// Seal which tags a group confirmation covers, before the mapping change that stores it:
    /// both name the reviewed mapping (its digest here; the change, its bundle).
    fn seal_confirmed(
        &self,
        caller: &api::Caller,
        draft: &Path,
        confirmed: &Confirmed,
    ) -> Result<(), api::Error> {
        let fail = |e: anyhow::Error| {
            tracing::warn!("a group confirmation was not sealed: {e:#}");
            api::Error::Unavailable
        };
        let by = caller.person.as_ref().ok_or(api::Error::Unauthorized)?;
        let bytes = std::fs::read(draft).map_err(|e| fail(e.into()))?;
        let mapping: String = kyubi_fs::hex::encode(&Sha256::digest(&bytes));
        let records = kyubi_context::names_confirmed::NamesConfirmed::parts(
            by.as_str(),
            (self.now)().get(),
            &confirmed.group,
            &mapping,
            &confirmed.tags,
            confirmed.fix_past_from,
            self.behaviour.part_limits(),
        )
        .iter()
        .map(kyubi_core::Record::of)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| fail(anyhow!("{e}")))?;
        let channels = kyubi_collector::workspace::load(&self.config).map_err(fail)?;
        let edge = channels.edge_id(None).map_err(fail)?;
        let dir = kyubi_collector::mapping_history::dir_beside(&kyubi_collector::state::store(
            &self.config,
        ));
        kyubi_collector::mapping_history::append_records(&dir, &edge, records).map_err(fail)
    }

    fn store(&self, caller: &api::Caller, draft: &Path) -> Result<(), api::Error> {
        let result = kyubi_base::commands::mapping_import::run_with_clock(
            &self.roles,
            &self.config,
            &kyubi_base::cli::MappingImportArgs {
                allow_unprotected: false,
                file: draft.to_owned(),
                yes: true,
                into: None,
                demo_plant: self.demo,
                by: caller.person.as_ref().map(|p| p.as_str().to_owned()),
                edge: None,
            },
            &mut std::io::empty(),
            &mut std::io::sink(),
            &mut std::io::sink(),
            self.now,
        );
        let _ = std::fs::remove_dir_all(draft.parent().unwrap_or(draft));
        match result {
            Ok(_) => Ok(()),
            Err(error)
                if error
                    .downcast_ref::<kyubi_context_contract::context_audit::MappingApplyError>()
                    .is_some() =>
            {
                Err(api::Error::Conflict)
            }
            Err(error) => {
                tracing::warn!("a page edit was not stored: {error:#}");
                Err(api::Error::Unavailable)
            }
        }
    }

    /// Take a place for a new change, queued; refused (try later) while every place is held by
    /// a running one. A finished one makes room, the oldest finished first.
    fn admit(&self, caller: &api::Caller, id: &str) -> Result<(), api::Error> {
        let mut jobs = self.jobs.lock().map_err(|_| api::Error::Unavailable)?;
        let limit = self.screens.jobs.get();
        if jobs.running() >= limit {
            return Err(api::Error::TryLater);
        }
        while jobs.entries.len() >= limit {
            if !jobs.forget_oldest_finished() {
                return Err(api::Error::TryLater);
            }
        }
        jobs.entries.insert(
            id.to_owned(),
            Job {
                owner: caller.clone(),
                progress: api::Progress::Queued,
                finished: None,
            },
        );
        Ok(())
    }

    /// A change admitted but never started (its record could not be sealed): its place again.
    fn withdraw(&self, id: &str) {
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.entries.remove(id);
        }
    }

    /// How far an admitted change got; it keeps its place, and when it ends it is kept as
    /// finished until room is needed.
    fn finish(&self, caller: &api::Caller, id: &str, progress: api::Progress) {
        if let Ok(mut jobs) = self.jobs.lock() {
            let ended = matches!(
                progress,
                api::Progress::Complete { .. } | api::Progress::Failed { .. }
            );
            jobs.finished = jobs.finished.saturating_add(u64::from(ended));
            let order = jobs.finished;
            let job = jobs.entries.entry(id.to_owned()).or_insert(Job {
                owner: caller.clone(),
                progress: api::Progress::Queued,
                finished: None,
            });
            job.progress = progress;
            if ended {
                job.finished = Some(order);
            }
        }
    }
}

impl api::AuditSink for Ports {
    fn record(&self, event: api::Audit) -> Result<(), api::Error> {
        let entry = AccessLog::entry((self.now)(), &event);
        self.access.send((entry, None))
    }
}

#[async_trait]
impl api::Uploads for Ports {
    async fn upload(
        &self,
        _caller: &api::Caller,
        file: api::DocumentUpload,
    ) -> Result<api::DocumentUploaded, api::Error> {
        use base64::Engine as _;
        let content = base64::engine::general_purpose::STANDARD
            .decode(file.content.as_bytes())
            // shape: a file that is not base64.
            .map_err(|_| api::Error::InvalidRequest)?;
        self.documents.upload(&file, &content)
    }
}

#[async_trait]
impl api::Look for Ports {
    async fn look(
        &self,
        caller: &api::Caller,
        query: api::LookQuery,
        budget: api::ReadBudget,
    ) -> Result<api::LookReply, api::Error> {
        if query.limit().is_some_and(|l| l > budget.items) {
            return Err(api::Error::Budget);
        }
        let search = match &query {
            api::LookQuery::Documents {
                search: Some(words),
                ..
            } => self.documents.reserve_search(words)?,
            _ => None,
        };
        // File reads stay off the async workers.
        let me = self.me.upgrade().ok_or(api::Error::Unavailable)?;
        // The writes view says what the person looking may do.
        let person = caller.person.as_ref().map(|p| p.as_str().to_owned());
        tokio::task::spawn_blocking(move || {
            let _search = search;
            match query {
                api::LookQuery::Writes {} => {
                    Ok(api::LookReply::Writes(me.writes(person.as_deref())))
                }
                query => me.look_now(query, budget),
            }
        })
        .await
        .map_err(|_| api::Error::Unavailable)?
    }
}

#[async_trait]
impl api::Context for Ports {
    async fn inspect(
        &self,
        _caller: &api::Caller,
        _resource: api::ContextResource,
        _budget: api::ReadBudget,
    ) -> Result<api::Page<api::Artifact>, api::Error> {
        Err(api::Error::Unsupported)
    }

    async fn review(
        &self,
        caller: &api::Caller,
        change: api::ContextChange,
    ) -> Result<api::ReviewResult, api::Error> {
        let me = self.me.upgrade().ok_or(api::Error::Unavailable)?;
        let caller = caller.clone();
        tokio::task::spawn_blocking(move || me.review_now(&caller, change))
            .await
            .map_err(|_| api::Error::Unavailable)?
    }

    async fn apply(
        &self,
        caller: &api::Caller,
        reviewed: api::Apply,
    ) -> Result<api::JobHandle, api::Error> {
        let pending = self.take(caller, &reviewed, api::Group::Context)?;
        if let Work::Language { revision, decision } = pending.work {
            let person = caller.person.clone().ok_or(api::Error::Unauthorized)?;
            return self
                .submit(caller, api::Group::Context, move |me| {
                    let (site, change) = me.language_change(revision, &decision, &person)?;
                    site.append(change)?;
                    me.prepared
                        .lock()
                        .map_err(|_| api::Error::Unavailable)?
                        .take();
                    Ok(())
                })
                .await;
        }
        if let Work::Register { decision, edit } = pending.work {
            let by = caller
                .person
                .as_ref()
                .ok_or(api::Error::Unauthorized)?
                .as_str()
                .to_owned();
            return self
                .submit(caller, api::Group::Context, move |me| {
                    me.documents
                        .decide_register(&decision, edit.as_ref(), &by, (me.now)().get())
                })
                .await;
        }
        if let Work::Document {
            version,
            confirmed,
            view,
        } = pending.work
        {
            let by = caller
                .person
                .as_ref()
                .ok_or(api::Error::Unauthorized)?
                .as_str()
                .to_owned();
            return self
                .submit(caller, api::Group::Context, move |me| {
                    me.decide_document(&version, confirmed, &by, view, (me.now)().get())
                })
                .await;
        }
        if let Work::KindRule {
            code,
            kind,
            from,
            confirmed,
        } = pending.work
        {
            let by = caller
                .person
                .as_ref()
                .ok_or(api::Error::Unauthorized)?
                .as_str()
                .to_owned();
            return self
                .submit(caller, api::Group::Context, move |me| {
                    me.apply_kind_rule(&code, &kind, &from, confirmed, &by)
                })
                .await;
        }
        if let Work::KindDecline {
            path,
            kind,
            fingerprint,
        } = pending.work
        {
            let by = caller
                .person
                .as_ref()
                .ok_or(api::Error::Unauthorized)?
                .as_str()
                .to_owned();
            return self
                .submit(caller, api::Group::Context, move |me| {
                    me.apply_kind_decline(&path, &kind, &fingerprint, &by)
                })
                .await;
        }
        if let Work::Link { change, digest } = pending.work {
            let by = caller
                .person
                .as_ref()
                .ok_or(api::Error::Unauthorized)?
                .as_str()
                .to_owned();
            return self
                .submit(caller, api::Group::Context, move |me| {
                    me.apply_link(&change, &digest, &by)
                })
                .await;
        }
        let Work::Mapping(draft, confirmed, reviewed) = pending.work else {
            return Err(api::Error::UnknownReview);
        };
        let owner = caller.clone();
        self.submit(caller, api::Group::Context, move |me| {
            let before = me.prepared()?;
            if before.view != reviewed {
                if let Some(dir) = draft.parent() {
                    let _ = std::fs::remove_dir_all(dir);
                }
                return Err(api::Error::Conflict);
            }
            if let Some(confirmed) = &confirmed {
                me.seal_confirmed(&owner, &draft, confirmed)?;
            }
            me.store(&owner, &draft)?;
            // The person's confirmations go to the context hub, which seals them with who.
            if let Some(by) = owner.person.as_ref()
                && let Err(error) = me.hub_confirmed(&before, by.as_str())
            {
                tracing::warn!("the context hub did not take a confirmation: {error:?}");
            }
            Ok(())
        })
        .await
    }
}

#[async_trait]
impl api::Jobs for Ports {
    async fn progress(
        &self,
        caller: &api::Caller,
        job: &api::JobHandle,
    ) -> Result<api::Progress, api::Error> {
        let jobs = self.jobs.lock().map_err(|_| api::Error::Unavailable)?;
        match jobs.entries.get(job.id.as_str()) {
            Some(kept) if &kept.owner == caller => Ok(kept.progress.clone()),
            // Not known here (another caller's, or from before a restart): not a sign that the
            // change had no effect; a screen reads its views again.
            _ => Err(api::Error::NotFound),
        }
    }
}

/// Return an admitted place if its caller leaves before the worker owns it.
struct PendingJob<'a> {
    ports: &'a Ports,
    id: Option<&'a str>,
}

impl PendingJob<'_> {
    fn transferred(mut self) {
        self.id = None;
    }
}

impl Drop for PendingJob<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            self.ports.withdraw(id);
        }
    }
}

/// One change job: whose, how far it got, and when it finished (in finish order).
struct Job {
    owner: api::Caller,
    progress: api::Progress,
    finished: Option<u64>,
}

/// The change jobs and how many have finished so far (their order).
#[derive(Default)]
struct Jobs {
    entries: BTreeMap<String, Job>,
    finished: u64,
}

impl Jobs {
    fn running(&self) -> usize {
        self.entries
            .values()
            .filter(|job| job.finished.is_none())
            .count()
    }

    /// Forget the finished job that finished first; `false` when none has finished.
    fn forget_oldest_finished(&mut self) -> bool {
        let oldest = self
            .entries
            .iter()
            .filter_map(|(id, job)| job.finished.map(|order| (order, id.clone())))
            .min();
        match oldest {
            Some((_, id)) => {
                self.entries.remove(&id);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
#[path = "front_door_tests.rs"]
mod tests;

#[path = "front_door_hub.rs"]
mod hub;
#[path = "front_door_syntax.rs"]
mod syntax;
pub(crate) use syntax::RuleNames;
#[path = "front_door_declared.rs"]
mod declared;
#[path = "front_door_drawing.rs"]
mod drawing;
#[path = "front_door_kinds.rs"]
mod kinds;
#[path = "front_door_links.rs"]
mod links;
#[path = "front_door_meanings.rs"]
mod meanings;
#[path = "front_door_relationships.rs"]
mod relationships;
#[path = "front_door_tags.rs"]
mod tags;
#[path = "front_door_views.rs"]
mod views;

#[path = "front_door_setup.rs"]
mod setup;

#[path = "front_door_output_fit.rs"]
pub(crate) mod output_fit;

#[path = "front_door_source_fit.rs"]
mod source_fit;

#[path = "front_door_ask_setup.rs"]
mod ask_setup_port;
#[path = "front_door_learning_port.rs"]
mod learning_port;
#[path = "front_door_naming.rs"]
mod naming;
/// Who the engine itself is in the mapping's history, for the points it offers to name.
const ENGINE: &str = "kyubi";
#[path = "front_door_approvals.rs"]
pub(crate) mod approvals;
use approvals::{held_points, ownership_of, point_fences};
#[path = "front_door_packages.rs"]
mod packages_port;
#[path = "front_door_rules.rs"]
mod rules;
#[path = "front_door_schemas.rs"]
mod schemas;
#[path = "front_door_writes.rs"]
mod writes;

/// A reading's name in parts: a confirmed tag at its place in the model (the levels of its
/// resolved context, which the model writes joined by "/"), else the source's own name split
/// where that source's names split (`separator`, learned by the syntax engine).
pub(crate) fn reading_parts(
    point: &str,
    meaning: Option<&str>,
    unconfirmed: bool,
    separator: Option<&str>,
) -> Vec<String> {
    match meaning {
        Some(path) if !unconfirmed && !path.is_empty() => path
            .split('/')
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => kyubi_syntax::pattern::parts(point, separator),
    }
}

/// The state a name is shown in: one the schema's own check refuses (`problems`) is never shown
/// as proposed or to confirm again; it is unknown because it is incomplete, and says what is
/// missing instead.
/// The first part of a source name (split at anything but letters and digits) that no placed
/// value accounts for: what a person is asked to say. The first part when every part is placed.
fn unplaced_part(name: &str, placed: &[&str]) -> String {
    let parts: Vec<&str> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|p| !p.is_empty())
        .collect();
    let known = |part: &str| {
        placed.iter().any(|v| {
            v.eq_ignore_ascii_case(part)
                || v.split(|c: char| !c.is_alphanumeric())
                    .any(|w| w.eq_ignore_ascii_case(part))
        })
    };
    parts
        .iter()
        .find(|part| !known(part))
        .or_else(|| parts.first())
        .map_or_else(String::new, |p| (*p).to_owned())
}

fn shown_state(code: &str, problems: &[String], unknown: String) -> (String, String) {
    if matches!(code, "proposed" | "to_reconfirm") && !problems.is_empty() {
        ("unknown".to_owned(), "incomplete".to_owned())
    } else {
        (code.to_owned(), unknown)
    }
}

/// A mapping check problem in plain words, with the schema's own label for a field: a level a
/// tag needs left empty reads "Missing: Equipment".
fn plain_problem(
    kind: &kyubi_context::MappingProblemKind,
    schema: &kyubi_context::mapping_schema::MappingSchema,
) -> String {
    use kyubi_context::MappingProblemKind as K;
    match kind {
        K::Empty { field } => format!("Missing: {}", schema.label(field)),
        K::Context { field, reason } if reason.contains("required") => {
            format!("Missing: {}", schema.label(field))
        }
        other => other.to_string(),
    }
}

/// Why the mapping check refuses `rows`, as a stated reason: the first problem the schema's own
/// check finds among the confirmed rows, by its kind (the check's problem kinds are the data).
fn refusal_of(
    engine: &kyubi_context::schema_pack::Engine,
    configured: &[kyubi_core::SourceChannel],
    rows: &[RawMappingRow],
) -> api::Reason {
    use kyubi_context::MappingProblemKind as K;
    let confirmed: Vec<RawMappingRow> = rows
        .iter()
        .filter(|r| MappingStatus::parse(&r.status) == Some(MappingStatus::Confirmed))
        .cloned()
        .collect();
    let problems = match kyubi_context::context_mapping::check(engine, configured, &confirmed) {
        Ok(_) => return api::Reason::SchemaRule,
        Err(problems) => problems,
    };
    match problems.first().map(|p| &p.kind) {
        Some(K::Empty { .. }) => api::Reason::RequiredLevelEmpty,
        Some(K::Context { reason, .. }) if reason.contains("required") => {
            api::Reason::RequiredLevelEmpty
        }
        Some(K::MachineTypeConflict { .. }) => api::Reason::MachineTypeConflict,
        Some(K::PathReused { .. } | K::ChannelReused { .. }) => api::Reason::PlaceReused,
        Some(K::InvalidName { .. }) => api::Reason::NameInvalid,
        Some(K::DeviceNotConfigured { .. } | K::ChannelNotConfigured) => {
            api::Reason::PointNotConfigured
        }
        Some(
            K::UomTooLong
            | K::UcumMalformed { .. }
            | K::NotANumber { .. }
            | K::RangeIncomplete
            | K::RangeInverted { .. },
        ) => api::Reason::ValueInvalid,
        _ => api::Reason::SchemaRule,
    }
}

#[cfg(test)]
mod reading_parts_tests {
    #[test]
    fn a_named_tag_sits_at_its_model_place_and_a_raw_one_where_its_source_splits() {
        assert_eq!(
            super::reading_parts("Burnaby/PLC1/GAA3/MAA1/PV", None, true, Some("/")),
            ["Burnaby", "PLC1", "GAA3", "MAA1", "PV"]
        );
        assert_eq!(
            super::reading_parts(
                "DUB-PK1-P101-SPD",
                Some("Dublin/Packing 1/Pump 101/speed"),
                false,
                Some("-")
            ),
            ["Dublin", "Packing 1", "Pump 101", "speed"]
        );
        // Named but waiting for a new look: still where the source puts it.
        assert_eq!(
            super::reading_parts(
                "DUB-PK1-P101-SPD",
                Some("Dublin/Packing 1/Pump 101/speed"),
                true,
                Some("-")
            ),
            ["DUB", "PK1", "P101", "SPD"]
        );
    }
}

#[cfg(test)]
mod door_address_tests {
    use super::door_settings;

    const TLS: &str =
        "\n[tls]\ncertificate = \"door.pem\"\nprivate_key_reference = \"env:KYUBI_DOOR_KEY\"\n\n";

    /// The shipped door settings with `bind` replaced and `more` put before the first table,
    /// with or without its token identities, in a folder of its own.
    fn site(bind: &str, more: &str, identities: bool) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let shipped = include_str!("../../../config/front-door.toml");
        let mut text = String::new();
        let mut skipping = false;
        for line in shipped.lines() {
            let line_start = line.trim_start();
            if line_start.starts_with("[[identities]]") {
                skipping = !identities;
            } else if line_start.starts_with('[') {
                skipping = false;
            }
            if skipping {
                continue;
            }
            if line.starts_with("bind") {
                text.push_str(&format!("bind = \"{bind}\"\n"));
            } else if line.starts_with("enabled") {
                text.push_str("enabled = true\n");
            } else {
                text.push_str(line);
                text.push('\n');
            }
        }
        let top = text.find("\n[").map_or(text.len(), |at| at + 1);
        text.insert_str(top, more);
        if !identities {
            text.insert_str(top, "identities = []\n");
        }
        std::fs::write(dir.path().join("front-door.toml"), text).unwrap_or_else(|e| panic!("{e}"));
        let config = dir.path().join("kyubi.toml");
        (dir, config)
    }

    fn refusal(config: &std::path::Path) -> String {
        door_settings(config)
            .err()
            .map(|e| format!("{e:#}"))
            .unwrap_or_default()
    }

    #[test]
    fn another_computer_reaches_the_door_only_encrypted_and_only_once_someone_can_sign_in() {
        // This computer's own address: as before, plain and signed in.
        let (_keep, config) = site("127.0.0.1:9470", "", true);
        assert!(
            door_settings(&config)
                .unwrap_or_else(|e| panic!("{e:#}"))
                .is_some()
        );
        // Every address, no encryption: refused, saying what to add.
        let (_keep, config) = site("0.0.0.0:9470", "", true);
        let refused = refusal(&config);
        assert!(refused.contains("needs encryption"), "{refused}");
        // Encrypted and a token identity: opens.
        let (_keep, config) = site("0.0.0.0:9470", TLS, true);
        assert!(
            door_settings(&config)
                .unwrap_or_else(|e| panic!("{e:#}"))
                .is_some()
        );
        // Encrypted, but nobody can sign in yet (no identity, no admin made on this box): the
        // browser set-up is never offered to other computers.
        let (_keep, config) = site("0.0.0.0:9470", TLS, false);
        let refused = refusal(&config);
        assert!(refused.contains("nobody could sign in"), "{refused}");
        let role = "admin_role = \"operator\"
";
        let (_keep, config) = site("0.0.0.0:9470", &format!("{role}{TLS}"), false);
        let refused = refusal(&config);
        assert!(refused.contains("first admin"), "{refused}");
    }
}
