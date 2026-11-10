//! OPC UA configuration: the `[opcua]` section of `channels.toml` (ADR 0008).
//!
//! The file is read in two stages. [`OpcUaSection`] is what serde produces:
//! plain values, unknown fields refused. [`OpcUaSection::validate`] turns it
//! into [`OpcUaConfig`], whose types cannot hold an invalid configuration
//! (for example, security `None` that nobody acknowledged). Every rule lives
//! in `validate`; the [`OpcUaDeviceBuilder`] for tests goes through it too.

use std::collections::HashSet;
use std::num::{NonZeroU32, NonZeroUsize};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kyubi_core::{ChannelAddress, DeviceId, PayloadEncoding, SourceChannel, TimestampMs};
use serde::Deserialize;

use super::certificate::read_client_certificate;
use super::node::{NodeAddress, NodeAddressError};

/// Publishing intervals without data before the server sends a keep-alive.
pub const MAX_KEEP_ALIVE_COUNT: u32 = defaults::declared::READ_LIMITS
    .subscription_keep_alive_count
    .get();

/// OPC UA requires lifetime >= three keepalive intervals (Part 4).
pub(super) const LIFETIME_KEEP_ALIVE_RATIO: u32 = 3;

/// The shortest subscription lifetime, in publishing intervals: three
/// keep-alive periods, the minimum OPC UA allows.
pub const MIN_LIFETIME_COUNT: u32 = LIFETIME_KEEP_ALIVE_RATIO * MAX_KEEP_ALIVE_COUNT;

/// Default-policy minimum for `timeouts.dead_session_ms`; devices capture their floor.
pub const MIN_DEAD_SESSION_MS: u64 = defaults::declared::READ_LIMITS
    .minimum_dead_session_ms
    .get() as u64;

/// Default-policy alias: publishes' worth of values. A server
/// may report faster than its revised sampling interval (ADR 0008, finding
/// 17: `opc-plc` about 2.5 times), and the consumer may be a publish behind.
pub const DELIVERY_QUEUE_MARGIN: usize = defaults::delivery_queue_publish_margin();

/// Default-policy alias: minimum delivery values; a device may explicitly override it.
pub const DELIVERY_QUEUE_FLOOR: usize = defaults::delivery_queue_min_values();

/// Captured connection policy for automatic delivery sizing, independent of its byte cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliveryQueuePolicy {
    minimum_values: NonZeroUsize,
    publish_margin: NonZeroUsize,
}
const DEFAULT_DELIVERY_QUEUE_POLICY: DeliveryQueuePolicy = match (
    NonZeroUsize::new(DELIVERY_QUEUE_FLOOR),
    NonZeroUsize::new(DELIVERY_QUEUE_MARGIN),
) {
    (Some(minimum_values), Some(publish_margin)) => DeliveryQueuePolicy {
        minimum_values,
        publish_margin,
    },
    _ => panic!("Generated delivery sizing defaults must be positive"),
};
impl Default for DeliveryQueuePolicy {
    fn default() -> Self {
        DEFAULT_DELIVERY_QUEUE_POLICY
    }
}
impl DeliveryQueuePolicy {
    /// Positive values preserve the one-publish minimum while allowing explicit tuning.
    pub fn new(minimum_values: NonZeroUsize, publish_margin: NonZeroUsize) -> Self {
        Self {
            minimum_values,
            publish_margin,
        }
    }
    /// Minimum count, regardless of the requested/revised publish rate.
    pub fn minimum_values(self) -> NonZeroUsize {
        self.minimum_values
    }
    /// Publishes' worth of buffering requested above the rate estimate.
    pub fn publish_margin(self) -> NonZeroUsize {
        self.publish_margin
    }
    /// Saturating rate multiplication, with the configured positive floor.
    pub fn minimum(self, per_publish: usize) -> NonZeroUsize {
        NonZeroUsize::new(per_publish.saturating_mul(self.publish_margin.get()))
            .map_or(self.minimum_values, |size| size.max(self.minimum_values))
    }
}

// --- Validated configuration ---

/// How big the delivery queue is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryQueueSize {
    /// Sized when the monitored items are created, from the server's
    /// revised publishing interval, sampling intervals and queue sizes:
    /// [`delivery_queue_minimum`] of what one publish can bring.
    FromServer,
    /// As configured; at least [`delivery_queue_minimum`] for the
    /// configured rates.
    Configured(NonZeroUsize),
}

/// Every OPC UA device, validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpcUaConfig {
    /// Devices, in file order.
    pub devices: Vec<OpcUaDevice>,
}

/// One OPC UA server and the channels read from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpcUaDevice {
    /// The device's name in Kyubi.
    pub id: DeviceId,
    /// The URL connected to, always (ADR 0008, finding 5).
    pub endpoint: EndpointUrl,
    /// How the channel to the server is secured.
    pub security: Security,
    /// Who Kyubi logs in as.
    pub identity: Identity,
    /// Metadata used only by the next explicit client-certificate creation.
    pub certificate_subject: super::CertificateSubject,
    /// The subscription's publishing interval.
    pub publishing_interval: Duration,
    /// Publishing intervals without a publish request before the server
    /// ends the subscription: `subscription_lifetime_s` over the publishing
    /// interval, rounded up, and at least three keep-alive periods
    /// ([`MIN_LIFETIME_COUNT`]). The server may revise it.
    pub subscription_lifetime_count: u32,
    /// Reconnect backoff.
    pub reconnect: Reconnect,
    /// How long connecting, waiting for the session and closing may take.
    pub timeouts: Timeouts,
    /// While disconnected, a further gap per channel this often.
    pub gap_heartbeat: Duration,
    /// Values held between the library and the device's stream. When it is
    /// full, values are dropped and an `Overflow` gap is recorded.
    pub delivery_queue_size: DeliveryQueueSize,
    /// Sizing policy used both before and after the server revises its rates.
    pub delivery_queue_policy: DeliveryQueuePolicy,
    /// Most memory the delivery queue's values take, all channels
    /// together, in bytes (estimated). Past it values are dropped and
    /// recorded as Overflow gaps: never unbounded growth, however many
    /// items. `delivery_queue_max_mib`, 256 MiB by default.
    pub delivery_queue_max_bytes: NonZeroUsize,
    /// Where and how far browsing goes.
    pub browse: Browse,
    /// History request budgets, independent of host planning and dedupe context.
    pub history: super::HistoryReadPolicy,
    /// Source handoff and service request budgets captured at device admission.
    pub read_limits: super::ReadLimits,
    /// Optional explicit SDK policy; absence retains the frozen 0.19.0 interpretation.
    pub sdk: Option<super::SdkLimits>,
    /// The channels subscribed, in file order. May be empty (browse only).
    pub channels: Vec<OpcUaChannel>,
}

/// One subscribed node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpcUaChannel {
    /// The node, by namespace URI.
    pub node: NodeAddress,
    /// The node's canonical spelling, as the channel's address.
    pub address: ChannelAddress,
    /// The encoding the channel is expected to carry.
    pub encoding: PayloadEncoding,
    /// How often the server samples the node.
    pub sampling_interval: Duration,
    /// Values the server keeps per node between publishes and during an
    /// outage, about `queue_size × sampling_interval` worth.
    pub queue_size: NonZeroU32,
    /// Whether `queue_size` was set or sized to the dead-session bound.
    pub queue_size_origin: QueueSizeOrigin,
}

