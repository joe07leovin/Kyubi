//! Shared package qualification. No identities, protocols, addresses or rates are
//! selected here. Adapter fixtures supply reviewed definitions and a fresh WAL.
/// One artifact-copy/review/install path for every reference package.
pub use kyubi_config::packages::qualification::{
    InstalledFixture, install_candidate, install_native,
};

mod smoke;
pub use smoke::{Simulator, qualify_endpoint, qualify_smoke};
mod installed;
use futures_util::StreamExt;
pub use installed::{case_document, installed_factory, qualify_cases, reference_context};
use kyubi_adapter_contract::{
    adapter::ReadCapability,
    adapter_capabilities::{
        BrowseFactory, HistoryFactory, HistoryQuery, SetupFactory, SourceContext, SourceDefinition,
        SourceFactory,
    },
};
use kyubi_core::TimeSpan;
use kyubi_core::{LogStore, Record, SeqId, SourceEvent};
use kyubi_source_process::{Factory, InvocationPurpose};
use std::{collections::BTreeSet, num::NonZeroUsize, time::Duration};
use tokio::time::Instant;
mod replay;
pub use replay::{ReplayProbe, exercise_replay};
mod outage;
pub use outage::{OutageFixture, exercise_transport_outage};
mod live;
pub use live::{LiveFixture, exercise_live_settings};

/// Fixture-owned admission for the shared suite. There are no implicit timers,
/// page limits or throughput targets in this module.
pub struct Policy {
    /// Disposable process fault control and outage timing, supplied by the fixture.
    pub outage: OutageFixture,
    /// Whole-case bound including independent capability sessions and cleanup.
    pub deadline: Duration,
    /// Bound on discovery and history continuation pages.
    pub pages: NonZeroUsize,
    /// Records per durable append; the same value applies to every package case.
    pub batch: NonZeroUsize,
    /// Fixture-owned historical source-time span when history is advertised.
    pub history_span: Option<TimeSpan>,
}

/// Actual durable measurement and capability evidence; no sampled payloads.
#[derive(Debug)]
pub struct Report {
    /// Independently sealed channel losses in the qualification outage.
    pub outage_gaps: usize,
    /// Bounded source-wide outage evidence.
    pub outage_heartbeats: usize,
    /// Manifest-declared minimum under its reference conditions.
    pub declared_values_per_second: u64,
    /// Values acknowledged durably during the timed phase and final drain.
    pub sealed_values: u64,
    /// Measured duration through the final durable append and process close.
    pub elapsed: Duration,
    /// Independently discovered source entries, zero if not advertised.
    pub discovered: usize,
    /// Independently retrieved historical entries, zero if not advertised.
    pub historical: usize,
}
impl Report {
    /// Includes durability and final drain, rather than counting pipe admission.
    pub fn measured_values_per_second(&self) -> f64 {
        self.sealed_values as f64 / self.elapsed.as_secs_f64()
    }
}

async fn flush(store: &mut dyn LogStore, pending: &mut Vec<Record>) -> Result<u64, String> {
    if pending.is_empty() {
        return Ok(0);
    }
    let expected = pending.len();
    let values = pending
        .iter()
        .filter(|record| matches!(record, Record::RawPayload(_)))
        .count();
    let receipts = store
        .append(std::mem::take(pending))
        .await
        .map_err(|_| "Durable conformance append failed")?;
    if receipts.len() != expected {
        return Err("Durable conformance receipts are incomplete".into());
    }
    u64::try_from(values).map_err(|_| "Conformance value count overflow".into())
}

