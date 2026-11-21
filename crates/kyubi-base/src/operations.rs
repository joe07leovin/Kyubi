//! Status cache adapter and sampler. Dedicated thread: no filesystem work on ingest.
use anyhow::{Result, anyhow, ensure};
use kyubi_adapter_contract::operations::*;
use kyubi_core::{DeviceId, LogReplay, SeqId, TimestampMs};
use kyubi_wal::WalReader;
use serde_json::{Value, json};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering, mpsc},
    time::{Duration, Instant},
};
mod storage;
/// The status cache file, in the state folder.
pub const FILE: &str = "operations.json";
fn micros(d: Duration) -> u64 {
    u64::try_from(d.as_micros()).unwrap_or(u64::MAX)
}
fn state_word(state: LinkState) -> &'static str {
    match state {
        LinkState::Connecting => "connecting",
        LinkState::Up => "up",
        LinkState::Down => "down",
        LinkState::Closed => "closed",
        LinkState::Failed => "failed",
    }
}
fn phase_word(phase: Phase) -> &'static str {
    match phase {
        Phase::Running => "running",
        Phase::Stopped => "stopped",
        Phase::Failed => "failed",
    }
}
fn link_json(link: Option<LinkSample>) -> Value {
    link.map_or(
        Value::Null,
        |s| json!({"state":state_word(s.state),"at_ms":s.at.get()}),
    )
}
fn ref_parse(value: &str) -> Result<kyubi_core::RecordRef> {
    let (log, seq) = value
        .rsplit_once('#')
        .ok_or_else(|| anyhow!("invalid record reference"))?;
    Ok(kyubi_core::RecordRef {
        log: log.parse()?,
        seq: SeqId::new(seq.parse()?)?,
    })
}
fn decision_json(d: &Option<DecisionStatus>) -> Value {
    d.as_ref().map_or(Value::Null,|d|json!({"record":d.record.to_string(),"active":d.active.map(|h|h.to_string()),"candidate":d.candidate.to_string(),"outcome":format!("{:?}",d.outcome),"reason":d.reason,"imported":d.imported.as_ref().map(ToString::to_string)}))
}
fn outcome(s: &str) -> Result<kyubi_adapter_contract::runtime_config::ActivationOutcome> {
    use kyubi_adapter_contract::runtime_config::ActivationOutcome::*;
    Ok(match s {
        "Started" => Started,
        "Prepared" => Prepared,
        "Activated" => Activated,
        "Rejected" => Rejected,
        "Failed" => Failed,
        "Restored" => Restored,
        _ => return Err(anyhow!("invalid runtime outcome")),
    })
}
fn decision(v: &Value) -> Result<Option<DecisionStatus>> {
    if v.is_null() {
        return Ok(None);
    }
    Ok(Some(DecisionStatus {
        record: ref_parse(text(v, "record")?)?,
        active: if v["active"].is_null() {
            None
        } else {
            Some(text(v, "active")?.parse()?)
        },
        candidate: text(v, "candidate")?.parse()?,
        outcome: outcome(text(v, "outcome")?)?,
        reason: text(v, "reason")?.into(),
        imported: if v["imported"].is_null() {
            None
        } else {
            Some(ref_parse(text(v, "imported")?)?)
        },
    }))
}
fn bounded(path: &Path, maximum: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(maximum + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= maximum, "file exceeds byte bound");
    Ok(bytes)
}
fn rate_json(rate: Option<Rate>) -> Value {
    rate.map_or(
        Value::Null,
        |r| json!({"per_second":r.per_second,"window_us":micros(r.window)}),
    )
}
pub(crate) fn encode(s: &Snapshot) -> Value {
    json!({"version":s.version,"instance":s.instance.get(),"at_ms":s.at.get(),"phase":phase_word(s.phase),
    "sealed_values":s.sealed_values,"sealed_payload_bytes":s.sealed_payload_bytes,"sealed_gaps":s.sealed_gaps,
    "values_rate":rate_json(s.values_rate),"payload_rate":rate_json(s.payload_rate),
    "append_us":s.append.map(micros),"worst_append_us":s.worst_append.map(micros),"append_failures":s.append_failures,
    "storage":s.storage,"raw_head":s.raw_head.map(SeqId::get),"decision":decision_json(&s.decision),
    "sources":s.sources.iter().map(|d|json!({"diagnostic": d.diagnostic,"next_try_ms":d.next_try.map(TimestampMs::get),"device":d.device.as_str(),"peer_versions":d.peer_versions,"down_since_ms":d.down_since.map(TimestampMs::get),"sealed_through_ms":d.sealed_through.map(TimestampMs::get),"epoch":d.epoch.map(|e|e.get()),"link":link_json(d.link),"received_values":d.received_values,"payload_bytes":d.payload_bytes,"last_received_ms":d.last_received.map(TimestampMs::get)})).collect::<Vec<_>>(),
    "faces":s.faces.iter().map(|f|json!({"name":f.name,"peer_versions":f.peer_versions,"broker":f.broker,"link":link_json(f.link),"acknowledged":f.acknowledged.map(SeqId::get),"backlog_records":f.backlog_records,"puback_us":f.puback.map(micros),"puback_at_ms":f.puback_at.map(TimestampMs::get),"diagnostic":f.diagnostic,"state":f.state,"next_try_ms":f.next_try.map(TimestampMs::get),"sizes":f.sizes.map(sizes_json)})).collect::<Vec<_>>()})
}
fn sizes_json(s: kyubi_adapter_contract::operations::DeliverySizes) -> Value {
    json!({"batch_records":s.batch_records,"in_flight":s.in_flight,"latency_us":micros(s.latency),"records_per_second":s.records_per_second})
}
fn sizes(v: &Value) -> Result<Option<kyubi_adapter_contract::operations::DeliverySizes>> {
    if v.is_null() {
        return Ok(None);
    }
    let count = |k: &str| usize::try_from(number(v, k)?).map_err(anyhow::Error::from);
    Ok(Some(kyubi_adapter_contract::operations::DeliverySizes {
        batch_records: count("batch_records")?,
        in_flight: if v["in_flight"].is_null() {
            None
        } else {
            Some(count("in_flight")?)
        },
        latency: Duration::from_micros(number(v, "latency_us")?),
        records_per_second: number(v, "records_per_second")?,
    }))
}
fn number(v: &Value, k: &str) -> Result<u64> {
    v[k].as_u64()
        .ok_or_else(|| anyhow!("invalid status field {k}"))
}
fn opt_number(v: &Value, k: &str) -> Result<Option<u64>> {
    if v.get(k).is_none_or(Value::is_null) {
        Ok(None)
    } else {
        number(v, k).map(Some)
    }
}
fn opt_time(v: &Value, k: &str) -> Result<Option<TimestampMs>> {
    if v.get(k).is_none_or(Value::is_null) {
        Ok(None)
    } else {
        v[k].as_i64()
            .map(|n| Some(TimestampMs::new(n)))
            .ok_or_else(|| anyhow!("invalid status time {k}"))
    }
}
fn text<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    let s = v[k]
        .as_str()
        .ok_or_else(|| anyhow!("invalid status field {k}"))?;
    ensure!(
        s.len() <= 512 && !s.chars().any(char::is_control),
        "invalid status text"
    );
    Ok(s)
}
fn link(v: &Value) -> Result<Option<LinkSample>> {
    if v.is_null() {
        return Ok(None);
    }
    let state = match text(v, "state")? {
        "connecting" => LinkState::Connecting,
        "up" => LinkState::Up,
        "down" => LinkState::Down,
        "closed" => LinkState::Closed,
        "failed" => LinkState::Failed,
        _ => return Err(anyhow!("unknown link state")),
    };
    Ok(Some(LinkSample {
        state,
        at: TimestampMs::new(
            v["at_ms"]
                .as_i64()
                .ok_or_else(|| anyhow!("invalid link time"))?,
        ),
    }))
}
fn rate(v: &Value) -> Result<Option<Rate>> {
    if v.is_null() {
        return Ok(None);
    }
    let n = v["per_second"]
        .as_f64()
        .ok_or_else(|| anyhow!("invalid rate"))?;
    let window = number(v, "window_us")?;
    ensure!(
        n.is_finite() && n >= 0.0 && window > 0,
        "invalid rate/window"
    );
    Ok(Some(Rate {
        per_second: n,
        window: Duration::from_micros(window),
    }))
}
fn decode(v: &Value) -> Result<Snapshot> {
    ensure!(
        number(v, "version")? == 1,
        "unsupported operations snapshot version"
    );
    let sources = v["sources"]
        .as_array()
        .ok_or_else(|| anyhow!("missing sources"))?;
    let faces = v["faces"]
        .as_array()
        .ok_or_else(|| anyhow!("missing faces"))?;
    // Source admission belongs to the captured runtime policy. The byte-bounded
    // reader already bounds this array; do not impose a second fixed worker cap.
    // Face count is admitted by the same byte-bounded snapshot reader as sources.
    let phase = match text(v, "phase")? {
        "running" => Phase::Running,
        "stopped" => Phase::Stopped,
        "failed" => Phase::Failed,
        _ => return Err(anyhow!("invalid process phase")),
    };
    Ok(Snapshot {
        version: 1,
        storage: if v["storage"].is_null() {
            None
        } else {
            let storage: StorageObservation = serde_json::from_value(v["storage"].clone())?;
            if let Some(total) = storage.total_bytes {
                ensure!(
                    total > 0
                        && storage.free_bytes.is_none_or(|free| free <= total)
                        && storage
                            .available_bytes
                            .is_none_or(|available| available <= total),
                    "invalid storage byte counts"
                );
            }
            Some(storage)
        },
        decision: decision(&v["decision"])?,
        instance: SeqId::new(number(v, "instance")?)?,
        at: TimestampMs::new(
            v["at_ms"]
                .as_i64()
                .ok_or_else(|| anyhow!("missing capture time"))?,
        ),
        phase,
        sealed_values: number(v, "sealed_values")?,
        sealed_payload_bytes: number(v, "sealed_payload_bytes")?,
        sealed_gaps: number(v, "sealed_gaps")?,
        values_rate: rate(&v["values_rate"])?,
        payload_rate: rate(&v["payload_rate"])?,
        append: opt_number(v, "append_us")?.map(Duration::from_micros),
        worst_append: opt_number(v, "worst_append_us")?.map(Duration::from_micros),
        append_failures: number(v, "append_failures")?,
        raw_head: opt_number(v, "raw_head")?.map(SeqId::new).transpose()?,
        sources: sources
            .iter()
            .map(|d| {
                Ok(SourceStatus {
                    diagnostic: if d["diagnostic"].is_null() {
                        None
                    } else {
                        Some(text(d, "diagnostic")?.to_owned())
                    },
                    next_try: opt_time(d, "next_try_ms")?,
                    sealed_through: opt_time(d, "sealed_through_ms")?,
                    peer_versions: peers(d)?,
                    device: DeviceId::new(text(d, "device")?)?,
                    down_since: opt_time(d, "down_since_ms")?,
                    epoch: opt_number(d, "epoch")?.map(kyubi_core::RunId::new),
                    link: link(&d["link"])?,
                    received_values: number(d, "received_values")?,
                    payload_bytes: number(d, "payload_bytes")?,
                    last_received: opt_time(d, "last_received_ms")?,
                })
            })
            .collect::<Result<_>>()?,
        faces: faces
            .iter()
            .map(|f| {
                let name = text(f, "name")?;
                ensure!(
                    !name.is_empty() && !name.chars().any(char::is_control),
                    "invalid destination"
                );
                Ok(FaceStatus {
                    peer_versions: peers(f)?,
                    name: name.into(),
                    broker: if f["broker"].is_null() {
                        None
                    } else {
                        Some(
                            f["broker"]
                                .as_str()
                                .ok_or_else(|| anyhow!("invalid destination address"))?
                                .to_owned(),
                        )
                    },
                    link: link(&f["link"])?,
                    acknowledged: opt_number(f, "acknowledged")?.map(SeqId::new).transpose()?,
                    backlog_records: opt_number(f, "backlog_records")?,
                    puback: opt_number(f, "puback_us")?.map(Duration::from_micros),
                    puback_at: opt_time(f, "puback_at_ms")?,
                    diagnostic: if f["diagnostic"].is_null() {
                        None
                    } else {
                        Some(text(f, "diagnostic")?.into())
                    },
                    state: if f["state"].is_null() {
                        None
                    } else {
                        Some(text(f, "state")?.into())
                    },
                    next_try: opt_time(f, "next_try_ms")?,
                    sizes: sizes(&f["sizes"])?,
                })
            })
            .collect::<Result<_>>()?,
    })
}
/// Only this cache path is read by the status adapter, with an enforced byte bound.
pub struct Backend {
    /// The state folder holding the cache.
    pub state: PathBuf,
    /// The most bytes it reads.
    pub max_bytes: usize,
}
impl StatusRead for Backend {
    fn snapshot(&self) -> std::result::Result<Snapshot, StatusError> {
        let path = self.state.join(FILE);
        let mut file = std::fs::File::open(path)
            .map_err(|e| StatusError::Unavailable(e.to_string()))?
            .take(self.max_bytes as u64 + 1);
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|e| StatusError::Unavailable(e.to_string()))?;
        if bytes.len() > self.max_bytes {
            return Err(StatusError::Invalid(format!(
                "status cache exceeds configured {} byte limit",
                self.max_bytes
            )));
        }
        let bytes = crate::at_rest::open_file(FILE, bytes)
            .map_err(|e| StatusError::Unavailable(e.to_string()))?;
        let value =
            serde_json::from_slice(&bytes).map_err(|e| StatusError::Invalid(e.to_string()))?;
        decode(&value).map_err(|e| StatusError::Invalid(e.to_string()))
    }
}

