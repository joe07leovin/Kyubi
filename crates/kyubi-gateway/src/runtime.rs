use crate::{
    Alarms,
    config::{Config, Point, PointRules as _},
    now,
    observation::Observations,
    ownership,
    trust::{self, Trust},
    wire,
};
use anyhow::{Result, anyhow};
use kyubi_adapter_contract::adapter_write::{Assertion, Delivery, IntakeOpen};
use kyubi_command::{CommandCoordinator, Dispatch, LedgerLimits, Receipt};
use kyubi_command_contract::command::{
    CommandContext, CommandId, CommandObservation, CommandPolicy, CommandRefusal, CommandRequest,
    CommandReview,
};
use kyubi_command_contract::command_execution::CommandState;
use kyubi_command_contract::write::{
    Expected, FencePair, Fencing, NotSentReason, Refusal, WriteDriver, WriteOutcome, WriteTimeout,
};
use kyubi_core::{ActorId, EdgeId, Hash32, LogId};
use kyubi_security::approval::digest::Purpose;
use kyubi_security::approval::ownership::CommissionResult;
use kyubi_security::approval::policy::{OnDrop, Owner};
use kyubi_security::approval::trust::{TrustEvent, TrustState};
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
    /// The approval trust rebuilt from the sealed records (hole 63).
    trust: Trust,
    /// Largest signed approval policy file read.
    policy_limit: std::num::NonZeroUsize,
    /// The last policy file refusal, said once.
    policy_refusal: Arc<std::sync::Mutex<Option<String>>>,
    /// This box's name at the witness and the witness's clock drift (the skew of an unfenced
    /// write's window), when it has a lease.
    holder: Option<(String, u64)>,
    /// How the other box's write log copy is read (hole 31): its storage settings and owners.
    storage: kyubi_adapter_contract::configuration::StoragePolicy,
    owners: kyubi_core::KindOwners,
    /// The other box's copy as last carried over: a held tenure reads it again when it changed.
    peer_copy: crate::peer::Watch,
}
/// One approved command waiting to be sent, who approved it and under which approval policy
/// (checked again at sending).
#[derive(Clone)]
struct Job {
    id: CommandId,
    approver: ActorId,
    approval: [u8; 32],
}
/// A point's approved commands, oldest approval first, the commissioning asked for (one at a
/// time), and the bell that wakes its worker.
#[derive(Default)]
struct Queue {
    jobs: Mutex<VecDeque<Job>>,
    commission: Mutex<Option<Commission>>,
    bell: Notify,
}
/// A signed commissioning of a point, sealed as it came in; the point's worker carries it out.
#[derive(Clone)]
struct Commission {
    actor: String,
}
type Queues = HashMap<String, Arc<Queue>>;
impl Shared {
    /// No write may go: the kill switch engaged by a sealed record or by the file asking (the
    /// next tick seals it), a recovery not yet acknowledged, or a policy record set aside.
    fn kill_engaged(&self) -> bool {
        trust::lock(&self.trust).writes_blocked() || self.config.kill_file_engages()
    }
    /// Seal one trust event in the write log, in order with the commands. It is checked against
    /// the state again right before the append, under the coordinator: `Ok(Err(reason))` when it
    /// no longer holds (a policy sealed meanwhile, say); nothing is appended then.
    async fn seal(&self, event: TrustEvent) -> Result<std::result::Result<(), String>> {
        let record = trust::record(event)?;
        match self.coordinator.lock().await.seal(record).await {
            Ok(()) => Ok(Ok(())),
            Err(kyubi_command::CoordinatorError::Refused(reason)) => Ok(Err(reason)),
            Err(error) => Err(error.into()),
        }
    }
    /// The point's command policy, with who may ask and approve as the policy in force says.
    fn command_policy(&self, point: &Point) -> Result<CommandPolicy> {
        let roles = trust::roles(&trust::lock(&self.trust), point);
        point.policy(&self.config, self.digest, &roles)
    }
    async fn review(&self, request: &CommandRequest, approver: ActorId) -> CommandReview {
        CommandReview {
            now: now(),
            authenticated_requester: Some(request.context().by.clone()),
            approver: Some(approver),
            kill_switch: Some(self.kill_engaged()),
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
        self.publish_with(actor, id, receipt, error, None).await;
    }
    /// A result with how the write proves itself at the controller: `proven` (a fence form),
    /// or `assumed` with the window an older box's write could still land in (hole 31).
    async fn publish_with(
        &self,
        actor: &str,
        id: &str,
        receipt: Option<Receipt>,
        error: Option<&str>,
        proof: Option<&Proof>,
    ) {
        let mut body = serde_json::json!({"id": id, "state": receipt.as_ref().map(|r|format!("{:?}",r.state)),
            "recordRef": receipt.as_ref().map(|r|r.latest.to_string()), "requestRef": receipt.as_ref().map(|r|r.request.to_string()),
            "duplicate": receipt.as_ref().map(|r|r.duplicate), "error": error, "policyDigest":self.digest.to_string()});
        if let (Some(proof), Some(fields)) = (proof, body.as_object_mut()) {
            fields.insert("proof".into(), proof.json());
        }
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
    let config = Arc::new(config);
    // The approval trust replays with the commands, every record checked again; one that does
    // not hold is set aside with its reason, and only what it decided is lost (hole 63).
    let trust: Trust = Arc::new(std::sync::Mutex::new(TrustState::new(
        policy.ledger_capacity,
    )));
    let coordinator = CommandCoordinator::open_with(
        writer,
        LedgerLimits::new(policy.ledger_capacity.get())
            .ok_or_else(|| anyhow!("invalid capacity"))?,
        Some(Box::new(trust::Side {
            trust: trust.clone(),
            subject: trust::subject_of(config.clone()),
        })),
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
    let policy_limit = settings
        .runtime
        .runtime_input_max_bytes
        .min(std::num::NonZeroUsize::from(std::num::NonZeroU16::MAX));
    // The signed approval policy: the sealed one, or exactly the next valid one; anything else
    // (unsigned, wrongly signed, older, skipped) and the gateway does not start. A fresh log
    // on a gateway whose root is pinned is not trusted on first use again.
    trust::pinned_root(
        &config.write_dir.with_extension("policies"),
        &trust::lock(&trust),
        policy_limit,
    )
    .map_err(|e| anyhow!("refusing to start: {e}"))?;
    let next = trust::next_policy(&trust::lock(&trust), &config, policy_limit, now().get());
    match next {
        None => {}
        Some(Ok(event)) => coordinator.seal(trust::record(event)?).await?,
        Some(Err(error)) => return Err(anyhow!("refusing to start: {error}")),
    }
    trust::pinned_root(
        &config.write_dir.with_extension("policies"),
        &trust::lock(&trust),
        policy_limit,
    )
    .map_err(|e| anyhow!("refusing to start: {e}"))?;
    trust::covered(&trust::lock(&trust), &config)?;
    // Hole 31: what the other box's write log holds (its holds, its commissionings) is carried
    // into this one. Its generations are carried at each new tenure, up to what the witness
    // confirmed then: no witness has confirmed anything yet.
    if let Some(peer) = &config.peer_write_log {
        crate::peer::carry_over(
            &mut coordinator,
            &trust,
            peer,
            settings.storage,
            owners,
            policy.observation_rows,
            0,
        )
        .await?;
    }
    if let Some(lease) = &lease {
        lease.set_floor(trust::lock(&trust).ownership().highest_tenure());
    }
    println!("{}", trust::ownership_line(&trust::lock(&trust)));
    // No kill-switch record yet: the first start engages it; the file may ask to engage too.
    let first = {
        let state = trust::lock(&trust);
        if state.kill_recorded() {
            None
        } else {
            trust::engage(&state, &config.gateway_user, "first start", now().get())
        }
    };
    if let Some(event) = first {
        coordinator.seal(trust::record(event)?).await?;
    }
    if config.kill_file_engages() {
        let event = trust::engage(
            &trust::lock(&trust),
            &config.gateway_user,
            "kill switch file",
            now().get(),
        );
        if let Some(event) = event {
            coordinator.seal(trust::record(event)?).await?;
        }
    }
    persist_approval(&config, &trust::lock(&trust))?;
    println!("{}", trust::kill_line(&trust::lock(&trust)));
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
        config,
        policy,
        digest,
        coordinator: Arc::new(Mutex::new(coordinator)),
        observations: Arc::new(Mutex::new(observations)),
        sender: packaged.sender(),
        lease,
        trust,
        policy_limit,
        policy_refusal: Arc::new(std::sync::Mutex::new(None)),
        holder: None,
        storage: settings.storage,
        owners: owners.clone(),
        peer_copy: crate::peer::Watch::default(),
    };
    let shared = Shared {
        holder: shared
            .config
            .lease
            .as_ref()
            .map(|l| (l.me.clone(), l.drift_ms)),
        ..shared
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
    // A name is only a label: who it is, is the signed policy's to say, and a signature's.
    let known = trust::lock(&shared.trust).policy().is_some_and(|p| {
        p.person(actor).is_some() || p.unsigned_requesters.iter().any(|r| r == actor)
    });
    if !known {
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
    match action {
        "request" => request(shared, delivery).await,
        "approve" => decide(shared, queues, rates, delivery, Purpose::Approve).await,
        "refuse" => decide(shared, queues, rates, delivery, Purpose::Refuse).await,
        "engage-kill" => {
            let event = trust::engage(
                &trust::lock(&shared.trust),
                actor,
                "asked to engage",
                now().get(),
            );
            if let Some(event) = event
                && let Err(reason) = shared.seal(event).await?
            {
                eprintln!("kill switch engage not sealed: {reason}");
            }
            println!("{}", trust::kill_line(&trust::lock(&shared.trust)));
            Ok(())
        }
        "clear-kill" => clear(shared, delivery).await,
        "acknowledge-recovery" => acknowledge(shared, delivery).await,
        "release" => release(shared, delivery).await,
        "commission" => commission(shared, queues, delivery).await,
        _ => {
            shared
                .refused(actor, &delivery, None, "action not permitted for principal")
                .await
        }
    }
}

/// The key signature a signed action carries (never the front door's countersignature).
fn key_signature(
    delivery: &Delivery,
) -> Option<&kyubi_adapter_contract::adapter_write::KeySignature> {
    match &delivery.assertion {
        Some(Assertion::Key(signature)) => Some(signature),
        _ => None,
    }
}

async fn request(shared: &Shared, delivery: Delivery) -> Result<()> {
    let actor = delivery.actor.as_str();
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
    // A person asks with their key; a program the policy names asks unsigned. The same id
    // handed over again is the same command: its signature was checked the first time.
    let unsigned = trust::lock(&shared.trust)
        .policy()
        .is_some_and(|p| p.unsigned_requesters.iter().any(|r| r == actor));
    let known = shared.coordinator.lock().await.request(&id).is_some();
    if !unsigned && !known {
        let event = {
            let state = trust::lock(&shared.trust);
            let Some(approval) = state.policy_digest() else {
                return Err(anyhow!("no approval policy sealed"));
            };
            match &delivery.assertion {
                Some(assertion) => state.signed(
                    id.as_str(),
                    &point.alias,
                    Purpose::Request,
                    &trust::subject(point, &request, &approval),
                    assertion.clone(),
                    now().get(),
                ),
                None => Err("a person's request needs their security key's signature".into()),
            }
        };
        let event = match event {
            Ok(TrustEvent::Signed { person, .. }) if person != actor => {
                Err(format!("the signing key is not the key of {actor}"))
            }
            other => other,
        };
        let event = match event {
            Ok(event) => shared.seal(event).await?,
            Err(reason) => Err(reason),
        };
        match event {
            Ok(()) => {}
            Err(reason) => {
                return shared
                    .refused(
                        actor,
                        &delivery,
                        Some(id),
                        &format!("request refused: {reason}"),
                    )
                    .await;
            }
        }
    }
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
                .await;
            Ok(())
        }
        Err(
            kyubi_command::CoordinatorError::Conflict | kyubi_command::CoordinatorError::Capacity,
        ) => {
            shared
                .refused(
                    actor,
                    &delivery,
                    Some(id),
                    "id conflict or identity capacity reached",
                )
                .await
        }
        Err(e) => Err(e.into()),
    }
}

/// An approval or a refusal: believed only from a signature by a key in the policy in force,
/// over the digest of the request exactly as sealed, by a person who may decide for the point's
/// class and is not the requester. A class needing several approvers waits for that many
/// distinct people.
async fn decide(
    shared: &Shared,
    queues: &Queues,
    rates: &mut HashMap<String, (Instant, u32)>,
    delivery: Delivery,
    purpose: Purpose,
) -> Result<()> {
    let actor = delivery.actor.as_str();
    let what = if purpose == Purpose::Approve {
        "approval"
    } else {
        "refusal"
    };
    let Ok(input) = serde_json::from_slice::<wire::Approval>(&delivery.payload) else {
        return shared
            .refused(actor, &delivery, None, "invalid approval JSON")
            .await;
    };
    let Ok(id) = CommandId::new(input.id) else {
        return shared
            .refused(actor, &delivery, None, "invalid approval id")
            .await;
    };
    if input.policy_digest.parse::<Hash32>().ok() != Some(shared.digest) {
        return shared
            .refused(actor, &delivery, Some(id), "policy digest mismatch")
            .await;
    }
    let (request, receipt) = {
        let coordinator = shared.coordinator.lock().await;
        (coordinator.request(&id).cloned(), coordinator.lookup(&id))
    };
    let (Some(request), Some(receipt)) = (request, receipt) else {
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
    let by = request.context().by.as_str().to_owned();
    // Decided already: the same answer again, nothing new (a replay changes nothing).
    if receipt.state != CommandState::Pending {
        let again = Receipt {
            duplicate: true,
            ..receipt
        };
        shared.publish(&by, id.as_str(), Some(again), None).await;
        return Ok(());
    }
    if actor == by {
        return shared
            .refused(
                actor,
                &delivery,
                Some(id),
                "the requester cannot decide on their own request",
            )
            .await;
    }
    let (event, needed, approval) = {
        let state = trust::lock(&shared.trust);
        let Some(approval) = state.policy_digest() else {
            return Err(anyhow!("no approval policy sealed"));
        };
        let needed = state
            .policy()
            .and_then(|p| p.class_of(&point.alias))
            .map_or(u32::MAX, |c| c.approvers);
        let event = match &delivery.assertion {
            None => Err(format!(
                "an {what} needs the approver's security key signature"
            )),
            Some(assertion) => state.signed(
                id.as_str(),
                &point.alias,
                purpose,
                &trust::subject(point, &request, &approval),
                assertion.clone(),
                now().get(),
            ),
        };
        (event, needed, approval)
    };
    let event = match event {
        Ok(TrustEvent::Signed { person, .. }) if person != actor => {
            Err(format!("the signing key is not the key of {actor}"))
        }
        other => other,
    };
    let event = match event {
        Ok(event) => event,
        Err(reason) => {
            return shared
                .refused(
                    actor,
                    &delivery,
                    Some(id),
                    &format!("{what} refused: {reason}"),
                )
                .await;
        }
    };
    let weaker = matches!(event, TrustEvent::Signed { weaker: true, .. });
    if let Err(reason) = shared.seal(event).await? {
        return shared
            .refused(
                actor,
                &delivery,
                Some(id),
                &format!("{what} refused: {reason}"),
            )
            .await;
    }
    let approver = ActorId::new(actor)?;
    if purpose == Purpose::Refuse {
        let receipt = shared
            .coordinator
            .lock()
            .await
            .refuse(&id, approver, now())
            .await?;
        shared.publish(&by, id.as_str(), Some(receipt), None).await;
        return Ok(());
    }
    // Distinct people approving under the policy in force, never the requester; the front
    // door's countersignature is at most one of them (the trust refuses a second).
    let counted = trust::lock(&shared.trust)
        .signers(id.as_str())
        .iter()
        .filter(|s| s.purpose == Purpose::Approve && s.policy == approval && s.person != by)
        .map(|s| s.person.as_str())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    if usize::try_from(needed).is_ok_and(|n| counted < n) {
        let note = format!(
            "approval {counted} of {needed} counted{}; waiting for another approver",
            if weaker {
                " (weaker: front door countersignature)"
            } else {
                ""
            }
        );
        shared
            .publish(&by, id.as_str(), Some(receipt), Some(&note))
            .await;
        return Ok(());
    }
    let mut state = shared.review(&request, approver.clone()).await;
    state.rate_limit_ok = admit_dispatch(rates, &shared.policy, &point.alias, point.writes_per_s);
    let policy = shared.command_policy(point)?;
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
        // Approved is not sent: the point's worker sends it when the point is free, in
        // approval order, only before it expires, and only while its approval still holds.
        if let Some(queue) = queues.get(&point.alias) {
            queue.jobs.lock().await.push_back(Job {
                id: id.clone(),
                approver,
                approval,
            });
            queue.bell.notify_one();
        }
    }
    shared.publish(&by, id.as_str(), Some(receipt), None).await;
    Ok(())
}

/// A signed clear of the kill switch: an admin's key over the engage record it clears.
async fn clear(shared: &Shared, delivery: Delivery) -> Result<()> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Clear {
        engaged: String,
    }
    let actor = delivery.actor.as_str();
    let Ok(input) = serde_json::from_slice::<Clear>(&delivery.payload) else {
        return shared
            .refused(actor, &delivery, None, "invalid clear JSON")
            .await;
    };
    let Some(signature) = key_signature(&delivery).cloned() else {
        return shared
            .refused(
                actor,
                &delivery,
                None,
                "clearing the kill switch needs an admin's security key signature",
            )
            .await;
    };
    let event = TrustEvent::KillClearSigned {
        engaged: input.engaged,
        signature,
        person: actor.to_owned(),
        at_ms: now().get(),
    };
    // Checked and sealed in one step under the coordinator: a policy or an engage sealed
    // meanwhile makes this clear refused, never a record that fails at the next start.
    if let Err(reason) = shared.seal(event).await? {
        return shared
            .refused(actor, &delivery, None, &format!("clear refused: {reason}"))
            .await;
    }
    println!("{}", trust::kill_line(&trust::lock(&shared.trust)));
    Ok(())
}

/// A signed release of a held point (hole 31): one approver's key over the hold it releases
/// under the policy in force; a class that needs two people needs two releases. Checked and
/// sealed in one step as an ownership record.
async fn release(shared: &Shared, delivery: Delivery) -> Result<()> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Release {
        target: String,
        hold: String,
    }
    let actor = delivery.actor.as_str();
    let Ok(input) = serde_json::from_slice::<Release>(&delivery.payload) else {
        return shared
            .refused(actor, &delivery, None, "invalid release JSON")
            .await;
    };
    let Some(signature) = key_signature(&delivery).cloned() else {
        return shared
            .refused(
                actor,
                &delivery,
                None,
                "a release needs an approver's security key signature",
            )
            .await;
    };
    let event = TrustEvent::ReleaseSigned {
        target: input.target,
        hold: input.hold,
        signature,
        person: actor.to_owned(),
        at_ms: now().get(),
    };
    if let Err(reason) = shared.seal(event).await? {
        return shared
            .refused(
                actor,
                &delivery,
                None,
                &format!("release refused: {reason}"),
            )
            .await;
    }
    println!("{}", trust::ownership_line(&trust::lock(&shared.trust)));
    Ok(())
}