/// Where a channel's server queue size came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueSizeOrigin {
    /// Left out: enough values for `timeouts.dead_session` at the channel's
    /// sampling interval ([`queue_size_for`]), so that a server answering
    /// late, but within the bound, discards nothing (ADR 0013, step 6
    /// follow-up).
    DeadSession,
    /// Set in the configuration.
    Configured,
}

/// The most values a server queue is sized for when left out.
pub const QUEUE_SIZE_CAP: u32 = defaults::declared::READ_LIMITS.channel_queue_cap.get();

/// A server queue holding `latency` worth of values at `sampling`, at most
/// [`QUEUE_SIZE_CAP`]: one per sampling interval, rounded up. Sampling 0
/// (every change) has no rate to divide by and gets the cap.
pub fn queue_size_for(latency: Duration, sampling: Duration) -> NonZeroU32 {
    queue_size_for_limit(
        latency,
        sampling,
        super::ReadLimits::default().channel_queue_cap,
    )
}

pub(super) fn queue_size_for_limit(
    latency: Duration,
    sampling: Duration,
    cap: NonZeroU32,
) -> NonZeroU32 {
    let n = match sampling.as_millis() {
        0 => u128::from(cap.get()),
        ms => latency.as_millis().div_ceil(ms),
    };
    let n = u32::try_from(n.min(u128::from(cap.get()))).unwrap_or(cap.get());
    NonZeroU32::new(n).unwrap_or(NonZeroU32::MIN)
}

impl OpcUaChannel {
    /// The channel as the rest of Kyubi sees it. Its address is the node's
    /// canonical spelling, so the `ChannelId` never depends on how it was written.
    pub fn source_channel(&self, device: &DeviceId) -> SourceChannel {
        SourceChannel {
            device: device.clone(),
            adapter: "opcua".into(),
            address: self.address.clone(),
            encoding: self.encoding,
        }
    }
}

/// An `opc.tcp://host[:port][/path]` URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointUrl(String);

impl EndpointUrl {
    /// The URL as written.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The host: a name, an IPv4 address, or an IPv6 address without its
    /// brackets. The server certificate must name it.
    pub fn host(&self) -> &str {
        let rest = self.0.strip_prefix("opc.tcp://").unwrap_or(&self.0);
        let authority = rest.split('/').next().unwrap_or_default();
        let host = match authority.rsplit_once(':') {
            Some((host, port)) if !port.contains(']') => host,
            _ => authority,
        };
        host.trim_start_matches('[').trim_end_matches(']')
    }

    fn parse(text: &str) -> Result<Self, Problem> {
        let bad = || Problem::InvalidEndpoint {
            endpoint: text.to_owned(),
        };
        let rest = text.strip_prefix("opc.tcp://").ok_or_else(bad)?;
        let authority = rest.split('/').next().unwrap_or_default();
        let (host, port) = match authority.rsplit_once(':') {
            // An IPv6 literal (`[::1]`) without a port also contains `:`.
            Some((host, port)) if !port.contains(']') => (host, Some(port)),
            _ => (authority, None),
        };
        let port_ok = port.is_none_or(|p| p.parse::<u16>().is_ok_and(|p| p != 0));
        if host.is_empty() || !port_ok || text.chars().any(char::is_whitespace) {
            return Err(bad());
        }
        Ok(Self(text.to_owned()))
    }
}

/// How the channel to the server is secured. Other states are not representable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Security {
    /// No signing, no encryption. Only for simulators; must be acknowledged.
    None(InsecureAcknowledged),
    /// Messages are signed.
    Sign {
        /// The security policy.
        policy: PolicyChoice,
        /// The device's certificate store: `own/` and `private/` for the
        /// client's key pair, `trusted/` and `rejected/` for server
        /// certificates. One per device.
        pki_dir: PathBuf,
    },
    /// Messages are signed and encrypted.
    SignAndEncrypt {
        /// The security policy.
        policy: PolicyChoice,
        /// The device's certificate store, as for `Sign`.
        pki_dir: PathBuf,
    },
}

impl Security {
    /// The certificate store, for a secured mode.
    pub fn pki_dir(&self) -> Option<&std::path::Path> {
        match self {
            Self::None(_) => None,
            Self::Sign { pki_dir, .. } | Self::SignAndEncrypt { pki_dir, .. } => Some(pki_dir),
        }
    }
}

/// Which security policy a secured device uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyChoice {
    /// The strongest the server offers, in the order of
    /// [`Policy::PREFERENCE`]: `policy` left out of the configuration.
    Strongest,
    /// Exactly this one; no other is tried.
    Only(Policy),
}

/// Proof that the configuration said `acknowledge_insecure = true`.
/// Only validation creates one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InsecureAcknowledged(());

/// The security policies Kyubi accepts. The deprecated `Basic128Rsa15` and
/// `Basic256` are refused at load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// `Basic256Sha256`.
    Basic256Sha256,
    /// `Aes128_Sha256_RsaOaep`.
    Aes128Sha256RsaOaep,
    /// `Aes256_Sha256_RsaPss`; preferred where offered (ADR 0008, RSA advisory).
    Aes256Sha256RsaPss,
}

impl Policy {
    /// Strongest first: `Aes256_Sha256_RsaPss` (blinded PSS signatures, ADR
    /// 0008's RSA conditions), then `Aes128_Sha256_RsaOaep`, then
    /// `Basic256Sha256`.
    pub const PREFERENCE: [Self; 3] = [
        Self::Aes256Sha256RsaPss,
        Self::Aes128Sha256RsaOaep,
        Self::Basic256Sha256,
    ];

    /// The OPC UA name, as written in the configuration.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Basic256Sha256 => "Basic256Sha256",
            Self::Aes128Sha256RsaOaep => "Aes128_Sha256_RsaOaep",
            Self::Aes256Sha256RsaPss => "Aes256_Sha256_RsaPss",
        }
    }

    fn parse(name: &str) -> Result<Self, Problem> {
        match name {
            "Basic256Sha256" => Ok(Self::Basic256Sha256),
            "Aes128_Sha256_RsaOaep" => Ok(Self::Aes128Sha256RsaOaep),
            "Aes256_Sha256_RsaPss" => Ok(Self::Aes256Sha256RsaPss),
            "Basic128Rsa15" | "Basic256" => Err(Problem::DeprecatedPolicy {
                policy: name.to_owned(),
            }),
            _ => Err(Problem::UnknownPolicy {
                policy: name.to_owned(),
            }),
        }
    }
}

/// Who Kyubi logs in to the server as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identity {
    /// No user.
    Anonymous,
    /// A user name; the password is read when connecting.
    UserName {
        /// The user name. Should have read rights only (ADR 0008).
        user: String,
        /// Where the password comes from.
        password: PasswordSource,
    },
    /// An X.509 user certificate.
    X509 {
        /// The certificate file.
        cert: PathBuf,
        /// The private key file.
        key: PathBuf,
    },
}

/// Where a password comes from; never written in `channels.toml` itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordSource {
    /// A file holding the password; one line break at its end is ignored.
    File(PathBuf),
    /// An environment variable, by name.
    Env(String),
}

/// Reconnect backoff: doubles from `initial` up to `max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reconnect {
    /// First delay.
    pub initial: Duration,
    /// Longest delay; at least `initial`.
    pub max: Duration,
    /// Up to how much of each delay is added at random.
    pub jitter: Jitter,
}

/// A share of a delay, 0 to 100 percent, added at random so that clients
/// that lost the same server do not all retry at the same moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Jitter(u8);

impl Jitter {
    /// No jitter.
    pub const NONE: Self = Self(0);

