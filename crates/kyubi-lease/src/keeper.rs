//! A box's lease, kept: its settings as a configuration names them, checked at start (the
//! margin rule, the witness's place), and the loop that renews it. A write asks
//! [`Keeper::may_write`] for its fencing number just before it starts; no number, no write.
//!
//! A person still decides a hand-over: a box takes a lease another held only after
//! `kyubi standby take-over` left its take file, and then only once the witness gives it (the
//! old lease ran out by the witness's rules). A box takes a lease by itself only on a site
//! where no lease was ever held (`take_at_start`, the first primary).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::{Holder, Renewal, Timing, refuse_place};
use kyubi_lease_contract::{Lease, Witness};

/// `[lease]` in a write gateway's configuration.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct LeaseSettings {
    /// This box's name at the witness.
    pub me: String,
    /// The site's two boxes as the network names them (to refuse a witness on either).
    pub boxes: Vec<String>,
    /// This machine's own names (its host name is added).
    #[serde(default)]
    pub here: Vec<String>,
    /// How long a granted lease holds at the witness.
    pub ttl_ms: u64,
    /// How long before the lease runs out this box stops writing.
    pub margin_ms: u64,
    /// The witness's clock drift allowance.
    pub drift_ms: u64,
    /// Where `kyubi standby take-over` asks this box to take the lease.
    pub take_file: PathBuf,
    /// Take a lease no one ever held, at start (the first primary of a site).
    #[serde(default)]
    pub take_at_start: bool,
    /// A Kubernetes Lease as the witness (when the boxes run in a cluster).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kubernetes: Option<KubernetesSettings>,
    /// Kyubi's broker on a third machine as the witness (the default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broker: Option<BrokerSettings>,
}

/// `[lease.broker]`: Kyubi's broker, reached through its pinned witness package.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct BrokerSettings {
    /// The witness package's executable (`kyubi-broker-witness`), absolute.
    pub package: PathBuf,
    /// Its SHA-256 (lower-case hex), checked before every start.
    pub sha256: String,
    /// The largest frame on the package's pipes.
    pub frame_bytes: usize,
    /// The broker's host and port.
    pub host: String,
    /// Its port (8883 with TLS).
    pub port: u16,
    /// The lease's name at the broker.
    pub lease: String,
    /// A credential reference for this box's password (its user name is `me`).
    pub password: String,
    /// The broker's CA, PEM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_file: Option<PathBuf>,
    /// How long one call may take.
    pub call_ms: u64,
    /// The largest packet read.
    pub max_packet_bytes: usize,
    /// Plain TCP (a test's broker only).
    #[serde(default)]
    pub plaintext_fixture: bool,
}

/// `[lease.kubernetes]`.
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct KubernetesSettings {
    /// The API server, `https://host:port`.
    pub server: String,
    /// The Lease object's namespace and name.
    pub namespace: String,
    /// The Lease object's name.
    pub name: String,
    /// A credential reference for the service account's token (`env:NAME`, `file:PATH`).
    pub token: String,
    /// The API server's CA (PEM), when not a public one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_file: Option<PathBuf>,
    /// How long one call may take.
    pub call_ms: u64,
    /// The largest answer read.
    pub answer_bytes: usize,
    /// Allow `http://` (a test's fake API server only).
    #[serde(default)]
    pub plaintext_fixture: bool,
}

/// The kept lease of one box.
pub struct Keeper {
    holder: Mutex<Holder>,
    witness: Arc<dyn Witness>,
    take_file: PathBuf,
    take_at_start: bool,
    /// What the last turn did, for status and logs.
    last: Mutex<Option<Renewal>>,
}

impl std::fmt::Debug for Keeper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keeper")
            .field("witness", &self.witness.place())
            .finish_non_exhaustive()
    }
}

impl LeaseSettings {
    /// The timing these settings give for writes up to `longest_write`.
    ///
    /// # Errors
    /// The margin rule, in words.
    pub fn timing(&self, longest_write: Duration) -> Result<Timing, String> {
        Timing::new(
            Duration::from_millis(self.ttl_ms),
            Duration::from_millis(self.margin_ms),
            Duration::from_millis(self.drift_ms),
            longest_write,
        )
    }

