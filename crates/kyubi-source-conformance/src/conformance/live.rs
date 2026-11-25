//! Live settings, the same check for every installed source: each declared
//! live and reconnect field changed while the package runs, the value in
//! effect, the same process, nothing lost or doubled; refusals keep the
//! previous revision; undo is applying the previous revision.
// Fixture-only qualification: a failed step panics with its name.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use kyubi_adapter_contract::adapter_source::WireEvent;
use kyubi_adapter_contract::connection_setup::{SettingsApply, SetupDraft, SetupValueKind};
use kyubi_core::BoxFuture;
use kyubi_source_process::Session;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::time::Duration;
use tokio::time::Instant;

/// Produces the readings numbered `range` with these settings; `fresh` when a
/// new connection follows.
pub type Producer<'a> =
    Box<dyn FnMut(&SetupDraft, Range<u64>, bool) -> BoxFuture<'static, ()> + 'a>;
/// The number a reading's payload carries.
pub type Numbering<'a> = Box<dyn Fn(&[u8]) -> Option<u64> + 'a>;

/// The worker's events in order: readings by number, records by kind and revision.
type Seen = [Result<
    u64,
    (
        kyubi_core::source_lifecycle::SourceTransition,
        kyubi_core::Hash32,
    ),
>];

/// What the package's fixture supplies.
pub struct LiveFixture<'a> {
    /// The new value of each declared live or reconnect field (login
    /// references excluded: they change only with a new connection).
    pub changes: Vec<(String, String)>,
    /// Declared fields this fixture cannot exercise, each with its reason; they
    /// are printed, and belong in the known holes until a fixture covers them.
    pub not_exercised: Vec<(String, String)>,
    /// Make the far side the settings point at produce the readings numbered
    /// `range` (for example: publish them to the broker those settings name,
    /// once the package is subscribed there). It runs while the host reads.
    /// `fresh` is true when a new connection follows (first step, after a
    /// reconnect, a new worker): wait until that connection is there.
    pub produce: Producer<'a>,
    /// The number a reading's payload carries.
    pub number: Numbering<'a>,
    /// Readings per step.
    pub per_step: u64,
    /// Longest wait for one step's readings.
    pub deadline: Duration,
}

struct Counting<'a> {
    number: &'a (dyn Fn(&[u8]) -> Option<u64> + 'a),
    deadline: Duration,
}

async fn collect(
    session: &mut Session,
    fixture: &Counting<'_>,
    range: Range<u64>,
    seen: &mut BTreeMap<u64, usize>,
    step: &str,
) {
    let until = Instant::now() + fixture.deadline;
    while !range.clone().all(|n| seen.contains_key(&n)) {
        assert!(
            Instant::now() < until,
            "{step}: readings {range:?} did not all arrive (seen {:?})",
            seen.keys()
                .filter(|n| range.contains(n))
                .collect::<Vec<_>>()
        );
        let batch = session
            .read_events()
            .await
            .expect("read during live settings");
        if let Some(position) = batch.position {
            session
                .sealed_through(position)
                .await
                .expect("seal during live settings");
        }
        for event in batch.events {
            if let WireEvent::Reading { sample, .. } = event
                && let Some(number) = (fixture.number)(&sample.payload)
            {
                *seen.entry(number).or_default() += 1;
            }
        }
    }
}

/// Open the installed `definition` through `factory` (the host path every
/// collection uses) and run the check. Panics name the step that failed.
pub async fn exercise_live_settings(
    factory: &kyubi_source_process::Factory,
    definition: &kyubi_adapter_contract::adapter_capabilities::SourceDefinition,
    fixture: LiveFixture<'_>,
) {
    let settings = definition.connection.settings.clone();
    let host = factory
        .host(
            &definition.instance(),
            Some(&settings),
            kyubi_source_process::InvocationPurpose::Collect,
        )
        .expect("installed host");
    let mut session = host.start().await.expect("package starts");
    session
        .open(
            kyubi_core::DeviceId::new(&definition.connection.id).expect("device id"),
            settings,
            definition.connection.channels.clone(),
        )
        .await
        .expect("open for collection");
    let worker = live(&mut session, fixture).await;
    session.stop_intake().await.expect("stop intake");
    loop {
        let batch = session.read_events().await.expect("drain");
        if let Some(position) = batch.position {
            session
                .sealed_through(position)
                .await
                .expect("seal while draining");
        }
        if batch.finished {
            break;
        }
    }
    session.close().await.expect("orderly close");
    revision_on_worker(factory, definition, worker).await;
}

