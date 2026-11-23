//! The installed source role of the MQTT package: one read-only subscription, one
//! wire language, and the shared sealed-through handoff. Readings are held (and QoS 1
//! deliveries left unacknowledged at the broker) until the host reports them sealed;
//! when the handoff is full the reader stops reading the broker, which slows the far
//! side instead of losing anything.
use super::{
    language::{Loaded, Out, Reader, STATUS_HISTORICAL, STATUS_NO_BIRTH, Scope},
    session::{Acker, Endpoint, Failure, Subscription},
};
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter::*,
    adapter_capabilities::{DiscoveredChannel, DiscoveryHints, SourceNames},
    adapter_source::*,
    adapter_versions::*,
    connection_setup::*,
    operations::LinkState,
};
use kyubi_core::GapCause;
use kyubi_credentials::{CredentialDeclaration, CredentialPurpose, CredentialValues, SecretValue};
use kyubi_protocol::{Credentials, TlsOptions};
use kyubi_push_source::handoff::{Bounds, Handoff, Release};
use kyubi_retry::{Backoff, Jitter};
use kyubi_source_process::server::{Backend, ReplyBudget, RequestContext};
use rumqttc::{Publish, QoS};
use std::{
    collections::{BTreeMap, HashMap},
    num::{NonZeroU64, NonZeroUsize},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::Instant;

/// Package-owned bounds; every limit is data.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Package-owned channel namespace.
    pub namespace: String,
    /// Package process worker threads.
    pub runtime_threads: NonZeroUsize,
    /// MQTT keep-alive in milliseconds (whole seconds).
    pub keep_alive_ms: NonZeroU64,
    /// Connect, CONNACK and SUBACK deadline.
    pub connect_timeout_ms: NonZeroU64,
    /// Longest wait inside one host read for the first message.
    pub pull_ms: NonZeroU64,
    /// First wait before reconnecting after a failure; doubles per failure.
    pub retry_ms: NonZeroU64,
    /// Longest wait between reconnects.
    pub retry_max_ms: NonZeroU64,
    /// Largest MQTT packet read.
    pub max_packet_bytes: NonZeroUsize,
    /// QoS 1 deliveries waiting for a seal.
    pub inflight: std::num::NonZeroU16,
    /// Readings and gaps waiting for the host's receipt.
    pub pending_events: NonZeroUsize,
    /// Reading payload bytes waiting for the host's receipt.
    pub pending_bytes: NonZeroUsize,
    /// Largest serialized reading.
    pub sample_bytes: NonZeroUsize,
    /// Discovery observation window.
    pub browse_ms: NonZeroU64,
    /// Most channels one discovery returns.
    pub browse_channels: NonZeroUsize,
    /// Orderly close wait.
    pub close_ms: NonZeroU64,
    /// Least time between two status lines.
    pub status_ms: NonZeroU64,
    /// Default for the empty-subscription report.
    pub empty_subscription_ms: u64,
    /// Loopback broker fixture: queued packets per client before it is dropped.
    pub simulator_queue: NonZeroUsize,
    /// Longest replay wait for the broker to take a message or acknowledge the last.
    pub replay_ack_wait_ms: NonZeroU64,
    /// Bounds for language files and translated messages.
    pub limits: kyubi_clr::Limits,
}

impl Policy {
    /// Replay and simulator pacing from this policy.
    pub fn pace(&self) -> crate::recording::Pace {
        crate::recording::Pace {
            max_packet_bytes: self.max_packet_bytes.get(),
            keep_alive: Duration::from_millis(self.keep_alive_ms.get()),
            inflight: self.inflight.get(),
            ack_wait: Duration::from_millis(self.replay_ack_wait_ms.get()),
            close_wait: Duration::from_millis(self.close_ms.get()),
        }
    }
}

/// Immutable package documents.
#[derive(Debug)]
pub struct Documents {
    /// Setup form.
    pub setup: &'static str,
    /// Bounds.
    pub policy: &'static str,
    /// Declared protocol versions.
    pub versions: &'static str,
    /// Reference rating.
    pub rating: &'static str,
}

/// The shipped package documents.
pub static DOCUMENTS: Documents = Documents {
    setup: include_str!("../../../connectors/native-mqtt-in/setup.toml"),
    policy: include_str!("../../../connectors/native-mqtt-in/policy.toml"),
    versions: include_str!("../../../connectors/native-mqtt-in/versions.toml"),
    rating: include_str!("../../../connectors/native-mqtt-in/rating.toml"),
};

/// Language files shipped in the package; a reviewed file of the same or a new name
/// supplied as package data replaces or adds one without a rebuild.
const LANGUAGES: [(&str, &str); 6] = [
    (
        "sparkplug-b.json",
        include_str!("../../../connectors/native-mqtt-in/languages/sparkplug-b.json"),
    ),
    (
        "topic-value.json",
        include_str!("../../../connectors/native-mqtt-in/languages/topic-value.json"),
    ),
    (
        "uns-json.json",
        include_str!("../../../connectors/native-mqtt-in/languages/uns-json.json"),
    ),
    (
        "iot-gateway-json.json",
        include_str!("../../../connectors/native-mqtt-in/languages/iot-gateway-json.json"),
    ),
    (
        "opcua-pubsub-json.json",
        include_str!("../../../connectors/native-mqtt-in/languages/opcua-pubsub-json.json"),
    ),
    (
        "influx-line.json",
        include_str!("../../../connectors/native-mqtt-in/languages/influx-line.json"),
    ),
];