/// A signed commissioning of a fenced point (write-ownership.md, 11): an approver of the point's
/// class asks for one deliberately stale write the controller must refuse before the point takes
/// writes. Checked and sealed here, in order with every other signature (a key's counter only
/// goes up); the point's worker (which owns its driver) carries it out and seals the result.
async fn commission(shared: &Shared, queues: &Queues, delivery: Delivery) -> Result<()> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Ask {
        target: String,
    }
    let actor = delivery.actor.as_str();
    let Ok(input) = serde_json::from_slice::<Ask>(&delivery.payload) else {
        return shared
            .refused(actor, &delivery, None, "invalid commission JSON")
            .await;
    };
    let Some(queue) = shared
        .config
        .points
        .iter()
        .find(|p| p.alias == input.target && !p.is_business())
        .and_then(|p| queues.get(&p.alias))
    else {
        return shared
            .refused(
                actor,
                &delivery,
                None,
                "commission refused: no such device point",
            )
            .await;
    };
    let Some(signature) = key_signature(&delivery).cloned() else {
        return shared
            .refused(
                actor,
                &delivery,
                None,
                "commissioning needs an approver's security key signature",
            )
            .await;
    };
    let event = TrustEvent::CommissionSigned {
        target: input.target,
        signature,
        person: actor.to_owned(),
        at_ms: now().get(),
    };
    // One at a time per point: the slot is held while the signature is sealed.
    let mut waiting = queue.commission.lock().await;
    let refusal = if waiting.is_some() {
        Some("commission refused: one is on its way for this point".to_owned())
    } else {
        shared
            .seal(event)
            .await?
            .err()
            .map(|reason| format!("commission refused: {reason}"))
    };
    if let Some(reason) = refusal {
        drop(waiting);
        return shared.refused(actor, &delivery, None, &reason).await;
    }
    *waiting = Some(Commission {
        actor: actor.to_owned(),
    });
    drop(waiting);
    queue.bell.notify_one();
    Ok(())
}