async fn discovery(
    factory: &Factory,
    definition: &SourceDefinition,
    pages: NonZeroUsize,
) -> Result<usize, String> {
    let mut browse = BrowseFactory::browse(factory, definition)
        .await
        .map_err(|_| "Declared discovery could not open")?;
    let result = async {
        let mut cursor = None;
        let mut visited = BTreeSet::new();
        let mut count = 0usize;
        for _ in 0..pages.get() {
            let page = browse
                .page(cursor)
                .await
                .map_err(|_| "Declared discovery failed")?;
            count = count
                .checked_add(page.channels.len())
                .ok_or("Discovery count overflow")?;
            for (channel, metadata) in page.channels {
                if metadata
                    .channel
                    .source_channel(&channel.device)
                    .map_err(|_| "Invalid discovery identity")?
                    != channel
                {
                    return Err("Discovery metadata changed its identity".into());
                }
            }
            if let Some(next) = page.next {
                if page.complete || !visited.insert(next.clone()) {
                    return Err("Invalid discovery continuation".into());
                }
                cursor = Some(next);
            } else {
                if !page.complete || count == 0 {
                    return Err("Reference discovery is incomplete or empty".into());
                }
                return Ok(count);
            }
        }
        Err("Reference discovery exceeded its fixture page bound".into())
    }
    .await;
    let closed = browse
        .close()
        .await
        .map_err(|_| "Discovery did not close cleanly");
    closed?;
    result
}

async fn history(
    factory: &Factory,
    definition: &SourceDefinition,
    span: TimeSpan,
    pages: NonZeroUsize,
) -> Result<usize, String> {
    let mut session = HistoryFactory::history(factory, definition)
        .await
        .map_err(|_| "Declared history could not open")?;
    let result = async {
        let mut total = 0usize;
        for channel in &definition.connection.channels {
            let mut cursor = None;
            let mut visited = BTreeSet::new();
            let mut ended = false;
            for _ in 0..pages.get() {
                let page = session
                    .read(HistoryQuery {
                        channel: channel.clone(),
                        start_ms: span.start.get(),
                        end_ms: span.end.get(),
                        cursor,
                    })
                    .await
                    .map_err(|_| "Declared history failed")?;
                total = total
                    .checked_add(page.samples.len())
                    .ok_or("History count overflow")?;
                if let Some(next) = page.next {
                    if page.complete || !visited.insert(next.clone()) {
                        return Err("Invalid historical continuation".into());
                    }
                    cursor = Some(next);
                } else {
                    // Unsupported/unknown resources remain explicit. A package
                    // having history does not imply history on every address.
                    ended = true;
                    break;
                }
            }
            if !ended {
                return Err("Reference history exceeded its fixture page bound".into());
            }
        }
        Ok(total)
    }
    .await;
    let closed = session
        .close()
        .await
        .map_err(|_| "History did not close cleanly");
    closed?;
    result
}