struct Inputs {
    state: PathBuf,
    reader: WalReader,
    counters: Arc<crate::run::Counters>,
    sources: crate::run_sources::States,
    metrics: Arc<crate::ops_metrics::Metrics>,
    instance: SeqId,
}
impl Inputs {
    fn capture(&self, phase: Phase) -> Snapshot {
        let load = |v: &std::sync::atomic::AtomicU64| v.load(Ordering::Relaxed);
        let c = &self.counters;
        let has_append = load(&c.append_count) > 0;
        let raw_head = self.reader.head().map(|h| h.id());
        let faces = self
            .metrics
            .faces()
            .into_iter()
            .map(|(name, sample)| {
                let acknowledged = sample.acknowledged;
                let diagnostic = sample.diagnostic.or_else(|| {
                    acknowledged
                        .is_none()
                        .then(|| "No destination-confirmed position observed".to_owned())
                });
                let backlog_records = if acknowledged.is_some() {
                    raw_head.and_then(|h| h.get().checked_sub(acknowledged.map_or(0, SeqId::get)))
                } else {
                    None
                };
                FaceStatus {
                    peer_versions: sample.peer_versions,
                    name,
                    broker: sample.broker,
                    link: sample.link,
                    acknowledged,
                    backlog_records,
                    puback: sample.puback,
                    puback_at: sample.puback_at,
                    diagnostic,
                    state: sample.state.map(str::to_owned),
                    next_try: sample.next_try,
                    sizes: sample.sizes,
                }
            })
            .collect();
        let sources = self
            .sources
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .map(|s| {
                let at = s.last_received.load(Ordering::Acquire);
                let metrics = s.metrics.snapshot();
                let retry = s.retry.lock().map(|v| v.clone()).unwrap_or_default();
                SourceStatus {
                    diagnostic: retry.0,
                    next_try: retry.1,
                    sealed_through: {
                        let at = s.sealed_through.load(Ordering::Acquire);
                        (at != i64::MIN).then(|| TimestampMs::new(at))
                    },
                    peer_versions: metrics.peer_versions,
                    device: s.id.clone(),
                    down_since: {
                        let at = s.down_since.load(Ordering::Acquire);
                        (at != i64::MIN).then(|| TimestampMs::new(at))
                    },
                    epoch: {
                        let value = s.epoch.load(Ordering::Acquire);
                        (value > 0).then(|| kyubi_core::RunId::new(value))
                    },
                    link: metrics.link,
                    received_values: load(&s.received),
                    payload_bytes: load(&s.payload_bytes),
                    last_received: (at != i64::MIN).then(|| TimestampMs::new(at)),
                }
            })
            .collect();
        Snapshot {
            version: 1,
            storage: None,
            instance: self.instance,
            at: self.metrics.now(),
            phase,
            sealed_values: load(&c.values),
            sealed_payload_bytes: load(&c.payload_bytes),
            sealed_gaps: load(&c.gaps),
            values_rate: None,
            payload_rate: None,
            append: has_append.then(|| Duration::from_micros(load(&c.last_append_us))),
            worst_append: has_append.then(|| Duration::from_micros(load(&c.worst_append_us))),
            append_failures: load(&c.append_failures),
            raw_head,
            sources,
            faces,
            decision: self.decision().ok().flatten(),
        }
    }
    fn decision(&self) -> Result<Option<DecisionStatus>> {
        let bytes = bounded(&self.state.join("runtime-status.json"), 8192)?;
        let value: Value = serde_json::from_slice(&bytes)?;
        let reference = ref_parse(text(&value, "rawRecord")?)?;
        ensure!(
            &reference.log == self.reader.log(),
            "foreign runtime record"
        );
        let after = reference
            .seq
            .get()
            .checked_sub(1)
            .filter(|n| *n > 0)
            .map(SeqId::new)
            .transpose()?;
        let rows = self
            .reader
            .rows_since_blocking(after, kyubi_core::Limit::new(1)?)?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        ensure!(row.id() == reference.seq, "runtime record unavailable");
        let Some(Ok(event)) =
            row.open::<kyubi_adapter_contract::runtime_config::RuntimeConfigChange>()
        else {
            return Err(anyhow!("not a runtime decision"));
        };
        let active = if matches!(
            event.outcome,
            kyubi_adapter_contract::runtime_config::ActivationOutcome::Started
                | kyubi_adapter_contract::runtime_config::ActivationOutcome::Activated
        ) {
            Some(event.to)
        } else {
            event.from
        };
        Ok(Some(DecisionStatus {
            record: reference,
            active,
            candidate: event.to,
            outcome: event.outcome,
            reason: event.reason.clone(),
            imported: event.imported.clone(),
        }))
    }
}
/// Dropping a failed run signals its sampler without waiting for slow cache I/O.
pub(crate) struct Monitor {
    done: Option<mpsc::SyncSender<Phase>>,
}
impl Monitor {
    pub fn start(
        state: PathBuf,
        reader: WalReader,
        counters: Arc<crate::run::Counters>,
        sources: crate::run_sources::States,
        metrics: Arc<crate::ops_metrics::Metrics>,
    ) -> Self {
        let instance = reader
            .head()
            .and_then(|h| h.id().next().ok())
            .unwrap_or(SeqId::FIRST);
        let inputs = Inputs {
            state,
            reader,
            counters,
            sources,
            metrics,
            instance,
        };
        let maximum = inputs.counters.runtime_policy().operations_max_bytes.get();
        Self::spawn(inputs, move |path, snapshot| {
            write_with_limit(path, snapshot, maximum)
        })
    }
    fn spawn(
        mut_inputs: Inputs,
        mut sink: impl FnMut(&Path, &Snapshot) -> Result<()> + Send + 'static,
    ) -> Self {
        let inputs = mut_inputs;
        let (tx, rx) = mpsc::sync_channel(1);
        let result = std::thread::Builder::new()
            .name("kyubi-status".into())
            .spawn(move || {
                let mut storage =
                    storage::Worker::start(inputs.reader.clone(), inputs.metrics.clock());
                let mut previous = None;
                let mut phase = Phase::Running;
                let mut warned = false;
                loop {
                    let mut snapshot = inputs.capture(phase);
                    snapshot.storage = storage.as_mut().and_then(storage::Worker::sample);
                    let now = Instant::now();
                    if let Some((then, values, bytes)) = previous {
                        let window = now.duration_since(then);
                        snapshot.values_rate =
                            Rate::between(values, snapshot.sealed_values, window);
                        snapshot.payload_rate =
                            Rate::between(bytes, snapshot.sealed_payload_bytes, window);
                    }
                    previous = Some((now, snapshot.sealed_values, snapshot.sealed_payload_bytes));
                    // Cache is expendable: atomic rename, no fsync on each heartbeat.
                    match sink(&inputs.state, &snapshot) {
                        Ok(()) => warned = false,
                        Err(e) => {
                            if !warned {
                                tracing::warn!("operations cache unavailable: {e:#}");
                            }
                            warned = true;
                        }
                    }
                    if phase != Phase::Running {
                        break;
                    }
                    match rx.recv_timeout(Duration::from_millis(
                        inputs
                            .counters
                            .runtime_policy()
                            .operations_interval_ms
                            .get(),
                    )) {
                        Ok(p) => phase = p,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(_) => phase = Phase::Failed,
                    }
                }
            });
        if let Err(e) = result {
            tracing::warn!("operations sampling unavailable: {e}");
            return Self { done: None };
        }
        Self { done: Some(tx) }
    }
    pub fn finish(&mut self) {
        if let Some(done) = self.done.take() {
            let _ = done.try_send(Phase::Stopped);
        }
    }
}
impl Drop for Monitor {
    fn drop(&mut self) {
        if let Some(done) = self.done.take() {
            let _ = done.try_send(Phase::Failed);
        }
    }
}