/// What a commissioning's deliberately stale write showed, from the controller's answer to it.
fn commission_result(outcome: &WriteOutcome, stale: FencePair) -> (CommissionResult, String) {
    let pair = format!("{}/{}", stale.generation, stale.sequence);
    match outcome {
        WriteOutcome::Refused(Refusal::Stale) => (
            CommissionResult::Proven,
            format!("the controller refused a deliberately stale write ({pair}): proven"),
        ),
        WriteOutcome::Accepted(_) | WriteOutcome::Created(_) => (
            CommissionResult::NotProven,
            format!(
                "the controller took a deliberately stale write ({pair}), or did not say it refused: not proven"
            ),
        ),
        WriteOutcome::Rejected(status) => (
            CommissionResult::NotProven,
            format!(
                "the controller refused a stale write ({pair}) without saying why (status {}): not proven",
                status.get()
            ),
        ),
        WriteOutcome::Refused(Refusal::Moved) => (
            CommissionResult::NotDone,
            "the point's value moved while it was commissioned; commission again".to_owned(),
        ),
        WriteOutcome::Uncertain | WriteOutcome::NotSent(_) => (
            CommissionResult::NotDone,
            format!("the stale write's answer is unknown ({outcome:?}); commission again"),
        ),
    }
}

/// One commissioning, on the point's worker: when the point cannot take a write now nothing is
/// sent and that is sealed as its result; otherwise its start is sealed (its position is the
/// first write's sequence), the value the point holds is written once under this box's pair and
/// once under a pair below it, and what the controller made of the stale one is sealed.
#[allow(clippy::too_many_lines)]
async fn commission_point<D: WriteDriver + ?Sized>(
    shared: &Shared,
    point: &Point,
    driver: &mut D,
    ask: Commission,
) -> Result<()> {
    let actor = ask.actor.clone();
    let refuse = |reason: String| async move {
        eprintln!("{}: commission refused: {reason}", point.alias);
        sealed_result(shared, point, &actor, CommissionResult::NotDone, reason).await
    };
    if let Fencing::Unfenced { reason } = driver.fencing() {
        return refuse(format!(
            "the point is unfenced ({reason}): there is no fence to prove"
        ))
        .await;
    }
    if shared.kill_engaged() {
        return refuse("the kill switch is engaged".into()).await;
    }
    let target = point.target(shared.config.adapter_of(point))?;
    if shared.coordinator.lock().await.busy(&target.id()) {
        return refuse("a write to the point is on its way".into()).await;
    }
    let gate = ownership::owner_gate(&trust::lock(&shared.trust), &point.alias);
    if let Err(refusal) = gate {
        return refuse(format!("{refusal:?}")).await;
    }
    let mut generation = match &shared.lease {
        Some(lease) => lease.may_write(),
        None => Some(shared.config.fence()?),
    };
    if let Some(g) = generation
        && !begin_tenure(shared, g).await?
    {
        generation = None;
    }
    let Some(generation) = generation else {
        return refuse("this box does not hold the site's lease".into()).await;
    };
    // The value the point holds now, read fresh: it is what both writes carry.
    {
        let mut observations = shared.observations.lock().await;
        if observations.refresh(&shared.config).is_err() {
            observations.latest.clear();
        }
    }
    let reading = shared
        .observations
        .lock()
        .await
        .latest
        .get(&target.id())
        .cloned()
        .filter(|o| {
            o.quality == Some(kyubi_core::QualityClass::Good)
                && now().get().saturating_sub(o.at.get()) <= i64::from(point.observation_age_ms)
        });
    let Some(reading) = reading else {
        return refuse("no fresh good reading of the point".into()).await;
    };
    let owner = trust::lock(&shared.trust)
        .policy()
        .and_then(|p| p.owner_of(&point.alias))
        .cloned();
    if let Some(owner) = &owner
        && let Owner::Handshake { permissive, .. } = &owner.owner
    {
        let channel = permissive_channel(&shared.config, point, permissive)?.id();
        let seen = shared
            .observations
            .lock()
            .await
            .latest
            .get(&channel)
            .cloned();
        if let Err(refusal) = ownership::permissive_gate(&owner.owner, seen.as_ref(), now()) {
            return refuse(format!("{refusal:?}")).await;
        }
    }
    let started = TrustEvent::CommissionStarted {
        target: point.alias.clone(),
        at_ms: now().get(),
    };
    let sealed = shared
        .coordinator
        .lock()
        .await
        .seal_at(trust::record(started)?)
        .await;
    let position = match sealed {
        Ok(position) => position.get(),
        Err(kyubi_command::CoordinatorError::Refused(reason)) => {
            // Its signature is no longer on its way (a newer one replaced it): nothing to seal.
            eprintln!("{}: commissioning not started: {reason}", point.alias);
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    };
    let budget = WriteTimeout::from_millis(point.write_timeout_ms)
        .ok_or_else(|| anyhow!("invalid write timeout"))?;
    let expect = driver
        .conditional()
        .then(|| Expected::new(reading.value, point.tolerance(reading.value)));
    let write =
        |id: &str, fence: FencePair| -> Result<kyubi_command_contract::write::NativeWrite> {
            let write = kyubi_command_contract::write::NativeWrite::new(
                CommandId::new(id)?,
                target.clone(),
                reading.value,
                budget,
            )
            .with_fence(fence);
            Ok(match expect {
                Some(expect) => write.with_expect(expect),
                None => write,
            })
        };
    let first = FencePair {
        generation,
        sequence: position,
    };
    // A deliberately stale pair: the generation before this box's, or below this box's own pair
    // when it has none before it. No request of any box carries it.
    let stale = if generation > 0 {
        FencePair {
            generation: generation - 1,
            sequence: u64::MAX,
        }
    } else {
        FencePair {
            generation: 0,
            sequence: position.saturating_sub(1),
        }
    };
    let bounded = |outcome: Option<WriteOutcome>, driver: &mut D| {
        outcome.unwrap_or_else(|| {
            driver.abandon();
            WriteOutcome::Uncertain
        })
    };
    let opening = write(&format!("commission-{position}"), first)?;
    let outcome = tokio::time::timeout(budget.duration(), driver.write(&opening))
        .await
        .ok();
    let outcome = bounded(outcome, driver);
    let (result, words) = match outcome {
        WriteOutcome::Accepted(_) => {
            let probe = write(&format!("commission-{position}-stale"), stale)?;
            let outcome = tokio::time::timeout(budget.duration(), driver.stale(&probe))
                .await
                .ok();
            let outcome = bounded(outcome, driver);
            eprintln!(
                "{}: commissioning stale write {stale:?}: {outcome:?}",
                point.alias
            );
            commission_result(&outcome, stale)
        }
        WriteOutcome::NotSent(NotSentReason::Reseed) => {
            let words = reseed_point(shared, point, driver, generation, budget).await?;
            (
                CommissionResult::NotDone,
                format!("{words}; commission again"),
            )
        }
        other => (
            CommissionResult::NotDone,
            format!("the first write was not taken ({other:?}); commission again"),
        ),
    };
    sealed_result(shared, point, &ask.actor, result, words).await
}

/// Seal what a commissioning showed (bounded words), print it and tell the person who asked.
async fn sealed_result(
    shared: &Shared,
    point: &Point,
    actor: &str,
    result: CommissionResult,
    words: String,
) -> Result<()> {
    let limit = trust::lock(&shared.trust)
        .policy()
        .map_or(0, |p| p.limits.text_bytes);
    let words: String = words.chars().take(limit).collect();
    let event = TrustEvent::Commissioned {
        target: point.alias.clone(),
        result,
        words: words.clone(),
        copied: None,
        at_ms: now().get(),
    };
    if let Err(reason) = shared.seal(event).await? {
        eprintln!("{}: commissioning result not sealed: {reason}", point.alias);
    }
    println!("{}", trust::ownership_line(&trust::lock(&shared.trust)));
    let body = serde_json::json!({"commission": point.alias, "result": result, "words": words});
    println!("{body}");
    if !matches!(
        tokio::time::timeout(
            Duration::from_millis(shared.policy.result_timeout_ms.get()),
            shared.sender.send(actor, body.to_string())
        )
        .await,
        Ok(Ok(()))
    ) {
        eprintln!("commission result publication unavailable");
    }
    Ok(())
}

/// An admin's signed acknowledgement of the last recovery.
async fn acknowledge(shared: &Shared, delivery: Delivery) -> Result<()> {
    let actor = delivery.actor.as_str();
    let Some(signature) = key_signature(&delivery).cloned() else {
        return shared
            .refused(
                actor,
                &delivery,
                None,
                "an acknowledgement needs an admin's security key signature",
            )
            .await;
    };
    let event = TrustEvent::RecoveryAcknowledged {
        signature,
        person: actor.to_owned(),
        at_ms: now().get(),
    };
    if let Err(reason) = shared.seal(event).await? {
        return shared
            .refused(
                actor,
                &delivery,
                None,
                &format!("acknowledgement refused: {reason}"),
            )
            .await;
    }
    println!("{}", trust::kill_line(&trust::lock(&shared.trust)));
    Ok(())
}
/// How a sent write proves itself at the controller, for its receipt (write-ownership.md, 4).
enum Proof {
    /// A fence form: the controller checks the pair.
    Proven,
    /// No fence form: what is assumed and for how long.
    Assumed { window_ms: u64, words: String },
}
impl Proof {
    fn json(&self) -> serde_json::Value {
        match self {
            Self::Proven => serde_json::json!({"kind": "proven"}),
            Self::Assumed { window_ms, words } => {
                serde_json::json!({"kind": "assumed", "windowMs": window_ms, "words": words})
            }
        }
    }
}

/// The permissive's channel on a handshake point: a true/false value on the point's device.
fn permissive_channel(
    config: &crate::config::Config,
    point: &Point,
    address: &str,
) -> Result<kyubi_core::SourceChannel> {
    Ok(kyubi_core::SourceChannel {
        device: kyubi_core::DeviceId::new(&point.device)?,
        adapter: config.adapter_of(point).into(),
        address: kyubi_core::ChannelAddress::new(address)?,
        encoding: kyubi_core::PayloadEncoding::Bool,
    })
}

/// What a write under a lease generation may do, from the highest generation the write log
/// sealed and whether this box sealed it.
#[derive(Debug, PartialEq, Eq)]
enum Tenure {
    /// This box's own tenure, sealed: write under it.
    Held,
    /// Above every generation sealed: seal it first.
    New,
    /// At or below a generation already written under (by this box before, or by the other box):
    /// never written with; the highest sealed.
    Refused(u64),
}

fn tenure_of(generation: u64, highest: u64, mine: bool) -> Tenure {
    match generation.cmp(&highest) {
        std::cmp::Ordering::Greater => Tenure::New,
        // Generation 0 is a box with no take-over yet (no lease, no fence file): nothing sealed.
        std::cmp::Ordering::Equal if mine || generation == 0 => Tenure::Held,
        _ => Tenure::Refused(highest),
    }
}

/// What decides a tenure (hole 31): the trust, the other box's copy and how it is read, and this
/// box's name at the witness.
struct TenureCheck<'a> {
    trust: &'a Trust,
    copy: Option<(&'a crate::config::PeerWriteLog, &'a crate::peer::Watch)>,
    storage: kyubi_adapter_contract::configuration::StoragePolicy,
    owners: &'a kyubi_core::KindOwners,
    page: std::num::NonZeroU32,
    me: &'a str,
}