/// A setting that cannot be used: its cause goes to the error output, which the host keeps
/// and shows beside the refusal (the wire carries only the fixed class).
fn config<E: std::fmt::Display>(cause: E) -> SourceFailure {
    eprintln!("settings refused: {cause}");
    SourceFailure::Configuration
}

impl Documents {
    /// Decode the package bounds.
    /// # Errors
    /// The document is malformed or a translation bound is zero.
    pub fn policy(&self) -> Result<Policy, String> {
        let policy: Policy = kyubi_source_process::data::toml("policy.toml", self.policy)?;
        policy.limits.validate().map_err(|e| e.to_string())?;
        if !policy.keep_alive_ms.get().is_multiple_of(1000) {
            return Err("keep_alive_ms must be whole seconds".into());
        }
        Ok(policy)
    }
    /// Decode the setup form, with the empty-subscription default from the bounds.
    /// # Errors
    /// The documents are malformed.
    pub fn declaration(&self) -> Result<SetupAdapter, String> {
        let mut setup: SetupAdapter = kyubi_source_process::data::toml("setup.toml", self.setup)?;
        let policy = self.policy()?;
        if let Some(field) = setup
            .fields
            .iter_mut()
            .find(|f| f.id == "empty_subscription_ms")
        {
            field.default = Some(policy.empty_subscription_ms.to_string());
        }
        Ok(setup)
    }
    /// Declared protocols plus the sealed-through receipt.
    /// # Errors
    /// The document is malformed.
    pub fn compatibility(&self) -> Result<Compatibility, String> {
        let mut c: Compatibility =
            kyubi_source_process::data::toml("versions.toml", self.versions)?;
        if !c.speaks.iter().any(|r| r.label == POSITION_LABEL) {
            c.speaks.push(VersionRule {
                label: POSITION_LABEL.into(),
                accepted: vec![POSITION_VERSION.into()],
                ..Default::default()
            });
        }
        Ok(c)
    }
    /// Login references, resolved by the host for each session.
    /// # Errors
    /// The setup form is malformed.
    pub fn credentials(&self) -> Result<Vec<CredentialDeclaration>, String> {
        Ok(self
            .declaration()?
            .fields
            .into_iter()
            .filter(|f| matches!(f.kind, SetupValueKind::Reference))
            .map(|f| CredentialDeclaration {
                purpose: if f.id == "password" {
                    CredentialPurpose::Password
                } else {
                    CredentialPurpose::Username
                },
                field: f.id,
                value_max_bytes: f.max_bytes,
            })
            .collect())
    }
    /// The installed-source manifest.
    /// # Errors
    /// A document is malformed or the artifact identity is invalid.
    pub fn manifest(
        &self,
        path: String,
        sha256: String,
        bytes: u64,
    ) -> Result<AdapterManifest, String> {
        let mut m = AdapterManifest::native(
            self.declaration()?,
            PackageFile {
                path,
                sha256,
                bytes,
            },
            env!("CARGO_PKG_VERSION"),
            "source-v4",
            ResourceKind::Signals,
        )
        .map_err(|e| e.to_string())?;
        m.format_version = CREDENTIAL_PACKAGE_VERSION;
        m.credentials = self.credentials()?;
        m.capabilities = capabilities();
        m.position_bytes = NonZeroUsize::new(u64::MAX.ilog10() as usize + 1);
        m.protocols = vec![self.policy()?.namespace];
        m.compatibility = self.compatibility()?;
        m.performance = Some(kyubi_source_process::data::toml(
            "rating.toml",
            self.rating,
        )?);
        if let EntryPoint::Native { arguments, .. } = &mut m.entry {
            *arguments = [
                "--request-bytes",
                "{request_bytes}",
                "--reply-bytes",
                "{response_bytes}",
                "--json-depth",
                "{json_depth}",
            ]
            .map(Into::into)
            .into();
        }
        Ok(m)
    }
}

fn capabilities() -> Vec<ReadCapability> {
    vec![
        ReadCapability::Read,
        ReadCapability::Subscribe,
        ReadCapability::Browse,
        ReadCapability::Setup,
        ReadCapability::SealedThrough,
    ]
}

/// Load one language by file name: package data first, then the shipped file.
/// # Errors
/// An unsafe or unknown name, or a file the language loader refuses.
pub fn language(name: &str, policy: &Policy) -> Result<Loaded, SourceFailure> {
    if name.is_empty()
        || !name.ends_with(".json")
        || name.contains(['/', '\\'])
        || name.contains("..")
        || name.chars().any(char::is_control)
    {
        return Err(SourceFailure::Configuration);
    }
    let shipped = LANGUAGES
        .iter()
        .find(|(n, _)| *n == name)
        .map_or("", |(_, text)| *text);
    let text = kyubi_process::data::text(&format!("languages/{name}"), shipped).map_err(config)?;
    if text.is_empty() {
        return Err(SourceFailure::Configuration);
    }
    Loaded::load(text.as_bytes(), policy.limits.clone()).map_err(config)
}