fn print_peers(owner: &str, versions: &[kyubi_adapter_contract::adapter_versions::PeerVersion]) {
    for peer in versions {
        println!(
            "  {owner} | {}: {} (cached peer evidence)",
            peer.label,
            peer.version.as_deref().unwrap_or("not announced")
        );
    }
}
/// Expose sampled versions through the same bounded status reader, not the WAL.
pub(crate) fn peer_versions(
    config: &Path,
    max_bytes: usize,
) -> Vec<(
    String,
    Vec<kyubi_adapter_contract::adapter_versions::PeerVersion>,
)> {
    let Ok(snapshot) = (Backend {
        state: crate::state::dir(config),
        max_bytes,
    })
    .snapshot() else {
        return Vec::new();
    };
    snapshot
        .sources
        .into_iter()
        .map(|source| (source.device.to_string(), source.peer_versions))
        .chain(
            snapshot
                .faces
                .into_iter()
                .map(|face| (face.name, face.peer_versions)),
        )
        .collect()
}

fn peers(value: &Value) -> Result<Vec<kyubi_adapter_contract::adapter_versions::PeerVersion>> {
    let peers: Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> = value
        .get("peer_versions")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()?
        .unwrap_or_default();
    for peer in &peers {
        peer.validate().map_err(anyhow::Error::msg)?;
    }
    Ok(peers)
}

