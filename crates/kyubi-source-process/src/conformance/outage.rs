//! The same process-loss qualification for every source package. Fixture-only.
use super::*;
use kyubi_core::{GapCause, QualityClass, source_lifecycle::SourceTransition};
use std::path::PathBuf;

/// A disposable transport fault, independent of the package's driver or language.
pub struct OutageFixture {
    /// Interpreter running the transparent test-only process proxy.
    pub program: PathBuf,
    /// Fixture proxy script; never a shipped adapter entry point.
    pub proxy: PathBuf,
    /// New marker within the caller's disposable fixture directory.
    pub marker: PathBuf,
    /// Hold the loss for this long after the first gap.
    pub duration: Duration,
    /// Marker observation interval, supplied by fixture data.
    pub poll: Duration,
}
struct Marker(PathBuf);
impl Drop for Marker {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(super) async fn exercise(
    factory: &Factory,
    definition: &SourceDefinition,
    context: SourceContext,
    store: &mut dyn LogStore,
    fixture: &OutageFixture,
) -> Result<(usize, usize), String> {
    let base = factory.clone();
    let program = fixture.program.clone();
    let proxy = fixture.proxy.clone();
    let marker = fixture.marker.clone();
    let poll = fixture.poll.as_secs_f64().to_string();
    let faulted = Factory::new(move |instance, settings, purpose| {
        let mut host = base.host(instance, settings, purpose)?;
        let mut arguments = vec![
            "-I".into(),
            proxy.clone().into_os_string(),
            marker.clone().into_os_string(),
            poll.clone().into(),
            host.limits.close_timeout_ms.get().to_string().into(),
            host.spec.executable.clone().into_os_string(),
        ];
        arguments.extend(host.spec.arguments.clone());
        host.spec.executable = program.clone();
        // The fault proxy is a test program, not a package: it starts the package itself, so the
        // package's pins do not name the program this host starts.
        host.spec.checked.clear();
        host.spec.arguments = arguments;
        Ok(host)
    });
    exercise_transport_outage(&faulted, definition, context, store, fixture).await
}
/// Run the same gap, heartbeat, recovery and durable-receipt checks against a
/// fixture-controlled far-side transport. The caller owns the transport fault;
/// the marker and timing have the same meaning as the process-loss fixture.
pub async fn exercise_transport_outage(
    factory: &Factory,
    definition: &SourceDefinition,
    context: SourceContext,
    store: &mut dyn LogStore,
    fixture: &OutageFixture,
) -> Result<(usize, usize), String> {
    if context.lifecycle.is_none()
        || fixture.marker.exists()
        || fixture.poll.is_zero()
        || fixture.duration.as_millis()
            < u128::from(definition.connection.policy.outage_heartbeat_ms.get())
    {
        return Err("Outage qualification needs lifecycle evidence, a new marker and a full heartbeat interval".into());
    }
    let faulted = factory.clone();
    let device = kyubi_core::DeviceId::new(&definition.connection.id)
        .map_err(|_| "Invalid outage device")?;
    let expected = definition
        .connection
        .channels
        .iter()
        .map(|channel| {
            channel
                .source_channel(&device)
                .map(|source| source.id())
                .map_err(|_| "Invalid outage channel")
        })
        .collect::<Result<BTreeSet<_>, _>>()?;
    let mut context = context;
    if let Some(lifecycle) = &context.lifecycle {
        context.position =
            kyubi_core::source_position::last_sealed(store, &lifecycle.device, lifecycle.origin)
                .await
                .map_err(|e| e.to_string())?;
    }
    let captured = definition.clone();
    let mut source =
        tokio::task::spawn_blocking(move || SourceFactory::source(&faulted, &captured, context))
            .await
            .map_err(|_| "Outage preparation task failed")?
            .map_err(|_| "Outage source preparation failed")?;
    source
        .connect()
        .await
        .map_err(|_| "Outage source did not connect")?;
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let receipt = source.seal_observer();
    let mut events = source.run(Box::pin(async {
        let _ = stopped.await;
    }));
    let mut seen = BTreeSet::new();
    let mut losses = BTreeSet::new();
    let mut onset = None;
    let mut first = None;
    let mut resumed = false;
    let mut recoveries = 0;
    let mut beats = 0;
    let mut recovered_at = None;
    let mut marker = None;
    let checked = async {
        loop {
            let due = onset.and_then(|at: Instant| at.checked_add(fixture.duration));
            let item = tokio::select! {
                () = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() && !resumed => {
                    std::fs::remove_file(&fixture.marker).map_err(|_| "Cannot resume outage fixture")?;
                    resumed = true;
                    continue;
                },
                item = events.next() => item.ok_or("Outage source ended early")?,
            };
            let event = match item {
                Ok(event) => event,
                Err(error) if !error.is_terminal() => continue,
                Err(_) => return Err("Terminal failure during outage qualification".to_string()),
            };
            let position=match &event {SourceEvent::Batch {position,..}=>Some(position.clone()),_=>None};
            let records=event.into_records();let expected_receipts=records.len();
            // Inspect durable receipts, not unsealed source events.
            let receipts = store.append(records).await.map_err(|_| "Outage append failed")?;
            if receipts.len() != expected_receipts { return Err("Outage durable receipt is incomplete".into()); }
            if let Some(position)=position {receipt.as_ref().ok_or("Missing source receipt port")?.sealed(position).map_err(|e|e.to_string())?;}
            for sealed in receipts {
                match sealed.record() {
                    Record::RawPayload(reading) if reading.source_quality.as_ref().is_none_or(|q| q.class == QualityClass::Good) => {
                        if marker.is_none() || resumed { seen.insert(reading.channel.id()); }
                    },
                    Record::DataGap(gap) if marker.is_some() && matches!(gap.cause, GapCause::Disconnected | GapCause::Silence) => {
                        if !expected.contains(&gap.channel) || !losses.insert(gap.channel) {
                            return Err("Outage produced repeated or foreign channel gaps".into());
                        }
                        onset.get_or_insert_with(Instant::now);
                        first.get_or_insert((gap.cause, gap.detected_at));
                    },
                    Record::SourceLifecycle(life) if marker.is_some() => match life.transition {
                        SourceTransition::StillDown { cause, since, attempts } => {
                            if recoveries != 0 || first != Some((cause, since)) || attempts == 0 {
                                return Err("Outage heartbeat lost its original cause/time or continued after recovery".into());
                            }
                            beats += 1;
                        },
                        SourceTransition::Recovered { since } => {
                            if !resumed || first.map(|(_, at)| at) != Some(since) || recoveries != 0 {
                                return Err("Outage recovery is missing its original loss or duplicated".into());
                            }
                            recoveries += 1;
                            recovered_at = Some(life.at);
                        },
                        _ => {},
                    },
                    _ => {},
                }
            }
            if marker.is_none() && expected.is_subset(&seen) {
                std::fs::OpenOptions::new().write(true).create_new(true).open(&fixture.marker)
                    .map_err(|_| "Cannot start disposable outage")?;
                marker = Some(Marker(fixture.marker.clone()));
                seen.clear();
            } else if resumed && expected.is_subset(&seen) && recoveries == 1 {
                break;
            }
        }
        let since = first.ok_or("No outage gap was sealed")?.1.get();
        let end = recovered_at.ok_or("No recovery was sealed")?.get();
        let span = u64::try_from(end - since).map_err(|_| "Outage clock went backwards")?;
        let limit = span / definition.connection.policy.outage_heartbeat_ms.get() + 1;
        if losses != expected || beats == 0 || beats > limit {
            return Err("Outage channel gaps or source heartbeats are missing/unbounded".into());
        }
        Ok((losses.len(), usize::try_from(beats).map_err(|_| "Heartbeat count overflow")?))
    }.await;
    drop(marker);
    let _ = stop.send(());
    while let Some(event) = events.next().await {
        match event {
            Ok(event) => {
                let position = match &event {
                    SourceEvent::Batch { position, .. } => Some(position.clone()),
                    _ => None,
                };
                store
                    .append(event.into_records())
                    .await
                    .map_err(|_| "Outage drain append failed")?;
                if let Some(position) = position {
                    receipt
                        .as_ref()
                        .ok_or("Missing source receipt port")?
                        .sealed(position)
                        .map_err(|e| e.to_string())?;
                }
            }
            Err(error) if !error.is_terminal() => {}
            Err(_) => return Err("Outage source did not drain".into()),
        }
    }
    checked
}