/// Settings checked and turned into a connection plan.
pub struct Plan {
    /// Broker endpoint (client id gets a fresh random part on each connect).
    pub endpoint: Endpoint,
    /// Subscription filters.
    pub filters: Vec<String>,
    /// Wire language.
    pub language: Loaded,
    /// Keep the broker's stored last values.
    pub accept_retained: bool,
    /// Report an empty subscription after this long.
    pub empty_after: Option<Duration>,
    prefix: String,
}

impl std::fmt::Debug for Plan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Plan")
            .field("endpoint", &self.endpoint)
            .field("filters", &self.filters)
            .finish_non_exhaustive()
    }
}

fn value<'a>(s: &'a SetupDraft, key: &str) -> &'a str {
    s.values.get(key).map(String::as_str).unwrap_or("")
}

fn flag(s: &SetupDraft, key: &str) -> Result<bool, SourceFailure> {
    match value(s, key) {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(SourceFailure::Configuration),
    }
}

/// Whether a broker host is this machine.
pub fn loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// A fresh client id: the configured prefix plus a random part, unique per connection.
pub fn client_id(prefix: &str) -> String {
    use std::hash::{BuildHasher, Hasher};
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default(),
    );
    format!("{prefix}{:016x}", hasher.finish())
}

impl Plan {
    /// Check settings; with `login` the host-resolved references become the login.
    /// # Errors
    /// Any setting is invalid, plain text is not allowed, or the TLS material is unusable.
    pub fn new(
        s: &SetupDraft,
        policy: &Policy,
        login: Option<&CredentialValues>,
    ) -> Result<Self, SourceFailure> {
        DOCUMENTS
            .declaration()
            .map_err(config)?
            .validate_draft_details(s)
            .map_err(config)?;
        let host = value(s, "host").to_owned();
        let port: u16 = value(s, "port").parse().map_err(config)?;
        if host.is_empty() || port == 0 {
            return Err(SourceFailure::Configuration);
        }
        let tls = if flag(s, "tls")? {
            let ca = value(s, "ca_file");
            if ca.is_empty() {
                return Err(SourceFailure::Configuration);
            }
            Some(
                TlsOptions::from_files(
                    std::path::Path::new(ca),
                    None,
                    policy.limits.message_bytes.try_into().map_err(config)?,
                )
                .map_err(config)?,
            )
        } else {
            None
        };
        if tls.is_none()
            && !loopback(&host)
            && (!flag(s, "allow_plain_text")? || value(s, "plain_text_reason").trim().is_empty())
        {
            return Err(SourceFailure::Configuration);
        }
        let filters: Vec<String> = serde_json::from_str(value(s, "topics")).map_err(config)?;
        let language = language(value(s, "language"), policy)?;
        language.check_filters(&filters).map_err(config)?;
        let prefix = value(s, "client_id_prefix").to_owned();
        if prefix.is_empty()
            || prefix.len() > 64
            || !prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(SourceFailure::Configuration);
        }
        let qos = match value(s, "qos") {
            "0" => QoS::AtMostOnce,
            "1" => QoS::AtLeastOnce,
            _ => return Err(SourceFailure::Configuration),
        };
        let empty: u64 = value(s, "empty_subscription_ms").parse().map_err(config)?;
        let login = match login {
            None => None,
            Some(values) => match (values.get("username"), values.get("password")) {
                (Some(user), Some(password)) => {
                    let vhost = value(s, "virtual_host");
                    let user = if vhost.is_empty() {
                        user.clone()
                    } else {
                        SecretValue::new(
                            format!("{vhost}:{}", user.expose()),
                            NonZeroUsize::new(vhost.len() + 1 + user.expose().len().max(1))
                                .ok_or(SourceFailure::Configuration)?,
                        )
                        .map_err(config)?
                    };
                    Some(Credentials::new(user, password.clone()))
                }
                (None, None) => None,
                _ => return Err(SourceFailure::Configuration),
            },
        };
        Ok(Self {
            endpoint: Endpoint {
                host,
                port,
                tls,
                client_id: client_id(&prefix),
                keep_alive: Duration::from_millis(policy.keep_alive_ms.get()),
                login,
                max_packet_bytes: policy.max_packet_bytes.get(),
                connect_timeout: Duration::from_millis(policy.connect_timeout_ms.get()),
                qos,
                clean_session: flag(s, "clean_session")?,
                inflight: policy.inflight.get(),
            },
            filters,
            language,
            accept_retained: flag(s, "accept_retained")?,
            empty_after: (empty > 0).then(|| Duration::from_millis(empty)),
            prefix,
        })
    }
    /// The endpoint with a new random client id.
    pub fn fresh(&self) -> Endpoint {
        let mut endpoint = self.endpoint.clone();
        endpoint.client_id = client_id(&self.prefix);
        endpoint
    }
}

