//! Durable central ticket requests. The caller owns the single sealing writer.
use anyhow::{Context as _, ensure};
use kyubi_core::{ChainHead, LogStore, SeqId};
use kyubi_rules_contract::rules::{ActionRequest, RulesRecord};
use std::{future::poll_fn, num::NonZeroUsize};

/// Seal an already authorized request once, or return its original position after restart.
/// The outbox has a fixed record budget. A full outbox can still confirm an existing request.
///
/// # Errors
/// Fails closed on a conflicting action identity, incomplete or corrupt history, an
/// exhausted budget, or a write failure. The caller must wait for success before pickup.
pub async fn seal_request(
    outbox: &mut dyn LogStore,
    request: &ActionRequest,
    capacity: NonZeroUsize,
) -> anyhow::Result<ChainHead> {
    let record = RulesRecord::ActionRequest(request.clone()).to_record()?;
    if let Some(head) = outbox.checked_head()? {
        ensure!(
            u128::from(head.id().get()) <= capacity.get() as u128,
            "outbox exceeds configured budget"
        );
        let mut history = outbox.replay(SeqId::FIRST);
        let mut prior = None;
        let mut original = None;
        loop {
            let envelope = poll_fn(|cx| history.as_mut().poll_next(cx))
                .await
                .context("outbox ended before its head")??;
            let position = match prior {
                Some(previous) => kyubi_core::verify_from(previous, [&envelope])?,
                None => kyubi_core::verify(outbox.log(), [&envelope])?
                    .context("missing first outbox record")?,
            };
            if let Some(RulesRecord::ActionRequest(existing)) =
                envelope.record().open::<RulesRecord>().transpose()?
                && existing.action_id == request.action_id
            {
                ensure!(
                    &existing == request,
                    "outbox action identity has different contents"
                );
                ensure!(
                    original.replace(position).is_none(),
                    "duplicate sealed outbox request"
                );
            }
            if position.id() >= head.id() {
                ensure!(position == head, "outbox head mismatch");
                break;
            }
            prior = Some(position);
        }
        if let Some(position) = original {
            return Ok(position);
        }
        ensure!(
            u128::from(head.id().get()) < capacity.get() as u128,
            "outbox capacity reached"
        );
    }
    let sealed = outbox.append(vec![record]).await?;
    let [envelope] = sealed.as_slice() else {
        anyhow::bail!("unexpected outbox receipt count")
    };
    Ok(ChainHead::of(envelope))
}

/// Receive a request from the pinned central rules log into a site's durable inbox.
/// The transport supplies an acknowledged central position. Verify its chain before
/// inspecting the action and enforce the receiving site's active policy and clocks.
///
/// # Errors
/// Rejects a foreign log, wrong site or policy, stale evidence, expired request,
/// conflicting retry or a full inbox.
pub async fn receive_request(
    central: &dyn kyubi_core::LogReplay,
    position: ChainHead,
    inbox: &mut dyn LogStore,
    admission: &PickupPolicy<'_>,
) -> anyhow::Result<ChainHead> {
    use kyubi_core::{LogKind, verify, verify_from};
    ensure!(
        admission.central_log.kind == LogKind::Rules && central.log() == admission.central_log,
        "unexpected central rules log"
    );
    ensure!(
        u128::from(position.id().get()) <= admission.central_capacity.get() as u128,
        "central position exceeds pickup budget"
    );
    let mut stream = central.replay(SeqId::FIRST);
    let mut prior = None;
    let envelope = loop {
        let envelope = poll_fn(|cx| stream.as_mut().poll_next(cx))
            .await
            .context("central request not available")??;
        let head = match prior {
            None => verify(admission.central_log, [&envelope])?.context("missing central seal")?,
            Some(previous) => verify_from(previous, [&envelope])?,
        };
        if head.id() >= position.id() {
            ensure!(head == position, "central request seal mismatch");
            break envelope;
        }
        prior = Some(head);
    };
    let Some(RulesRecord::ActionRequest(request)) =
        envelope.record().open::<RulesRecord>().transpose()?
    else {
        anyhow::bail!("central position does not contain a ticket request");
    };
    ensure!(
        request.site == *admission.site && request.target_scope == admission.site.as_str(),
        "request belongs to another site"
    );
    ensure!(
        request.policy == admission.policy,
        "site write policy changed"
    );
    ensure!(
        request.operation == "create_ticket",
        "unsupported cross-site request"
    );
    ensure!(
        admission.wall_ms < request.valid_until_wall
            && admission.event_ms < request.valid_until_event,
        "ticket request expired"
    );
    seal_request(inbox, &request, admission.inbox_capacity).await
}