/// The coordinator, locked from the carry to the seal.
type Locked<'c, L> = tokio::sync::MutexGuard<'c, CommandCoordinator<L>>;

impl TenureCheck<'_> {
    fn now(&self, generation: u64) -> Tenure {
        let trust = trust::lock(self.trust);
        let ownership = trust.ownership();
        tenure_of(
            generation,
            ownership.highest_tenure(),
            ownership.tenure_holder() == self.me,
        )
    }

    /// The tenure, decided after the other box's copy is carried over (its generations up to
    /// `confirmed`, the highest the witness confirmed to this box): always for a new tenure,
    /// and for a held one each time the import changed the copy or the witness confirmed more
    /// (no copy read while neither did). A held tenure ends only on a higher generation the
    /// copy proves: one equal to it is this box's own carried back by the other box, or forged,
    /// and is not carried ([`crate::peer::carried`]). The coordinator stays locked from the carry to the seal.
    async fn decide<'c, L: kyubi_core::LogStore>(
        &self,
        coordinator: &'c Mutex<CommandCoordinator<L>>,
        generation: u64,
        confirmed: u64,
    ) -> Result<(Tenure, Option<Locked<'c, L>>)> {
        match self.now(generation) {
            Tenure::Held
                if self
                    .copy
                    .is_none_or(|(peer, watch)| !watch.changed(&peer.path, confirmed)) =>
            {
                return Ok((Tenure::Held, None));
            }
            Tenure::Refused(highest) => return Ok((Tenure::Refused(highest), None)),
            Tenure::Held | Tenure::New => {}
        }
        let mut coordinator = coordinator.lock().await;
        if let Some((peer, watch)) = self.copy {
            watch
                .carry_over(
                    &mut *coordinator,
                    self.trust,
                    peer,
                    self.storage,
                    self.owners,
                    self.page,
                    confirmed,
                )
                .await?;
        }
        Ok((self.now(generation), Some(coordinator)))
    }
}