/// Counts a person reads to see what the source did, per node where it matters.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Status {
    /// Messages received.
    pub messages: u64,
    /// Readings handed to Kyubi.
    pub readings: u64,
    /// Values for channels nobody selected.
    pub not_selected: u64,
    /// Retained messages skipped by setting.
    pub retained_skipped: u64,
    /// Refused messages, by fixed cause.
    pub refused: BTreeMap<String, u64>,
    /// Declared gaps, by fixed reason.
    pub gaps: BTreeMap<String, u64>,
    /// Departures from the language's specification, per node then kind.
    pub departures: BTreeMap<String, BTreeMap<String, u64>>,
    /// The broker granted less than the requested QoS.
    pub qos_downgraded: bool,
    /// Filters that delivered nothing for longer than the configured time.
    pub empty_subscription: Option<Vec<String>>,
    /// Connection outcomes, by fixed word.
    pub connections: BTreeMap<String, u64>,
    /// Messages held raw, per node, waiting for the birth that names their aliases; they are
    /// read into typed values once it arrives.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub waiting_for_birth: BTreeMap<String, u64>,
}

struct Active {
    purpose: SourcePurpose,
    plan: Plan,
    selected: HashMap<String, WireChannel>,
    reader: Box<dyn Reader>,
    link: Option<(Subscription, Acker)>,
    retry: Instant,
    backoff: Backoff,
    handoff: Handoff,
    stash: Option<(Vec<WireEvent>, Option<Release>)>,
    finished: bool,
    stopping: bool,
    issue: Option<SourceFailure>,
    last_seen: HashMap<String, i64>,
    subscribed_at: Option<Instant>,
    received: bool,
    discovery: Option<Vec<DiscoveredChannel>>,
    cursor: usize,
    /// The settings in effect.
    settings: SetupDraft,
    /// A revision with reconnect fields, waiting for everything admitted to be
    /// sealed and acknowledged before the link is replaced.
    next: Option<(Plan, SetupDraft)>,
}

/// One source session.
pub struct Native {
    policy: Policy,
    credentials: CredentialValues,
    active: Option<Active>,
    status: Arc<Mutex<Status>>,
    printed: Option<(Instant, Status)>,
}

impl Native {
    /// A session under the package's own bounds.
    /// # Errors
    /// The policy document is malformed.
    pub fn new() -> Result<Self, String> {
        Ok(Self::with_policy(DOCUMENTS.policy()?))
    }
    /// A session under other bounds (reviewed package data, or a test).
    pub fn with_policy(policy: Policy) -> Self {
        Self {
            policy,
            credentials: CredentialValues::new(),
            active: None,
            status: Arc::default(),
            printed: None,
        }
    }
}

impl std::fmt::Debug for Native {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Native").finish_non_exhaustive()
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

fn bump(map: &mut BTreeMap<String, u64>, key: &str) {
    *map.entry(key.to_owned()).or_default() += 1;
}

impl Native {
    /// Current counters, for tests and the status line.
    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
    /// Shared counters, readable while the session runs.
    pub fn status_handle(&self) -> Arc<Mutex<Status>> {
        self.status.clone()
    }

    fn report(&mut self, every: Duration) {
        let now = self.status();
        let due = self
            .printed
            .as_ref()
            .is_none_or(|(at, last)| *last != now && at.elapsed() >= every);
        if due {
            if let Ok(line) = serde_json::to_string(&now) {
                eprintln!("mqtt source status {line}");
            }
            self.printed = Some((Instant::now(), now));
        }
    }

    /// Translate one reader output into host events; counts go to status.
    fn events(
        active: &mut Active,
        status: &Mutex<Status>,
        out: Vec<Out>,
        topic: &str,
        policy: &Policy,
    ) -> Vec<WireEvent> {
        let mut events = Vec::new();
        let Ok(mut status) = status.lock() else {
            return events;
        };
        let now = now_ms();
        for o in out {
            match o {
                Out::Reading(point) => {
                    let Some(channel) = active.selected.get(&point.model.key) else {
                        status.not_selected += 1;
                        continue;
                    };
                    let mut flags = Vec::new();
                    if point.status & STATUS_NO_BIRTH != 0 {
                        flags.push("no_birth_seen");
                    }
                    if point.status & STATUS_HISTORICAL != 0 {
                        flags.push("historical");
                    }
                    let payload = kyubi_clr::seal::sample_document(
                        &kyubi_clr::seal::SampleDocument {
                            key: &point.model.key,
                            value: &point.model.value,
                            time_ms: point.model.time_ms,
                            quality: point.model.quality,
                            unit: point.model.unit.as_deref(),
                            status: flags,
                            topic: point.topic.as_deref().unwrap_or(topic),
                        },
                        policy.sample_bytes.get(),
                    );
                    let Ok(payload) = payload else {
                        bump(&mut status.refused, "sample_over_budget");
                        events.push(WireEvent::Gap {
                            channel: channel.clone(),
                            cause: GapCause::EncodeFailure.code(),
                            last_seen_ms: active
                                .last_seen
                                .get(&point.model.key)
                                .copied()
                                .unwrap_or(now),
                            detected_at_ms: now,
                        });
                        continue;
                    };
                    // A value before any birth keeps the quality its metric gives: "no birth
                    // seen" is said beside it (status), never as a lower quality.
                    let quality = point.model.quality;
                    active.last_seen.insert(point.model.key.clone(), now);
                    status.readings += 1;
                    events.push(WireEvent::Reading {
                        selected: channel.clone(),
                        sample: kyubi_clr::seal::wire_sample(
                            channel.clone(),
                            payload,
                            point.model.time_ms,
                            quality,
                            // Status bits travel only beside a quality (the host's rule); the
                            // status words are in the sample document either way.
                            (point.status != 0 && quality.is_some()).then_some(point.status),
                        ),
                    });
                }
                Out::Gap {
                    scope,
                    cause,
                    reason,
                } => {
                    bump(&mut status.gaps, reason);
                    if scope == Scope::All {
                        active.handoff.loss(cause);
                        continue;
                    }
                    for (address, channel) in &active.selected {
                        if scope.covers(address) {
                            events.push(WireEvent::Gap {
                                channel: channel.clone(),
                                cause: cause.code(),
                                last_seen_ms: active.last_seen.get(address).copied().unwrap_or(now),
                                detected_at_ms: now,
                            });
                        }
                    }
                }
                Out::Departure { node, kind } => {
                    bump(status.departures.entry(node).or_default(), kind);
                }
                Out::Refused(cause) => bump(&mut status.refused, cause),
            }
        }
        events
    }