    /// `percent` of a delay; `None` above 100.
    pub fn percent(percent: u8) -> Option<Self> {
        (percent <= 100).then_some(Self(percent))
    }

    /// The share as a fraction, 0.0 to 1.0.
    pub fn fraction(self) -> f64 {
        f64::from(self.0) / 100.0
    }
}

/// How long each step of a session's life may take before it is an error
/// instead of a wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// Asking the server for its endpoints, each connect attempt (TCP and
    /// the `Hello` exchange), and creating a subscription. A session that
    /// does not answer a subscription's creation within it is taken as
    /// dead and replaced: on a network that drops packets silently, its
    /// socket stays open. 10 s by default.
    pub connect: Duration,
    /// From setting up the session until it is connected.
    pub session: Duration,
    /// Deleting subscriptions (legacy close_ms).
    pub close: Duration,
    /// Whole session close, including its event poller: 5 s by default,
    /// configurable from 100 ms to 30 s.
    pub session_close: Duration,
    /// Nothing heard from a connected session for this long (no publish
    /// response, no successful keep-alive) and it is dead: dropped without
    /// deleting its subscription or closing it, and replaced (ADR 0013).
    /// The session's keep-alive runs every third of it, so the bound holds
    /// whatever the publishing interval. 15 s by default, at least 1 s.
    pub dead_session: Duration,
}

impl Timeouts {
    /// Default-policy helper for callers without a device snapshot. Runtime
    /// sessions use their captured probe divisor and admission floor.
    pub fn keep_alive_interval(&self) -> Duration {
        self.dead_session / super::ReadLimits::default().session_probe_divisor.get()
    }
}

/// Where and how far browsing goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Browse {
    /// The node browsing starts from.
    pub root: NodeAddress,
    /// How many levels below the root.
    pub max_depth: NonZeroU32,
    /// How many nodes at most.
    pub max_nodes: NonZeroU32,
}

impl OpcUaConfig {
    /// Problems that do not stop Kyubi but should be fixed, found by
    /// looking at the files the configuration names. Call once at startup
    /// and log each at WARN.
    ///
    /// Today: a password file that its group or others may access (looser
    /// than `600`), and a client certificate that has expired or expires
    /// within the captured certificate-warning horizon. A file that cannot be read at
    /// all is not a warning here; connecting reports it.
    pub fn startup_warnings(&self) -> Vec<ConfigWarning> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        self.startup_warnings_at(TimestampMs::new(now))
    }

    /// [`startup_warnings`](Self::startup_warnings) as of `now`.
    pub fn startup_warnings_at(&self, now: TimestampMs) -> Vec<ConfigWarning> {
        let mut warnings = Vec::new();
        for device in &self.devices {
            if let Identity::UserName {
                password: PasswordSource::File(password_file),
                ..
            } = &device.identity
                && let Some(mode) = password_file_too_open(password_file)
            {
                warnings.push(ConfigWarning::PasswordFileTooOpen {
                    device: device.id.to_string(),
                    path: password_file.clone(),
                    mode,
                });
            }
            if device.security.pki_dir().is_some()
                && let Ok(cert) = read_client_certificate(device)
                && cert.expires_within(now, device.read_limits.certificate_warning())
            {
                let days_left = (cert.not_after.get() - now.get()) / (24 * 60 * 60 * 1000);
                warnings.push(ConfigWarning::ClientCertificateExpiresSoon {
                    device: device.id.to_string(),
                    path: cert.cert,
                    days_left,
                });
            }
            for channel in &device.channels {
                let needed = queue_size_for_limit(
                    device.timeouts.dead_session,
                    channel.sampling_interval,
                    device.read_limits.channel_queue_cap,
                );
                if channel.queue_size_origin == QueueSizeOrigin::Configured
                    && channel.queue_size < needed
                {
                    warnings.push(ConfigWarning::QueueSizeBelowDeadSession {
                        device: device.id.to_string(),
                        node: channel.node.to_string(),
                        configured: channel.queue_size.get(),
                        needed: needed.get(),
                    });
                }
            }
        }
        warnings
    }
}

/// The file's permission bits, if its group or others have any access.
#[cfg(unix)]
fn password_file_too_open(path: &std::path::Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path).ok()?.permissions().mode() & 0o7777;
    (mode & 0o077 != 0).then_some(mode)
}

/// Permission bits are a Unix notion; elsewhere nothing is checked.
#[cfg(not(unix))]
fn password_file_too_open(_path: &std::path::Path) -> Option<u32> {
    None
}

/// Something in a valid configuration that should be fixed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigWarning {
    /// A password file that its group or others may access.
    #[error(
        "OPC UA device {device:?}: password file {} has mode {mode:03o}; only its owner should read it (chmod 600)",
        path.display()
    )]
    PasswordFileTooOpen {
        /// The device.
        device: String,
        /// The password file.
        path: PathBuf,
        /// Its permission bits.
        mode: u32,
    },
    /// The client certificate has expired, or expires within 30 days.
    #[error(
        "OPC UA device {device:?}: the client certificate {} {}; make a new one with `kyubi cert create --device {device} --replace` and give it to the server's owner",
        path.display(),
        if *days_left < 0 { "has expired".to_owned() } else { format!("expires in {days_left} days") }
    )]
    ClientCertificateExpiresSoon {
        /// The device.
        device: String,
        /// The certificate.
        path: PathBuf,
        /// Whole days until it expires; negative once it has.
        days_left: i64,
    },
    /// A configured server queue too small to hold the values of a
    /// dead-session bound: a server answering late, but within the bound,
    /// discards values (recorded as `Overflow` gaps).
    #[error(
        "OPC UA device {device:?}, channel {node}: queue_size = {configured} holds less than timeouts.dead_session_ms at its sampling interval, which needs {needed}; a late but live server will discard values. Leave it out to size it so"
    )]
    QueueSizeBelowDeadSession {
        /// The device.
        device: String,
        /// The channel's node.
        node: String,
        /// As configured.
        configured: u32,
        /// What the default would be.
        needed: u32,
    },
}

// --- Errors ---

/// A configuration that cannot be used, with where it is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("OPC UA device {device:?}{}: {problem}", channel.as_ref().map(|c| format!(", channel {c:?}")).unwrap_or_default())]
pub struct ConfigError {
    /// The device, as written.
    pub device: String,
    /// The channel's node, as written, if the problem is in one.
    pub channel: Option<String>,
    /// What is wrong.
    pub problem: Problem,
}