/// A new tenure begins with its first write (write-ownership.md, 2): the other box's log copy is
/// carried over first (its generations up to the highest the witness confirmed to this box), then
/// the generation is sealed before any request leaves under it, all under the coordinator, so a
/// worker beginning the same tenure meanwhile is seen. Only the generation this box itself sealed
/// last is written with again ([`tenure_of`]); otherwise `false`, and the tenure is given up. A
/// held tenure reads the copy again when it changed ([`TenureCheck::decide`]).
async fn begin_tenure(shared: &Shared, generation: u64) -> Result<bool> {
    let me = shared
        .holder
        .as_ref()
        .map_or_else(|| shared.config.edge.clone(), |(me, _)| me.clone());
    let confirmed = shared
        .lease
        .as_ref()
        .map_or(generation, |lease| lease.seen().max(generation));
    let check = TenureCheck {
        trust: &shared.trust,
        copy: shared
            .config
            .peer_write_log
            .as_ref()
            .map(|peer| (peer, &shared.peer_copy)),
        storage: shared.storage,
        owners: &shared.owners,
        page: shared.policy.observation_rows,
        me: &me,
    };
    let mut coordinator = match check
        .decide(&shared.coordinator, generation, confirmed)
        .await?
    {
        (Tenure::Held, _) => return Ok(true),
        (Tenure::Refused(highest), coordinator) => {
            drop(coordinator);
            give_up(shared, generation, highest);
            return Ok(false);
        }
        (Tenure::New, Some(coordinator)) => coordinator,
        (Tenure::New, None) => shared.coordinator.lock().await,
    };
    let record = trust::record(TrustEvent::Tenure {
        generation,
        holder: me,
        at_ms: now().get(),
    })?;
    match coordinator.seal(record).await {
        Ok(()) => {
            println!("{}", trust::ownership_line(&trust::lock(&shared.trust)));
            Ok(true)
        }
        Err(kyubi_command::CoordinatorError::Refused(reason)) => {
            eprintln!("lease generation {generation} not sealed: {reason}");
            Ok(false)
        }
        Err(error) => Err(error.into()),
    }
}

/// Hole 31: a tenure at or below a generation already written under is given up, not kept: the
/// lease is released here (no more writes, no more renewals), so it runs out at the witness for
/// the standby, and a take asks for a new tenure above `highest`.
fn give_up(shared: &Shared, generation: u64, highest: u64) {
    eprintln!(
        "lease generation {generation} is not above {highest}, already written under: nothing is written with it; the tenure is given up"
    );
    if let Some(lease) = &shared.lease {
        lease.give_up(highest);
    }
}

/// One attempt, bounded by its deadline: at the deadline it is abandoned and its connection
/// closed. On a handshake point the permissive is watched while it is on its way; a drop
/// abandons it (`cancel`) or is written on its receipt (`record`).
async fn send_watched(
    shared: &Shared,
    driver: &mut PackageDriver,
    operation: &kyubi_command_contract::write::NativeWrite,
    budget: WriteTimeout,
    permissive: Option<(kyubi_core::ChannelId, u32, OnDrop)>,
) -> (WriteOutcome, Option<&'static str>) {
    let (outcome, note) = {
        let write = tokio::time::timeout(budget.duration(), driver.write(operation));
        let mut write = std::pin::pin!(write);
        match permissive {
            None => ((&mut write).await.ok(), None),
            Some((channel, age_ms, on_drop)) => {
                let dropped = permissive_dropped(shared, channel, age_ms);
                let mut dropped = std::pin::pin!(dropped);
                let mut seen = false;
                loop {
                    tokio::select! {
                        result = &mut write => break (result.ok(), seen.then_some("the permissive dropped while the write was on its way")),
                        () = &mut dropped, if !seen => {
                            seen = true;
                            if on_drop == OnDrop::Cancel {
                                break (None, Some("the permissive dropped; the write was abandoned, its connection closed"));
                            }
                        }
                    }
                }
            }
        }
    };
    match outcome {
        Some(outcome) => (outcome, note),
        None => {
            driver.abandon();
            (
                WriteOutcome::Uncertain,
                note.or(Some(
                    "the deadline passed; the write was abandoned, its connection closed",
                )),
            )
        }
    }
}

/// Resolves once the permissive is off, stale or unknown.
async fn permissive_dropped(shared: &Shared, channel: kyubi_core::ChannelId, age_ms: u32) {
    let mut tick =
        tokio::time::interval(Duration::from_millis(shared.policy.readback_poll_ms.get()));
    loop {
        tick.tick().await;
        let on = ownership::permissive_on(
            shared.observations.lock().await.latest.get(&channel),
            age_ms,
            now(),
        );
        if !on {
            return;
        }
    }
}

/// The controller restarted and forgot its pair: only the lease holder, confirmed with the
/// witness right now, re-seeds it, with a sequence sealed before the frame leaves. The words
/// for the refused command's receipt.
async fn reseed_point<D: WriteDriver + ?Sized>(
    shared: &Shared,
    point: &Point,
    driver: &mut D,
    generation: u64,
    budget: WriteTimeout,
) -> Result<&'static str> {
    let confirmed = match &shared.lease {
        Some(lease) => lease.confirm().await == Some(generation),
        None => true,
    };
    if !confirmed {
        return Ok(
            "controller restarted; not re-seeded: the witness did not confirm this box holds the lease",
        );
    }
    let record = trust::record(TrustEvent::Reseeded {
        target: point.alias.clone(),
        generation,
        at_ms: now().get(),
    })?;
    let sealed = shared.coordinator.lock().await.seal_at(record).await;
    let position = match sealed {
        Ok(position) => position,
        Err(kyubi_command::CoordinatorError::Refused(reason)) => {
            eprintln!("{}: re-seed not sealed: {reason}", point.alias);
            return Ok("controller restarted; the re-seed could not be sealed, so it was not sent");
        }
        Err(error) => return Err(error.into()),
    };
    let fence = FencePair {
        generation,
        sequence: position.get(),
    };
    let attempt = tokio::time::timeout(budget.duration(), driver.reseed(fence, budget)).await;
    let outcome = match attempt {
        Ok(outcome) => outcome,
        Err(_) => {
            driver.abandon();
            WriteOutcome::Uncertain
        }
    };
    eprintln!("{}: re-seeded with {fence:?}: {outcome:?}", point.alias);
    Ok(match outcome {
        WriteOutcome::Accepted(_) => {
            "controller restarted; re-seeded by the lease holder; ask again"
        }
        _ => "controller restarted; the re-seed was not taken; it is tried at the next write",
    })
}

