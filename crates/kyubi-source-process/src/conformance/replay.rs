//! Replay qualification on the existing source factory and durable store.
use super::*;
use kyubi_core::{BoxStream, SourceError, source_position::SourcePosition};
use std::sync::Arc;
/// Adapter fixture observes its far-side acknowledgement independently of the host.
#[async_trait::async_trait]
pub trait ReplayProbe: Send + Sync {
    /// None before the first confirmation; otherwise the exact package-owned token.
    async fn confirmed(&self) -> Result<Option<String>, String>;
}
fn context(base: &SourceContext, position: Option<SourcePosition>) -> SourceContext {
    SourceContext {
        position,
        lifecycle: base.lifecycle.clone(),
        run: base.run,
        last_seen: base.last_seen.clone(),
        observer: base.observer.clone(),
        log: base.log.clone(),
        alarms: base.alarms.clone(),
    }
}
async fn next_batch(
    events: &mut BoxStream<'_, Result<SourceEvent, SourceError>>,
) -> Result<SourceEvent, String> {
    while let Some(event) = events.next().await {
        let event = event.map_err(|e| format!("Replay source failed: {e}"))?;
        if matches!(event, SourceEvent::Batch { .. }) {
            return Ok(event);
        }
    }
    Err("Replay source ended before its batch".into())
}
fn boundary(event: &SourceEvent) -> Result<SourcePosition, String> {
    match event {
        SourceEvent::Batch { position, .. } => Ok(position.clone()),
        _ => Err("Missing replay boundary".into()),
    }
}
fn require(condition: bool, cause: &str) -> Result<(), String> {
    if condition { Ok(()) } else { Err(cause.into()) }
}
/// Kill before sealing, restart after sealing without a receipt, then drain and verify.
/// All state comes from the supplied WAL; the probe is a separate far-side connection.
pub async fn exercise_replay(
    factory: &Factory,
    definition: &SourceDefinition,
    base: SourceContext,
    store: &mut dyn LogStore,
    probe: Option<Arc<dyn ReplayProbe>>,
) -> Result<(), String> {
    let open = |position| {
        factory
            .source(definition, context(&base, position))
            .map_err(|e| e.to_string())
    };
    let lifecycle = base
        .lifecycle
        .as_ref()
        .ok_or("Replay qualification requires ownership provenance")?;
    let initial =
        kyubi_core::source_position::last_sealed(store, &lifecycle.device, lifecycle.origin)
            .await
            .map_err(|e| e.to_string())?;
    let baseline_head = store.head();
    let mut baseline_values = 0;
    {
        let mut rows = store.replay(SeqId::FIRST);
        while let Some(row) = rows.next().await {
            if matches!(
                row.map_err(|e| e.to_string())?.record(),
                Record::RawPayload(_)
            ) {
                baseline_values += 1;
            }
        }
    }
    let mut source = open(initial.clone())?;
    source.connect().await.map_err(|e| e.to_string())?;
    let mut events = source.run(Box::pin(std::future::pending()));
    let unsealed = next_batch(&mut events).await?;
    let first = boundary(&unsealed)?;
    if let Some(probe) = &probe {
        require(
            probe.confirmed().await? == initial.as_ref().map(|p| p.token.clone()),
            "Far side confirmed before sealing",
        )?;
    }
    // Dropping the owned session kills and reaps its actual package process.
    drop(events);
    drop(source);
    require(
        store.head() == baseline_head,
        "An unsealed read changed the WAL",
    )?;
    let mut source = open(initial.clone())?;
    source.connect().await.map_err(|e| e.to_string())?;
    let mut events = source.run(Box::pin(std::future::pending()));
    let redelivered = next_batch(&mut events).await?;
    require(
        boundary(&redelivered)?.token == first.token,
        "Unsealed batch was not redelivered",
    )?;
    let records = redelivered.into_records();
    let expected = records
        .iter()
        .filter(|r| matches!(r, Record::RawPayload(_)))
        .count();
    store.append(records).await.map_err(|e| e.to_string())?;
    if let Some(probe) = &probe {
        require(
            probe.confirmed().await? == initial.as_ref().map(|p| p.token.clone()),
            "No receipt was issued, but the far side advanced",
        )?;
    }
    drop(events);
    drop(source);
    // Recover the token only through verified WAL replay, never the live event.
    let sealed = kyubi_core::source_position::last_sealed(store, &first.device, first.origin)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("No durable replay token")?;
    let mut source = open(Some(sealed.clone()))?;
    source.connect().await.map_err(|e| e.to_string())?;
    let receipt = source
        .seal_observer()
        .ok_or("Replay source has no receipt port")?;
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut events = source.run(Box::pin(async move {
        let _ = stopped.await;
    }));
    let second = next_batch(&mut events).await?;
    let mut through = boundary(&second)?;
    require(
        through.token != sealed.token,
        "A sealed batch was offered again after restart",
    )?;
    if let Some(probe) = &probe {
        require(
            probe.confirmed().await? == Some(sealed.token),
            "Open did not reconcile the last sealed token",
        )?;
    }
    let records = second.into_records();
    let mut expected = expected
        + records
            .iter()
            .filter(|r| matches!(r, Record::RawPayload(_)))
            .count();
    store.append(records).await.map_err(|e| e.to_string())?;
    receipt.sealed(through.clone()).map_err(|e| e.to_string())?;
    let _ = stop.send(());
    while let Some(event) = events.next().await {
        let event = event.map_err(|e| format!("Replay drain failed: {e:?}"))?;
        let position = match &event {
            SourceEvent::Batch { position, .. } => Some(position.clone()),
            _ => None,
        };
        let records = event.into_records();
        expected += records
            .iter()
            .filter(|record| matches!(record, Record::RawPayload(_)))
            .count();
        if !records.is_empty() {
            store.append(records).await.map_err(|e| e.to_string())?;
        }
        if let Some(position) = position {
            receipt
                .sealed(position.clone())
                .map_err(|e| e.to_string())?;
            through = position;
        }
    }
    drop(events);
    drop(source);
    if let Some(probe) = &probe {
        require(
            probe.confirmed().await? == Some(through.token),
            "Shutdown did not confirm the durable boundary",
        )?;
    }
    let mut rows = store.replay(SeqId::FIRST);
    let mut count = 0;
    while let Some(row) = rows.next().await {
        if matches!(
            row.map_err(|e| e.to_string())?.record(),
            Record::RawPayload(_)
        ) {
            count += 1;
        }
    }
    require(
        count == baseline_values + expected,
        "Replay lost or duplicated a sealed reading",
    )?;
    Ok(())
}