/// Site-owned pickup settings and clocks. These are independent of the request body.
pub struct PickupPolicy<'a> {
    /// Configured source of central decisions.
    pub central_log: &'a kyubi_core::LogId,
    /// Receiving site's own identity.
    pub site: &'a kyubi_rules_contract::rules::SiteId,
    /// Digest of the policy currently approved at the site.
    pub policy: kyubi_core::Hash32,
    /// Site wall clock in Unix milliseconds.
    pub wall_ms: i64,
    /// Site event clock in Unix milliseconds.
    pub event_ms: i64,
    /// Maximum number of central records to verify.
    pub central_capacity: NonZeroUsize,
    /// Maximum number of durable site inbox records.
    pub inbox_capacity: NonZeroUsize,
}

pub(super) async fn rules_writer(
    context: &kyubi_base::role::Context,
    dir: &std::path::Path,
    edge: &str,
) -> anyhow::Result<kyubi_wal::WalWriter<kyubi_wal::Sealing>> {
    use kyubi_core::{EdgeId, LogId, LogKind};
    use kyubi_wal::{LogMode, WalConfig, WalWriter};
    std::fs::create_dir_all(dir)?;
    kyubi_base::workspace_context::check_wal_filesystem(dir)?;
    let id = LogId {
        edge: EdgeId::new(edge)?,
        kind: LogKind::Rules,
    };
    let config = WalConfig::builder(
        dir,
        id,
        LogMode::Sealing,
        std::sync::Arc::new(super::replica::ImportAlarms),
    )
    .sealed()
    .owners(context.owners.clone())
    .policy(super::replica::policy(&context.config)?.storage)
    .build()?;
    Ok(WalWriter::<kyubi_wal::Sealing>::open(config).await?)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PickupSettings {
    central_replica: std::path::PathBuf,
    central_id: String,
    site: String,
    collector: String,
    inbox: std::path::PathBuf,
    policy: kyubi_engine_api::Digest,
    central_capacity: NonZeroUsize,
    inbox_capacity: NonZeroUsize,
}

pub(super) fn pickup(
    context: &kyubi_base::role::Context,
    settings: &std::path::Path,
    position: ChainHead,
    event_ms: i64,
) -> anyhow::Result<()> {
    use kyubi_core::{EdgeId, LogId, LogKind};
    use std::time::{SystemTime, UNIX_EPOCH};
    let bytes = kyubi_fs::read_bounded(
        settings,
        kyubi_collector::settings::bootstrap()
            .runtime
            .runtime_input_max_bytes,
    )?;
    let cfg: PickupSettings = toml::from_str(std::str::from_utf8(&bytes)?)?;
    let reader = super::replica::open(
        &cfg.central_replica,
        super::replica::policy(&context.config)?,
        &context.owners,
    )?;
    let acknowledged = reader
        .acked_head()?
        .context("central copy is not acknowledged")?;
    ensure!(
        position.id() <= acknowledged.id(),
        "request is beyond the acknowledged copy"
    );
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
        let mut writer = rules_writer(context, &cfg.inbox, &cfg.collector).await?;
        let central_log = LogId { edge: EdgeId::new(&cfg.central_id)?, kind: LogKind::Rules };
        let site = kyubi_rules_contract::rules::SiteId::new(&cfg.site)?;
        let admission = PickupPolicy {
            central_log: &central_log, site: &site, policy: cfg.policy.0,
            wall_ms: i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?,
            event_ms, central_capacity: cfg.central_capacity, inbox_capacity: cfg.inbox_capacity,
        };
        let received = receive_request(&reader, position, &mut writer, &admission).await?;
        writer.record_acked_head().await?;
        writer.close().await?;
        println!("{}", serde_json::json!({"site":cfg.site,"central_sequence":position.id().get(),"central_hash":position.hash().to_string(),
            "received_sequence":received.id().get(),"received_hash":received.hash().to_string()}));
        Ok(())
    })
}