/// What is wrong with a configuration.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Problem {
    /// Public certificate subject metadata failed profile validation.
    #[error("invalid certificate subject: {reason}")]
    CertificateSubject {
        /// Fixed diagnostic without field values.
        reason: String,
    },
    /// SDK policy did not satisfy its declared or wire constraints.
    #[error("{reason}")]
    SdkLimits {
        /// Bounded diagnostic without submitted values.
        reason: String,
    },
    /// Invalid native read policy.
    #[error("{reason}")]
    ReadLimits {
        /// Bounded diagnostic without submitted setting values.
        reason: String,
    },
    /// Session close must have a finite operational bound.
    #[error("timeouts.session_close_ms must be 100..=30000 (got {ms})")]
    SessionCloseRange {
        /// Configured timeout in milliseconds.
        ms: u64,
    },
    /// The device id is empty.
    #[error("the device id is empty")]
    EmptyDeviceId,
    /// Two devices share an id.
    #[error("another device has the same id")]
    DuplicateDevice,
    /// Two devices share a certificate store.
    #[error("`pki_dir` is also used by device {other:?}; each device needs its own")]
    SharedPkiDir {
        /// The device that uses it first.
        other: String,
    },
    /// A user name login with no password source, or with two.
    #[error("a username login needs exactly one of `password_file` and `password_env`")]
    PasswordSource,
    /// Two channels of a device name the same node.
    #[error("another channel of this device names the same node ({node})")]
    DuplicateChannel {
        /// The node, canonically.
        node: String,
    },
    /// The endpoint is not an `opc.tcp://host[:port][/path]` URL.
    #[error("{endpoint:?} is not an opc.tcp://host[:port][/path] URL")]
    InvalidEndpoint {
        /// As written.
        endpoint: String,
    },
    /// A node address is malformed.
    #[error("{field}: {source}")]
    InvalidNode {
        /// Which setting.
        field: &'static str,
        /// Why.
        source: NodeAddressError,
    },
    /// Security `none` without `acknowledge_insecure = true`.
    #[error(
        "security mode \"none\" sends everything unsigned and unencrypted; it is only for simulators and needs `acknowledge_insecure = true`"
    )]
    InsecureNotAcknowledged,
    /// `acknowledge_insecure` with a secured mode.
    #[error("`acknowledge_insecure` only applies to security mode \"none\"")]
    AcknowledgeWithSecureMode,
    /// A policy with security `none`.
    #[error("a policy only applies to security mode \"sign\" or \"sign_and_encrypt\"")]
    PolicyWithNone,
    /// A deprecated policy.
    #[error(
        "policy {policy:?} is deprecated and refused; use Basic256Sha256, Aes128_Sha256_RsaOaep or Aes256_Sha256_RsaPss"
    )]
    DeprecatedPolicy {
        /// As written.
        policy: String,
    },
    /// An unknown policy.
    #[error(
        "unknown policy {policy:?}; use Basic256Sha256, Aes128_Sha256_RsaOaep or Aes256_Sha256_RsaPss"
    )]
    UnknownPolicy {
        /// As written.
        policy: String,
    },
    /// A secured mode without a certificate store.
    #[error("security mode \"sign\" or \"sign_and_encrypt\" needs `pki_dir`")]
    PkiDirRequired,
    /// A certificate store with security `none`, where it is not used.
    #[error("`pki_dir` is only used with security mode \"sign\" or \"sign_and_encrypt\"")]
    PkiDirWithNone,
    /// A password would cross the network unencrypted.
    #[error(
        "a user name and password need security mode \"sign\" or \"sign_and_encrypt\"; with \"none\" the password would cross the network unprotected"
    )]
    PasswordWithoutSecurity,
    /// A required text or path setting is empty.
    #[error("`{field}` is empty")]
    EmptySetting {
        /// Which setting.
        field: &'static str,
    },
    /// A delivery queue below [`delivery_queue_minimum`] for the
    /// configured rates.
    #[error(
        "`delivery_queue_size` = {size} is too small: one publish can bring about {per_publish} values, so this connection's delivery_queue_min_values/delivery_queue_publish_margin policy requires at least {minimum}; leave it out to size it from the server's revised rates"
    )]
    DeliveryQueueTooSmall {
        /// As configured.
        size: u32,
        /// Values one publish can bring.
        per_publish: usize,
        /// The minimum for that.
        minimum: usize,
    },
    /// An interval, count or limit is zero.
    #[error("`{field}` must be greater than zero")]
    Zero {
        /// Which setting.
        field: &'static str,
    },
    /// Jitter above 100 percent of the delay.
    #[error("`reconnect.jitter_percent` = {percent} must be 0 to 100")]
    JitterAbove100 {
        /// As written.
        percent: u8,
    },
    /// A subscription lifetime of more publishing intervals than OPC UA can
    /// count.
    #[error(
        "`subscription_lifetime_s` = {seconds} is too long: it must be at most 4294967295 publishing intervals"
    )]
    SubscriptionLifetimeTooLong {
        /// As written.
        seconds: u64,
    },
    /// A dead-session bound too short to keep-alive in.
    #[error("`timeouts.dead_session_ms` = {ms} must be at least {MIN_DEAD_SESSION_MS}")]
    DeadSessionTooShort {
        /// As written.
        ms: u64,
    },
    /// Reconnect backoff that shrinks.
    #[error("`reconnect.max_ms` must be at least `reconnect.initial_ms`")]
    ReconnectMaxBelowInitial,
    /// An unknown payload encoding.
    #[error("unknown encoding {encoding:?}; known: {}", PayloadEncoding::ALL.map(PayloadEncoding::name).join(", "))]
    UnknownEncoding {
        /// As written.
        encoding: String,
    },
}

// --- The file as written ---

