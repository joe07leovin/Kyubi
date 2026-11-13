//! Gateway runtime over injected intake, result and driver ports. Every name,
//! word and bound comes from the configuration's layout data.
use crate::config::{Config, Point};
use crate::intake::{Delivery, Intake, Results};
use crate::layout::Layout;
use crate::observation::Observations;
use crate::{Alarms, now};
use anyhow::{Result, anyhow};
use kyubi_command::{
    CommandCoordinator, CommandState, LedgerLimits, NativeWrite, NotSentReason, Receipt,
    WriteDriver, WriteOutcome, WriteTimeout,
};
use kyubi_core::command::{CommandContext, CommandId, CommandRequest, CommandReview};
use kyubi_core::{ActorId, BoxFuture, EdgeId, Hash32, LogId};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, mpsc, watch};
type Coordinator = CommandCoordinator<WalWriter<Sealing>>;

/// Creates one independently owned driver per approved target.
pub trait DriverFactory: Send + Sync {
    /// Bind and prepare the driver for this point.
    fn open<'a>(
        &'a self,
        config: &'a Config,
        point: &'a Point,
    ) -> BoxFuture<'a, Result<Box<dyn WriteDriver>>>;
}
/// The installed write package host.
pub struct PackageDrivers {
    admission: Arc<kyubi_process::Admission>,
}
impl PackageDrivers {
    /// One child slot per target, captured from the configuration.
    pub fn new(config: &Config) -> Result<Self> {
        Ok(Self {
            admission: Arc::new(config.admission()?),
        })
    }
}
impl DriverFactory for PackageDrivers {
    fn open<'a>(
        &'a self,
        config: &'a Config,
        point: &'a Point,
    ) -> BoxFuture<'a, Result<Box<dyn WriteDriver>>> {
        Box::pin(async move {
            let directory = config.data_dir.join(&point.alias);
            std::fs::create_dir_all(&directory)?;
            let mut driver = crate::package::ProcessWriteDriver::new(
                config.writer(point)?,
                config.target(point)?,
                config.package_target(point)?,
                config.operating(&point.package)?,
                crate::package::Writer::environment(directory),
                config.layout()?.package_bounds(),
                self.admission.clone(),
            );
            // A package that cannot start yet is retried at the first attempt,
            // which then reports NotSent; nothing is sent without a session.
            let _ = driver.prepare().await;
            Ok(Box::new(driver) as Box<dyn WriteDriver>)
        })
    }
}