async fn worker(
    shared: Shared,
    point: Point,
    mut driver: PackageDriver,
    queue: Arc<Queue>,
    mut stop: watch::Receiver<bool>,
) -> Result<()> {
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
            // A commissioning asked for goes before the next command.
            let asked = queue.commission.lock().await.take();
            if let Some(ask) = asked {
                commission_point(&shared, &point, &mut driver, ask).await?;
            }
            let Some(job) = queue.jobs.lock().await.front().cloned() else {
                break;
            };
            let Some(request) = shared.coordinator.lock().await.request(&job.id).cloned() else {
                queue.jobs.lock().await.pop_front();
                continue;
            };
            let mut state = shared.review(&request, job.approver.clone()).await;
            // Compare before write: a reading older than the point's age window is read fresh
            // first (the source log is caught up now), never judged stale on an old cache.
            let stale = state.observation.as_ref().is_none_or(|o| {
                state.now.get().saturating_sub(o.at.get()) > i64::from(point.observation_age_ms)
            });
            if stale && !point.is_business() {
                let mut observations = shared.observations.lock().await;
                if observations.refresh(&shared.config).is_err() {
                    observations.latest.clear();
                }
                drop(observations);
                state = shared.review(&request, job.approver.clone()).await;
            }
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
            // Audit N02 and hole 31: a write starts only under a held lease, carrying its
            // generation, sealed in the write log before the first request under it leaves.
            let mut generation = match &shared.lease {
                Some(lease) => lease.may_write(),
                None => Some(shared.config.fence()?),
            };
            if let Some(g) = generation
                && !begin_tenure(&shared, g).await?
            {
                generation = None;
            }
            // Who owns the point and its handshake, as the signed policy in force says.
            let owner = trust::lock(&shared.trust)
                .policy()
                .and_then(|p| p.owner_of(&point.alias))
                .cloned();
            let permissive = match owner.as_ref().map(|o| &o.owner) {
                Some(Owner::Handshake {
                    permissive,
                    age_ms,
                    on_drop,
                }) => Some((
                    permissive_channel(&shared.config, &point, permissive)?.id(),
                    *age_ms,
                    *on_drop,
                )),
                _ => None,
            };
            let permissive_now = match &permissive {
                Some((channel, ..)) => shared
                    .observations
                    .lock()
                    .await
                    .latest
                    .get(channel)
                    .cloned(),
                None => None,
            };
            let fencing = driver.fencing();
            let gate = |review: &CommandReview, approved: Option<&CommandObservation>| {
                ownership::owner_gate(&trust::lock(&shared.trust), &point.alias)?;
                if point.is_business() {
                    return Ok(());
                }
                ownership::commissioned_gate(&trust::lock(&shared.trust), &point.alias, &fencing)?;
                if let Some(owner) = &owner {
                    ownership::permissive_gate(&owner.owner, permissive_now.as_ref(), review.now)?;
                }
                let tolerance = approved.map_or(0.0, |a| point.tolerance(a.value));
                ownership::compare_before_write(
                    request.target().encoding,
                    approved,
                    review.observation.as_ref(),
                    tolerance,
                )
            };
            let decided = send_or_withdraw(
                &mut *shared.coordinator.lock().await,
                &shared.trust,
                &point.alias,
                &job,
                || shared.command_policy(&point),
                gate,
                shared.config.kill_file_engages(),
                &mut state,
                actor.clone(),
                budget,
            )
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
                    // The sequence is the position of the send's claim in the write log, sealed
                    // before the request leaves, so no two requests of this box ever carry one
                    // pair (write-ownership.md, 2).
                    let sequence = receipt.latest.seq.get();
                    queue.jobs.lock().await.pop_front();
                    shared
                        .publish(by, job.id.as_str(), Some(receipt), None)
                        .await;
                    // Still the tenure checked before the claim, or nothing is sent.
                    let generation = generation.filter(|g| {
                        shared
                            .lease
                            .as_ref()
                            .is_none_or(|lease| lease.may_write() == Some(*g))
                    });
                    let mut proof = None;
                    let mut note = None;
                    let outcome = match generation {
                        None => {
                            eprintln!(
                                "{}: not sent: this box does not hold the site's lease",
                                job.id.as_str()
                            );
                            WriteOutcome::NotSent(NotSentReason::Fenced)
                        }
                        Some(generation) => {
                            // An unfenced write is sealed with what is assumed before it leaves;
                            // so is one to a fenced point whose commissioning did not prove it.
                            let fencing = ownership::proof_of(
                                &trust::lock(&shared.trust),
                                &point.alias,
                                driver.fencing(),
                            );
                            let sealed = match fencing {
                                Fencing::Unfenced { reason } => {
                                    let window_ms = ownership::unfenced_window_ms(
                                        shared.holder.as_ref().map_or(0, |(_, drift)| *drift),
                                        point.write_timeout_ms,
                                    );
                                    let event = TrustEvent::Unfenced {
                                        command: job.id.as_str().to_owned(),
                                        target: point.alias.clone(),
                                        generation,
                                        window_ms,
                                        at_ms: now().get(),
                                    };
                                    shared.seal(event).await?.map(|()| Proof::Assumed {
                                        window_ms,
                                        words: ownership::assumed(window_ms, &reason),
                                    })
                                }
                                Fencing::Fenced { .. } => Ok(Proof::Proven),
                            };
                            match sealed {
                                Err(reason) => {
                                    eprintln!(
                                        "{}: not sent: its unfenced record was not sealed: {reason}",
                                        job.id.as_str()
                                    );
                                    WriteOutcome::NotSent(NotSentReason::Fenced)
                                }
                                Ok(sealed) => {
                                    proof = Some(sealed);
                                    let operation = operation.with_fence(FencePair {
                                        generation,
                                        sequence,
                                    });
                                    // Compare before write at the controller too, where the
                                    // profile declares a conditional write (write-ownership.md, 6).
                                    let approved = shared
                                        .coordinator
                                        .lock()
                                        .await
                                        .approved_against(&job.id)
                                        .cloned();
                                    let operation = match approved {
                                        Some(a) if driver.conditional() && !point.is_business() => {
                                            operation.with_expect(Expected::new(
                                                a.value,
                                                point.tolerance(a.value),
                                            ))
                                        }
                                        _ => operation,
                                    };
                                    let (outcome, said) = send_watched(
                                        &shared,
                                        &mut driver,
                                        &operation,
                                        budget,
                                        permissive,
                                    )
                                    .await;
                                    note = said.or(match outcome {
                                        WriteOutcome::Refused(Refusal::Stale) => Some(
                                            "the controller refused the pair: another box took over, or the request was delayed",
                                        ),
                                        WriteOutcome::Refused(Refusal::Moved) => Some(
                                            "the controller refused it: the point no longer holds the value it was approved against (conditional write)",
                                        ),
                                        _ => None,
                                    });
                                    if let (WriteOutcome::Refused(_), Some(note)) = (&outcome, note)
                                    {
                                        eprintln!("{}: {note}", job.id.as_str());
                                    }
                                    if outcome == WriteOutcome::NotSent(NotSentReason::Reseed) {
                                        note = Some(
                                            reseed_point(
                                                &shared,
                                                &point,
                                                &mut driver,
                                                generation,
                                                budget,
                                            )
                                            .await?,
                                        );
                                    }
                                    outcome
                                }
                            }
                        }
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
                            note.unwrap_or(if point.is_business() {
                                "one attempt; the created record's id is read back next"
                            } else {
                                "one native attempt; source read-back required"
                            }),
                            actor.clone(),
                            now(),
                        )
                        .await?;
                    shared
                        .publish_with(by, job.id.as_str(), Some(receipt), None, proof.as_ref())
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
    // Each reading of a point is judged once for another writer.
    let mut judged: HashMap<String, kyubi_core::SeqId> = HashMap::new();
    loop {
        tokio::select! { _=stop.changed()=>break, _=tick.tick()=>{} }
        watch_trust(&shared).await?;
        // The handshakes' permissives are read beside the points, as the policy in force names.
        let permissives = permissives(&shared);
        shared.observations.lock().await.watch_also(permissives);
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
        other_writers(&shared, &latest, &mut judged).await?;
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
                // The read-back confirms within the point's one tolerance (hole 35).
                let receipt = shared
                    .coordinator
                    .lock()
                    .await
                    .confirm_within(
                        &id,
                        observation.clone(),
                        actor.clone(),
                        now(),
                        point.observation_age_ms,
                        point.tolerance(request.value()),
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

/// Whether an approved command's approval still holds now: the approval policy it was approved
/// under is still the one in force, and every person who approved it still has their key and
/// may still approve the point's class.
fn still_holds(trust: &Trust, alias: &str, job: &Job) -> bool {
    let state = trust::lock(trust);
    let Some(policy) = state.policy() else {
        return false;
    };
    let Some(class) = policy.class_of(alias) else {
        return false;
    };
    state.policy_digest() == Some(job.approval)
        && state
            .signers(job.id.as_str())
            .iter()
            .filter(|s| s.purpose == Purpose::Approve)
            .all(|s| {
                policy.person(&s.person).is_some_and(|p| {
                    p.approves.contains(&class.name)
                        && (s.weaker || p.keys.iter().any(|k| k.credential == s.credential))
                })
            })
}

/// At send, with compare-before-write: under the coordinator's exclusive borrow (every change
/// to the trust is sealed through it, so none can come between), the approval still holds under
/// the policy in force (same policy, every approver's key and role still there) and no write is
/// blocked, and only then is the send claimed; else the approval is withdrawn and the person
/// approves again (hole 63). In the same step the point's owner and hold, its handshake and
/// compare before write are checked (`gate`, hole 31): a write refused there is cancelled with
/// the reason, never sent.
#[allow(clippy::too_many_arguments)]
async fn send_or_withdraw<L: kyubi_core::LogStore>(
    coordinator: &mut CommandCoordinator<L>,
    trust: &Trust,
    alias: &str,
    job: &Job,
    policy: impl FnOnce() -> Result<CommandPolicy>,
    gate: impl FnOnce(&CommandReview, Option<&CommandObservation>) -> Result<(), CommandRefusal>,
    kill_file: bool,
    review: &mut CommandReview,
    actor: ActorId,
    budget: WriteTimeout,
) -> Result<Dispatch> {
    if !still_holds(trust, alias, job) {
        let receipt = coordinator
            .withdraw(&job.id, CommandRefusal::ApprovalWithdrawn, actor, now())
            .await?;
        return Ok(Dispatch::Done(receipt));
    }
    // Judged only when it would go now: while the point is busy it waits as before.
    let approved = coordinator.approved_against(&job.id).cloned();
    let free = coordinator
        .request(&job.id)
        .is_some_and(|r| !coordinator.busy(&r.target().id()));
    if free
        && coordinator
            .lookup(&job.id)
            .is_some_and(|r| r.state == CommandState::Approved)
        && let Err(refusal) = gate(review, approved.as_ref())
    {
        let receipt = coordinator.withdraw(&job.id, refusal, actor, now()).await?;
        return Ok(Dispatch::Done(receipt));
    }
    review.kill_switch = Some(trust::lock(trust).writes_blocked() || kill_file);
    let policy = policy()?;
    Ok(coordinator
        .dispatch(&job.id, Some(&policy), review, actor, budget)
        .await?)
}

/// The approval policy in force, for the screens: its digest beside the gateway policy's.
fn persist_approval(config: &Config, state: &TrustState) -> Result<()> {
    let directory = config.write_dir.with_extension("policies");
    if let Some(digest) = state.policy_digest() {
        kyubi_fs::save(
            &directory.join(kyubi_config::gateway::CURRENT_APPROVAL),
            kyubi_fs::hex::encode(&digest).as_bytes(),
        )?;
        kyubi_fs::sync_dir(&directory)?;
    }
    Ok(())
}

/// Each tick: the kill-switch file may ask to engage (sealed once), and a changed policy file
/// is admitted when it is exactly the next valid version (else said once and not taken).
async fn watch_trust(shared: &Shared) -> Result<()> {
    if shared.config.kill_file_engages() {
        let event = trust::engage(
            &trust::lock(&shared.trust),
            &shared.config.gateway_user,
            "kill switch file",
            now().get(),
        );
        if let Some(event) = event {
            if let Err(reason) = shared.seal(event).await? {
                eprintln!("kill switch engage not sealed: {reason}");
            }
            println!("{}", trust::kill_line(&trust::lock(&shared.trust)));
        }
    }
    let next = trust::next_policy(
        &trust::lock(&shared.trust),
        &shared.config,
        shared.policy_limit,
        now().get(),
    );
    // Checked again as it is sealed: a signature or clear sealed meanwhile may have moved a
    // counter, and the record is then refused, said once and tried at the next tick.
    let next = match next {
        Some(Ok(event)) => match shared.seal(event).await? {
            Ok(()) => Some(Ok(())),
            Err(reason) => Some(Err(anyhow!(reason))),
        },
        Some(Err(error)) => Some(Err(error)),
        None => None,
    };
    match next {
        None => {}
        Some(Ok(())) => {
            let state = trust::lock(&shared.trust);
            persist_approval(&shared.config, &state)?;
            println!(
                "{}",
                serde_json::json!({"approvalPolicy": state.policy_digest().map(|d| kyubi_fs::hex::encode(&d))})
            );
        }
        Some(Err(error)) => {
            let reason = error.to_string();
            let mut said = match shared.policy_refusal.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            if said.as_deref() != Some(reason.as_str()) {
                eprintln!(
                    "approval policy file not taken; the sealed one stays in force: {reason}"
                );
                *said = Some(reason);
            }
        }
    }
    Ok(())
}

/// The permissive channels of the handshake points, each with its device, as the policy in
/// force names them.
fn permissives(shared: &Shared) -> HashMap<kyubi_core::ChannelId, String> {
    let state = trust::lock(&shared.trust);
    let Some(policy) = state.policy() else {
        return HashMap::new();
    };
    shared
        .config
        .points
        .iter()
        .filter_map(|point| match &policy.owner_of(&point.alias)?.owner {
            Owner::Handshake { permissive, .. } => {
                let channel = permissive_channel(&shared.config, point, permissive).ok()?;
                Some((channel.id(), point.device.clone()))
            }
            _ => None,
        })
        .collect()
}

/// Each new reading of a point Kyubi writes, judged once (write-ownership.md, 8 and 9): one that
/// is none of Kyubi's values and outside the controller's declared behaviours is another
/// writer, and holds the point, sealed with both values, when and where it was read. A point
/// already held is not sealed again (one hold per point: a flood of other writes is bounded).
async fn other_writers(
    shared: &Shared,
    latest: &HashMap<kyubi_core::ChannelId, CommandObservation>,
    judged: &mut HashMap<String, kyubi_core::SeqId>,
) -> Result<()> {
    let (written, active) = {
        let coordinator = shared.coordinator.lock().await;
        let active: Vec<_> = coordinator
            .active()
            .into_iter()
            .filter_map(|(id, state, started)| {
                let request = coordinator.request(&id)?;
                let baseline = coordinator.baseline(&id).map(|b| b.value);
                Some((
                    request.target().id(),
                    (state, started, request.value(), baseline),
                ))
            })
            .collect();
        (coordinator.last_written().clone(), active)
    };
    let active: HashMap<_, _> = active.into_iter().collect();
    for point in shared.config.points.iter().filter(|p| !p.is_business()) {
        let adapter = shared.config.adapter_of(point);
        let target = point.target(adapter)?;
        let channel = target.id();
        let Some(reading) = latest.get(&channel) else {
            continue;
        };
        if judged.get(&point.alias) == Some(&reading.record.seq) {
            continue;
        }
        judged.insert(point.alias.clone(), reading.record.seq);
        let encoding = target.encoding;
        let number = |raw: i64| kyubi_command_contract::command::value::number(encoding, raw);
        let (expect, kyubi) = match active.get(&channel) {
            Some((
                CommandState::Executing | CommandState::AwaitingReadback,
                since,
                value,
                base,
            )) => {
                let (Some(target), Some(baseline)) = (number(*value), base.and_then(number)) else {
                    continue;
                };
                (
                    ownership::Expect::InFlight {
                        baseline,
                        target,
                        since: *since,
                    },
                    *value,
                )
            }
            // Uncertain: Kyubi may have written what it cannot tell; nothing is judged.
            Some(_) => continue,
            None => match written.get(&channel) {
                Some(Some(value)) => match number(*value) {
                    Some(written) => (ownership::Expect::Idle { written }, *value),
                    None => continue,
                },
                _ => continue,
            },
        };
        let Some(seen) = number(reading.value) else {
            continue;
        };
        let pv = point
            .pv_target(adapter)
            .and_then(|t| t.ok())
            .and_then(|t| latest.get(&t.id()))
            .and_then(|o| {
                kyubi_command_contract::command::value::number(
                    point
                        .pv_target(adapter)
                        .and_then(|t| t.ok())
                        .map_or(encoding, |t| t.encoding),
                    o.value,
                )
            });
        let event = {
            let state = trust::lock(&shared.trust);
            let Some(owner) = state.policy().and_then(|p| p.owner_of(&point.alias)) else {
                continue;
            };
            if !kyubi_security::approval::ownership::kyubi_writes(
                state.policy().ok_or_else(|| anyhow!("no policy"))?,
                &point.alias,
            ) || state.ownership().hold(&point.alias).is_some()
                || !ownership::another_writer(
                    expect,
                    seen,
                    reading.at,
                    owner,
                    pv,
                    point.tolerance(kyubi),
                )
            {
                continue;
            }
            TrustEvent::Held {
                target: point.alias.clone(),
                kyubi: Some(kyubi),
                other: reading.value,
                seen_at_ms: reading.at.get(),
                source: format!("source log record {}", reading.record.seq.get()),
                copied: None,
                at_ms: now().get(),
            }
        };
        match shared.seal(event).await? {
            Ok(()) => {
                eprintln!(
                    "write hold: another writer moved {} while Kyubi owns it; its writes are refused until an approver releases it",
                    point.alias
                );
                println!("{}", trust::ownership_line(&trust::lock(&shared.trust)));
            }
            Err(reason) => eprintln!("{}: hold not sealed: {reason}", point.alias),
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

    #[tokio::test]
    async fn a_policy_change_before_the_send_withdraws_the_approval_in_the_same_step() {
        use crate::trust::tests as t;
        use kyubi_command_contract::command_execution::CancelReason;
        use kyubi_command_contract::testing as f;
        use kyubi_security::approval::digest::clear_kill;
        use kyubi_security::approval::testing::{SoftKey, site};
        let (root, key) = (SoftKey::es256("root"), SoftKey::es256("operator-b"));
        let (mut coordinator, trust, v2) = t::sealed(&root, &key).await;
        // The kill switch engaged and cleared: writes may go.
        let engage = TrustEvent::KillEngaged {
            by: "kyubi".into(),
            source: "first start".into(),
            at_ms: 2,
        };
        coordinator
            .seal(trust::record(engage).unwrap())
            .await
            .unwrap();
        let (engaged, v1) = {
            let state = trust::lock(&trust);
            (state.engaged().unwrap(), state.policy_digest().unwrap())
        };
        let clear = TrustEvent::KillClearSigned {
            engaged: kyubi_fs::hex::encode(&engaged),
            signature: root.sign(&site(), Purpose::ClearKill, &clear_kill(&engaged, &v1)),
            person: "root".into(),
            at_ms: 3,
        };
        coordinator
            .seal(trust::record(clear).unwrap())
            .await
            .unwrap();
        let gateway = ActorId::new("gateway").unwrap();
        let budget = WriteTimeout::from_millis(1000).unwrap();
        let approved = |id: &str| {
            let request = f::request(id);
            let job = Job {
                id: request.id().clone(),
                approver: ActorId::new("operator-b").unwrap(),
                approval: v1,
            };
            (request, job)
        };
        let (one, first_job) = approved("w-1");
        let (two, second_job) = approved("w-2");
        for request in [&one, &two] {
            coordinator.submit(request.clone()).await.unwrap();
            coordinator
                .review(
                    request.id(),
                    Some(&f::policy()),
                    &f::state(),
                    gateway.clone(),
                )
                .await
                .unwrap();
        }
        // Under the policy it was approved with: sent.
        let sent = send_or_withdraw(
            &mut coordinator,
            &trust,
            "speed",
            &first_job,
            || Ok(f::policy()),
            |_, _| Ok(()),
            false,
            &mut f::state(),
            gateway.clone(),
            budget,
        )
        .await
        .unwrap();
        assert!(matches!(sent, Dispatch::Send(..)), "{sent:?}");
        // A policy sealed after the approval: the check made with the dispatch withdraws it.
        t::seal_next(&mut coordinator, &trust, v2, &root).await;
        let withdrawn = send_or_withdraw(
            &mut coordinator,
            &trust,
            "speed",
            &second_job,
            || Ok(f::policy()),
            |_, _| Ok(()),
            false,
            &mut f::state(),
            gateway,
            budget,
        )
        .await
        .unwrap();
        assert!(
            matches!(
                &withdrawn,
                Dispatch::Done(r) if r.state == CommandState::Cancelled(CancelReason::Rechecked(CommandRefusal::ApprovalWithdrawn))
            ),
            "{withdrawn:?}"
        );
    }

    #[tokio::test]
    async fn a_held_point_or_a_moved_value_cancels_the_approved_write_in_the_send_step() {
        use crate::trust::tests as t;
        use kyubi_command_contract::command_execution::CancelReason;
        use kyubi_command_contract::testing as f;
        use kyubi_security::approval::digest::clear_kill;
        use kyubi_security::approval::testing::{SoftKey, site};
        let (root, key) = (SoftKey::es256("root"), SoftKey::es256("operator-b"));
        let (mut coordinator, trust, _) = t::sealed(&root, &key).await;
        let engage = TrustEvent::KillEngaged {
            by: "kyubi".into(),
            source: "first start".into(),
            at_ms: 2,
        };
        coordinator
            .seal(trust::record(engage).unwrap())
            .await
            .unwrap();
        let (engaged, v1) = {
            let state = trust::lock(&trust);
            (state.engaged().unwrap(), state.policy_digest().unwrap())
        };
        let clear = TrustEvent::KillClearSigned {
            engaged: kyubi_fs::hex::encode(&engaged),
            signature: root.sign(&site(), Purpose::ClearKill, &clear_kill(&engaged, &v1)),
            person: "root".into(),
            at_ms: 3,
        };
        coordinator
            .seal(trust::record(clear).unwrap())
            .await
            .unwrap();
        let gateway = ActorId::new("gateway").unwrap();
        let budget = WriteTimeout::from_millis(1000).unwrap();
        let approve = |id: &str| Job {
            id: f::request(id).id().clone(),
            approver: ActorId::new("operator-b").unwrap(),
            approval: v1,
        };
        for id in ["w-1", "w-2", "w-3"] {
            let request = f::request(id);
            coordinator.submit(request.clone()).await.unwrap();
            coordinator
                .review(
                    request.id(),
                    Some(&f::policy()),
                    &f::state(),
                    gateway.clone(),
                )
                .await
                .unwrap();
        }
        // Another writer holds the point: the approval is cancelled with the reason.
        let held = TrustEvent::Held {
            target: "speed".into(),
            kyubi: None,
            other: 5,
            seen_at_ms: 4,
            source: "source log record 12".into(),
            copied: None,
            at_ms: 5,
        };
        coordinator
            .seal(trust::record(held).unwrap())
            .await
            .unwrap();
        let gate = |_: &CommandReview, _: Option<&CommandObservation>| {
            ownership::owner_gate(&trust::lock(&trust), "speed")
        };
        let decided = send_or_withdraw(
            &mut coordinator,
            &trust,
            "speed",
            &approve("w-1"),
            || Ok(f::policy()),
            gate,
            false,
            &mut f::state(),
            gateway.clone(),
            budget,
        )
        .await
        .unwrap();
        assert!(
            matches!(&decided, Dispatch::Done(r) if r.state == CommandState::Cancelled(CancelReason::Rechecked(CommandRefusal::PointHeld))),
            "{decided:?}"
        );
        // The value moved since the approval: compare before write cancels it.
        let mut moved = f::state();
        if let Some(o) = moved.observation.as_mut() {
            o.value += 3;
        }
        let compare = |review: &CommandReview, approved: Option<&CommandObservation>| {
            ownership::compare_before_write(
                kyubi_core::PayloadEncoding::I16Be,
                approved,
                review.observation.as_ref(),
                0.0,
            )
        };
        let decided = send_or_withdraw(
            &mut coordinator,
            &trust,
            "speed",
            &approve("w-2"),
            || Ok(f::policy()),
            compare,
            false,
            &mut moved,
            gateway.clone(),
            budget,
        )
        .await
        .unwrap();
        assert!(
            matches!(&decided, Dispatch::Done(r) if r.state == CommandState::Cancelled(CancelReason::Rechecked(CommandRefusal::ValueMoved))),
            "{decided:?}"
        );
        // Unmoved and not held: it is sent.
        let decided = send_or_withdraw(
            &mut coordinator,
            &trust,
            "speed",
            &approve("w-3"),
            || Ok(f::policy()),
            compare,
            false,
            &mut f::state(),
            gateway,
            budget,
        )
        .await
        .unwrap();
        assert!(matches!(decided, Dispatch::Send(..)), "{decided:?}");
    }

    /// Hole 31, item 4: only the generation this box sealed last is written with again; one
    /// below it (a fence file restored from before), or one the other box's log carried in at the
    /// same number, is refused.
    #[test]
    fn only_this_boxs_own_sealed_generation_is_written_with_again() {
        assert_eq!(tenure_of(5, 5, true), Tenure::Held);
        assert_eq!(tenure_of(6, 5, true), Tenure::New);
        assert_eq!(tenure_of(6, 5, false), Tenure::New);
        assert_eq!(tenure_of(3, 5, true), Tenure::Refused(5), "below its own");
        assert_eq!(
            tenure_of(5, 5, false),
            Tenure::Refused(5),
            "the other box's"
        );
        assert_eq!(tenure_of(0, 0, false), Tenure::Held, "no take-over yet");
    }

    /// Hole 31 follow-up: a held tenure reads the other box's copy again when the import changed
    /// it or the witness confirmed more (and only then); a forged tenure equal to its own hands
    /// nothing over, one above what the witness confirmed neither, and a higher one the witness
    /// confirmed ends it.
    #[tokio::test]
    async fn a_held_tenure_ends_only_on_a_higher_witnessed_generation_in_the_changed_copy() {
        use crate::peer::tests as p;
        use kyubi_command_contract::testing as f;
        use kyubi_security::approval::testing::{SoftKey, trust_state};
        let (root, key) = (SoftKey::es256("root"), SoftKey::es256("operator-b"));
        let first = p::policy_event(&trust_state(), &root, &key);
        let (mut coordinator, trust) = trust::tests::open(trust::tests::Store::new(f::log())).await;
        coordinator
            .seal(trust::record(first.clone()).unwrap())
            .await
            .unwrap();
        let tenure = |generation: u64, holder: &str| TrustEvent::Tenure {
            generation,
            holder: holder.into(),
            at_ms: 2,
        };
        let dir = tempfile::tempdir().unwrap();
        p::sealed_log(dir.path(), "box-a", &[first, tenure(7, "box-a")]).await;
        let peer = crate::config::PeerWriteLog {
            path: dir.path().to_path_buf(),
            edge: "box-a".into(),
        };
        let watch = crate::peer::Watch::default();
        let owners = Arc::new(kyubi_security::approval::trust::owners());
        let check = TenureCheck {
            trust: &trust,
            copy: Some((&peer, &watch)),
            storage: Default::default(),
            owners: &owners,
            page: std::num::NonZeroU32::new(2).unwrap(),
            me: "box-b",
        };
        let coordinator = Mutex::new(coordinator);
        let highest = || trust::lock(&trust).ownership().highest_tenure();
        // The witness gives 8: above the copy's 7, so a new tenure, sealed by this box.
        let (decided, guard) = check.decide(&coordinator, 8, 8).await.unwrap();
        assert_eq!(decided, Tenure::New);
        guard
            .unwrap()
            .seal(trust::record(tenure(8, "box-b")).unwrap())
            .await
            .unwrap();
        // Held, the copy unchanged: not read.
        let (decided, guard) = check.decide(&coordinator, 8, 8).await.unwrap();
        assert_eq!(decided, Tenure::Held);
        assert!(guard.is_none(), "an unchanged copy is not read again");
        // A forged tenure equal to this box's own: read again, nothing handed over.
        p::sealed_log(dir.path(), "box-a", &[tenure(8, "box-a")]).await;
        assert!(watch.changed(&peer.path, 8));
        let (decided, guard) = check.decide(&coordinator, 8, 8).await.unwrap();
        assert_eq!(decided, Tenure::Held);
        assert!(guard.is_some(), "a changed copy is read again");
        drop(guard);
        assert_eq!(trust::lock(&trust).ownership().tenure_holder(), "box-b");
        // A higher one the witness never confirmed: not believed, still held.
        p::sealed_log(dir.path(), "box-a", &[tenure(9, "box-a")]).await;
        let (decided, _) = check.decide(&coordinator, 8, 8).await.unwrap();
        assert_eq!(decided, Tenure::Held);
        assert_eq!(highest(), 8);
        // The witness saw the other box take 9: the copy is read again with it, and the tenure
        // held here ends.
        let (decided, _) = check.decide(&coordinator, 8, 9).await.unwrap();
        assert_eq!(decided, Tenure::Refused(9));
        assert_eq!(highest(), 9);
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