/// The `[opcua]` section of `channels.toml`, as written. Call
/// [`validate`](Self::validate) before use.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpcUaSection {
    #[serde(default)]
    device: Vec<RawDevice>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDevice {
    id: String,
    endpoint: String,
    security: RawSecurity,
    #[serde(default)]
    identity: RawIdentity,
    #[serde(default)]
    certificate_subject: super::CertificateSubject,
    pki_dir: Option<PathBuf>,
    #[serde(default = "defaults::publishing_interval_ms")]
    publishing_interval_ms: u64,
    #[serde(default = "defaults::subscription_lifetime_s")]
    subscription_lifetime_s: u64,
    #[serde(default)]
    reconnect: RawReconnect,
    #[serde(default)]
    timeouts: RawTimeouts,
    #[serde(default = "defaults::gap_heartbeat_s")]
    gap_heartbeat_s: u64,
    delivery_queue_size: Option<u32>,
    #[serde(default = "defaults::delivery_queue_max_mib")]
    delivery_queue_max_mib: u64,
    #[serde(default = "defaults::delivery_queue_min_values")]
    delivery_queue_min_values: usize,
    #[serde(default = "defaults::delivery_queue_publish_margin")]
    delivery_queue_publish_margin: usize,
    #[serde(default)]
    browse: RawBrowse,
    #[serde(default)]
    history: super::HistoryReadPolicy,
    #[serde(default)]
    read_limits: super::ReadLimits,
    #[serde(default)]
    sdk: Option<super::SdkLimits>,
    #[serde(default)]
    channel: Vec<RawChannel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    None,
    Sign,
    SignAndEncrypt,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSecurity {
    mode: Mode,
    policy: Option<String>,
    acknowledge_insecure: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum RawIdentity {
    // A struct variant, not a unit one: serde ignores unknown fields next to
    // the tag of a unit variant, even with `deny_unknown_fields`.
    Anonymous {},
    Username {
        user: String,
        password_file: Option<PathBuf>,
        password_env: Option<String>,
    },
    X509 {
        cert: PathBuf,
        key: PathBuf,
    },
}

impl Default for RawIdentity {
    fn default() -> Self {
        Self::Anonymous {}
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawReconnect {
    #[serde(default = "defaults::reconnect_initial_ms")]
    initial_ms: u64,
    #[serde(default = "defaults::reconnect_max_ms")]
    max_ms: u64,
    #[serde(default = "defaults::reconnect_jitter_percent")]
    jitter_percent: u8,
}

impl Default for RawReconnect {
    fn default() -> Self {
        Self {
            initial_ms: defaults::reconnect_initial_ms(),
            max_ms: defaults::reconnect_max_ms(),
            jitter_percent: defaults::reconnect_jitter_percent(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTimeouts {
    #[serde(default = "defaults::connect_timeout_ms")]
    connect_ms: u64,
    #[serde(default = "defaults::session_timeout_ms")]
    session_ms: u64,
    #[serde(default = "defaults::subscription_close_timeout_ms")]
    close_ms: u64,
    #[serde(default = "defaults::session_close_ms")]
    session_close_ms: u64,
    #[serde(default = "defaults::dead_session_ms")]
    dead_session_ms: u64,
}

impl Default for RawTimeouts {
    fn default() -> Self {
        Self {
            connect_ms: defaults::connect_timeout_ms(),
            session_ms: defaults::session_timeout_ms(),
            close_ms: defaults::subscription_close_timeout_ms(),
            session_close_ms: defaults::session_close_ms(),
            dead_session_ms: defaults::dead_session_ms(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBrowse {
    #[serde(default = "defaults::browse_root")]
    root: String,
    #[serde(default = "defaults::browse_max_depth")]
    max_depth: u32,
    #[serde(default = "defaults::browse_max_nodes")]
    max_nodes: u32,
}

impl Default for RawBrowse {
    fn default() -> Self {
        Self {
            root: defaults::browse_root(),
            max_depth: defaults::browse_max_depth(),
            max_nodes: defaults::browse_max_nodes(),
        }
    }
}

pub(super) fn setup_browse_defaults() -> (String, u32, u32) {
    (
        defaults::browse_root(),
        defaults::browse_max_depth(),
        defaults::browse_max_nodes(),
    )
}
pub(super) const fn history_default_policy() -> super::HistoryReadPolicy {
    defaults::declared::HISTORY_POLICY
}
pub(super) fn certificate_subject_labels() -> &'static [(&'static str, &'static str)] {
    defaults::declared::CERTIFICATE_SUBJECT_LABELS
}

pub(super) fn default_certificate_subject() -> super::CertificateSubject {
    defaults::declared::certificate_subject_default()
}

pub(super) const fn read_default_limits() -> super::ReadLimits {
    defaults::declared::READ_LIMITS
}
pub(super) use defaults::declared::{READ_LIMIT_FIELDS, READ_LIMIT_KEYS};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawChannel {
    node: String,
    encoding: String,
    /// Defaults to the device's publishing interval.
    sampling_interval_ms: Option<u64>,
    /// Defaults to [`queue_size_for`] the dead-session bound.
    queue_size: Option<u32>,
}

/// Defaults, as documented in ADR 0008.
mod defaults {
    pub(super) mod declared {
        include!(concat!(env!("OUT_DIR"), "/adapter_defaults.rs"));
    }
    pub(super) const fn delivery_queue_min_values() -> usize {
        declared::DELIVERY_QUEUE_MIN_VALUES
    }
    pub(super) const fn delivery_queue_publish_margin() -> usize {
        declared::DELIVERY_QUEUE_PUBLISH_MARGIN
    }
    pub(super) fn publishing_interval_ms() -> u64 {
        declared::PUBLISHING_INTERVAL_MS
    }
    pub(super) fn subscription_lifetime_s() -> u64 {
        declared::SUBSCRIPTION_LIFETIME_S
    }
    pub(super) fn reconnect_initial_ms() -> u64 {
        declared::RECONNECT_INITIAL_MS
    }
    pub(super) fn reconnect_max_ms() -> u64 {
        declared::RECONNECT_MAX_MS
    }
    pub(super) fn reconnect_jitter_percent() -> u8 {
        declared::RECONNECT_JITTER_PERCENT
    }
    pub(super) fn gap_heartbeat_s() -> u64 {
        declared::GAP_HEARTBEAT_S
    }
    /// Each connect attempt, and creating a subscription: on a network that
    /// drops packets silently, an attempt that gets no answer is given up
    /// after this, and a session that does not answer is replaced (ADR
    /// 0008, "As built (M2 step 13)").
    pub(super) fn connect_timeout_ms() -> u64 {
        declared::CONNECT_TIMEOUT_MS
    }
    /// The delivery queue's memory cap, all channels of a device together.
    pub(super) fn delivery_queue_max_mib() -> u64 {
        declared::DELIVERY_QUEUE_MAX_MIB
    }
    pub(super) fn session_close_ms() -> u64 {
        declared::SESSION_CLOSE_MS
    }

    pub(super) fn session_timeout_ms() -> u64 {
        declared::SESSION_TIMEOUT_MS
    }
    pub(super) fn subscription_close_timeout_ms() -> u64 {
        declared::SUBSCRIPTION_CLOSE_TIMEOUT_MS
    }
    /// A connected session heard nothing from for this long is dead (ADR
    /// 0013).
    pub(super) fn dead_session_ms() -> u64 {
        declared::DEAD_SESSION_MS
    }
    pub(super) fn browse_root() -> String {
        declared::ROOT.to_owned()
    }
    pub(super) fn browse_max_depth() -> u32 {
        declared::DEPTH
    }
    pub(super) fn browse_max_nodes() -> u32 {
        declared::NODES
    }
}

// --- Validation ---

impl OpcUaSection {
    /// Checks every rule and returns the typed configuration, or the first
    /// problem found, with the device and channel it is in.
    pub fn validate(self) -> Result<OpcUaConfig, ConfigError> {
        let mut seen = HashSet::new();
        let mut devices = Vec::with_capacity(self.device.len());
        for raw in self.device {
            let id = raw.id.clone();
            let at = |problem| ConfigError {
                device: id.clone(),
                channel: None,
                problem,
            };
            if !seen.insert(raw.id.clone()) {
                return Err(at(Problem::DuplicateDevice));
            }
            let device = raw.validate()?;
            // Each device has its own client certificate, so a key that
            // leaks impersonates one client to one server (ADR 0008).
            let other = device.security.pki_dir().and_then(|dir| {
                devices
                    .iter()
                    .find(|d: &&OpcUaDevice| d.security.pki_dir() == Some(dir))
            });
            if let Some(other) = other {
                return Err(at(Problem::SharedPkiDir {
                    other: other.id.to_string(),
                }));
            }
            devices.push(device);
        }
        Ok(OpcUaConfig { devices })
    }
}

impl RawDevice {
    fn validate(self) -> Result<OpcUaDevice, ConfigError> {
        let device = self.id.clone();
        let at = |problem| ConfigError {
            device: device.clone(),
            channel: None,
            problem,
        };

        self.certificate_subject
            .validate()
            .map_err(|reason| at(Problem::CertificateSubject { reason }))?;
        self.read_limits
            .validate()
            .map_err(|reason| at(Problem::ReadLimits { reason }))?;
        self.sdk
            .unwrap_or_else(super::SdkLimits::legacy_019)
            .validate()
            .map_err(|reason| at(Problem::SdkLimits { reason }))?;
        let id = DeviceId::new(self.id.as_str()).map_err(|_| at(Problem::EmptyDeviceId))?;
        let endpoint = EndpointUrl::parse(&self.endpoint).map_err(at)?;
        let security = validate_security(self.security, self.pki_dir).map_err(at)?;
        let identity = validate_identity(self.identity, &security).map_err(at)?;
        let publishing_interval =
            millis(self.publishing_interval_ms, "publishing_interval_ms").map_err(at)?;
        let subscription_lifetime_count = lifetime_count(
            self.subscription_lifetime_s,
            publishing_interval,
            self.read_limits.subscription_keep_alive_count.get(),
        )
        .map_err(at)?;
        let reconnect = Reconnect {
            initial: millis(self.reconnect.initial_ms, "reconnect.initial_ms").map_err(at)?,
            max: millis(self.reconnect.max_ms, "reconnect.max_ms").map_err(at)?,
            jitter: Jitter::percent(self.reconnect.jitter_percent).ok_or(at(
                Problem::JitterAbove100 {
                    percent: self.reconnect.jitter_percent,
                },
            ))?,
        };
        if reconnect.max < reconnect.initial {
            return Err(at(Problem::ReconnectMaxBelowInitial));
        }
        let timeouts = Timeouts {
            connect: millis(self.timeouts.connect_ms, "timeouts.connect_ms").map_err(at)?,
            session: millis(self.timeouts.session_ms, "timeouts.session_ms").map_err(at)?,
            close: millis(self.timeouts.close_ms, "timeouts.close_ms").map_err(at)?,
            session_close: session_close(self.timeouts.session_close_ms).map_err(at)?,
            dead_session: dead_session(
                self.timeouts.dead_session_ms,
                u64::from(self.read_limits.minimum_dead_session_ms.get()),
            )
            .map_err(at)?,
        };
        self.read_limits
            .probe_interval(timeouts.dead_session)
            .map_err(|reason| at(Problem::ReadLimits { reason }))?;
        if self.gap_heartbeat_s == 0 {
            return Err(at(Problem::Zero {
                field: "gap_heartbeat_s",
            }));
        }
        let browse = Browse {
            root: node(&self.browse.root, "browse.root").map_err(at)?,
            max_depth: non_zero(self.browse.max_depth, "browse.max_depth").map_err(at)?,
            max_nodes: non_zero(self.browse.max_nodes, "browse.max_nodes").map_err(at)?,
        };

        let mut nodes = HashSet::new();
        let mut channels = Vec::with_capacity(self.channel.len());
        for raw in self.channel {
            let in_channel = |problem| ConfigError {
                device: device.clone(),
                channel: Some(raw.node.clone()),
                problem,
            };
            let channel = raw
                .validate(
                    publishing_interval,
                    timeouts.dead_session,
                    self.read_limits.channel_queue_cap,
                )
                .map_err(in_channel)?;
            if !nodes.insert(channel.node.clone()) {
                return Err(in_channel(Problem::DuplicateChannel {
                    node: channel.node.to_string(),
                }));
            }
            channels.push(channel);
        }
        let delivery_queue_policy = DeliveryQueuePolicy::new(
            NonZeroUsize::new(self.delivery_queue_min_values).ok_or(at(Problem::Zero {
                field: "delivery_queue_min_values",
            }))?,
            NonZeroUsize::new(self.delivery_queue_publish_margin).ok_or(at(Problem::Zero {
                field: "delivery_queue_publish_margin",
            }))?,
        );
        let delivery_queue_size = delivery_queue_size(
            self.delivery_queue_size,
            publishing_interval,
            &channels,
            delivery_queue_policy,
        )
        .map_err(at)?;
        let delivery_queue_max_bytes = usize::try_from(self.delivery_queue_max_mib)
            .ok()
            .and_then(|mib| mib.checked_mul(1024 * 1024))
            .and_then(NonZeroUsize::new)
            .ok_or(at(Problem::Zero {
                field: "delivery_queue_max_mib",
            }))?;

        Ok(OpcUaDevice {
            id,
            endpoint,
            security,
            identity,
            certificate_subject: self.certificate_subject,
            publishing_interval,
            subscription_lifetime_count,
            reconnect,
            timeouts,
            gap_heartbeat: Duration::from_secs(self.gap_heartbeat_s),
            delivery_queue_size,
            delivery_queue_policy,
            delivery_queue_max_bytes,
            browse,
            history: self.history,
            read_limits: self.read_limits,
            sdk: self.sdk,
            channels,
        })
    }
}

/// About how many values one publish can bring: per monitored item, given
/// as its sampling interval and queue size, how many times it is sampled in
/// a publishing interval, but no more than the server keeps for it. A
/// sampling interval of 0 (the server's fastest) counts as once per
/// millisecond. At least 1.
pub fn values_per_publish(
    publishing_interval: Duration,
    items: impl IntoIterator<Item = (Duration, u32)>,
) -> usize {
    let publishing = publishing_interval.as_millis().max(1);
    let total: u128 = items
        .into_iter()
        .map(|(sampling, queue_size)| {
            let sampling = sampling.as_millis().max(1);
            publishing
                .div_ceil(sampling)
                .min(u128::from(queue_size.max(1)))
        })
        .sum();
    usize::try_from(total).unwrap_or(usize::MAX).max(1)
}

/// Compatibility helper using the declared default policy. Runtime device
/// consumers use their captured [`DeliveryQueuePolicy::minimum`] instead.
pub fn delivery_queue_minimum(per_publish: usize) -> NonZeroUsize {
    DeliveryQueuePolicy::default().minimum(per_publish)
}

/// The configured delivery queue size, refused below the minimum for the
/// configured rates; or, if none is set, sized from the server.
fn delivery_queue_size(
    configured: Option<u32>,
    publishing_interval: Duration,
    channels: &[OpcUaChannel],
    policy: DeliveryQueuePolicy,
) -> Result<DeliveryQueueSize, Problem> {
    let Some(size) = configured else {
        return Ok(DeliveryQueueSize::FromServer);
    };
    let per_publish = values_per_publish(publishing_interval, configured_items(channels));
    let minimum = policy.minimum(per_publish);
    match NonZeroUsize::new(usize::try_from(size).unwrap_or(usize::MAX)) {
        Some(size) if size >= minimum => Ok(DeliveryQueueSize::Configured(size)),
        _ => Err(Problem::DeliveryQueueTooSmall {
            size,
            per_publish,
            minimum: minimum.get(),
        }),
    }
}

/// Each channel's configured sampling interval and queue size.
fn configured_items(channels: &[OpcUaChannel]) -> impl Iterator<Item = (Duration, u32)> + '_ {
    channels
        .iter()
        .map(|c| (c.sampling_interval, c.queue_size.get()))
}

impl OpcUaDevice {
    /// About how many values one publish can bring, from the channels'
    /// configured sampling intervals and queue sizes and the publishing
    /// interval.
    pub fn values_per_publish(&self) -> usize {
        values_per_publish(self.publishing_interval, configured_items(&self.channels))
    }

    /// The delivery queue's size until the server's revised rates are
    /// known: the configured size, or the minimum for the configured rates.
    pub fn initial_delivery_queue_size(&self) -> NonZeroUsize {
        match self.delivery_queue_size {
            DeliveryQueueSize::Configured(size) => size,
            DeliveryQueueSize::FromServer => self
                .delivery_queue_policy
                .minimum(self.values_per_publish()),
        }
    }
}

impl RawChannel {
    fn validate(
        &self,
        publishing_interval: Duration,
        dead_session: Duration,
        queue_cap: NonZeroU32,
    ) -> Result<OpcUaChannel, Problem> {
        let node = node(&self.node, "node")?;
        // 0 asks for every change, at the server's fastest (OPC UA Part 4,
        // 5.12.1.2): sampling at a value's own update rate misses changes
        // now and then (ADR 0013, step 2).
        let sampling_interval = self
            .sampling_interval_ms
            .map_or(publishing_interval, Duration::from_millis);
        let (queue_size, queue_size_origin) = match self.queue_size {
            Some(n) => (non_zero(n, "queue_size")?, QueueSizeOrigin::Configured),
            None => (
                queue_size_for_limit(dead_session, sampling_interval, queue_cap),
                QueueSizeOrigin::DeadSession,
            ),
        };
        Ok(OpcUaChannel {
            address: ChannelAddress::new(node.to_string())
                .map_err(|_| Problem::EmptySetting { field: "node" })?,
            node,
            encoding: PayloadEncoding::from_name(&self.encoding).ok_or_else(|| {
                Problem::UnknownEncoding {
                    encoding: self.encoding.clone(),
                }
            })?,
            sampling_interval,
            queue_size,
            queue_size_origin,
        })
    }
}

fn validate_security(raw: RawSecurity, pki_dir: Option<PathBuf>) -> Result<Security, Problem> {
    match raw.mode {
        Mode::None => {
            if raw.policy.is_some() {
                return Err(Problem::PolicyWithNone);
            }
            if pki_dir.is_some() {
                return Err(Problem::PkiDirWithNone);
            }
            match raw.acknowledge_insecure {
                Some(true) => Ok(Security::None(InsecureAcknowledged(()))),
                _ => Err(Problem::InsecureNotAcknowledged),
            }
        }
        Mode::Sign | Mode::SignAndEncrypt => {
            if raw.acknowledge_insecure.is_some() {
                return Err(Problem::AcknowledgeWithSecureMode);
            }
            let policy = match raw.policy {
                None => PolicyChoice::Strongest,
                Some(name) => PolicyChoice::Only(Policy::parse(&name)?),
            };
            let pki_dir = pki_dir.ok_or(Problem::PkiDirRequired)?;
            if pki_dir.as_os_str().is_empty() {
                return Err(Problem::EmptySetting { field: "pki_dir" });
            }
            Ok(match raw.mode {
                Mode::Sign => Security::Sign { policy, pki_dir },
                _ => Security::SignAndEncrypt { policy, pki_dir },
            })
        }
    }
}

fn validate_identity(raw: RawIdentity, security: &Security) -> Result<Identity, Problem> {
    let not_empty = |path: &PathBuf, field| {
        if path.as_os_str().is_empty() {
            Err(Problem::EmptySetting { field })
        } else {
            Ok(())
        }
    };
    match raw {
        RawIdentity::Anonymous {} => Ok(Identity::Anonymous),
        RawIdentity::Username {
            user,
            password_file,
            password_env,
        } => {
            if matches!(security, Security::None(_)) {
                return Err(Problem::PasswordWithoutSecurity);
            }
            if user.is_empty() {
                return Err(Problem::EmptySetting {
                    field: "identity.user",
                });
            }
            let password = match (password_file, password_env) {
                (Some(file), None) => {
                    not_empty(&file, "identity.password_file")?;
                    PasswordSource::File(file)
                }
                (None, Some(var)) => {
                    if var.is_empty() {
                        return Err(Problem::EmptySetting {
                            field: "identity.password_env",
                        });
                    }
                    PasswordSource::Env(var)
                }
                _ => return Err(Problem::PasswordSource),
            };
            Ok(Identity::UserName { user, password })
        }
        RawIdentity::X509 { cert, key } => {
            not_empty(&cert, "identity.cert")?;
            not_empty(&key, "identity.key")?;
            Ok(Identity::X509 { cert, key })
        }
    }
}

fn node(text: &str, field: &'static str) -> Result<NodeAddress, Problem> {
    text.parse()
        .map_err(|source| Problem::InvalidNode { field, source })
}

fn millis(ms: u64, field: &'static str) -> Result<Duration, Problem> {
    if ms == 0 {
        return Err(Problem::Zero { field });
    }
    Ok(Duration::from_millis(ms))
}

fn session_close(ms: u64) -> Result<Duration, Problem> {
    if !(100..=30_000).contains(&ms) {
        return Err(Problem::SessionCloseRange { ms });
    }
    Ok(Duration::from_millis(ms))
}

fn dead_session(ms: u64, minimum: u64) -> Result<Duration, Problem> {
    if ms < minimum {
        return Err(if minimum == MIN_DEAD_SESSION_MS {
            Problem::DeadSessionTooShort { ms }
        } else {
            Problem::ReadLimits {
                reason: format!("timeouts.dead_session_ms must be at least {minimum} ms"),
            }
        });
    }
    Ok(Duration::from_millis(ms))
}

/// The subscription lifetime in publishing intervals, rounded up, and at
/// least the protocol minimum for the captured keepalive count.
fn lifetime_count(
    seconds: u64,
    publishing_interval: Duration,
    keep_alive: u32,
) -> Result<u32, Problem> {
    if seconds == 0 {
        return Err(Problem::Zero {
            field: "subscription_lifetime_s",
        });
    }
    let lifetime_ms = u128::from(seconds) * 1_000;
    let count = lifetime_ms.div_ceil(publishing_interval.as_millis().max(1));
    u32::try_from(count)
        .map(|count| count.max(LIFETIME_KEEP_ALIVE_RATIO * keep_alive))
        .map_err(|_| Problem::SubscriptionLifetimeTooLong { seconds })
}

fn non_zero(n: u32, field: &'static str) -> Result<NonZeroU32, Problem> {
    NonZeroU32::new(n).ok_or(Problem::Zero { field })
}

// --- Builder, for tests and tools ---

/// Builds one validated device in code, through the same rules as the file.
///
/// Starts from security `None` (acknowledged), anonymous, and the defaults.
#[derive(Debug, Clone)]
pub struct OpcUaDeviceBuilder {
    raw: RawDevice,
}

impl OpcUaDevice {
    /// Captured SDK behavior; absent historical policy never follows new defaults.
    pub fn sdk_policy(&self) -> super::SdkLimits {
        self.sdk.unwrap_or_else(super::SdkLimits::legacy_019)
    }
    /// A builder for a device with this id and endpoint.
    pub fn builder(id: impl Into<String>, endpoint: impl Into<String>) -> OpcUaDeviceBuilder {
        OpcUaDeviceBuilder {
            raw: RawDevice {
                id: id.into(),
                endpoint: endpoint.into(),
                security: RawSecurity {
                    mode: Mode::None,
                    policy: None,
                    acknowledge_insecure: Some(true),
                },
                identity: RawIdentity::default(),
                certificate_subject: super::CertificateSubject::default(),
                pki_dir: None,
                publishing_interval_ms: defaults::publishing_interval_ms(),
                subscription_lifetime_s: defaults::subscription_lifetime_s(),
                reconnect: RawReconnect::default(),
                timeouts: RawTimeouts::default(),
                gap_heartbeat_s: defaults::gap_heartbeat_s(),
                delivery_queue_size: None,
                delivery_queue_max_mib: defaults::delivery_queue_max_mib(),
                delivery_queue_min_values: defaults::delivery_queue_min_values(),
                delivery_queue_publish_margin: defaults::delivery_queue_publish_margin(),
                browse: RawBrowse::default(),
                history: super::HistoryReadPolicy::default(),
                read_limits: super::ReadLimits::default(),
                sdk: None,
                channel: Vec::new(),
            },
        }
    }
}

impl OpcUaDeviceBuilder {
    pub(super) fn read_channel(
        mut self,
        node: impl Into<String>,
        encoding: PayloadEncoding,
        settings: super::SourceReadSettings,
    ) -> Self {
        self.raw.channel.push(RawChannel {
            node: node.into(),
            encoding: encoding.name().to_owned(),
            sampling_interval_ms: settings.sampling_interval_ms,
            queue_size: settings.queue_size,
        });
        self
    }
    /// Secures the channel with signing, or signing and encryption, with
    /// exactly `policy`.
    pub fn secured(self, encrypt: bool, policy: Policy, pki_dir: impl Into<PathBuf>) -> Self {
        self.secured_with(encrypt, Some(policy), pki_dir)
    }

    /// Secures the channel with signing, or signing and encryption, with
    /// the strongest policy the server offers.
    pub fn secured_strongest(self, encrypt: bool, pki_dir: impl Into<PathBuf>) -> Self {
        self.secured_with(encrypt, None, pki_dir)
    }

    fn secured_with(
        mut self,
        encrypt: bool,
        policy: Option<Policy>,
        pki_dir: impl Into<PathBuf>,
    ) -> Self {
        self.raw.security = RawSecurity {
            mode: if encrypt {
                Mode::SignAndEncrypt
            } else {
                Mode::Sign
            },
            policy: policy.map(|p| p.name().to_owned()),
            acknowledge_insecure: None,
        };
        self.raw.pki_dir = Some(pki_dir.into());
        self
    }

    /// Logs in with a user name; the password is read from `password_file`.
    pub fn user(mut self, user: impl Into<String>, password_file: impl Into<PathBuf>) -> Self {
        self.raw.identity = RawIdentity::Username {
            user: user.into(),
            password_file: Some(password_file.into()),
            password_env: None,
        };
        self
    }

    /// Logs in with a user name; the password is read from the environment
    /// variable `password_env`.
    pub fn user_from_env(
        mut self,
        user: impl Into<String>,
        password_env: impl Into<String>,
    ) -> Self {
        self.raw.identity = RawIdentity::Username {
            user: user.into(),
            password_file: None,
            password_env: Some(password_env.into()),
        };
        self
    }

    /// Logs in with an X.509 user certificate and its private key.
    pub fn x509_user(mut self, cert: impl Into<PathBuf>, key: impl Into<PathBuf>) -> Self {
        self.raw.identity = RawIdentity::X509 {
            cert: cert.into(),
            key: key.into(),
        };
        self
    }

    /// Sets the publishing interval.
    pub fn publishing_interval(mut self, interval: Duration) -> Self {
        self.raw.publishing_interval_ms = saturating_ms(interval);
        self
    }

    /// Sets the subscription lifetime, in whole seconds.
    pub fn subscription_lifetime_secs(mut self, secs: u64) -> Self {
        self.raw.subscription_lifetime_s = secs;
        self
    }

    /// Sets the reconnect backoff.
    pub fn reconnect(mut self, initial: Duration, max: Duration) -> Self {
        self.raw.reconnect = RawReconnect {
            initial_ms: saturating_ms(initial),
            max_ms: saturating_ms(max),
            jitter_percent: self.raw.reconnect.jitter_percent,
        };
        self
    }

    /// Sets the reconnect jitter, 0 to 100 percent of each delay.
    pub fn reconnect_jitter_percent(mut self, percent: u8) -> Self {
        self.raw.reconnect.jitter_percent = percent;
        self
    }

    /// Sets connect, session-setup and subscription-delete timeouts.
    /// Session closing has its own `session_close_timeout` budget.
    pub fn timeouts(mut self, connect: Duration, session: Duration, close: Duration) -> Self {
        self.raw.timeouts = RawTimeouts {
            connect_ms: saturating_ms(connect),
            session_ms: saturating_ms(session),
            close_ms: saturating_ms(close),
            ..self.raw.timeouts
        };
        self
    }

    /// Sets the whole session-close budget (100 ms to 30 s).
    pub fn session_close_timeout(mut self, after: Duration) -> Self {
        self.raw.timeouts.session_close_ms = saturating_ms(after);
        self
    }

    /// Sets how long a connected session may be silent before it is dead.
    pub fn dead_session(mut self, after: Duration) -> Self {
        self.raw.timeouts.dead_session_ms = saturating_ms(after);
        self
    }

    /// Sets how deep and how far browsing goes.
    pub fn browse_limits(mut self, max_depth: u32, max_nodes: u32) -> Self {
        self.raw.browse.max_depth = max_depth;
        self.raw.browse.max_nodes = max_nodes;
        self
    }

    /// Sets the discovery root; the existing device validator checks its address.
    pub fn browse_root(mut self, root: impl Into<String>) -> Self {
        self.raw.browse.root = root.into();
        self
    }
    /// Injects validated, captured history request limits without changing planner context.
    pub fn history_policy(mut self, policy: super::HistoryReadPolicy) -> Self {
        self.raw.history = policy;
        self
    }
    /// Subject requests affect explicit certificate creation, never automatic rotation.
    pub fn certificate_subject(mut self, subject: super::CertificateSubject) -> Self {
        self.raw.certificate_subject = subject;
        self
    }
    /// Set a complete explicit SDK policy, admitted by the normal device validator.
    pub fn sdk_limits(mut self, limits: super::SdkLimits) -> Self {
        self.raw.sdk = Some(limits);
        self
    }
    /// Capture read budgets; build applies the same validation as a file load.
    pub fn read_limits(mut self, limits: super::ReadLimits) -> Self {
        self.raw.read_limits = limits;
        self
    }

    /// Sets the delivery queue's memory cap, in MiB.
    pub fn delivery_queue_max_mib(mut self, mib: u64) -> Self {
        self.raw.delivery_queue_max_mib = mib;
        self
    }

    /// Sets how many values the delivery queue holds.
    pub fn delivery_queue_size(mut self, size: u32) -> Self {
        self.raw.delivery_queue_size = Some(size);
        self
    }

    /// Sets the automatic delivery count floor; validation rejects zero.
    pub fn delivery_queue_min_values(mut self, values: usize) -> Self {
        self.raw.delivery_queue_min_values = values;
        self
    }
    /// Sets positive publishes' worth of delivery buffering.
    pub fn delivery_queue_publish_margin(mut self, publishes: usize) -> Self {
        self.raw.delivery_queue_publish_margin = publishes;
        self
    }

    /// Sets the gap heartbeat, in whole seconds.
    pub fn gap_heartbeat_secs(mut self, secs: u64) -> Self {
        self.raw.gap_heartbeat_s = secs;
        self
    }

    /// Adds a channel with the default sampling interval and queue size.
    pub fn channel(mut self, node: impl Into<String>, encoding: PayloadEncoding) -> Self {
        self.raw.channel.push(RawChannel {
            node: node.into(),
            encoding: encoding.name().to_owned(),
            sampling_interval_ms: None,
            queue_size: None,
        });
        self
    }

    /// Adds a channel sampled every `sampling`, its server queue sized to
    /// the dead-session bound ([`queue_size_for`]).
    pub fn channel_every(
        mut self,
        node: impl Into<String>,
        encoding: PayloadEncoding,
        sampling: Duration,
    ) -> Self {
        self.raw.channel.push(RawChannel {
            node: node.into(),
            encoding: encoding.name().to_owned(),
            sampling_interval_ms: Some(saturating_ms(sampling)),
            queue_size: None,
        });
        self
    }

    /// Adds a channel sampled every `sampling` with a server queue of
    /// `queue_size` values.
    pub fn channel_sampled(
        mut self,
        node: impl Into<String>,
        encoding: PayloadEncoding,
        sampling: Duration,
        queue_size: u32,
    ) -> Self {
        self.raw.channel.push(RawChannel {
            node: node.into(),
            encoding: encoding.name().to_owned(),
            sampling_interval_ms: Some(saturating_ms(sampling)),
            queue_size: Some(queue_size),
        });
        self
    }

    /// Validates and returns the device.
    pub fn build(self) -> Result<OpcUaDevice, ConfigError> {
        self.raw.validate()
    }
}

fn saturating_ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}