#[cfg(test)]
fn write(state: &Path, snapshot: &Snapshot) -> Result<()> {
    write_with_limit(
        state,
        snapshot,
        crate::settings::bootstrap()
            .runtime
            .operations_max_bytes
            .get(),
    )
}
fn write_with_limit(state: &Path, snapshot: &Snapshot, maximum: usize) -> Result<()> {
    let bytes = serde_json::to_vec(&encode(snapshot))?;
    ensure!(bytes.len() <= maximum, "snapshot exceeds byte bound");
    // A read side at rest: encrypted when the site encrypts.
    let bytes = crate::at_rest::seal_file(FILE, &bytes)?;
    let tmp = state.join(format!("operations-{}.tmp", snapshot.instance.get()));
    std::fs::write(&tmp, bytes)?;
    kyubi_fs::rename(&tmp, &state.join(FILE))?;
    Ok(())
}
pub(crate) fn status(
    config: &Path,
    json_output: bool,
    registry: &crate::role::Registry,
    clock: &crate::engine_ports::Clock,
) -> Result<()> {
    let policy =
        crate::settings::existing(config)?.map_or_else(crate::settings::bootstrap, |s| s.policy);
    let snapshot = Backend {
        state: crate::state::dir(config),
        max_bytes: policy.runtime.operations_max_bytes.get(),
    }
    .snapshot()
    .map_err(|e| anyhow!(e))?;
    let freshness = snapshot.freshness(
        clock.now(),
        Duration::from_millis(policy.ui.freshness_ms.get()),
    );
    // Read from the store itself, so it is shown even while nothing runs.
    let aside =
        crate::run_kokonoe::positions(&crate::state::dir(config).join(crate::run_kokonoe::DIR))
            .set_aside_summaries()
            .map_err(|e| anyhow!("{e}"))?;
    // Roles that stopped are listed only when there are any, so a healthy status reads as before.
    let mut roles: Vec<(String, String)> = crate::role::stopped(&crate::state::dir(config))
        .into_iter()
        .collect();
    roles.extend(registry.failed().iter().map(|(role, reason)| {
        (
            format!("the {role} role"),
            format!("failed to start: {reason}"),
        )
    }));
    if json_output {
        let mut value = encode(&snapshot);
        if !roles.is_empty() {
            value["stoppedRoles"] = roles
                .iter()
                .map(|(name, reason)| serde_json::json!({"name": name, "reason": reason}))
                .collect::<Vec<_>>()
                .into();
        }
        value["freshness"] = format!("{freshness:?}").into();
        value["setAside"] = aside
            .iter()
            .map(|(name, s)| {
                serde_json::json!({"destination": name, "count": s.count,
                    "firstCause": s.first_cause, "stopped": s.stopped})
            })
            .collect::<Vec<_>>()
            .into();
        println!("{value}");
        return Ok(());
    }
    println!(
        "Kyubi status | last sampled {} | {freshness:?} | instance {}",
        phase_word(snapshot.phase),
        snapshot.instance.get()
    );
    println!(
        "Sealed: {} values | {} payload bytes | {} gaps | raw head {}",
        snapshot.sealed_values,
        snapshot.sealed_payload_bytes,
        snapshot.sealed_gaps,
        snapshot
            .raw_head
            .map_or_else(|| "unavailable".into(), |n| n.get().to_string())
    );
    println!(
        "Rate: {} values/s | {} payload bytes/s",
        snapshot.values_rate.map_or_else(
            || "unavailable".into(),
            |r| format!(
                "{:.1} ({:.1}s window)",
                r.per_second,
                r.window.as_secs_f64()
            )
        ),
        snapshot
            .payload_rate
            .map_or_else(|| "unavailable".into(), |r| format!("{:.1}", r.per_second))
    );
    println!(
        "Append+sync: {} | worst {} | failed attempts {}",
        duration(snapshot.append),
        duration(snapshot.worst_append),
        snapshot.append_failures
    );
    if let Some(d) = &snapshot.decision {
        println!("Runtime: {:?} | {} | {}", d.outcome, d.record, d.reason);
    }
    for s in &snapshot.sources {
        print_peers(&s.device.to_string(), &s.peer_versions);
        if let Some(cause) = &s.diagnostic {
            println!(
                "  {}: {}{}",
                s.device,
                cause,
                s.next_try.map_or_else(
                    || "; stopped".into(),
                    |at| format!("; next try {}", at.get())
                )
            );
        }
        if let Some(at) = s.sealed_through {
            println!("  {}: sealed through at {}", s.device, at.get());
        }
        println!(
            "  {}: {} | {} source-delivered values | {} payload bytes{}",
            s.device,
            s.link.map_or("unavailable", |l| state_word(l.state)),
            s.received_values,
            s.payload_bytes,
            s.down_since
                .map_or(String::new(), |at| format!(" | down since {}", at.get()))
        );
    }
    for f in &snapshot.faces {
        print_peers(&f.name, &f.peer_versions);
        println!(
            "  Kyubi Host {}: {} | backlog {} records | last PUBACK {}{}",
            f.name,
            f.link.map_or("unavailable", |l| state_word(l.state)),
            f.backlog_records
                .map_or_else(|| "unavailable".into(), |n| n.to_string()),
            duration(f.puback),
            f.diagnostic
                .as_ref()
                .map_or(String::new(), |s| format!(" | {s}"))
        );
        if let Some(s) = &f.sizes {
            println!(
                "  {}: batch {} records | in flight {} | latency {} | {} records/s",
                f.name,
                s.batch_records,
                s.in_flight
                    .map_or_else(|| "the package's own".into(), |n| n.to_string()),
                duration(Some(s.latency)),
                s.records_per_second
            );
        }
        if let Some(state) = &f.state {
            println!(
                "  {}: {state}{}",
                f.name,
                f.next_try
                    .map_or(String::new(), |at| format!(" | next try {}", at.get()))
            );
        }
    }
    for (name, summary) in &aside {
        println!(
            "  {name}: {} record(s) set aside, never accepted{}{}",
            summary.count,
            summary
                .first_cause
                .as_ref()
                .map_or(String::new(), |cause| format!(" | first cause: {cause}")),
            summary
                .stopped
                .as_ref()
                .map_or(String::new(), |reason| format!(
                    " | STOPPED, waiting for a person: {reason}"
                ))
        );
    }
    for (name, reason) in &roles {
        println!("Stopped: {name}: {reason}; collection continues");
    }
    if freshness != Freshness::Fresh {
        println!("Cached evidence only; current process/session health is unknown.");
    }
    Ok(())
}
fn duration(value: Option<Duration>) -> String {
    value.map_or_else(
        || "unavailable".into(),
        |d| format!("{:.3} ms", d.as_secs_f64() * 1000.0),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_reader_rejects_missing_future_schema_and_giant_cache() {
        let temp = tempfile::tempdir().unwrap();
        let backend = Backend {
            state: temp.path().into(),
            max_bytes: crate::settings::bootstrap()
                .runtime
                .operations_max_bytes
                .get(),
        };
        assert!(backend.snapshot().is_err());
        std::fs::write(temp.path().join(FILE), b"{\"version\":2}").unwrap();
        assert!(
            backend
                .snapshot()
                .unwrap_err()
                .to_string()
                .contains("version")
        );
        std::fs::write(temp.path().join(FILE), vec![b' '; backend.max_bytes + 1]).unwrap();
        assert!(
            backend
                .snapshot()
                .unwrap_err()
                .to_string()
                .contains(&format!("configured {} byte limit", backend.max_bytes))
        );
    }
    #[test]
    fn source_retry_cause_and_next_try_survive_the_status_cache() {
        let snapshot = Snapshot {
            storage: None,
            version: 1,
            instance: SeqId::FIRST,
            at: TimestampMs::new(10),
            phase: Phase::Running,
            sealed_values: 0,
            sealed_payload_bytes: 0,
            sealed_gaps: 0,
            values_rate: None,
            payload_rate: None,
            append: None,
            worst_append: None,
            append_failures: 0,
            raw_head: None,
            faces: vec![],
            decision: None,
            sources: vec![SourceStatus {
                diagnostic: Some("Source returned malformed data".into()),
                next_try: Some(TimestampMs::new(120)),
                sealed_through: None,
                peer_versions: vec![],
                down_since: Some(TimestampMs::new(10)),
                device: DeviceId::new("device").unwrap(),
                epoch: None,
                link: None,
                received_values: 0,
                payload_bytes: 0,
                last_received: None,
            }],
        };
        assert_eq!(decode(&encode(&snapshot)).unwrap(), snapshot);
        let mut legacy = encode(&snapshot);
        legacy["sources"][0]
            .as_object_mut()
            .unwrap()
            .remove("diagnostic");
        legacy["sources"][0]
            .as_object_mut()
            .unwrap()
            .remove("next_try_ms");
        let decoded = decode(&legacy).unwrap();
        assert!(decoded.sources[0].diagnostic.is_none());
        assert!(decoded.sources[0].next_try.is_none());
    }
    #[test]
    fn destination_state_cause_and_next_try_survive_the_status_cache() {
        use crate::ops_metrics::LinkMetrics;
        use kyubi_adapter_contract::operations::{DestinationState, PublishObserver};
        let metrics = LinkMetrics::new(crate::engine_ports::system_clock());
        metrics.state(&DestinationState::Down {
            cause: "far side is not answering".into(),
            next_try: std::time::Duration::from_secs(60),
        });
        let sample = metrics.snapshot();
        assert_eq!(sample.state, Some("down"));
        assert_eq!(
            sample.diagnostic.as_deref(),
            Some("far side is not answering")
        );
        let next = sample.next_try.unwrap().get() - crate::engine_ports::system_clock().now().get();
        assert!((55_000..=60_000).contains(&next), "{next}");
        let face = FaceStatus {
            peer_versions: vec![],
            name: "db".into(),
            broker: None,
            link: None,
            acknowledged: None,
            backlog_records: None,
            puback: None,
            puback_at: None,
            diagnostic: sample.diagnostic,
            state: sample.state.map(str::to_owned),
            next_try: sample.next_try,
            sizes: Some(kyubi_adapter_contract::operations::DeliverySizes {
                batch_records: 288,
                in_flight: Some(40),
                latency: std::time::Duration::from_micros(1500),
                records_per_second: 4000,
            }),
        };
        let snapshot = Snapshot {
            storage: None,
            version: 1,
            instance: SeqId::FIRST,
            at: TimestampMs::new(10),
            phase: Phase::Running,
            sealed_values: 0,
            sealed_payload_bytes: 0,
            sealed_gaps: 0,
            values_rate: None,
            payload_rate: None,
            append: None,
            worst_append: None,
            append_failures: 0,
            raw_head: None,
            faces: vec![face],
            decision: None,
            sources: vec![],
        };
        assert_eq!(decode(&encode(&snapshot)).unwrap(), snapshot);
        let mut legacy = encode(&snapshot);
        legacy["faces"][0].as_object_mut().unwrap().remove("state");
        legacy["faces"][0]
            .as_object_mut()
            .unwrap()
            .remove("next_try_ms");
        legacy["faces"][0].as_object_mut().unwrap().remove("sizes");
        let decoded = decode(&legacy).unwrap();
        assert!(decoded.faces[0].state.is_none() && decoded.faces[0].next_try.is_none());
        assert!(decoded.faces[0].sizes.is_none());
    }
    fn fixture() -> (
        tempfile::TempDir,
        kyubi_wal::WalWriter<kyubi_wal::Sealing>,
        Inputs,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let log = kyubi_core::LogId::raw(kyubi_core::EdgeId::new("test-edge").unwrap());
        let cfg = kyubi_wal::WalConfig::builder(
            dir.path().join("raw"),
            log,
            kyubi_wal::LogMode::Sealing,
            Arc::new(crate::log_view::NoAlarms),
        )
        .build()
        .unwrap();
        let writer = kyubi_wal::WalWriter::<kyubi_wal::Sealing>::open_blocking(cfg).unwrap();
        let inputs = Inputs {
            state: dir.path().into(),
            reader: writer.reader(),
            counters: Arc::default(),
            sources: Arc::default(),
            metrics: Arc::new(crate::ops_metrics::Metrics::new(
                crate::engine_ports::system_clock(),
            )),
            instance: SeqId::FIRST,
        };
        (dir, writer, inputs)
    }
    #[test]
    fn storage_cache_is_additive_and_refuses_invalid_measurements() {
        let (_dir, _writer, inputs) = fixture();
        let mut snapshot = inputs.capture(Phase::Running);
        let mut legacy = encode(&snapshot);
        legacy.as_object_mut().unwrap().remove("storage");
        assert!(decode(&legacy).unwrap().storage.is_none());
        snapshot.storage = Some(StorageObservation {
            at_ms: snapshot.at.get(),
            wal_segment_bytes: Some(12),
            total_bytes: Some(100),
            free_bytes: Some(60),
            available_bytes: Some(50),
            unavailable: None,
        });
        assert_eq!(decode(&encode(&snapshot)).unwrap(), snapshot);
        let mut invalid = encode(&snapshot);
        invalid["storage"]["free_bytes"] = json!(101);
        assert!(decode(&invalid).is_err());
        snapshot.storage.as_mut().unwrap().total_bytes = Some(0);
        assert!(decode(&encode(&snapshot)).is_err());
    }

    #[test]
    fn configured_source_counts_are_not_limited_by_a_second_fixed_decoder_cap() {
        let (_dir, _writer, inputs) = fixture();
        let mut value = encode(&inputs.capture(Phase::Running));
        value["sources"]=json!((0..257).map(|i|json!({"device":format!("source-{i}"),"epoch":null,"link":null,"down_since_ms":null,"received_values":0,"payload_bytes":0,"last_received_ms":null})).collect::<Vec<_>>());
        assert_eq!(decode(&value).unwrap().sources.len(), 257);
    }
    #[test]
    fn roundtrip_fresh_stale_clock_skew_and_unavailable_measurements() {
        let (_dir, _writer, inputs) = fixture();
        let mut s = inputs.capture(Phase::Running);
        s.at = TimestampMs::new(10_000);
        assert_eq!(decode(&encode(&s)).unwrap(), s);
        assert_eq!(
            s.freshness(
                TimestampMs::new(10_001),
                Duration::from_millis(crate::settings::bootstrap().ui.freshness_ms.get())
            ),
            Freshness::Fresh
        );
        assert_eq!(
            s.freshness(
                TimestampMs::new(16_000),
                Duration::from_millis(crate::settings::bootstrap().ui.freshness_ms.get())
            ),
            Freshness::Stale
        );
        assert_eq!(
            s.freshness(
                TimestampMs::new(9_999),
                Duration::from_millis(crate::settings::bootstrap().ui.freshness_ms.get())
            ),
            Freshness::ClockSkew
        );
        assert_eq!(s.append, None);
        assert_eq!(s.values_rate, None);
        inputs.counters.last_append_us.store(123, Ordering::Relaxed);
        inputs.counters.append_count.store(1, Ordering::Release);
        let s = inputs.capture(Phase::Stopped);
        assert_eq!(s.append, Some(Duration::from_micros(123)));
        assert_eq!(decode(&encode(&s)).unwrap(), s);
    }
    #[test]
    fn unobserved_destination_position_is_not_zero_backlog() {
        let (_dir, _writer, inputs) = fixture();
        let face = inputs.metrics.face("destination");
        face.link(LinkState::Up);
        assert_eq!(
            inputs.capture(Phase::Running).faces[0].backlog_records,
            None
        );
        assert_eq!(inputs.capture(Phase::Running).faces[0].puback, None);
        face.acknowledged(Duration::from_micros(234));
        assert_eq!(
            inputs.capture(Phase::Running).faces[0].puback,
            Some(Duration::from_micros(234))
        );
        assert!(
            inputs.capture(Phase::Running).faces[0]
                .diagnostic
                .as_ref()
                .unwrap()
                .contains("No destination-confirmed position")
        );
        face.delivered(Some(SeqId::FIRST));
        assert_eq!(
            inputs.capture(Phase::Running).faces[0].acknowledged,
            Some(SeqId::FIRST)
        );
        assert_eq!(inputs.capture(Phase::Running).faces[0].diagnostic, None);
        face.link(LinkState::Down);
        assert_eq!(inputs.capture(Phase::Running).faces[0].puback, None);
    }
    #[test]
    fn slow_sampler_never_blocks_the_run_and_clean_stop_is_observable() {
        let (dir, _writer, inputs) = fixture();
        let (entered, waiting) = mpsc::sync_channel(1);
        let (release, blocked) = mpsc::sync_channel(1);
        let mut first = true;
        let mut monitor = Monitor::spawn(inputs, move |state, snapshot| {
            if first {
                first = false;
                entered.send(()).unwrap();
                blocked.recv().unwrap();
            }
            write(state, snapshot)
        });
        waiting.recv_timeout(Duration::from_secs(2)).unwrap();
        let start = Instant::now();
        monitor.finish();
        assert!(start.elapsed() < Duration::from_millis(100));
        release.send(()).unwrap();
        let backend = Backend {
            state: dir.path().into(),
            max_bytes: crate::settings::bootstrap()
                .runtime
                .operations_max_bytes
                .get(),
        };
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if backend.snapshot().is_ok_and(|s| s.phase == Phase::Stopped) {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
    }
}