/// What the worker phase reuses from the session phase.
struct Worker<'a> {
    live: (String, String),
    invalid: Option<(String, String)>,
    produce: Producer<'a>,
    number: Numbering<'a>,
    per_step: u64,
    deadline: Duration,
}

/// The collection worker takes a revision between reads and its first record
/// under it is "connection on revision at time", sealed in order with the
/// readings; a refused revision changes nothing.
async fn revision_on_worker(
    factory: &kyubi_source_process::Factory,
    definition: &kyubi_adapter_contract::adapter_capabilities::SourceDefinition,
    mut worker: Worker<'_>,
) {
    use futures_util::StreamExt as _;
    use kyubi_core::source_lifecycle::{SourceHistory, SourceLifecycle, SourceTransition};
    use kyubi_core::{Hash32, Source as _, SourceEvent};
    let settings = definition.connection.settings.clone();
    let host = factory
        .host(
            &definition.instance(),
            Some(&settings),
            kyubi_source_process::InvocationPurpose::Collect,
        )
        .expect("installed host");
    let device = kyubi_core::DeviceId::new(&definition.connection.id).expect("device id");
    let opened = Hash32::from_bytes([1; 32]);
    let template = SourceLifecycle {
        by: kyubi_core::ActorId::new("live-settings-check").expect("actor"),
        device: device.clone(),
        origin: Hash32::from_bytes([2; 32]),
        selected: opened,
        history: SourceHistory::ThisEpoch,
        at: kyubi_core::TimestampMs::new(0),
        transition: SourceTransition::Opened,
    };
    let policy = &definition.connection.policy;
    let (revisions, receiver) = tokio::sync::mpsc::channel(1);
    let mut source = kyubi_source_process::ProcessSource::new(
        host,
        device,
        settings.clone(),
        definition.connection.channels.clone(),
        kyubi_core::RunId::new(1),
        kyubi_source_process::Polling {
            interval_ms: policy.interval_ms,
            reconnect_ms: policy.reconnect_ms,
            outage_heartbeat_ms: policy.outage_heartbeat_ms,
        },
    )
    .expect("worker")
    .with_lifecycle(Some(template))
    .with_revisions(receiver);
    let observer = source.seal_observer();
    source.connect().await.expect("worker connects");
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let mut events = source.run(Box::pin(async move {
        let _ = stopped.await;
    }));
    // Every event in order: readings by number, and lifecycle records.
    let mut order: Vec<Result<u64, (SourceTransition, Hash32)>> = Vec::new();
    let mut pull = async |order: &mut Vec<_>, until: &dyn Fn(&Seen) -> bool| {
        let deadline = Instant::now() + worker.deadline;
        while !until(order) {
            let event = tokio::time::timeout_at(deadline, events.next())
                .await
                .expect("worker events in time")
                .expect("worker stream open")
                .expect("worker event");
            let mut flat = Vec::new();
            match event {
                SourceEvent::Batch { events, position } => {
                    flat.extend(events);
                    if let Some(observer) = &observer {
                        observer.sealed(position).expect("seal receipt");
                    }
                }
                other => flat.push(other),
            }
            for event in flat {
                match event {
                    SourceEvent::Reading(reading) => {
                        if let Some(n) = (worker.number)(reading.payload.as_bytes()) {
                            order.push(Ok(n));
                        }
                    }
                    SourceEvent::Lifecycle(event) => {
                        order.push(Err((event.transition, event.selected)))
                    }
                    _ => {}
                }
            }
        }
    };
    let has = |range: Range<u64>| move |order: &Seen| range.clone().all(|n| order.contains(&Ok(n)));
    let first = 0..worker.per_step;
    let producing = tokio::spawn((worker.produce)(&settings, first.clone(), true));
    pull(&mut order, &has(first.clone())).await;
    producing.await.expect("producer");
    // A refused revision: nothing changes, nothing is recorded.
    if let Some((field, value)) = worker.invalid.clone() {
        let mut draft = settings.clone();
        draft.values.insert(field, value);
        let (done, mut answer) = tokio::sync::oneshot::channel();
        revisions
            .send(kyubi_source_process::Revision {
                selected: Hash32::from_bytes([3; 32]),
                settings: draft,
                done,
            })
            .await
            .expect("worker takes revisions");
        let refused = loop {
            tokio::select! {
                answer = &mut answer => break answer.expect("answered"),
                _ = pull(&mut order, &|_| false) => {}
            }
        };
        assert!(
            refused.is_err(),
            "an invalid revision is refused on the worker"
        );
    }
    let revised = Hash32::from_bytes([4; 32]);
    let mut draft = settings.clone();
    draft
        .values
        .insert(worker.live.0.clone(), worker.live.1.clone());
    let (done, mut answer) = tokio::sync::oneshot::channel();
    revisions
        .send(kyubi_source_process::Revision {
            selected: revised,
            settings: draft.clone(),
            done,
        })
        .await
        .expect("worker takes revisions");
    let applied = loop {
        tokio::select! {
            answer = &mut answer => break answer.expect("answered"),
            _ = pull(&mut order, &|_| false) => {}
        }
    };
    applied.unwrap_or_else(|reason| panic!("{}: {reason}", worker.live.0));
    let second = worker.per_step..2 * worker.per_step;
    let producing = tokio::spawn((worker.produce)(&draft, second.clone(), false));
    pull(&mut order, &has(second.clone())).await;
    producing.await.expect("producer");
    let _ = stop.send(());
    drop(pull);
    while let Some(event) = events.next().await {
        event.expect("orderly end");
    }
    let records: Vec<_> = order.iter().filter_map(|e| e.as_ref().err()).collect();
    assert_eq!(
        records,
        vec![&(SourceTransition::Revised, revised)],
        "exactly one record: the connection on the new revision"
    );
    let at = order
        .iter()
        .position(Result::is_err)
        .expect("revision record");
    assert!(
        order[..at]
            .iter()
            .filter_map(|e| e.as_ref().ok())
            .all(|n| !second.contains(n)),
        "no reading under the new revision is sealed before its record"
    );
    let mut numbers: Vec<u64> = order
        .iter()
        .filter_map(|e| e.as_ref().ok().copied())
        .collect();
    numbers.sort_unstable();
    assert_eq!(
        numbers,
        (0..2 * worker.per_step).collect::<Vec<_>>(),
        "nothing lost or doubled on the worker"
    );
}