    /// The witness these settings name; `resolve` gives a credential reference's value.
    ///
    /// # Errors
    /// None or more than one witness, a refused setting, or a credential that cannot be had.
    pub fn witness(
        &self,
        resolve: &dyn Fn(&str) -> Result<String, String>,
    ) -> Result<Arc<dyn Witness>, String> {
        match (&self.kubernetes, &self.broker) {
            (Some(_), Some(_)) => Err(
                "[lease] names two witnesses: keep [lease.broker] or [lease.kubernetes]".to_owned(),
            ),
            (None, Some(b)) => {
                let ca_pem = match &b.ca_file {
                    Some(path) => Some(
                        std::fs::read_to_string(path)
                            .map_err(|e| format!("the broker's CA {}: {e}", path.display()))?,
                    ),
                    None => None,
                };
                let frame_bytes = std::num::NonZeroUsize::new(b.frame_bytes)
                    .ok_or("[lease.broker] frame_bytes must be above 0")?;
                let witness = crate::package::PackageWitness::new(crate::package::PackageSettings {
                    executable: b.package.clone(),
                    sha256: b.sha256.clone(),
                    place: format!("{}:{}", b.host, b.port),
                    holder: self.me.clone(),
                    settings: serde_json::json!({
                        "host": b.host,
                        "port": b.port,
                        "lease": b.lease,
                        "ca_pem": ca_pem,
                        "call_ms": b.call_ms,
                        "max_packet_bytes": b.max_packet_bytes,
                        "plaintext_fixture": b.plaintext_fixture,
                        "frame_bytes": b.frame_bytes,
                    }),
                    secret: resolve(&b.password)?,
                    // The package bounds its own call to the broker by call_ms; the gateway
                    // bounds the whole exchange, the package's start included, by twice that.
                    call: Duration::from_millis(b.call_ms.saturating_mul(2)),
                    frame_bytes,
                })
                .map_err(|e| e.to_string())?;
                Ok(Arc::new(witness))
            }
            (Some(k), None) => {
                let ca_pem = match &k.ca_file {
                    Some(path) => Some(
                        std::fs::read(path)
                            .map_err(|e| format!("the API server's CA {}: {e}", path.display()))?,
                    ),
                    None => None,
                };
                let witness = crate::k8s::K8sLease::new(crate::k8s::Settings {
                    server: k.server.clone(),
                    namespace: k.namespace.clone(),
                    name: k.name.clone(),
                    token: resolve(&k.token)?,
                    ca_pem,
                    drift: Duration::from_millis(self.drift_ms),
                    call: Duration::from_millis(k.call_ms),
                    answer_bytes: k.answer_bytes,
                    plaintext_fixture: k.plaintext_fixture,
                })
                .map_err(|e| e.to_string())?;
                Ok(Arc::new(witness))
            }
            (None, None) => Err(
                "[lease] names no witness: add [lease.broker] (Kyubi's broker on a third machine) or [lease.kubernetes]".to_owned(),
            ),
        }
    }

    /// The keeper, checked: the margin rule for writes up to `longest_write`, and the witness
    /// on a third machine.
    ///
    /// # Errors
    /// Why this box must not start writing with these settings.
    pub fn keeper(
        &self,
        witness: Arc<dyn Witness>,
        longest_write: Duration,
    ) -> Result<Keeper, String> {
        let timing = self.timing(longest_write)?;
        if self.me.trim().is_empty() || self.boxes.len() != 2 {
            return Err("[lease] needs this box's name and the site's two boxes".to_owned());
        }
        let mut here: Vec<String> = self.here.clone();
        if let Ok(name) = std::fs::read_to_string("/etc/hostname") {
            here.push(name.trim().to_owned());
        }
        let boxes: Vec<&str> = self.boxes.iter().map(String::as_str).collect();
        let here: Vec<&str> = here
            .iter()
            .map(String::as_str)
            .filter(|h| !h.is_empty())
            .collect();
        refuse_place(&witness.place(), &boxes, &here)?;
        Ok(Keeper {
            holder: Mutex::new(Holder::new(self.me.clone(), timing)),
            witness,
            take_file: self.take_file.clone(),
            take_at_start: self.take_at_start,
            last: Mutex::new(None),
        })
    }
}