    fn admit(
        active: &mut Active,
        events: Vec<WireEvent>,
        release: Option<Release>,
        bounds: Bounds,
    ) {
        if !active.handoff.fits(&events, bounds) {
            active.stash = Some((events, release));
            return;
        }
        if let Err((_, Some(release))) = active.handoff.admit(events, release, bounds) {
            // Intake stopped: nothing is confirmed, so the broker keeps the message.
            release(false);
        }
    }

    fn receive(&mut self, publish: Publish, policy: &Policy, bounds: Bounds) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        active.received = true;
        let acker = active.link.as_ref().map(|(_, a)| a.clone());
        let release: Option<Release> = (publish.qos != QoS::AtMostOnce)
            .then_some(acker)
            .flatten()
            .map(|acker| {
                let held = publish.clone();
                Box::new(move |sealed: bool| {
                    if sealed {
                        acker.ack(&held);
                    }
                }) as Release
            });
        if let Ok(mut s) = self.status.lock() {
            s.messages += 1;
            if publish.retain && !active.plan.accept_retained {
                s.retained_skipped += 1;
                drop(s);
                if let Some(release) = release {
                    release(true);
                }
                return;
            }
        }
        let mut out = Vec::new();
        active
            .reader
            .accept(&publish.topic, &publish.payload, &mut out);
        let events = Self::events(active, &self.status, out, &publish.topic, policy);
        if let Ok(mut s) = self.status.lock() {
            s.waiting_for_birth = active.reader.waiting_for_birth().into_iter().collect();
        }
        Self::admit(active, events, release, bounds);
    }

