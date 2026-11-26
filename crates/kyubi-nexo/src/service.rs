//! Single bounded owner of registry transactions and per-box copy operations.
use crate::{
    Copies,
    error::Error,
    registry::{Decision, Enrolment, Invitation, Registry, State},
    settings::{Clock, Settings},
};
use async_trait::async_trait;
use kyubi_core::{Envelope, LogKind};
use kyubi_engine_api::link::{AdminReply, Administer, Administration, Link, Peer, Reply, Request};
use kyubi_engine_api::sites::{Head, Site};
use kyubi_engine_api::{
    Audit, AuditDecision, AuditSink, Caller, Health, Look, LookQuery, LookReply, Name, Page,
    ReadBudget,
};
use std::{
    num::NonZeroUsize,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, UNIX_EPOCH},
};
use tokio::sync::{mpsc, oneshot};

type Answer<T> = oneshot::Sender<Result<T, Error>>;
/// A stop's answer and what it says, sent once the owner (registry and lock) is gone.
type Stopped = (Answer<()>, Result<(), Error>);
enum Work {
    Exchange(Peer, Request, Answer<Reply>),
    Admin(Name, Administration, Answer<AdminReply>),
    Sites(Option<Name>, NonZeroUsize, Answer<Page<Site>>),
    Audit(Audit),
    Health(u64, Answer<()>),
    Stop(Answer<()>),
}
/// Central owner, with one bounded queue and no request-dependent task collection.
pub struct Service {
    sender: mpsc::Sender<Work>,
    accepting: Arc<AtomicBool>,
    request_bytes: usize,
    clock: Arc<dyn Clock>,
}
impl std::fmt::Debug for Service {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Service")
            .field("queue_capacity", &self.sender.max_capacity())
            .finish_non_exhaustive()
    }
}
impl Service {
    /// Start the owned registry worker and recover copied heads before serving requests.
    ///
    /// # Errors
    /// Refuses invalid settings, locked/unreadable registry, invalid certificates or unsafe/corrupt copies.
    pub async fn start(
        settings: Settings,
        clock: Arc<dyn Clock>,
        authority: kyubi_security::issue::Identity,
        copies: Box<dyn Copies>,
    ) -> Result<Arc<Self>, Error> {
        settings.validate()?;
        let (sender, receiver) = mpsc::channel(settings.queue.get());
        let accepting = Arc::new(AtomicBool::new(true));
        let service = Arc::new(Self {
            accepting: accepting.clone(),
            sender,
            request_bytes: settings.request_bytes.get(),
            clock: clock.clone(),
        });
        let (ready, started) = oneshot::channel();
        let runtime = tokio::runtime::Handle::current();
        tokio::task::spawn_blocking(move || {
            let owner = Owner::open(settings, clock, authority, copies, runtime, accepting);
            match owner {
                Ok(mut owner) => {
                    let _ = ready.send(Ok(()));
                    let stopped = owner.run(receiver);
                    // The registry and its lock go before the stop is answered, so a service
                    // started after `shutdown` returns finds them free.
                    drop(owner);
                    if let Some((reply, result)) = stopped {
                        let _ = reply.send(result);
                    }
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                }
            }
        });
        started
            .await
            .map_err(|error| Error::Io(std::io::Error::other(error)))??;
        Ok(service)
    }
    /// Round trip to the real owner and its durable stores, with immediate admission.
    pub async fn health(&self, reserve_bytes: u64) -> kyubi_process::health::Dependency {
        use kyubi_process::health::Dependency;
        let (reply, answer) = oneshot::channel();
        match self.sender.try_send(Work::Health(reserve_bytes, reply)) {
            Err(mpsc::error::TrySendError::Full(_)) => return Dependency::Busy,
            Err(mpsc::error::TrySendError::Closed(_)) => return Dependency::Closed,
            Ok(()) => {}
        }
        match answer.await {
            Ok(Ok(())) => Dependency::Ready,
            Ok(Err(_)) => Dependency::Unavailable,
            Err(_) => Dependency::Closed,
        }
    }
    fn admit(&self, work: Work) -> Result<(), Error> {
        if !self.accepting.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        match self.sender.try_send(work) {
            Ok(()) => Ok(()),
            Err(mpsc::error::TrySendError::Full(_)) => {
                Err(Error::Budget("central work queue is full"))
            }
            Err(mpsc::error::TrySendError::Closed(_)) => Err(Error::Closed),
        }
    }
    /// Drain accepted work and close every copy before returning.
    ///
    /// # Errors
    /// Returns unavailable-owner or durable-copy close errors.
    pub async fn shutdown(&self) -> Result<(), Error> {
        let (reply, answer) = oneshot::channel();
        self.sender
            .send(Work::Stop(reply))
            .await
            .map_err(|error| Error::Io(std::io::Error::other(error)))?;
        answer
            .await
            .map_err(|error| Error::Io(std::io::Error::other(error)))?
    }
}
#[async_trait]
impl Link for Service {
    async fn exchange(
        &self,
        peer: Peer,
        request: Request,
    ) -> Result<Reply, kyubi_engine_api::Error> {
        if let Err(cause) = kyubi_process::encode_bounded(&request, self.request_bytes) {
            return Err(Error::Json(cause).api());
        }
        let (reply, answer) = oneshot::channel();
        self.admit(Work::Exchange(peer, request, reply))
            .map_err(|e| e.api())?;
        match answer.await {
            Ok(result) => result.map_err(|e| e.api()),
            Err(_) => Err(kyubi_engine_api::Error::Unavailable),
        }
    }
}
#[async_trait]
impl Administer for Service {
    async fn administer(
        &self,
        caller: &Caller,
        change: Administration,
    ) -> Result<AdminReply, kyubi_engine_api::Error> {
        let who = caller
            .person
            .clone()
            .ok_or(kyubi_engine_api::Error::Unauthorized)?;
        if let Err(cause) = kyubi_process::encode_bounded(&change, self.request_bytes) {
            return Err(Error::Json(cause).api());
        }
        let (reply, answer) = oneshot::channel();
        self.admit(Work::Admin(who, change, reply))
            .map_err(|e| e.api())?;
        match answer.await {
            Ok(result) => result.map_err(|e| e.api()),
            Err(_) => Err(kyubi_engine_api::Error::Unavailable),
        }
    }
}
#[async_trait]
impl Look for Service {
    async fn look(
        &self,
        _: &Caller,
        query: LookQuery,
        budget: ReadBudget,
    ) -> Result<LookReply, kyubi_engine_api::Error> {
        match query {
            LookQuery::Sites { after, limit } => {
                if limit > budget.items {
                    return Err(kyubi_engine_api::Error::Budget);
                }
                let (reply, answer) = oneshot::channel();
                self.admit(Work::Sites(after, limit, reply))
                    .map_err(|e| e.api())?;
                match answer.await {
                    Ok(Ok(page)) => {
                        if let Err(cause) = kyubi_process::encode_bounded(&page, budget.bytes.get())
                        {
                            return Err(Error::Json(cause).api());
                        }
                        Ok(LookReply::Sites(page))
                    }
                    Ok(Err(e)) => Err(e.api()),
                    Err(_) => Err(kyubi_engine_api::Error::Unavailable),
                }
            }
            LookQuery::Health {} => Ok(LookReply::Health(Health {
                state: if matches!(
                    self.health(0).await,
                    kyubi_process::health::Dependency::Ready
                ) {
                    kyubi_engine_api::HealthState::Healthy
                } else {
                    kyubi_engine_api::HealthState::Unavailable
                },
                at_ms: self.clock.now_ms(),
            })),
            _ => Err(kyubi_engine_api::Error::Unsupported),
        }
    }
}
impl AuditSink for Service {
    fn record(&self, event: Audit) -> Result<(), kyubi_engine_api::Error> {
        match self.admit(Work::Audit(event)) {
            Ok(()) => Ok(()),
            Err(_) => Err(kyubi_engine_api::Error::AuditUnavailable),
        }
    }
}
struct Owner {
    settings: Settings,
    clock: Arc<dyn Clock>,
    authority: kyubi_security::issue::Identity,
    copies: Box<dyn Copies>,
    runtime: tokio::runtime::Handle,
    registry: Registry,
    state: State,
    accepting: Arc<AtomicBool>,
}
impl Owner {
    fn open(
        settings: Settings,
        clock: Arc<dyn Clock>,
        authority: kyubi_security::issue::Identity,
        mut copies: Box<dyn Copies>,
        runtime: tokio::runtime::Handle,
        accepting: Arc<AtomicBool>,
    ) -> Result<Self, Error> {
        let (mut registry, mut state) = Registry::open(&settings)?;
        if state.enrolments.len() > settings.sites.get().saturating_add(settings.pending.get())
            || state.invitations.len() > settings.pending.get()
            || state.decisions.len() > settings.decisions.get()
        {
            return Err(Error::Budget("stored registry exceeds captured limits"));
        }
        for entry in state
            .enrolments
            .values_mut()
            .filter(|e| e.certificate.is_some())
        {
            entry.status.head = runtime.block_on(copies.head(&entry.log.0))?.map(|h| Head {
                sequence: h.id().get(),
                hash: h.hash().to_string(),
            });
        }
        registry.save(&state)?;
        Ok(Self {
            settings,
            clock,
            authority,
            copies,
            runtime,
            registry,
            state,
            accepting,
        })
    }
    fn persist<T>(&mut self, result: Result<T, Error>) -> Result<T, Error> {
        if let Err(error) = self.registry.save(&self.state) {
            self.accepting.store(false, Ordering::Release);
            return Err(error);
        }
        result
    }
    fn refusal(&mut self, fingerprint: Option<&str>, error: &Error) {
        self.state.refusals = self.state.refusals.saturating_add(1);
        self.state.last_refusal = Some(error.category().into());
        if let Some(entry) = self
            .state
            .enrolments
            .values_mut()
            .find(|e| fingerprint.is_some() && e.fingerprint.as_deref() == fingerprint)
        {
            entry.status.refusals = entry.status.refusals.saturating_add(1);
            entry.status.last_refusal = Some(error.category().into());
            if entry.active_refusal.as_deref() != Some(error.category()) {
                tracing::warn!(
                    site = entry.site.as_str(),
                    cause = error.category(),
                    "site link refused"
                );
                entry.active_refusal = Some(error.category().into());
            }
        }
    }
    /// Serve until stopped; a stop's answer is returned, to be sent once this owner is gone.
    fn run(&mut self, mut receiver: mpsc::Receiver<Work>) -> Option<Stopped> {
        while let Some(work) = receiver.blocking_recv() {
            if let Work::Health(reserve, reply) = work {
                let result = if !self.accepting.load(Ordering::Acquire) {
                    Err(Error::Refused("registry needs recovery"))
                } else {
                    self.registry
                        .health(&self.settings.directory)
                        .and_then(|()| self.runtime.block_on(self.copies.health(reserve)))
                };
                let _ = reply.send(result);
                continue;
            }
            if !self.accepting.load(Ordering::Acquire) && !matches!(work, Work::Stop(_)) {
                match work {
                    Work::Exchange(_, _, reply) => {
                        let _ = reply.send(Err(Error::Closed));
                    }
                    Work::Admin(_, _, reply) => {
                        let _ = reply.send(Err(Error::Closed));
                    }
                    Work::Sites(_, _, reply) => {
                        let _ = reply.send(Err(Error::Closed));
                    }
                    Work::Audit(_) => {}
                    Work::Health(_, _) | Work::Stop(_) => unreachable!(),
                }
                continue;
            }
            match work {
                Work::Exchange(peer, request, reply) => {
                    let result = self.exchange(&peer, request);
                    if let Err(error) = &result {
                        self.refusal(peer.certificate.as_deref(), error);
                    }
                    let result = self.persist(result);
                    let _ = reply.send(result);
                }
                Work::Admin(who, change, reply) => {
                    let result = self.administer(who, change);
                    if let Err(error) = &result {
                        self.refusal(None, error);
                    }
                    let result = self.persist(result);
                    let _ = reply.send(result);
                }
                Work::Sites(after, limit, reply) => {
                    let _ = reply.send(self.sites(after, limit));
                }
                Work::Audit(audit) => {
                    if let AuditDecision::Refused { error } = audit.decision {
                        self.refusal(None, &Error::Api(error));
                        let _ = self.persist(Ok(()));
                    }
                }
                Work::Health(_, _) => unreachable!("health was handled before mutation dispatch"),
                Work::Stop(reply) => {
                    let result = self.runtime.block_on(self.copies.close());
                    return Some((reply, result));
                }
            }
        }
        if let Err(error) = self.runtime.block_on(self.copies.close()) {
            tracing::error!(%error, "central copy shutdown failed");
        }
        None
    }
    fn sites(&self, after: Option<Name>, limit: NonZeroUsize) -> Result<Page<Site>, Error> {
        let now = self.clock.now_ms();
        let mut sites: Vec<_> = self
            .state
            .enrolments
            .values()
            .map(|e| e.status.clone())
            .collect();
        sites.sort_by(|a, b| a.log.0.edge.cmp(&b.log.0.edge));
        sites.retain(|s| {
            after
                .as_ref()
                .is_none_or(|a| s.log.0.edge.as_str() > a.as_str())
        });
        let more = sites.len() > limit.get();
        sites.truncate(limit.get());
        for site in &mut sites {
            site.delay_ms = site
                .last_record_time
                .map(|t| now.saturating_sub(t).max(0) as u64);
        }
        let next = if more {
            sites
                .last()
                .map(|s| Name::new(s.log.0.edge.as_str()))
                .transpose()?
        } else {
            None
        };
        Ok(Page { items: sites, next })
    }
    fn authorised(
        &self,
        peer: &Peer,
        log: &kyubi_engine_api::LogName,
        site: &Name,
    ) -> Result<String, Error> {
        let fingerprint = peer
            .certificate
            .as_deref()
            .ok_or(kyubi_engine_api::Error::Unauthorized)?;
        let (request, entry) = self
            .state
            .enrolments
            .iter()
            .find(|(_, e)| e.fingerprint.as_deref() == Some(fingerprint))
            .ok_or(kyubi_engine_api::Error::Unauthorized)?;
        if entry.status.revoked {
            return Err(Error::Refused("box revoked"));
        }
        if &entry.log != log || &entry.site != site {
            return Err(Error::Refused(
                "certificate does not own the claimed box and site",
            ));
        }
        Ok(request.clone())
    }
    fn exchange(&mut self, peer: &Peer, request: Request) -> Result<Reply, Error> {
        let now = self.clock.now_ms();
        match request {
            Request::Enrol {
                code,
                log,
                valid_from,
                request,
            } => {
                let code_hash = kyubi_security::fingerprint(code.as_bytes());
                let invitation = self
                    .state
                    .invitations
                    .get(&code_hash)
                    .filter(|i| now < i.expires_at)
                    .cloned()
                    .ok_or(Error::Refused(
                        "invitation is invalid, expired or already used",
                    ))?;
                if valid_from == 0 || log.0.kind != LogKind::Raw {
                    return Err(Error::Refused(
                        "enrolment requires an original raw log and a positive site boundary",
                    ));
                }
                if request.len() > self.settings.certificate_bytes.get() {
                    return Err(Error::Budget("certificate request exceeds its budget"));
                }
                if self.state.enrolments.values().any(|e| e.log == log) {
                    return Err(Error::Refused("box log is already enrolled"));
                }
                if self
                    .state
                    .enrolments
                    .values()
                    .filter(|e| e.certificate.is_none())
                    .count()
                    >= self.settings.pending.get()
                {
                    return Err(Error::Budget("pending enrolment quota reached"));
                }
                kyubi_security::issue::Identity::verify_request(
                    &request,
                    self.settings.rsa_bits.get(),
                )?;
                let digest = kyubi_security::fingerprint(&request);
                if self.state.enrolments.contains_key(&digest) {
                    return Err(Error::Refused("certificate request already used"));
                }
                let status = Site {
                    site: invitation.site.clone(),
                    log: log.clone(),
                    head: None,
                    last_contact: None,
                    last_record_time: None,
                    delay_ms: None,
                    refusals: 0,
                    last_refusal: None,
                    revoked: false,
                };
                self.state.enrolments.insert(
                    digest.clone(),
                    Enrolment {
                        log,
                        site: invitation.site.clone(),
                        valid_from,
                        request,
                        certificate: None,
                        fingerprint: None,
                        status,
                        active_refusal: None,
                    },
                );
                self.state.invitations.remove(&code_hash);
                Ok(Reply::Pending {
                    request: digest,
                    site: invitation.site,
                    valid_from,
                })
            }
            Request::Certificate { request } => {
                let entry = self
                    .state
                    .enrolments
                    .get(&request)
                    .ok_or(kyubi_engine_api::Error::NotFound)?;
                if entry.status.revoked {
                    return Err(Error::Refused("box revoked"));
                }
                match &entry.certificate {
                    Some(certificate) => Ok(Reply::Certificate {
                        certificate: certificate.clone(),
                        site: entry.site.clone(),
                        valid_from: entry.valid_from,
                    }),
                    None => Ok(Reply::Pending {
                        request,
                        site: entry.site.clone(),
                        valid_from: entry.valid_from,
                    }),
                }
            }
            Request::Hello { log, site } => {
                let key = self.authorised(peer, &log, &site)?;
                let entry = self.state.enrolments.get_mut(&key).ok_or(Error::Closed)?;
                entry.status.last_contact = Some(now);
                // Immutable implemented wire version, not a deployment setting.
                Ok(Reply::Ready {
                    version: "1.0".into(),
                })
            }
            Request::Import {
                log,
                site,
                envelopes,
            } => {
                let key = self.authorised(peer, &log, &site)?;
                if envelopes.is_empty() || envelopes.len() > self.settings.batch_records.get() {
                    return Err(Error::Budget("invalid batch record count"));
                }
                let entry = self.state.enrolments.get(&key).ok_or(Error::Closed)?;
                let decoded = envelopes
                    .iter()
                    .map(|bytes| Envelope::from_wire(bytes))
                    .collect::<Result<Vec<_>, _>>()?;
                for record in &decoded {
                    let expected = if record.id().get() < entry.valid_from {
                        log.0.edge.as_str()
                    } else {
                        site.as_str()
                    };
                    if record.site(&log.0).map(|s| s.as_str()) != Ok(expected) {
                        return Err(Error::Refused(
                            "sealed site differs from the approved enrolment boundary",
                        ));
                    }
                }
                let last = decoded.last().ok_or(Error::Refused("empty batch"))?;
                let expected = (last.id(), *last.hash());
                let head = self.runtime.block_on(self.copies.head(&log.0))?;
                if head.is_some_and(|head| last.id() < head.id()) {
                    return Err(Error::Refused("old batch replay refused"));
                }
                let last_time = decoded.iter().rev().find_map(|r| match r.record() {
                    kyubi_core::Record::RawPayload(r) => Some(r.t_wall.get()),
                    _ => None,
                });
                let receipt = self.runtime.block_on(self.copies.import(&log.0, decoded))?;
                let head = receipt
                    .head
                    .ok_or(Error::Refused("copy did not return a durable head"))?;
                if head.id() != expected.0 || head.hash() != &expected.1 {
                    return Err(Error::Refused(
                        "copy confirmation differs from submitted head",
                    ));
                }
                let entry = self.state.enrolments.get_mut(&key).ok_or(Error::Closed)?;
                entry.status.head = Some(Head {
                    sequence: head.id().get(),
                    hash: head.hash().to_string(),
                });
                entry.status.last_contact = Some(now);
                if let Some(time) = last_time {
                    entry.status.last_record_time = Some(time);
                }
                entry.active_refusal = None;
                Ok(Reply::Confirmed {
                    sequence: head.id().get(),
                    hash: head.hash().to_string(),
                })
            }
        }
    }
    fn administer(&mut self, who: Name, change: Administration) -> Result<AdminReply, Error> {
        if self.state.decisions.len() >= self.settings.decisions.get() {
            return Err(Error::Budget(
                "human decision history quota reached; previous approvals retained",
            ));
        }
        let now = self.clock.now_ms();
        let (reply, operation, subject) = match change {
            Administration::Invite { site } => {
                kyubi_core::EdgeId::new(site.as_str())?;
                self.state
                    .invitations
                    .retain(|_, invitation| now < invitation.expires_at);
                if self.state.invitations.len() >= self.settings.pending.get() {
                    return Err(Error::Budget("invitation quota reached"));
                }
                // 256 bits is the invitation entropy requirement, not an operating limit.
                const CODE_BYTES: usize = 32;
                let mut random = [0_u8; CODE_BYTES];
                getrandom::fill(&mut random)?;
                let code = kyubi_security::fingerprint(&random);
                let expires_at = now
                    .checked_add(
                        i64::try_from(self.settings.invitation_ms.get())
                            .map_err(|e| Error::Io(std::io::Error::other(e)))?,
                    )
                    .ok_or(Error::Refused("invitation expiry overflow"))?;
                self.state.invitations.insert(
                    kyubi_security::fingerprint(code.as_bytes()),
                    Invitation {
                        site: site.clone(),
                        expires_at,
                    },
                );
                (
                    AdminReply::Invitation { code, expires_at },
                    "invite",
                    site.as_str().to_owned(),
                )
            }
            Administration::Approve { request } => {
                if self
                    .state
                    .enrolments
                    .values()
                    .filter(|e| e.certificate.is_some())
                    .count()
                    >= self.settings.sites.get()
                {
                    return Err(Error::Budget("approved box quota reached"));
                }
                let entry = self
                    .state
                    .enrolments
                    .get(&request)
                    .ok_or(kyubi_engine_api::Error::NotFound)?;
                if entry.certificate.is_some() || entry.status.revoked {
                    return Err(Error::Refused("request is already approved or revoked"));
                }
                let start = UNIX_EPOCH
                    .checked_add(Duration::from_millis(
                        u64::try_from(now).map_err(|e| Error::Io(std::io::Error::other(e)))?,
                    ))
                    .ok_or(Error::Refused("certificate time overflow"))?;
                let end = start
                    .checked_add(Duration::from_millis(self.settings.certificate_ms.get()))
                    .ok_or(Error::Refused("certificate expiry overflow"))?;
                // The approved site travels in the certificate so the box can compare it
                // with its own settings before every link session.
                let subject = kyubi_engine_api::link::certificate_subject(&entry.log, &entry.site);
                let request_data = kyubi_security::issue::Request {
                    subject: &subject,
                    not_before: start,
                    not_after: end,
                    serial: 0,
                    ca: false,
                    key_usage: kyubi_security::issue::KeyUsages::DigitalSignature.into(),
                    extended: &["1.3.6.1.5.5.7.3.2"],
                    dns: &[],
                    ips: &[],
                    uris: &[],
                };
                let certificate = self.authority.sign_request(
                    &entry.request,
                    &request_data,
                    self.settings.rsa_bits.get(),
                )?;
                if certificate.len() > self.settings.certificate_bytes.get() {
                    return Err(Error::Budget("issued certificate exceeds captured budget"));
                }
                let entry = self
                    .state
                    .enrolments
                    .get_mut(&request)
                    .ok_or(Error::Closed)?;
                entry.fingerprint = Some(kyubi_security::fingerprint(&certificate));
                entry.certificate = Some(certificate);
                (AdminReply::Recorded {}, "approve", request)
            }
            Administration::Revoke { log } => {
                let entry = self
                    .state
                    .enrolments
                    .values_mut()
                    .find(|e| e.log == log)
                    .ok_or(kyubi_engine_api::Error::NotFound)?;
                entry.status.revoked = true;
                (AdminReply::Recorded {}, "revoke", log.0.to_string())
            }
        };
        self.state.decisions.push(Decision {
            who,
            at: now,
            operation: operation.into(),
            subject,
        });
        Ok(reply)
    }
}
