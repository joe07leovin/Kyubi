use crate::{
    Alarms,
    config::{Config, Point, PointRules as _},
    now,
    observation::Observations,
    trust::{self, Trust},
    wire,
};
use anyhow::{Result, anyhow};
use kyubi_adapter_contract::adapter_write::{Assertion, Delivery, IntakeOpen};
use kyubi_command::{CommandCoordinator, CommandState, Dispatch, LedgerLimits, Receipt};
use kyubi_command_contract::command::{
    CommandContext, CommandId, CommandPolicy, CommandRefusal, CommandRequest, CommandReview,
};
use kyubi_command_contract::write::{FencePair, WriteDriver, WriteOutcome, WriteTimeout};
use kyubi_core::{ActorId, EdgeId, Hash32, LogId};
use kyubi_security::approval::digest::Purpose;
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
}
/// One approved command waiting to be sent, who approved it and under which approval policy
/// (checked again at sending).
#[derive(Clone)]
struct Job {
    id: CommandId,
    approver: ActorId,
    approval: [u8; 32],
}
/// A point's approved commands, oldest approval first, and the bell that wakes its worker.
#[derive(Default)]
struct Queue {
    jobs: Mutex<VecDeque<Job>>,
    bell: Notify,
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
    let trust: Trust = Arc::new(std::sync::Mutex::new(TrustState::default()));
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
        eprintln!(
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
                    Some(IntakeEvent::Down) => { eprintln!("command transport unavailable"); continue },
                    None => { eprintln!("command intake package stopped"); break },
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
                    &trust::subject(&shared.config, point, &request, &approval),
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
                &trust::subject(&shared.config, point, &request, &approval),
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
            let Some(job) = queue.jobs.lock().await.front().cloned() else {
                break;
            };
            let Some(request) = shared.coordinator.lock().await.request(&job.id).cloned() else {
                queue.jobs.lock().await.pop_front();
                continue;
            };
            let mut state = shared.review(&request, job.approver.clone()).await;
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
            let decided = send_or_withdraw(
                &mut *shared.coordinator.lock().await,
                &shared.trust,
                &point.alias,
                &job,
                || shared.command_policy(&point),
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
                    let sequence = receipt.latest.seq.get();
                    queue.jobs.lock().await.pop_front();
                    shared
                        .publish(by, job.id.as_str(), Some(receipt), None)
                        .await;
                    // Audit N02: a write starts only under a held lease, carrying its generation;
                    // without one it is not sent at all. The sequence is the position of the
                    // send's claim in the write log, sealed before the request leaves, so no
                    // two requests of this box ever carry one pair (write-ownership.md, 2).
                    let generation = match &shared.lease {
                        Some(lease) => lease.may_write(),
                        None => Some(shared.config.fence()?),
                    };
                    let outcome = match generation {
                        None => {
                            eprintln!(
                                "{}: not sent: this box does not hold the site's lease",
                                job.id.as_str()
                            );
                            WriteOutcome::NotSent(
                                kyubi_command_contract::write::NotSentReason::Fenced,
                            )
                        }
                        Some(generation) => {
                            let operation = operation.with_fence(FencePair {
                                generation,
                                sequence,
                            });
                            tokio::time::timeout(budget.duration(), driver.write(&operation))
                                .await
                                .unwrap_or(WriteOutcome::Uncertain)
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
        watch_trust(&shared).await?;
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
            eprintln!("{}: not sent before it expired; cancelled", receipt.latest);
            let found = shared.coordinator.lock().await.request_of(&receipt);
            if let Some((by, id)) = found {
                shared.publish(&by, &id, Some(receipt), None).await;
            }
        }
        for receipt in released {
            // The durable manual-check record carries the reason; result publication
            // continues to say Uncertain, never successful or failed.
            eprintln!(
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
                    eprintln!(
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
            eprintln!(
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
/// approves again (hole 63).
#[allow(clippy::too_many_arguments)]
async fn send_or_withdraw<L: kyubi_core::LogStore>(
    coordinator: &mut CommandCoordinator<L>,
    trust: &Trust,
    alias: &str,
    job: &Job,
    policy: impl FnOnce() -> Result<CommandPolicy>,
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