    fn lost(&mut self, failure: Failure) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        if let Some((subscription, _)) = active.link.take() {
            drop(subscription);
        }
        let mut out = Vec::new();
        active.reader.disconnected(&mut out);
        if let Ok(mut s) = self.status.lock() {
            bump(
                &mut s.connections,
                if failure == Failure::Oversized {
                    "oversized_packet"
                } else {
                    "lost"
                },
            );
            if failure == Failure::Oversized {
                bump(&mut s.refused, "oversized_packet");
            }
        }
        let events = Self::events(active, &self.status, out, "", &self.policy);
        let bounds = Bounds {
            events: self.policy.pending_events.get(),
            bytes: self.policy.pending_bytes.get(),
        };
        Self::admit(active, events, None, bounds);
        active.handoff.loss(GapCause::Disconnected);
        active.retry = Instant::now() + active.backoff.next_delay();
        active.subscribed_at = None;
    }

    async fn connect(&mut self, policy: &Policy) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        let endpoint = active.plan.fresh();
        let opened = Subscription::open(&endpoint, &active.plan.filters).await;
        let mut s = self
            .status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match opened {
            Ok(subscription) => {
                bump(&mut s.connections, "connected");
                if subscription
                    .granted()
                    .iter()
                    .any(|g| g.is_none_or(|q| (q as u8) < (endpoint.qos as u8)))
                {
                    s.qos_downgraded = true;
                }
                let acker = subscription.acker();
                active.backoff.reset();
                active.link = Some((subscription, acker));
                active.subscribed_at = Some(Instant::now());
                active.received = false;
            }
            Err(failure) => {
                let word = match failure {
                    Failure::Unreachable => "unreachable",
                    Failure::Authentication => "authentication",
                    Failure::Refused => "refused",
                    Failure::SubscriptionRefused => "subscription_refused",
                    Failure::SubscriptionClosed => "subscription_closed",
                    Failure::Tls => "tls",
                    Failure::Lost | Failure::Oversized => "lost",
                };
                bump(&mut s.connections, word);
                drop(s);
                let notice = WireEvent::Notice {
                    notice: SourceNotice::ConnectionFailure {},
                };
                let bounds = Bounds {
                    events: policy.pending_events.get(),
                    bytes: policy.pending_bytes.get(),
                };
                Self::admit(active, vec![notice], None, bounds);
                active.handoff.loss(GapCause::Disconnected);
                active.retry = Instant::now() + active.backoff.next_delay();
                // Refusals that retrying cannot fix end the session with their cause.
                active.issue = match failure {
                    Failure::Authentication => Some(SourceFailure::Authentication),
                    Failure::Refused
                    | Failure::SubscriptionRefused
                    | Failure::SubscriptionClosed
                    | Failure::Tls => Some(SourceFailure::Configuration),
                    Failure::Unreachable | Failure::Lost | Failure::Oversized => None,
                };
                active.finished |= active.issue.is_some();
            }
        }
    }

    async fn read(
        &mut self,
        limit: usize,
        ctx: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        let policy = self.policy.clone();
        let bounds = Bounds {
            events: policy.pending_events.get(),
            bytes: policy.pending_bytes.get(),
        };
        let pull = Duration::from_millis(policy.pull_ms.get());
        {
            let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
            if limit == 0 || active.purpose != SourcePurpose::Collect {
                return Err(SourceFailure::Configuration);
            }
            if let Some((events, release)) = active.stash.take() {
                Self::admit(active, events, release, bounds);
            }
        }
        self.switch_when_drained(&policy).await;
        let needs_link = self
            .active
            .as_ref()
            .is_some_and(|a| a.link.is_none() && !a.stopping && !a.finished && a.next.is_none());
        if needs_link {
            let wait = self.active.as_ref().map(|a| a.retry);
            if let Some(at) = wait
                && Instant::now() < at
            {
                tokio::time::sleep_until(at.min(Instant::now() + pull)).await;
            }
            if self
                .active
                .as_ref()
                .is_some_and(|a| Instant::now() >= a.retry)
            {
                self.connect(&policy).await;
            }
        }
        let until = Instant::now() + pull;
        while let Some(active) = self.active.as_mut() {
            if active.stash.is_some()
                || active.finished
                || active.stopping
                || (active.next.is_some() && active.link.as_ref().is_none_or(|(s, _)| s.quiet()))
                || active.handoff.pending() >= limit
            {
                break;
            }
            let waiting = !active.handoff.drained();
            let Some((subscription, _)) = active.link.as_mut() else {
                break;
            };
            // Wait for the first message; then take what already arrived, up to the limit.
            let deadline = if waiting { Instant::now() } else { until };
            match subscription.next(deadline).await {
                Ok(Some(publish)) => self.receive(publish, &policy, bounds),
                Ok(None) => break,
                Err(failure) => self.lost(failure),
            }
            if self
                .active
                .as_ref()
                .is_some_and(|a| a.handoff.drained() && Instant::now() >= until)
            {
                break;
            }
        }
        let empty_word = {
            let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
            match (active.subscribed_at, active.plan.empty_after) {
                (Some(at), Some(after)) if !active.received && at.elapsed() >= after => {
                    active.subscribed_at = None;
                    active.handoff.loss(GapCause::Silence);
                    Some(active.plan.filters.clone())
                }
                _ => None,
            }
        };
        if let Some(filters) = empty_word
            && let Ok(mut s) = self.status.lock()
        {
            s.empty_subscription = Some(filters);
        }
        self.report(Duration::from_millis(policy.status_ms.get()));
        let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
        let link = if active.link.is_some() {
            LinkState::Up
        } else {
            LinkState::Down
        };
        let stopped = active.stopping || active.finished;
        let result = active.handoff.read(limit, ctx, stopped, None, link)?;
        Ok(match result {
            SourceResult::Events {
                link,
                events,
                finished,
                ..
            } if finished => SourceResult::Events {
                link,
                events,
                finished,
                issue: active.issue,
            },
            other => other,
        })
    }

    async fn browse(
        &mut self,
        cursor: Option<String>,
        limit: usize,
        ctx: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        let policy = self.policy.clone();
        let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
        let expected = (active.cursor != 0).then(|| active.cursor.to_string());
        if active.purpose != SourcePurpose::Browse || limit == 0 || cursor != expected {
            return Err(SourceFailure::Configuration);
        }
        if active.discovery.is_none() {
            let mut subscription = Subscription::open(&active.plan.fresh(), &active.plan.filters)
                .await
                .map_err(|f| match f {
                    Failure::Authentication => SourceFailure::Authentication,
                    Failure::Unreachable | Failure::Lost | Failure::Oversized => {
                        SourceFailure::Unreachable
                    }
                    _ => SourceFailure::Configuration,
                })?;
            let acker = subscription.acker();
            let end = Instant::now() + Duration::from_millis(policy.browse_ms.get());
            let mut rows: BTreeMap<String, DiscoveredChannel> = BTreeMap::new();
            let namespace = policy.namespace.clone();
            loop {
                let publish = match subscription.next(end).await {
                    Ok(Some(p)) => p,
                    Ok(None) => break,
                    Err(_) => return Err(SourceFailure::Disconnected),
                };
                // Discovery seals nothing; the broker may forget what it showed.
                acker.ack(&publish);
                let mut out = Vec::new();
                active
                    .reader
                    .accept(&publish.topic, &publish.payload, &mut out);
                for o in out {
                    let Out::Reading(point) = o else {
                        continue;
                    };
                    let key = point.model.key.clone();
                    let known = rows.get(&key).is_some_and(|r| !r.name.is_empty());
                    if known && point.status & STATUS_NO_BIRTH != 0 {
                        continue;
                    }
                    if !rows.contains_key(&key) && rows.len() >= policy.browse_channels.get() {
                        return Err(SourceFailure::Budget);
                    }
                    let channel = WireChannel {
                        settings: BTreeMap::new(),
                        protocol: WireProtocol {
                            namespace: namespace.clone(),
                        },
                        address: key.clone(),
                        encoding: "json".into(),
                    };
                    let names = point.names.unwrap_or_default();
                    let mut hints = DiscoveryHints {
                        names: Some(SourceNames {
                            comment: names.documentation.clone(),
                            data_type: names.datatype.clone(),
                            unit: names.unit.clone(),
                            scaling: None,
                            sort: None,
                            origin: None,
                        }),
                        parent_type: names.kind.clone(),
                        unit: names.unit.clone(),
                        range: names.low.zip(names.high).map(|(l, h)| [l, h]),
                    };
                    if hints.validate().is_err() {
                        hints.unit = None;
                        hints.range = None;
                    }
                    let mut properties = BTreeMap::new();
                    if point.status & STATUS_NO_BIRTH != 0 {
                        properties.insert("birth".into(), "not_seen".into());
                    }
                    rows.insert(
                        key.clone(),
                        DiscoveredChannel {
                            channel,
                            name: names.name.clone(),
                            display_name: if names.name.is_empty() {
                                key.clone()
                            } else {
                                names.name.clone()
                            },
                            path: key.split('/').map(str::to_owned).collect(),
                            properties,
                            hints,
                        },
                    );
                }
            }
            subscription
                .close(Duration::from_millis(policy.close_ms.get()))
                .await;
            active.discovery = Some(rows.into_values().collect());
        }
        let rows = active
            .discovery
            .as_ref()
            .ok_or(SourceFailure::Configuration)?;
        let mut budget = ReplyBudget::new(
            ctx,
            SourceResult::Browsed {
                channels: vec![],
                names: vec![],
                issues: vec![],
                next: Some(usize::MAX.to_string()),
                complete: false,
            },
        )?;
        let mut channels = Vec::new();
        let mut names = Vec::new();
        for row in rows.iter().skip(active.cursor).take(limit) {
            if !budget.admit_pair(&row.channel, row) {
                if channels.is_empty() {
                    return Err(SourceFailure::Budget);
                }
                break;
            }
            channels.push(row.channel.clone());
            names.push(row.clone());
        }
        active.cursor += channels.len();
        let complete = active.cursor == rows.len();
        Ok(SourceResult::Browsed {
            channels,
            names,
            issues: vec![],
            next: (!complete).then(|| active.cursor.to_string()),
            complete,
        })
    }

    async fn close(&mut self) {
        let wait = Duration::from_millis(self.policy.close_ms.get());
        if let Some(mut active) = self.active.take() {
            // Cancel first: nothing waiting is acknowledged, the broker keeps it.
            active.handoff.close();
            if let Some((subscription, _)) = active.link.take() {
                subscription.close(wait).await;
            }
        }
        self.credentials.clear();
    }

    /// "settings N": live fields go into the plan for the next decision; a
    /// change to a reconnect field waits until everything admitted is sealed
    /// and acknowledged, then the link is replaced on this process.
    fn revise(&mut self, revision: String, settings: SetupDraft, policy: &Policy) -> SourceResult {
        let refuse =
            |revision: String, reason: String| SourceResult::SettingsRefused { revision, reason };
        let declaration = match DOCUMENTS.declaration() {
            Ok(declaration) => declaration,
            Err(reason) => return refuse(revision, reason),
        };
        let Some(active) = self.active.as_mut() else {
            return refuse(revision, "no open collection session".into());
        };
        if active.purpose != SourcePurpose::Collect || active.stopping || active.finished {
            return refuse(revision, "collection is stopping".into());
        }
        let current = active
            .next
            .as_ref()
            .map_or(&active.settings, |(_, next)| next);
        let needed = match declaration.apply_change(current, &settings) {
            Ok(needed) => needed,
            Err(reason) => return refuse(revision, reason),
        };
        let plan = match Plan::new(&settings, policy, Some(&self.credentials)) {
            Ok(plan) => plan,
            Err(failure) => return refuse(revision, format!("settings refused: {failure:?}")),
        };
        let reconnected = match needed {
            None => false,
            Some(SettingsApply::Live) if active.next.is_none() => {
                if value(&active.settings, "language") != value(&settings, "language") {
                    active.reader = plan.language.reader();
                }
                active.plan = plan;
                active.settings = settings;
                false
            }
            // Live over a pending reconnect, or any reconnect field: one replacement.
            Some(_) => {
                active.next = Some((plan, settings));
                true
            }
        };
        SourceResult::SettingsApplied {
            revision,
            reconnected,
        }
    }

    /// Once nothing admitted waits for a seal, replace the link with the
    /// pending revision's; until then the broker is not read.
    async fn switch_when_drained(&mut self, policy: &Policy) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        if active.next.is_none() {
            return;
        }
        // First the broker stops sending; what it already sent is still admitted.
        if let Some((subscription, _)) = active.link.as_mut()
            && !subscription.quiet()
        {
            subscription.unsubscribe(&active.plan.filters);
            return;
        }
        if active.stash.is_some() || !active.handoff.drained() {
            return;
        }
        if let Some((subscription, _)) = active.link.take() {
            subscription
                .close(Duration::from_millis(policy.close_ms.get()))
                .await;
        }
        if let Some((plan, settings)) = active.next.take() {
            if value(&active.settings, "language") != value(&settings, "language") {
                active.reader = plan.language.reader();
            }
            active.plan = plan;
            active.settings = settings;
        }
        active.retry = Instant::now();
        active.backoff.reset();
    }

    async fn dispatch(
        &mut self,
        operation: SourceOperation,
        ctx: RequestContext,
    ) -> Result<SourceResult, SourceFailure> {
        let policy = self.policy.clone();
        match operation {
            SourceOperation::Describe {} => Ok(SourceResult::Described {
                id: DOCUMENTS.declaration().map_err(config)?.id,
                version: env!("CARGO_PKG_VERSION").into(),
                capabilities: capabilities(),
                protocols: vec![WireProtocol {
                    namespace: policy.namespace,
                }],
                credentials: DOCUMENTS.credentials().map_err(config)?,
            }),
            SourceOperation::Validate { settings } => {
                if self.active.is_some() {
                    return Err(SourceFailure::Configuration);
                }
                Plan::new(&settings, &policy, None)?;
                Ok(SourceResult::Validated {
                    report: SetupReport {
                        summary: "Read-only broker subscription settings accepted".into(),
                        details: vec![],
                    },
                })
            }
            SourceOperation::Open {
                purpose,
                settings,
                channels,
                resume,
                ..
            } => {
                if self.active.is_some() || purpose == SourcePurpose::History {
                    return Err(SourceFailure::Configuration);
                }
                let last_token = resume
                    .map(|t| t.parse::<u64>())
                    .transpose()
                    .map_err(config)?
                    .unwrap_or(0);
                let plan = Plan::new(&settings, &policy, Some(&self.credentials))?;
                let captured = settings.clone();
                let mut selected = HashMap::new();
                for channel in channels {
                    if channel.protocol.namespace != policy.namespace
                        || channel.encoding != "json"
                        || selected.insert(channel.address.clone(), channel).is_some()
                    {
                        return Err(SourceFailure::Configuration);
                    }
                }
                if selected.len() > policy.limits.channels {
                    return Err(SourceFailure::Configuration);
                }
                let reader = plan.language.reader();
                self.active = Some(Active {
                    purpose,
                    plan,
                    selected,
                    reader,
                    link: None,
                    retry: Instant::now(),
                    backoff: Backoff::doubling(
                        Duration::from_millis(policy.retry_ms.get()),
                        Duration::from_millis(policy.retry_max_ms.get()),
                        Jitter::NONE,
                    ),
                    handoff: Handoff::open(last_token),
                    stash: None,
                    finished: false,
                    stopping: false,
                    issue: None,
                    last_seen: HashMap::new(),
                    subscribed_at: None,
                    received: false,
                    discovery: None,
                    cursor: 0,
                    settings: captured,
                    next: None,
                });
                Ok(SourceResult::Opened {
                    link: LinkState::Connecting,
                })
            }
            SourceOperation::Read { limit } => self.read(limit, ctx).await,
            SourceOperation::Browse { cursor, limit } => self.browse(cursor, limit, ctx).await,
            SourceOperation::SealedThrough { token } => {
                let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
                active.handoff.sealed(&token)?;
                Ok(SourceResult::SealedThrough {})
            }
            SourceOperation::StopIntake {} => {
                let active = self.active.as_mut().ok_or(SourceFailure::Configuration)?;
                active.stopping = true;
                active.handoff.stop();
                // Unsealed deliveries stay unacknowledged; the broker keeps QoS 1 ones.
                if let Some((subscription, _)) = active.link.take() {
                    subscription
                        .close(Duration::from_millis(policy.close_ms.get()))
                        .await;
                }
                Ok(SourceResult::IntakeStopped {})
            }
            SourceOperation::Close {} => {
                self.close().await;
                Ok(SourceResult::Closed {})
            }
            SourceOperation::Settings { revision, settings } => {
                Ok(self.revise(revision, settings, &policy))
            }
            _ => Err(SourceFailure::Unsupported),
        }
    }
}