async fn live<'a>(session: &mut Session, fixture: LiveFixture<'a>) -> Worker<'a> {
    let LiveFixture {
        changes,
        not_exercised,
        mut produce,
        number,
        per_step,
        deadline,
    } = fixture;
    let counting = Counting {
        number: number.as_ref(),
        deadline,
    };
    let process = session.process_id().expect("an open package process");
    let declaration = session.declaration().clone();
    let initial = session.settings().expect("opened settings").1.clone();
    let declared: BTreeSet<&str> = declaration
        .fields
        .iter()
        .filter(|f| f.apply.is_some() && !matches!(f.kind, SetupValueKind::Reference))
        .map(|f| f.id.as_str())
        .collect();
    let changed: BTreeSet<&str> = changes
        .iter()
        .chain(&not_exercised)
        .map(|(f, _)| f.as_str())
        .collect();
    assert_eq!(
        declared, changed,
        "every live and reconnect field is changed once, or named as not exercised"
    );
    for (field, reason) in &not_exercised {
        eprintln!(
            "LIVE SETTINGS NOT EXERCISED {}: {field}: {reason}",
            declaration.id
        );
    }
    let mut seen = BTreeMap::new();
    let mut next = 0_u64;
    let mut step = |current: &SetupDraft, next: &mut u64, fresh: bool| {
        let range = *next..*next + per_step;
        *next = range.end;
        (produce(current, range.clone(), fresh), range)
    };
    let (produced, range) = step(&initial, &mut next, true);
    let producing = tokio::spawn(produced);
    collect(session, &counting, range, &mut seen, "before any change").await;
    producing.await.expect("producer");
    let mut current = initial.clone();
    for (index, (field, value)) in changes.iter().enumerate() {
        let mut draft = current.clone();
        draft.values.insert(field.clone(), value.clone());
        let revision = (index + 1).to_string();
        let reconnected = session
            .apply_settings(revision.clone(), draft.clone())
            .await
            .expect("settings exchange")
            .unwrap_or_else(|refused| panic!("{field}: {refused}"));
        let apply = declaration
            .fields
            .iter()
            .find(|f| &f.id == field)
            .and_then(|f| f.apply);
        assert_eq!(
            reconnected,
            apply == Some(SettingsApply::Reconnect),
            "{field}: reconnects exactly when it declares reconnect"
        );
        assert_eq!(
            session.settings().map(|s| s.0.clone()),
            Some(Some(revision))
        );
        current = draft;
        let (produced, range) = step(&current, &mut next, reconnected);
        let producing = tokio::spawn(produced);
        collect(session, &counting, range, &mut seen, field).await;
        producing.await.expect("producer");
    }
    // A value outside its declaration, a field without live apply, a changed
    // login reference: refused, nothing sent, the revision in effect stays.
    let in_effect = session.settings().cloned();
    let mut refusals = Vec::new();
    if let Some(field) = declaration
        .fields
        .iter()
        .find(|f| f.apply.is_some() && matches!(f.kind, SetupValueKind::Unsigned { .. }))
    {
        refusals.push((field.id.clone(), "not a number".to_owned()));
    }
    if let Some(field) = declaration.fields.iter().find(|f| f.apply.is_none()) {
        refusals.push((field.id.clone(), format!("{}-changed", field.id)));
    }
    if let Some(field) = declaration
        .fields
        .iter()
        .find(|f| matches!(f.kind, SetupValueKind::Reference))
    {
        refusals.push((field.id.clone(), "env:KYUBI_LIVE_SETTINGS_OTHER".to_owned()));
    }
    for (field, value) in refusals {
        let mut draft = current.clone();
        draft.values.insert(field.clone(), value);
        let refused = session
            .apply_settings(format!("refused-{field}"), draft)
            .await
            .expect("settings exchange");
        assert!(refused.is_err(), "{field}: an invalid revision is refused");
        assert_eq!(
            session.settings().cloned(),
            in_effect,
            "{field}: the old revision stays"
        );
    }
    let (produced, range) = step(&current, &mut next, false);
    let producing = tokio::spawn(produced);
    collect(session, &counting, range, &mut seen, "after refusals").await;
    producing.await.expect("producer");
    // Undo: the previous settings applied as a new revision.
    let reconnected = session
        .apply_settings("undo".into(), initial.clone())
        .await
        .expect("settings exchange")
        .unwrap_or_else(|refused| panic!("undo: {refused}"));
    let (produced, range) = step(&initial, &mut next, reconnected);
    let producing = tokio::spawn(produced);
    collect(session, &counting, range, &mut seen, "undo").await;
    producing.await.expect("producer");
    assert_eq!(
        session.process_id(),
        Some(process),
        "the same process throughout"
    );
    let lost: Vec<_> = (0..next).filter(|n| !seen.contains_key(n)).collect();
    let doubled: Vec<_> = seen
        .iter()
        .filter(|(_, c)| **c > 1)
        .map(|(n, _)| *n)
        .collect();
    assert!(
        lost.is_empty() && doubled.is_empty(),
        "lost {lost:?}, doubled {doubled:?}"
    );
    assert_eq!(seen.len() as u64, next);
    let live = changes
        .iter()
        .find(|(field, _)| {
            declaration
                .fields
                .iter()
                .any(|f| &f.id == field && f.apply == Some(SettingsApply::Live))
        })
        .cloned()
        .expect("a live field to change on the worker");
    let invalid = declaration
        .fields
        .iter()
        .find(|f| f.apply.is_some() && matches!(f.kind, SetupValueKind::Unsigned { .. }))
        .map(|f| (f.id.clone(), "not a number".to_owned()));
    drop(step);
    let _ = counting;
    Worker {
        live,
        invalid,
        produce,
        number,
        per_step,
        deadline,
    }
}