/// Run exactly the same capability and sealed-throughput checks for any package.
/// The caller must provide disposable, independently verifiable WAL storage;
/// neither this suite nor an adapter chooses or opens a storage path.
pub async fn exercise(
    factory: &Factory,
    definition: &SourceDefinition,
    context: SourceContext,
    store: &mut dyn LogStore,
    policy: Policy,
) -> Result<Report, String> {
    let outage_context = SourceContext {
        position: None,
        lifecycle: context.lifecycle.clone(),
        run: context.run,
        last_seen: context.last_seen.clone(),
        observer: context.observer.clone(),
        log: context.log.clone(),
        alarms: context.alarms.clone(),
    };
    let result = async {
        if store.head().is_some() || definition.connection.channels.is_empty() {
            return Err("Conformance requires a fresh disposable WAL and selected channels".into());
        }
        let host = factory
            .capability_host(
                &definition.instance(),
                Some(&definition.connection.settings),
                InvocationPurpose::Collect,
            )
            .await
            .map_err(|_| "Reference package could not be resolved")?;
        let manifest = &host.qualification_package().manifest;
        let rating = manifest
            .performance
            .as_ref()
            .ok_or("Reference package lacks its own rating")?;
        rating.validate().map_err(|error| error.to_string())?;
        eprintln!(
            "Qualifying {} / {}: {}",
            manifest.id, manifest.version, rating.conditions
        );
        let has = |capability| manifest.capabilities.contains(&capability);
        if has(ReadCapability::Setup) {
            let mut setup = SetupFactory::setup(factory, &definition.instance())
                .await
                .map_err(|_| "Declared setup could not open")?;
            if setup.declaration().id != definition.connection.adapter {
                return Err("Setup declaration changed identity".into());
            }
            let validated = setup.validate(definition.connection.settings.clone()).await;
            let closed = setup.close().await;
            validated.map_err(|_| "Declared reference setup did not validate")?;
            closed.map_err(|_| "Setup did not close cleanly")?;
        } else if SetupFactory::setup(factory, &definition.instance())
            .await
            .is_ok()
        {
            return Err("Undeclared setup was admitted".into());
        }
        let discovered = if has(ReadCapability::Browse) {
            discovery(factory, definition, policy.pages).await?
        } else {
            if BrowseFactory::browse(factory, definition).await.is_ok() {
                return Err("Undeclared discovery was admitted".into());
            }
            0
        };
        if !has(ReadCapability::History)
            && HistoryFactory::history(factory, definition).await.is_ok()
        {
            return Err("Undeclared history was admitted".into());
        }
        let history_future = async {
            if has(ReadCapability::History) {
                history(
                    factory,
                    definition,
                    policy
                        .history_span
                        .ok_or("History fixture span is required")?,
                    policy.pages,
                )
                .await
            } else {
                Ok(0)
            }
        };
        let collection = async {
            let factory = factory.clone();
            let captured = definition.clone();
            let mut context = context;
            if let Some(lifecycle) = &context.lifecycle {
                context.position = kyubi_core::source_position::last_sealed(
                    store,
                    &lifecycle.device,
                    lifecycle.origin,
                )
                .await
                .map_err(|e| e.to_string())?;
            }
            let expected_run = context.run;
            let mut source = tokio::task::spawn_blocking(move || {
                SourceFactory::source(&factory, &captured, context)
            })
            .await
            .map_err(|_| "Reference preparation task failed")?
            .map_err(|_| "Reference source could not be prepared")?;
            source
                .connect()
                .await
                .map_err(|_| "Reference source could not connect")?;
            let receipt = source.seal_observer();
            let (stop, stopped) = tokio::sync::oneshot::channel();
            let mut events = source.run(Box::pin(async {
                let _ = stopped.await;
            }));
            let warmup = Duration::from_millis(rating.warmup_ms.get());
            let measurement = Duration::from_millis(rating.measurement_ms.get());
            let mut until = Instant::now()
                .checked_add(warmup)
                .ok_or("Reference warmup is out of range")?;
            let mut measured = false;
            let mut started = Instant::now();
            let mut sealed_values = 0u64;
            let mut pending = Vec::new();
            let mut seen = BTreeSet::new();
            let device = kyubi_core::DeviceId::new(&definition.connection.id)
                .map_err(|_| "Invalid reference source identity")?;
            let expected = definition
                .connection
                .channels
                .iter()
                .map(|channel| {
                    channel
                        .source_channel(&device)
                        .map(|source| source.id())
                        .map_err(|_| "Invalid reference channel")
                })
                .collect::<Result<BTreeSet<_>, _>>()?;
            let mut ready = false;
            loop {
                let item = tokio::select! { biased;
                    () = tokio::time::sleep_until(until), if ready => None,
                    event = events.next() => Some(event.ok_or("Reference source ended before measurement completed")?),
                };
                let Some(item) = item else {
                    let count = flush(store, &mut pending).await?;
                    if measured {
                        sealed_values = sealed_values
                            .checked_add(count)
                            .ok_or("Sealed value count overflow")?;
                        break;
                    }
                    measured = true;
                    started = Instant::now();
                    until = started
                        .checked_add(measurement)
                        .ok_or("Reference measurement is out of range")?;
                    continue;
                };
                let event = item.map_err(|error| {
                    format!("Reference source reported a collection failure: {error}")
                })?;
                let position = match &event {
                    SourceEvent::Batch { position, .. } => Some(position.clone()),
                    _ => None,
                };
                if position.is_some() {
                    let count = flush(store, &mut pending).await?;
                    if measured {
                        sealed_values += count;
                    }
                }
                let offered = match &event {
                    SourceEvent::Batch { events, .. } => events.as_slice(),
                    _ => std::slice::from_ref(&event),
                };
                for event in offered {
                    if let SourceEvent::Reading(reading) = event {
                        if reading.run != expected_run
                            || reading.channel.device.as_str() != definition.connection.id
                        {
                            return Err("Reference source lost host provenance".into());
                        }
                        seen.insert(reading.channel.id());
                        if !ready && expected.is_subset(&seen) {
                            ready = true;
                            until = Instant::now()
                                .checked_add(warmup)
                                .ok_or("Reference warmup is out of range")?;
                        }
                    }
                }
                pending.extend(event.into_records());
                if pending.len() >= policy.batch.get() || position.is_some() {
                    let count = flush(store, &mut pending).await?;
                    if measured {
                        sealed_values = sealed_values
                            .checked_add(count)
                            .ok_or("Sealed value count overflow")?;
                    }
                    if let Some(position) = position {
                        receipt
                            .as_ref()
                            .ok_or("Missing source receipt port")?
                            .sealed(position)
                            .map_err(|e| e.to_string())?;
                    }
                }
            }
            let _ = stop.send(());
            while let Some(event) = events.next().await {
                let event = event.map_err(|_| "Reference source did not drain cleanly")?;
                let position = match &event {
                    SourceEvent::Batch { position, .. } => Some(position.clone()),
                    _ => None,
                };
                if position.is_some() {
                    sealed_values += flush(store, &mut pending).await?;
                }
                pending.extend(event.into_records());
                if pending.len() >= policy.batch.get() || position.is_some() {
                    sealed_values = sealed_values
                        .checked_add(flush(store, &mut pending).await?)
                        .ok_or("Sealed value count overflow")?;
                    if let Some(position) = position {
                        receipt
                            .as_ref()
                            .ok_or("Missing source receipt port")?
                            .sealed(position)
                            .map_err(|e| e.to_string())?;
                    }
                }
            }
            sealed_values = sealed_values
                .checked_add(flush(store, &mut pending).await?)
                .ok_or("Sealed value count overflow")?;
            let elapsed = started.elapsed();
            if !expected.is_subset(&seen) {
                return Err("Not every selected channel reached the disposable WAL".into());
            }
            // Force an independent read through the storage port after receipts.
            let mut replay = store.replay(SeqId::FIRST);
            while let Some(envelope) = replay.next().await {
                envelope.map_err(|_| "Sealed reference WAL could not be replayed")?;
            }
            Ok::<_, String>((sealed_values, elapsed))
        };
        let (collected, historical) = tokio::join!(collection, history_future);
        let (sealed_values, elapsed) = collected?;
        let (outage_gaps, outage_heartbeats) =
            outage::exercise(factory, definition, outage_context, store, &policy.outage).await?;
        let report = Report {
            outage_gaps,
            outage_heartbeats,
            declared_values_per_second: rating.values_per_second.get(),
            sealed_values,
            elapsed,
            discovered,
            historical: historical?,
        };
        eprintln!(
            "{}: declared {} values/s; measured {:.2} sealed values/s ({} values; {:.3}s); {}",
            definition.connection.adapter,
            report.declared_values_per_second,
            report.measured_values_per_second(),
            report.sealed_values,
            report.elapsed.as_secs_f64(),
            rating.conditions
        );
        if report.measured_values_per_second() < report.declared_values_per_second as f64 {
            return Err("Package did not sustain its declared rate into the disposable WAL under its reference conditions".into());
        }
        Ok(report)
    };
    tokio::time::timeout(policy.deadline, result)
        .await
        .map_err(|_| "Package conformance exceeded its fixture deadline")?
}