#[derive(Clone)]
struct Shared {
    config: Arc<Config>,
    layout: Arc<Layout>,
    policy: kyubi_core::configuration::GatewayPolicy,
    digest: Hash32,
    coordinator: Arc<Mutex<Coordinator>>,
    observations: Arc<Mutex<Observations>>,
    results: Arc<dyn Results>,
}
struct Job {
    operation: NativeWrite,
    approver: ActorId,
}
#[derive(Hash, PartialEq, Eq)]
enum Rate {
    Principal(String),
    Gateway,
    Target(String),
}
impl Shared {
    async fn review(&self, request: &CommandRequest, approver: ActorId) -> CommandReview {
        CommandReview {
            now: now(),
            authenticated_requester: Some(request.context().by.clone()),
            approver: Some(approver),
            kill_switch: self.config.kill(),
            retained: false,
            rate_limit_ok: true,
            observation: self
                .observations
                .lock()
                .await
                .latest
                .get(&request.target().id())
                .cloned(),
        }
    }
    fn point_for(&self, request: &CommandRequest) -> Option<&Point> {
        self.config
            .points
            .iter()
            .find(|p| self.config.target(p).is_ok_and(|t| &t == request.target()))
    }
    async fn publish(&self, actor: &str, id: &str, receipt: Option<Receipt>, error: Option<&str>) {
        let f = &self.layout.result;
        let mut body = Map::new();
        body.insert(f.id.clone(), id.into());
        body.insert(
            f.state.clone(),
            receipt
                .as_ref()
                .map(|r| self.layout.state_word(&format!("{:?}", r.state)))
                .into(),
        );
        body.insert(
            f.record.clone(),
            receipt.as_ref().map(|r| r.latest.to_string()).into(),
        );
        body.insert(
            f.request.clone(),
            receipt.as_ref().map(|r| r.request.to_string()).into(),
        );
        body.insert(
            f.duplicate.clone(),
            receipt.as_ref().map(|r| r.duplicate).into(),
        );
        body.insert(f.error.clone(), error.into());
        body.insert(f.policy.clone(), self.digest.to_string().into());
        let body = Value::Object(body).to_string();
        println!("{body}");
        if !matches!(
            tokio::time::timeout(
                Duration::from_millis(self.policy.result_timeout_ms.get()),
                self.results.send(actor, body.into_bytes())
            )
            .await,
            Ok(Ok(()))
        ) {
            eprintln!("result publication unavailable; retry the same id for durable state");
        }
    }
    async fn refused(
        &self,
        actor: &str,
        delivery: &Delivery,
        id: Option<CommandId>,
        reason: &str,
    ) -> Result<()> {
        self.coordinator
            .lock()
            .await
            .reject_ingress(
                ActorId::new(actor)?,
                id.clone(),
                Hash32::from_bytes(Sha256::digest(&delivery.payload).into()),
                reason,
                now(),
            )
            .await?;
        self.publish(
            actor,
            id.as_ref().map_or("", CommandId::as_str),
            None,
            Some(reason),
        )
        .await;
        Ok(())
    }
}
/// Run until `stop` resolves. The write log, policy archive and readback
/// reader are opened here; drivers come from the injected factory.
pub async fn run(
    config: Config,
    settings: kyubi_core::configuration::ConfigurationPolicy,
    mut intake: Box<dyn Intake>,
    results: Arc<dyn Results>,
    drivers: Arc<dyn DriverFactory>,
    stop_signal: BoxFuture<'static, ()>,
) -> Result<()> {
    settings.validate()?;
    let policy = settings.gateway;
    let layout = Arc::new(config.layout()?.clone());
    let digest = config.digest()?;
    let cfg = WalConfig::builder(
        &config.write_dir,
        LogId::write(EdgeId::new(&config.edge)?),
        LogMode::Sealing,
        Arc::new(Alarms),
    )
    .policy(settings.storage)
    .build()?;
    let writer = WalWriter::<Sealing>::open(cfg).await?;
    config.persist()?;
    let coordinator = CommandCoordinator::open(
        writer,
        LedgerLimits::within(
            policy.ledger_capacity.get(),
            layout.limits.max_ledger_commands,
        )
        .ok_or_else(|| anyhow!("invalid capacity"))?,
    )
    .await?;
    let mut observations = Observations::open_with_settings(&config, policy, settings.storage)?;
    // A large existing log catches up over ticks. No stale cache is used on failure.
    if observations.refresh(&config).is_err() {
        observations.latest.clear();
    }
    let shared = Shared {
        config: Arc::new(config),
        layout: layout.clone(),
        policy,
        digest,
        coordinator: Arc::new(Mutex::new(coordinator)),
        observations: Arc::new(Mutex::new(observations)),
        results,
    };
    let (stop_tx, stop) = watch::channel(false);
    let (input_tx, mut input_rx) = mpsc::channel(policy.input_queue.get());
    let mut transport_stop = stop.clone();
    let transport = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = transport_stop.changed() => break,
                event = intake.next() => match event {
                    Ok(Some(delivery)) => { tokio::select! { result = input_tx.send(delivery) => if result.is_err() {break}, _ = transport_stop.changed() => break } },
                    Ok(None) => {},
                    Err(crate::intake::IntakeError::Contract) => break,
                    Err(crate::intake::IntakeError::Unavailable) => { eprintln!("command intake unavailable"); tokio::select! { _ = tokio::time::sleep(Duration::from_millis(policy.reconnect_ms.get())) => {}, _ = transport_stop.changed() => break } }
                }
            }
        }
    });
    let mut workers = Vec::new();
    let mut queues = HashMap::new();
    for point in &shared.config.points {
        let (tx, rx) = mpsc::channel(layout.limits.worker_queue);
        queues.insert(point.alias.clone(), tx);
        let driver = drivers.open(&shared.config, point).await?;
        workers.push(tokio::spawn(worker(
            shared.clone(),
            point.clone(),
            driver,
            rx,
        )));
    }
    let observer = tokio::spawn(observe(shared.clone(), stop.clone()));
    println!(
        "READY gateway {} policy {} (local simulator only)",
        shared.config.edge, digest
    );
    let mut rates: HashMap<Rate, (Instant, u32)> = HashMap::new();
    let mut health = tokio::time::interval(Duration::from_millis(policy.health_ms.get()));
    let mut stop_signal = stop_signal;
    let result = loop {
        tokio::select! {
            () = &mut stop_signal => break Ok(()),
            Some(delivery) = input_rx.recv() => {
                if let Err(error) = intake_one(&shared, &queues, &mut rates, delivery).await { break Err(error); }
            },
            _ = health.tick() => {},
        }
        if transport.is_finished() {
            break Err(anyhow!("command intake contract failed"));
        }
        if workers.iter().any(|w| w.is_finished()) || observer.is_finished() {
            break Err(anyhow!(
                "gateway worker stopped; audit reconciliation required"
            ));
        }
    };
    // Stop accepting commands; owned workers finish their bounded attempt first.
    drop(queues);
    for worker in workers {
        worker.await??;
    }
    let _ = stop_tx.send(true);
    observer.await??;
    transport.await?;
    let coordinator = Arc::try_unwrap(shared.coordinator)
        .map_err(|_| anyhow!("audit still borrowed"))?
        .into_inner();
    coordinator.into_store().close().await?;
    result
}
fn text(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key)?.as_str().map(str::to_owned)
}
fn integer(map: &Map<String, Value>, key: &str) -> Option<i64> {
    map.get(key)?.as_i64()
}
/// Exactly these fields, no others, as the layout names them.
fn object(payload: &[u8], fields: &[&String]) -> Option<Map<String, Value>> {
    let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(payload) else {
        return None;
    };
    (map.len() == fields.len() && fields.iter().all(|f| map.contains_key(f.as_str())))
        .then_some(map)
}
async fn intake_one(
    shared: &Shared,
    queues: &HashMap<String, mpsc::Sender<Job>>,
    rates: &mut HashMap<Rate, (Instant, u32)>,
    delivery: Delivery,
) -> Result<()> {
    let layout = &shared.layout;
    let limits = &layout.limits;
    let words = &layout.words;
    let actor = delivery.actor.as_str();
    let action = delivery.action.as_str();
    if !shared
        .config
        .requesters
        .iter()
        .chain(&shared.config.approvers)
        .any(|s| s == actor)
    {
        return shared
            .refused(
                &shared.config.gateway_user,
                &delivery,
                None,
                &words.unknown_principal,
            )
            .await;
    }
    let admitted = admit(
        rates,
        Rate::Principal(actor.to_owned()),
        limits.principal_per_window,
        limits.rate_window_ms,
    );
    if delivery.retained || delivery.payload.len() > limits.max_payload_bytes || !admitted {
        return shared
            .refused(actor, &delivery, None, &words.rejected_input)
            .await;
    }
    if action == layout.intake.request_action && shared.config.requesters.iter().any(|s| s == actor)
    {
        let f = &layout.request;
        let fields = [
            &f.id,
            &f.target,
            &f.value,
            &f.issued_at_ms,
            &f.expires_at_ms,
            &f.policy_digest,
            &f.reason,
        ];
        let parsed = object(&delivery.payload, &fields).and_then(|m| {
            Some((
                text(&m, &f.id)?,
                text(&m, &f.target)?,
                i16::try_from(integer(&m, &f.value)?).ok()?,
                integer(&m, &f.issued_at_ms)?,
                integer(&m, &f.expires_at_ms)?,
                text(&m, &f.policy_digest)?,
                text(&m, &f.reason)?,
            ))
        });
        let Some((raw_id, target, value, issued, expires, digest, reason)) = parsed else {
            return shared
                .refused(actor, &delivery, None, &words.invalid_request)
                .await;
        };
        let Ok(id) = CommandId::new(raw_id) else {
            return shared
                .refused(actor, &delivery, None, &words.invalid_request_id)
                .await;
        };
        let Some(point) = shared.config.points.iter().find(|p| p.alias == target) else {
            return shared
                .refused(actor, &delivery, Some(id), &words.not_allowlisted)
                .await;
        };
        let policy = match digest.parse::<Hash32>() {
            Ok(p) if p == shared.digest => p,
            _ => {
                return shared
                    .refused(actor, &delivery, Some(id), &words.policy_mismatch)
                    .await;
            }
        };
        let request = CommandRequest::new(
            id.clone(),
            shared.config.target(point)?,
            value,
            CommandContext {
                by: ActorId::new(actor)?,
                issued_at: kyubi_core::TimestampMs::new(issued),
                received_at: now(),
                expires_at: kyubi_core::TimestampMs::new(expires),
                reason,
                policy,
            },
        );
        let Ok(request) = request else {
            return shared
                .refused(actor, &delivery, Some(id), &words.invalid_values)
                .await;
        };
        let result = shared.coordinator.lock().await.submit(request).await;
        match result {
            Ok(receipt) => {
                shared
                    .publish(actor, id.as_str(), Some(receipt), None)
                    .await
            }
            Err(
                kyubi_command::CoordinatorError::Conflict
                | kyubi_command::CoordinatorError::Capacity,
            ) => {
                return shared
                    .refused(actor, &delivery, Some(id), &words.conflict)
                    .await;
            }
            Err(e) => return Err(e.into()),
        }
    } else if action == layout.intake.approve_action
        && shared.config.approvers.iter().any(|s| s == actor)
    {
        let f = &layout.approval;
        let parsed = object(&delivery.payload, &[&f.id, &f.policy_digest])
            .and_then(|m| Some((text(&m, &f.id)?, text(&m, &f.policy_digest)?)));
        let Some((raw_id, digest)) = parsed else {
            return shared
                .refused(actor, &delivery, None, &words.invalid_approval)
                .await;
        };
        let Ok(id) = CommandId::new(raw_id) else {
            return shared
                .refused(actor, &delivery, None, &words.invalid_approval_id)
                .await;
        };
        if digest.parse::<Hash32>().ok() != Some(shared.digest) {
            return shared
                .refused(actor, &delivery, Some(id), &words.policy_mismatch)
                .await;
        }
        let request = shared.coordinator.lock().await.request(&id).cloned();
        let Some(request) = request else {
            return shared
                .refused(actor, &delivery, Some(id), &words.unknown_request)
                .await;
        };
        let Some(point) = shared.point_for(&request) else {
            return shared
                .refused(actor, &delivery, Some(id), &words.no_longer_allowlisted)
                .await;
        };
        let approver = ActorId::new(actor)?;
        let mut state = shared.review(&request, approver.clone()).await;
        if shared
            .coordinator
            .lock()
            .await
            .lookup(&id)
            .is_some_and(|r| r.state == CommandState::Pending)
        {
            state.rate_limit_ok = admit(
                rates,
                Rate::Gateway,
                limits.gateway_dispatch_per_window,
                limits.rate_window_ms,
            ) && admit(
                rates,
                Rate::Target(point.alias.clone()),
                limits.target_dispatch_per_window,
                limits.rate_window_ms,
            );
        }
        let policy = shared.config.policy(point, shared.digest)?;
        let ceiling = shared.config.writer(point)?.declaration.deadline_max_ms;
        let timeout = WriteTimeout::within(point.write_timeout_ms, ceiling)
            .ok_or_else(|| anyhow!("invalid timeout"))?;
        let gateway = ActorId::new(&shared.config.gateway_user)?;
        let (receipt, operation) = shared
            .coordinator
            .lock()
            .await
            .begin(&id, Some(&policy), &state, gateway.clone(), timeout)
            .await?;
        if let Some(operation) = operation {
            let job = Job {
                operation,
                approver,
            };
            if queues
                .get(&point.alias)
                .is_none_or(|q| q.try_send(job).is_err())
            {
                let receipt = shared
                    .coordinator
                    .lock()
                    .await
                    .finish(
                        &id,
                        WriteOutcome::NotSent(NotSentReason::NotConnected),
                        &words.worker_unavailable,
                        gateway,
                        now(),
                    )
                    .await?;
                shared
                    .publish(
                        request.context().by.as_str(),
                        id.as_str(),
                        Some(receipt),
                        None,
                    )
                    .await;
                return Ok(());
            }
        }
        shared
            .publish(
                request.context().by.as_str(),
                id.as_str(),
                Some(receipt),
                None,
            )
            .await;
    } else {
        return shared
            .refused(actor, &delivery, None, &words.not_permitted)
            .await;
    }
    Ok(())
}
async fn worker(
    shared: Shared,
    point: Point,
    mut driver: Box<dyn WriteDriver>,
    mut input: mpsc::Receiver<Job>,
) -> Result<()> {
    let policy = shared.config.policy(&point, shared.digest)?;
    let ceiling = shared.config.writer(&point)?.declaration.deadline_max_ms;
    let actor = ActorId::new(&shared.config.gateway_user)?;
    while let Some(job) = input.recv().await {
        let request = shared
            .coordinator
            .lock()
            .await
            .request(job.operation.id())
            .cloned()
            .ok_or_else(|| anyhow!("lost durable intent"))?;
        let state = shared.review(&request, job.approver).await;
        let remaining = request
            .context()
            .expires_at
            .get()
            .saturating_sub(state.now.get());
        let outcome = if kyubi_core::command::review(&request, Some(&policy), &state).is_err()
            || remaining <= 0
        {
            WriteOutcome::NotSent(NotSentReason::DeadlineExpired)
        } else {
            let ms = u32::try_from(remaining)
                .unwrap_or(u32::MAX)
                .min(point.write_timeout_ms);
            let budget =
                WriteTimeout::within(ms, ceiling).ok_or_else(|| anyhow!("invalid budget"))?;
            let operation = NativeWrite::from_request(&request, budget);
            tokio::time::timeout(budget.duration(), driver.write(&operation))
                .await
                .unwrap_or(WriteOutcome::Uncertain)
        };
        let receipt = shared
            .coordinator
            .lock()
            .await
            .finish(
                request.id(),
                outcome,
                &shared.layout.words.attempt_note,
                actor.clone(),
                now(),
            )
            .await?;
        shared
            .publish(
                request.context().by.as_str(),
                request.id().as_str(),
                Some(receipt),
                None,
            )
            .await;
    }
    Ok(())
}
async fn observe(shared: Shared, mut stop: watch::Receiver<bool>) -> Result<()> {
    let actor = ActorId::new(&shared.config.gateway_user)?;
    let mut tick =
        tokio::time::interval(Duration::from_millis(shared.policy.readback_poll_ms.get()));
    loop {
        tokio::select! { _=stop.changed()=>break, _=tick.tick()=>{} }
        let latest = {
            let mut observations = shared.observations.lock().await;
            if observations.refresh(&shared.config).is_err() {
                observations.latest.clear();
            }
            observations.latest.clone()
        };
        let active = shared.coordinator.lock().await.active();
        for (id, state, started) in active {
            if state == CommandState::Executing {
                continue;
            }
            let request = shared
                .coordinator
                .lock()
                .await
                .request(&id)
                .cloned()
                .ok_or_else(|| anyhow!("lost active request"))?;
            let Some(point) = shared.point_for(&request) else {
                continue;
            };
            if let Some(observation) = latest.get(&request.target().id()) {
                let receipt = shared
                    .coordinator
                    .lock()
                    .await
                    .confirm(
                        &id,
                        observation.clone(),
                        actor.clone(),
                        now(),
                        point.observation_age_ms,
                    )
                    .await?;
                if let Some(receipt) = receipt {
                    shared
                        .publish(
                            request.context().by.as_str(),
                            id.as_str(),
                            Some(receipt),
                            None,
                        )
                        .await;
                    continue;
                }
            }
            if state == CommandState::AwaitingReadback
                && now().get().saturating_sub(started.get())
                    > i64::from(point.write_timeout_ms) + i64::from(point.confirmation_timeout_ms)
            {
                let receipt = shared
                    .coordinator
                    .lock()
                    .await
                    .finish(
                        &id,
                        WriteOutcome::Uncertain,
                        &shared.layout.words.confirmation_expired,
                        actor.clone(),
                        now(),
                    )
                    .await?;
                shared
                    .publish(
                        request.context().by.as_str(),
                        id.as_str(),
                        Some(receipt),
                        None,
                    )
                    .await;
            }
        }
    }
    Ok(())
}

fn admit(
    rates: &mut HashMap<Rate, (Instant, u32)>,
    key: Rate,
    maximum: u32,
    window_ms: u64,
) -> bool {
    let window = rates.entry(key).or_insert((Instant::now(), 0));
    if window.0.elapsed() >= Duration::from_millis(window_ms) {
        *window = (Instant::now(), 0);
    }
    window.1 = window.1.saturating_add(1);
    window.1 <= maximum
}
/// Resolves on Ctrl-C or, on Unix, SIGTERM.
pub async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let Ok(mut terminate) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        else {
            return;
        };
        tokio::select! { _=tokio::signal::ctrl_c()=>{}, _=terminate.recv()=>{} }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rate_windows_are_bounded_and_independent() {
        #![allow(clippy::unwrap_used)]
        let mut rates = HashMap::new();
        let a = || Rate::Target("a".into());
        assert!(admit(&mut rates, a(), 1, 1000));
        assert!(!admit(&mut rates, a(), 1, 1000));
        assert!(admit(&mut rates, Rate::Target("b".into()), 1, 1000));
        rates.get_mut(&a()).unwrap().0 = Instant::now() - Duration::from_secs(2);
        assert!(admit(&mut rates, a(), 1, 1000));
    }
}
