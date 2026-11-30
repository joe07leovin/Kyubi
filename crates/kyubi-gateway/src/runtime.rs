use crate::{
    Alarms,
    config::{Config, Point, PointRules as _},
    now,
    observation::Observations,
    wire,
};
use anyhow::{Result, anyhow};
use kyubi_adapter_contract::adapter_write::{Delivery, IntakeOpen};
use kyubi_command::{CommandCoordinator, CommandState, Dispatch, LedgerLimits, Receipt};
use kyubi_command_contract::command::{CommandContext, CommandId, CommandRequest, CommandReview};
use kyubi_command_contract::write::{WriteDriver, WriteOutcome, WriteTimeout};
use kyubi_core::{ActorId, EdgeId, Hash32, LogId};
use kyubi_wal::{LogMode, Sealing, WalConfig, WalWriter};
use kyubi_write_process::host::{IntakeEvent, PackageDriver, PackageIntake, ResultSender};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, Notify, mpsc, watch};
type Coordinator = CommandCoordinator<WalWriter<Sealing>>;
#[derive(Clone)]
struct Shared {
    uncertain_release_ms: std::num::NonZeroU64,
    config: Arc<Config>,
    policy: kyubi_adapter_contract::configuration::GatewayPolicy,
    digest: Hash32,
    coordinator: Arc<Mutex<Coordinator>>,
    observations: Arc<Mutex<Observations>>,
    sender: ResultSender,
    /// The site's lease, when the box has one: no number, no write.
    lease: Option<Arc<kyubi_lease::keeper::Keeper>>,
}
/// One approved command waiting to be sent, and who approved it (checked again at sending).
#[derive(Clone)]
struct Job {
    id: CommandId,
    approver: ActorId,
}
/// A point's approved commands, oldest approval first, and the bell that wakes its worker.
#[derive(Default)]
struct Queue {
    jobs: Mutex<VecDeque<Job>>,
    bell: Notify,
}
type Queues = HashMap<String, Arc<Queue>>;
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
                self.sender.send(actor, body.to_string())
            )
            .await,
            Ok(Ok(()))
        ) {
            kyubi_fs::say!("result publication unavailable; retry the same id for durable state");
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
/// What the intake task hands the gateway loop.
enum Input {
    Delivery(Delivery),
    /// A message outside the transport's address contract.
    Foreign,
}
pub(crate) async fn run(
    config: Config,
    drivers: Vec<(String, PackageDriver)>,
    settings: kyubi_adapter_contract::configuration::ConfigurationPolicy,
    credentials: &dyn kyubi_credentials::CredentialProvider,
    owners: &kyubi_core::KindOwners,
) -> Result<()> {
    settings.validate()?;
    let policy = settings.gateway;
    let digest = config.digest()?;
    // The lease is checked before anything is opened: the margin rule for the longest write
    // and a witness on a third machine, else this box does not start writing.
    let lease = match &config.lease {
        Some(lease) => {
            let limit = settings
                .runtime
                .runtime_input_max_bytes
                .min(std::num::NonZeroUsize::from(std::num::NonZeroU16::MAX));
            let resolve = |reference: &str| -> std::result::Result<String, String> {
                credentials.validate(reference).map_err(|e| e.to_string())?;
                credentials
                    .resolve(reference, limit)
                    .map(|v| v.expose().to_owned())
                    .map_err(|e| e.to_string())
            };
            let longest = config
                .points
                .iter()
                .map(|p| Duration::from_millis(u64::from(p.write_timeout_ms)))
                .max()
                .unwrap_or_default();
            let witness = lease.witness(&resolve).map_err(|e| anyhow!("lease: {e}"))?;
            Some(Arc::new(
                lease
                    .keeper(witness, longest)
                    .map_err(|e| anyhow!("lease: {e}"))?,
            ))
        }
        None => None,
    };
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
    .plaintext("the gateway process holds no site cipher")
    .policy(settings.storage)
    .owners(owners.clone())
    .build()?;
    let writer = WalWriter::<Sealing>::open(cfg).await?;
    config.persist()?;
    let coordinator = CommandCoordinator::open(
        writer,
        LedgerLimits::new(policy.ledger_capacity.get())
            .ok_or_else(|| anyhow!("invalid capacity"))?,
    )
    .await?;
    let mut coordinator = coordinator;
    // An approval from before this start is never a permit to send: cancel and seal it.
    for receipt in coordinator
        .cancel_unsent(now(), ActorId::new(&config.gateway_user)?)
        .await?
    {
        kyubi_fs::say!(
            "{}: approved before the gateway restarted and never sent; cancelled",
            receipt.latest
        );
    }
    let mut observations =
        Observations::open_with_settings(&config, policy, settings.storage, owners)?;
    // A large existing log catches up over ticks. No stale cache is used on failure.
    if observations.refresh(&config).is_err() {
        observations.latest.clear();
    }
    let launch = config.launches()?.intake.clone();
    let mut intake_settings = config.intake.settings.clone();
    // The gateway's reconnect wait is the default the intake package may override.
    intake_settings.entry("reconnect_ms").or_insert_with(|| {
        toml::Value::Integer(i64::try_from(policy.reconnect_ms.get()).unwrap_or(i64::MAX))
    });
    let mut packaged = PackageIntake::open(
        launch.spec,
        launch.declaration,
        IntakeOpen {
            edge: config.edge.clone(),
            client: format!("{}-gateway", config.edge),
            username: username.expose().to_owned(),
            password: password.expose().to_owned(),
            settings: toml::to_string(&intake_settings)?,
        },
        policy.input_queue,
    )
    .await?;
    let shared = Shared {
        uncertain_release_ms: settings.fault_controls.uncertain_release_ms,
        config: Arc::new(config),
        policy,
        digest,
        coordinator: Arc::new(Mutex::new(coordinator)),
        observations: Arc::new(Mutex::new(observations)),
        sender: packaged.sender(),
        lease,
    };
    let (stop_tx, stop) = watch::channel(false);
    let (input_tx, mut input_rx) = mpsc::channel(policy.input_queue.get());
    let mut transport_stop = stop.clone();
    let transport = tokio::spawn(async move {
        loop {
            let input = tokio::select! {
                _ = transport_stop.changed() => break,
                event = packaged.next() => match event {
                    Some(IntakeEvent::Delivery(delivery)) => Input::Delivery(delivery),
                    Some(IntakeEvent::Foreign) => Input::Foreign,
                    Some(IntakeEvent::Down) => { kyubi_fs::say!("command transport unavailable"); continue },
                    None => { kyubi_fs::say!("command intake package stopped"); break },
                }
            };
            tokio::select! { result = input_tx.send(input) => if result.is_err() {break}, _ = transport_stop.changed() => break }
        }
    });
    let mut workers = Vec::new();
    let mut queues = Queues::new();
    let mut drivers: HashMap<_, _> = drivers.into_iter().collect();
    for point in &shared.config.points {
        let driver = drivers
            .remove(&point.alias)
            .ok_or_else(|| anyhow!("no driver for target {}", point.alias))?;
        let queue = Arc::new(Queue::default());
        queues.insert(point.alias.clone(), queue.clone());
        workers.push(tokio::spawn(worker(
            shared.clone(),
            point.clone(),
            driver,
            queue,
            stop.clone(),
        )));
    }
    let observer = tokio::spawn(observe(shared.clone(), stop.clone()));
    // The lease is renewed on its own task, joined at the end; at the stop it is given up here.
    let keeper = shared.lease.clone().map(|keeper| {
        let mut stopped = stop.clone();
        tokio::spawn(async move {
            keeper
                .run(async move {
                    let _ = stopped.changed().await;
                })
                .await;
        })
    });
    println!(
        "READY gateway {} policy {} (local simulator only)",
        shared.config.edge, digest
    );
    let mut rates: HashMap<String, (Instant, u32)> = HashMap::new();
    let mut health = tokio::time::interval(Duration::from_millis(policy.health_ms.get()));
    let result = loop {
        tokio::select! {
            signal = shutdown_signal() => { break signal.map_err(anyhow::Error::from); },
            input = input_rx.recv() => match input {
                Some(Input::Delivery(delivery)) => if let Err(error) = intake(&shared, &queues, &mut rates, delivery).await { break Err(error); },
                Some(Input::Foreign) => break Err(anyhow!("command transport address contract failed")),
                None => break Err(anyhow!("command intake stopped; audit reconciliation required")),
            },
            _ = health.tick() => {},
        }
        if workers.iter().any(|w| w.is_finished()) || observer.is_finished() {
            break Err(anyhow!(
                "gateway worker stopped; audit reconciliation required"
            ));
        }
    };
    // Stop accepting commands; owned workers finish their bounded attempt first. Approvals
    // still queued are cancelled at the next start.
    drop(queues);
    let _ = stop_tx.send(true);
    for worker in workers {
        worker.await??;
    }
    observer.await??;
    if let Some(keeper) = keeper {
        keeper.await?;
    }
    transport.await?;
    let coordinator = Arc::try_unwrap(shared.coordinator)
        .map_err(|_| anyhow!("audit still borrowed"))?
        .into_inner();
    coordinator.into_store().close().await?;
    result
}
async fn intake(
    shared: &Shared,
    queues: &Queues,
    rates: &mut HashMap<String, (Instant, u32)>,
    delivery: Delivery,
) -> Result<()> {
    let (actor, action) = (delivery.actor.as_str(), delivery.action.as_str());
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
        let target = point.target(shared.config.adapter_of(point))?;
        let value = match (point.is_business(), input.value, &input.parameters) {
            (false, Some(value), None) => {
                kyubi_command_contract::command::value::from_number(target.encoding, value)
            }
            (true, None, Some(_)) => Some(0),
            _ => {
                return shared
                    .refused(
                        actor,
                        &delivery,
                        Some(id),
                        "a device point takes a value, a business point its fields",
                    )
                    .await;
            }
        };
        let Some(value) = value else {
            return shared
                .refused(
                    actor,
                    &delivery,
                    Some(id),
                    "value does not fit the point's datatype",
                )
                .await;
        };
        let request = CommandRequest::new(
            id.clone(),
            target,
            value,
            CommandContext {
                by: ActorId::new(actor)?,
                issued_at: kyubi_core::TimestampMs::new(input.issued_at_ms),
                received_at: now(),
                expires_at: kyubi_core::TimestampMs::new(input.expires_at_ms),
                reason: input.reason,
                policy,
            },
        )
        .and_then(|r| match &input.parameters {
            Some(fields) => r.with_parameters(
                serde_json::to_vec(fields).unwrap_or_default(),
                shared
                    .config
                    .business_limits
                    .map_or(0, |l| l.parameters_bytes.get()),
            ),
            None => Ok(r),
        });
        let request = match request {
            Ok(r) => r,
            Err(_) => {
                return shared
                    .refused(actor, &delivery, Some(id), "invalid request values")
                    .await;
            }
        };
        let result = shared
            .coordinator
            .lock()
            .await
            .submit_one(
                request,
                input.replace,
                ActorId::new(&shared.config.gateway_user)?,
            )
            .await;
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
        let Some(point) = shared.config.points.iter().find(|p| {
            p.target(shared.config.adapter_of(p))
                .is_ok_and(|t| &t == request.target())
        }) else {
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
            state.rate_limit_ok =
                admit_dispatch(rates, &shared.policy, &point.alias, point.writes_per_s);
        }
        let policy = point.policy(&shared.config, shared.digest)?;
        let receipt = shared
            .coordinator
            .lock()
            .await
            .review(
                &id,
                Some(&policy),
                &state,
                ActorId::new(&shared.config.gateway_user)?,
            )
            .await?;
        if receipt.state == CommandState::Approved && !receipt.duplicate {
            // Approved is not sent: the point's worker sends it when the point is free,
            // in approval order, and only before it expires.
            if let Some(queue) = queues.get(&point.alias) {
                queue.jobs.lock().await.push_back(Job {
                    id: id.clone(),
                    approver,
                });
                queue.bell.notify_one();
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
    } else if action == "refuse" && shared.config.approvers.iter().any(|s| s == actor) {
        let input = match serde_json::from_slice::<wire::Approval>(&delivery.payload) {
            Ok(v) => v,
            Err(_) => {
                return shared
                    .refused(actor, &delivery, None, "invalid refusal JSON")
                    .await;
            }
        };
        let Ok(id) = CommandId::new(input.id) else {
            return shared
                .refused(actor, &delivery, None, "invalid refusal id")
                .await;
        };
        if input.policy_digest.parse::<Hash32>().ok() != Some(shared.digest) {
            return shared
                .refused(actor, &delivery, Some(id), "policy digest mismatch")
                .await;
        }
        let result = shared
            .coordinator
            .lock()
            .await
            .refuse(&id, ActorId::new(actor)?, now())
            .await;
        match result {
            Ok(receipt) => {
                let by = shared
                    .coordinator
                    .lock()
                    .await
                    .request(&id)
                    .map(|r| r.context().by.as_str().to_owned())
                    .unwrap_or_default();
                shared.publish(&by, id.as_str(), Some(receipt), None).await;
            }
            Err(kyubi_command::CoordinatorError::UnknownRequest) => {
                return shared
                    .refused(actor, &delivery, Some(id), "unknown request")
                    .await;
            }
            Err(e) => return Err(e.into()),
        }
    } else {
        return shared
            .refused(actor, &delivery, None, "action not permitted for principal")
            .await;
    }
    Ok(())
}
async fn worker(
    shared: Shared,
    point: Point,
    mut driver: PackageDriver,
    queue: Arc<Queue>,
    mut stop: watch::Receiver<bool>,
) -> Result<()> {
    let policy = point.policy(&shared.config, shared.digest)?;
    let actor = ActorId::new(&shared.config.gateway_user)?;
    // The point may free up without a new approval (a read-back confirms an earlier write).
    let mut tick =
        tokio::time::interval(Duration::from_millis(shared.policy.readback_poll_ms.get()));
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            () = queue.bell.notified() => {},
            _ = tick.tick() => {},
        }
        loop {
            let Some(job) = queue.jobs.lock().await.front().cloned() else {
                break;
            };
            let Some(request) = shared.coordinator.lock().await.request(&job.id).cloned() else {
                queue.jobs.lock().await.pop_front();
                continue;
            };
            let state = shared.review(&request, job.approver).await;
            let remaining = request
                .context()
                .expires_at
                .get()
                .saturating_sub(state.now.get())
                .max(1);
            let ms = u32::try_from(remaining)
                .unwrap_or(u32::MAX)
                .min(point.write_timeout_ms);
            let budget = WriteTimeout::from_millis(ms).ok_or_else(|| anyhow!("invalid budget"))?;
            let decided = shared
                .coordinator
                .lock()
                .await
                .dispatch(&job.id, Some(&policy), &state, actor.clone(), budget)
                .await?;
            let by = request.context().by.as_str();
            match decided {
                Dispatch::Wait => break,
                Dispatch::Done(receipt) => {
                    queue.jobs.lock().await.pop_front();
                    if !receipt.duplicate {
                        shared
                            .publish(by, job.id.as_str(), Some(receipt), None)
                            .await;
                    }
                }
                Dispatch::Send(receipt, operation) => {
                    queue.jobs.lock().await.pop_front();
                    shared
                        .publish(by, job.id.as_str(), Some(receipt), None)
                        .await;
                    // Audit N02: a write starts only under a held lease, carrying its generation;
                    // without one it is not sent at all.
                    let fenced = match &shared.lease {
                        Some(lease) => match lease.may_write() {
                            Some(generation) => {
                                driver.set_fence(generation);
                                false
                            }
                            None => true,
                        },
                        None => false,
                    };
                    let outcome = if fenced {
                        kyubi_fs::say!(
                            "{}: not sent: this box does not hold the site's lease",
                            job.id.as_str()
                        );
                        WriteOutcome::NotSent(kyubi_command_contract::write::NotSentReason::Fenced)
                    } else {
                        tokio::time::timeout(budget.duration(), driver.write(&operation))
                            .await
                            .unwrap_or(WriteOutcome::Uncertain)
                    };
                    // An id longer than the setting cannot be read back: uncertain, never claimed.
                    let outcome = match outcome {
                        WriteOutcome::Created(id)
                            if shared
                                .config
                                .business_limits
                                .is_none_or(|l| id.len() > l.external_id_bytes.get()) =>
                        {
                            WriteOutcome::Uncertain
                        }
                        other => other,
                    };
                    let receipt = shared
                        .coordinator
                        .lock()
                        .await
                        .finish(
                            &job.id,
                            outcome,
                            if point.is_business() {
                                "one attempt; the created record's id is read back next"
                            } else {
                                "one native attempt; source read-back required"
                            },
                            actor.clone(),
                            now(),
                        )
                        .await?;
                    shared
                        .publish(by, job.id.as_str(), Some(receipt), None)
                        .await;
                }
            }
        }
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
        let expired = shared
            .coordinator
            .lock()
            .await
            .cancel_expired(now(), actor.clone())
            .await?;
        for receipt in expired {
            kyubi_fs::say!("{}: not sent before it expired; cancelled", receipt.latest);
            let found = shared.coordinator.lock().await.request_of(&receipt);
            if let Some((by, id)) = found {
                shared.publish(&by, &id, Some(receipt), None).await;
            }
        }
        for receipt in released {
            // The durable manual-check record carries the reason; result publication
            // continues to say Uncertain, never successful or failed.
            kyubi_fs::say!(
                "{}: uncertain target released; a person must check the machine; command will not be resent",
                receipt.latest
            );
        }
        let (latest, created) = {
            let mut observations = shared.observations.lock().await;
            if observations.refresh(&shared.config).is_err() {
                observations.latest.clear();
            }
            (observations.latest.clone(), observations.created.clone())
        };
        settle(&shared, &latest, &created, &actor).await?;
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
            let Some(point) = shared.config.points.iter().find(|p| {
                p.target(shared.config.adapter_of(p))
                    .is_ok_and(|t| &t == request.target())
            }) else {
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

/// After the read-back: whether each written point's process value followed (reached, or not
/// in time; an alarm when the point asks for one).
async fn settle(
    shared: &Shared,
    latest: &HashMap<kyubi_core::ChannelId, kyubi_command_contract::command::CommandObservation>,
    created: &HashMap<(String, String), kyubi_core::RecordRef>,
    actor: &ActorId,
) -> Result<()> {
    let settling = shared.coordinator.lock().await.settling();
    let awaiting: HashMap<_, _> = shared
        .coordinator
        .lock()
        .await
        .awaiting_record()
        .into_iter()
        .map(|(id, external, _)| (id, external))
        .collect();
    for (id, channel, _) in settling {
        let Some(point) = shared.config.points.iter().find(|p| {
            p.target(shared.config.adapter_of(p))
                .is_ok_and(|t| t.id() == channel)
        }) else {
            continue;
        };
        // A business point: reached when the reader recorded the id the system gave.
        if point.is_business() {
            let found = awaiting.get(&id).and_then(|external| {
                Some((
                    external,
                    created.get(&(point.alias.clone(), external.clone()))?,
                ))
            });
            let receipt = match found {
                Some((external, record)) => {
                    shared
                        .coordinator
                        .lock()
                        .await
                        .found(&id, record.clone(), external, actor.clone(), now())
                        .await?
                }
                None => {
                    shared
                        .coordinator
                        .lock()
                        .await
                        .settle(&id, None, 0.0, point.settle_ms, actor.clone(), now())
                        .await?
                }
            };
            if let Some(receipt) = receipt {
                if receipt.state == CommandState::NotReached && point.alarm_not_reached {
                    kyubi_fs::say!(
                        "write alarm: {} on {}: the business system named a record the reader did not record within {} ms",
                        id.as_str(),
                        point.alias,
                        point.settle_ms
                    );
                }
                let by = shared.coordinator.lock().await.request_of(&receipt);
                if let Some((by, id)) = by {
                    shared.publish(&by, &id, Some(receipt), None).await;
                }
            }
            continue;
        }
        let adapter = shared.config.adapter_of(point);
        let Some(Ok(pv)) = point.pv_target(adapter) else {
            continue;
        };
        let receipt = shared
            .coordinator
            .lock()
            .await
            .settle(
                &id,
                latest.get(&pv.id()).cloned().map(|o| (o, pv.encoding)),
                point.tolerance,
                point.settle_ms,
                actor.clone(),
                now(),
            )
            .await?;
        let Some(receipt) = receipt else { continue };
        if receipt.state == CommandState::NotReached && point.alarm_not_reached {
            kyubi_fs::say!(
                "write alarm: {} on {} was written but the process value did not follow within {} ms",
                id.as_str(),
                point.alias,
                point.settle_ms
            );
        }
        let by = shared.coordinator.lock().await.request_of(&receipt);
        if let Some((by, id)) = by {
            shared.publish(&by, &id, Some(receipt), None).await;
        }
    }
    Ok(())
}

fn admit_dispatch(
    rates: &mut HashMap<String, (Instant, u32)>,
    policy: &kyubi_adapter_contract::configuration::GatewayPolicy,
    alias: &str,
    target_per_s: u32,
) -> bool {
    admit(rates, "gateway-dispatch", policy.dispatch_per_s.get())
        && admit(rates, &format!("target:{alias}"), target_per_s)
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
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn dispatch_uses_captured_global_budget_and_preserves_each_target_ceiling() {
        let mut policy = kyubi_adapter_contract::configuration::GatewayPolicy {
            dispatch_per_s: std::num::NonZeroU32::new(2).unwrap(),
            ..Default::default()
        };
        let mut rates = HashMap::new();
        assert!(admit_dispatch(&mut rates, &policy, "a", 4));
        assert!(admit_dispatch(&mut rates, &policy, "b", 4));
        assert!(
            !admit_dispatch(&mut rates, &policy, "c", 4),
            "ignored non-default global budget"
        );
        rates.clear();
        policy.dispatch_per_s = std::num::NonZeroU32::new(4).unwrap();
        assert!(admit_dispatch(&mut rates, &policy, "a", 1));
        assert!(
            !admit_dispatch(&mut rates, &policy, "a", 1),
            "weakened per-target budget"
        );
        assert!(admit_dispatch(&mut rates, &policy, "b", 1));
    }

    #[test]
    fn global_dispatch_setting_round_trips_and_invalid_values_refuse() {
        let mut policy = kyubi_config::bootstrap_policy().unwrap();
        policy.gateway.dispatch_per_s = std::num::NonZeroU32::new(3).unwrap();
        policy.validate().unwrap();
        let bytes = serde_json::to_vec(&policy).unwrap();
        let captured: kyubi_adapter_contract::configuration::ConfigurationPolicy =
            serde_json::from_slice(&bytes).unwrap();
        assert_eq!(captured.gateway.dispatch_per_s.get(), 3);
        let mut bad = serde_json::to_value(policy).unwrap();
        bad["gateway"]["dispatch_per_s"] = 0.into();
        assert!(
            serde_json::from_value::<kyubi_adapter_contract::configuration::ConfigurationPolicy>(
                bad
            )
            .is_err()
        );
        let above = u32::try_from(policy.admission.max_capacity.get())
            .unwrap()
            .checked_add(1)
            .unwrap();
        policy.gateway.dispatch_per_s = std::num::NonZeroU32::new(above).unwrap();
        assert!(policy.validate().is_err());
    }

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