impl Keeper {
    /// One renewal (or take): what it did.
    pub async fn turn(&self) -> Renewal {
        let take = self.take_file.exists() || (self.take_at_start && self.never_held().await);
        // No lock is held across the call: writes go on reading the last grant meanwhile.
        let mut holder = match self.holder.lock() {
            Ok(holder) => holder.clone(),
            Err(_) => return Renewal::Idle,
        };
        let asked = holder.held.is_some();
        let renewal = holder
            .renew(self.witness.as_ref(), take, Instant::now())
            .await;
        if let Ok(mut held) = self.holder.lock() {
            // A floor set, or the tenure given up, while the witness was asked stands: the
            // answer is about a tenure this box no longer keeps.
            let (floor, given_up) = (held.floor, asked && held.held.is_none());
            *held = holder;
            held.set_floor(floor);
            if given_up {
                held.release();
            }
        }
        if let Ok(mut last) = self.last.lock() {
            if last.as_ref() != Some(&renewal) {
                kyubi_fs::say!("lease: {}", said(&renewal));
            }
            *last = Some(renewal.clone());
        }
        renewal
    }

    async fn never_held(&self) -> bool {
        matches!(self.witness.read().await, Ok(None))
    }

    /// The fencing number a write starting now carries; `None`: this box must not write.
    pub fn may_write(&self) -> Option<u64> {
        self.holder.lock().ok()?.may_write(Instant::now())
    }

    /// The highest generation this box's write log sealed (and its standby copy's): a new
    /// tenure the witness gives is above it, or it is refused.
    pub fn set_floor(&self, floor: u64) {
        if let Ok(mut holder) = self.holder.lock() {
            holder.set_floor(floor);
        }
    }

    /// The highest generation the witness has said to this box (its own grants and the leases
    /// it saw held by the other box).
    pub fn seen(&self) -> u64 {
        self.holder.lock().map_or(0, |h| h.seen())
    }

    /// Give the tenure held up here, with `floor` the highest generation either box's write log
    /// sealed (hole 31): this box writes no more under it, and renews it no more, so it runs out
    /// at the witness for the standby; a take asks the witness for a new tenure above `floor`.
    pub fn give_up(&self, floor: u64) {
        if let Ok(mut holder) = self.holder.lock() {
            holder.set_floor(floor);
            holder.release();
        }
    }

    /// Ask the witness now, not from the last renewal: the generation this box holds when the
    /// witness confirms it (a re-seed goes only then); `None` otherwise.
    pub async fn confirm(&self) -> Option<u64> {
        match self.turn().await {
            Renewal::Holds(generation) => self.may_write().filter(|g| *g == generation),
            _ => None,
        }
    }

    /// How often it renews.
    pub fn every(&self) -> Duration {
        self.holder
            .lock()
            .map_or(Duration::from_secs(1), |h| h.timing().renew_every())
    }

    /// Renew until `stopped` resolves; the tenure is then given up here (no more writes).
    pub async fn run(&self, stopped: impl std::future::Future<Output = ()>) {
        let mut stopped = std::pin::pin!(stopped);
        loop {
            self.turn().await;
            tokio::select! {
                () = &mut stopped => break,
                () = tokio::time::sleep(self.every()) => {}
            }
        }
        if let Ok(mut holder) = self.holder.lock() {
            holder.release();
        }
    }
}

fn said(renewal: &Renewal) -> String {
    match renewal {
        Renewal::Holds(g) => format!("this box holds the site (fencing number {g})"),
        Renewal::Standby(Lease { holder, generation }) if holder.is_empty() => format!(
            "no box holds the site (last fencing number {generation}); this box does not write"
        ),
        Renewal::Standby(Lease { holder, generation }) => {
            format!(
                "{holder} holds the site (fencing number {generation}); this box does not write"
            )
        }
        Renewal::NoAnswer(e) => format!("{e}; this box stops writing when its lease runs out"),
        Renewal::Idle => "standby; waiting for a hand-over".to_owned(),
    }
}