#[async_trait]
impl Backend for Native {
    fn peer_versions(&self) -> Vec<PeerVersion> {
        DOCUMENTS
            .compatibility()
            .map(|c| c.unannounced())
            .unwrap_or_default()
    }
    fn wire_version(&self) -> u32 {
        CREDENTIAL_SOURCE_VERSION
    }
    fn open_credentials(&mut self, values: CredentialValues) -> Result<(), SourceFailure> {
        if values.keys().any(|k| k != "username" && k != "password") {
            return Err(SourceFailure::Configuration);
        }
        self.credentials = values;
        Ok(())
    }
    async fn handle(&mut self, operation: SourceOperation, ctx: RequestContext) -> SourceResult {
        self.dispatch(operation, ctx)
            .await
            .unwrap_or_else(|reason| SourceResult::Failed { reason })
    }
    async fn shutdown(&mut self) -> Result<(), SourceFailure> {
        self.close().await;
        Ok(())
    }
}

/// Serve the host pipes.
/// # Errors
/// The arguments or the exchange fail.
pub async fn serve(args: &[String]) -> Result<(), String> {
    let limits = kyubi_source_process::server::arguments(args)?;
    kyubi_source_process::server::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        &mut Native::new()?,
        limits,
    )
    .await
    .map_err(|e| e.to_string())
}
