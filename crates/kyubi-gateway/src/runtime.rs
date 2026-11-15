use crate::{
    Alarms,
    config::{Config, Point},
    now,
    observation::Observations,
    wire,
};
use anyhow::{Result, anyhow};
use kyubi_command::{
    CommandCoordinator, CommandState, LedgerLimits, NativeWrite, NotSentReason, Receipt,
    WriteDriver, WriteOutcome, WriteTimeout,
};
use kyubi_command_mqtt::{CommandMqtt, Delivery, ResultSender};
use kyubi_core::command::{CommandContext, CommandId, CommandRequest, CommandReview};
use kyubi_core::{ActorId, EdgeId, Hash32, LogId};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, mpsc, watch};
type Coordinator = CommandCoordinator<WalWriter<Sealing>>;
#[derive(Clone)]
struct Shared {
    uncertain_release_ms: std::num::NonZeroU64,
    config: Arc<Config>,
    policy: kyubi_core::configuration::GatewayPolicy,
    digest: Hash32,
    coordinator: Arc<Mutex<Coordinator>>,
    observations: Arc<Mutex<Observations>>,
    sender: ResultSender,
}
struct Job {
    operation: NativeWrite,
    approver: ActorId,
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
    async fn publish(&self, actor: &str, id: &str, receipt: Option<Receipt>, error: Option<&str>) {
        let body = serde_json::json!({"id": id, "state": receipt.as_ref().map(|r|format!("{:?}",r.state)),
            "recordRef": receipt.as_ref().map(|r|r.latest.to_string()), "requestRef": receipt.as_ref().map(|r|r.request.to_string()),
            "duplicate": receipt.as_ref().map(|r|r.duplicate), "error": error, "policyDigest":self.digest.to_string()});
        println!("{body}");
        if !matches!(
            tokio::time::timeout(
                Duration::from_millis(self.policy.result_timeout_ms.get()),
                self.sender
                    .send(&self.config.edge, actor, body.to_string().into_bytes())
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
pub(crate) async fn run(
    config: Config,
    settings: kyubi_core::configuration::ConfigurationPolicy,
    credentials: &dyn kyubi_core::credentials::CredentialProvider,
) -> Result<()> {
    settings.validate()?;
    let policy = settings.gateway;
    let digest = config.digest()?;
    let (username, password) = config.credentials(
        credentials,
        settings
            .runtime
            .runtime_input_max_bytes
            .min(std::num::NonZeroUsize::from(std::num::NonZeroU16::MAX)),
    )?;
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
        LedgerLimits::new(policy.ledger_capacity.get())
            .ok_or_else(|| anyhow!("invalid capacity"))?,
    )
    .await?;
    let mut observations = Observations::open_with_settings(&config, policy, settings.storage)?;
    // A large existing log catches up over ticks. No stale cache is used on failure.
    if observations.refresh(&config).is_err() {
        observations.latest.clear();
    }
    let mut mqtt = CommandMqtt::local(
        &config.broker_host,
        config.broker_port,
        &format!("{}-gateway", config.edge),
        username.expose(),
        password.expose(),
        &config.edge,
    )
    .await?
    .with_topics(config.topics.clone(), &config.edge)?;
    let shared = Shared {
        uncertain_release_ms: settings.fault_controls.uncertain_release_ms,
        config: Arc::new(config),
        policy,
        digest,
        coordinator: Arc::new(Mutex::new(coordinator)),
        observations: Arc::new(Mutex::new(observations)),
        sender: mqtt.sender(),
    };
    let (stop_tx, stop) = watch::channel(false);
    let (input_tx, mut input_rx) = mpsc::channel(policy.input_queue.get());
    let mut transport_stop = stop.clone();
    let transport = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = transport_stop.changed() => break,
                event = mqtt.next() => match event {
                    Ok(Some(delivery)) => { tokio::select! { result = input_tx.send(delivery) => if result.is_err() {break}, _ = transport_stop.changed() => break } },
                    Ok(None) => {},
                    Err(_) => { eprintln!("command broker unavailable"); tokio::select! { _ = tokio::time::sleep(Duration::from_millis(policy.reconnect_ms.get())) => {}, _ = transport_stop.changed() => break } }
                }
            }
        }
    });
    let mut workers = Vec::new();
    let mut queues = HashMap::new();
    for point in &shared.config.points {
        let (tx, rx) = mpsc::channel(1);
        queues.insert(point.alias.clone(), tx);
        workers.push(tokio::spawn(worker(shared.clone(), point.clone(), rx)));
    }
    let observer = tokio::spawn(observe(shared.clone(), stop.clone()));
    println!(
        "READY gateway {} policy {} (local simulator only)",
        shared.config.edge, digest
    );
    let mut rates: HashMap<String, (Instant, u32)> = HashMap::new();
    let mut health = tokio::time::interval(Duration::from_millis(policy.health_ms.get()));
    let result = loop {
        tokio::select! {
            signal = shutdown_signal() => { break signal.map_err(anyhow::Error::from); },
            Some(delivery) = input_rx.recv() => {
                if let Err(error) = intake(&shared, &queues, &mut rates, delivery).await { break Err(error); }
            },
            _ = health.tick() => {},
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
async fn intake(
    shared: &Shared,
    queues: &HashMap<String, mpsc::Sender<Job>>,
    rates: &mut HashMap<String, (Instant, u32)>,
    delivery: Delivery,
) -> Result<()> {
    let (actor, action) = shared
        .config
        .topics
        .request_parts(&delivery.topic, &shared.config.edge)
        .ok_or_else(|| anyhow!("broker ACL/topic contract failed"))?;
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
                "unknown principal",
            )
            .await;
    }
    let window = rates
        .entry(actor.to_string())
        .or_insert((Instant::now(), 0));
    if window.0.elapsed() >= Duration::from_secs(1) {
        *window = (Instant::now(), 0);
    }
    window.1 += 1;
    if delivery.retained || delivery.payload.len() > 4096 || window.1 > 20 {
        return shared
            .refused(
                actor,
                &delivery,
                None,
                "retained, oversized or rate-limited input",
            )
            .await;
    }
    if action == "request" && shared.config.requesters.iter().any(|s| s == actor) {
        let parsed = serde_json::from_slice::<wire::Request>(&delivery.payload);
        let input = match parsed {
            Ok(v) => v,
            Err(_) => {
                return shared
                    .refused(actor, &delivery, None, "invalid request JSON")
                    .await;
            }
        };
        let id = match CommandId::new(input.id) {
            Ok(id) => id,
            Err(_) => {
                return shared
                    .refused(actor, &delivery, None, "invalid request id")
                    .await;
            }
        };
        let Some(point) = shared
            .config
            .points
            .iter()
            .find(|p| p.alias == input.target)
        else {
            return shared
                .refused(actor, &delivery, Some(id), "target not allowlisted")
                .await;
        };
        let policy = match input.policy_digest.parse::<Hash32>() {
            Ok(p) if p == shared.digest => p,
            _ => {
                return shared
                    .refused(actor, &delivery, Some(id), "policy digest mismatch")
                    .await;
            }
        };
        let request = CommandRequest::new(
            id.clone(),
            point.target()?,
            input.value,
            CommandContext {
                by: ActorId::new(actor)?,
                issued_at: kyubi_core::TimestampMs::new(input.issued_at_ms),
                received_at: now(),
                expires_at: kyubi_core::TimestampMs::new(input.expires_at_ms),
                reason: input.reason,
                policy,
            },
        );
        let request = match request {
            Ok(r) => r,
            Err(_) => {
                return shared
                    .refused(actor, &delivery, Some(id), "invalid request values")
                    .await;
            }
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
                    .refused(
                        actor,
                        &delivery,
                        Some(id),
                        "id conflict or identity capacity reached",
                    )
                    .await;
            }
            Err(e) => return Err(e.into()),
        }
    } else if action == "approve" && shared.config.approvers.iter().any(|s| s == actor) {
        let input = match serde_json::from_slice::<wire::Approval>(&delivery.payload) {
            Ok(v) => v,
            Err(_) => {
                return shared
                    .refused(actor, &delivery, None, "invalid approval JSON")
                    .await;
            }
        };
        let id = match CommandId::new(input.id) {
            Ok(id) => id,
            Err(_) => {
                return shared
                    .refused(actor, &delivery, None, "invalid approval id")
                    .await;
            }
        };
        if input.policy_digest.parse::<Hash32>().ok() != Some(shared.digest) {
            return shared
                .refused(actor, &delivery, Some(id), "policy digest mismatch")
                .await;
        }
        let request = shared.coordinator.lock().await.request(&id).cloned();
        let Some(request) = request else {
            return shared
                .refused(actor, &delivery, Some(id), "unknown request")
                .await;
        };
        let Some(point) = shared
            .config
            .points
            .iter()
            .find(|p| p.target().is_ok_and(|t| &t == request.target()))
        else {
            return shared
                .refused(actor, &delivery, Some(id), "target no longer allowlisted")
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
            state.rate_limit_ok = admit(rates, "gateway-dispatch", 10)
                && admit(rates, &format!("target:{}", point.alias), 4);
        }
        let policy = point.policy(&shared.config, shared.digest)?;
        let timeout = WriteTimeout::from_millis(point.write_timeout_ms)
            .ok_or_else(|| anyhow!("invalid timeout"))?;
        let (receipt, operation) = shared
            .coordinator
            .lock()
            .await
            .begin(
                &id,
                Some(&policy),
                &state,
                ActorId::new(&shared.config.gateway_user)?,
                timeout,
            )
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
                        "worker unavailable",
                        ActorId::new(&shared.config.gateway_user)?,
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
            .refused(actor, &delivery, None, "action not permitted for principal")
            .await;
    }
    Ok(())
}
async fn worker(shared: Shared, point: Point, mut input: mpsc::Receiver<Job>) -> Result<()> {
    let mut driver = kyubi_opcua_write::OpcUaWriteDriver::demo_with_settings(
        point.endpoint.clone(),
        point.target()?,
        shared.config.pki_dir.join(&point.alias),
        true,
        shared.config.operating_settings(),
    )?;
    let policy = point.policy(&shared.config, shared.digest)?;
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
            let budget = WriteTimeout::from_millis(ms).ok_or_else(|| anyhow!("invalid budget"))?;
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
                "one native attempt; source read-back required",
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
        let released = shared
            .coordinator
            .lock()
            .await
            .release_uncertain(now(), shared.uncertain_release_ms, actor.clone())
            .await?;
        for receipt in released {
            // The durable manual-check record carries the reason; result publication
            // continues to say Uncertain, never successful or failed.
            eprintln!(
                "{}: uncertain target released; a person must check the machine; command will not be resent",
                receipt.latest
            );
        }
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
            let Some(point) = shared
                .config
                .points
                .iter()
                .find(|p| p.target().is_ok_and(|t| &t == request.target()))
            else {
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
                    > i64::from(point.write_timeout_ms + point.confirmation_timeout_ms)
            {
                let receipt = shared
                    .coordinator
                    .lock()
                    .await
                    .finish(
                        &id,
                        WriteOutcome::Uncertain,
                        "normal-source confirmation deadline expired; uncertain until manual check",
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

fn admit(rates: &mut HashMap<String, (Instant, u32)>, key: &str, maximum: u32) -> bool {
    let window = rates.entry(key.into()).or_insert((Instant::now(), 0));
    if window.0.elapsed() >= Duration::from_secs(1) {
        *window = (Instant::now(), 0);
    }
    window.1 = window.1.saturating_add(1);
    window.1 <= maximum
}
async fn shutdown_signal() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        tokio::select! { result=tokio::signal::ctrl_c()=>result, _=terminate.recv()=>Ok(()) }
    }
    #[cfg(not(unix))]
    {
        tokio::signal::ctrl_c().await
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rate_windows_are_bounded_and_independent() {
        let mut rates = HashMap::new();
        assert!(admit(&mut rates, "target:a", 1));
        assert!(!admit(&mut rates, "target:a", 1));
        assert!(admit(&mut rates, "target:b", 1));
        rates.get_mut("target:a").unwrap().0 = Instant::now() - Duration::from_secs(2);
        assert!(admit(&mut rates, "target:a", 1));
    }
}
