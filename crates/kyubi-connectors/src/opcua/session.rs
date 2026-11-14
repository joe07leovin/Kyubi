//! The only owner of the OPC UA session (ADR 0008, "Read only").
//!
//! [`ReadOnlySession`] holds the library's `Session` privately and exposes
//! only the services Kyubi needs: connect and close, `GetEndpoints` (as
//! part of connecting), `Browse` and `BrowseNext`, `Read`,
//! `TranslateBrowsePaths`, and the subscription and monitored-item services.
//! There is no way to write, call a method, update history or change the
//! address space through it, and no way to reach the session underneath.
//!
//! `clippy.toml` bans the library's `Session` type everywhere except the one
//! field below, and bans its write paths outright.

use std::fmt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context as TaskContext, Poll};
use std::time::Duration;

use futures_core::Stream;
use kyubi_core::{EdgeId, TimestampMs};
use opcua::client::{
    ClientBuilder, HistoryReadAction, IdentityToken, OnSubscriptionNotificationCore, Password,
    SessionPollResult,
};
use opcua::crypto::{CertificateStore, SecurityPolicy, X509};
use opcua::sync::RwLock;
use opcua::types::{
    AttributeId, BrowseDescription, BrowsePath, BrowsePathResult, BrowseResult, ByteString,
    ContextOwned, DataValue, EndpointDescription, HistoryReadResult, HistoryReadValueId,
    MessageSecurityMode, MonitoredItemCreateRequest, MonitoredItemCreateResult, NodeId,
    ReadRawModifiedDetails, ReadValueId, StatusCode, TimestampsToReturn, UserTokenType, VariableId,
    Variant,
};

use super::certificate::{self, ClientCertificate};
use super::config::{EndpointUrl, Identity, OpcUaDevice, Policy, PolicyChoice, Security};
use super::history::{self, HistoryError, HistoryTransport, RawHistory, RawHistoryQuery};
use super::insecure::{self, Insecure};
use super::node::Namespaces;
use super::transport::{self, EachAddress};
use crate::clock::{Clock as _, SystemClock};
use kyubi_core::retry::Backoff;

/// A subscription on the server, as the server numbered it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SubscriptionId(u32);

/// A monitored item on the server, as the server numbered it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MonitoredItemId(u32);

impl MonitoredItemId {
    /// The id from a `CreateMonitoredItems` result.
    pub fn of(result: &MonitoredItemCreateResult) -> Self {
        Self(result.monitored_item_id)
    }
}

/// What a new subscription asks the server for, or what the server
/// revised it to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubscriptionSettings {
    /// How often the server sends notifications.
    pub publishing_interval: Duration,
    /// Publishing intervals without data before the server sends a keep-alive.
    pub max_keep_alive_count: u32,
    /// Publishing intervals without a publish request before the server
    /// drops the subscription; at least three times the keep-alive count.
    pub lifetime_count: u32,
}

/// A session with one OPC UA server that can only read.
///
/// Created by [`connect`](Self::connect), which also returns the
/// [`SessionEvents`] that must be polled for anything to happen.
pub struct ReadOnlySession {
    #[expect(
        clippy::disallowed_types,
        reason = "the one place that holds the library's session (ADR 0008)"
    )]
    inner: Arc<opcua::client::Session>,
    /// How long [`close`](Self::close) may take.
    close_timeout: Duration,
    read_limits: super::ReadLimits,
    /// Security `None` only: kept until both halves are dropped.
    _insecure: Option<Arc<Insecure>>,
    /// Secured only: the client certificate the session was opened with.
    client_certificate: Option<ClientCertificate>,
}

impl fmt::Debug for ReadOnlySession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReadOnlySession").finish_non_exhaustive()
    }
}

/// The session's event loop, as a stream: connects, reconnects, keeps alive
/// and publishes while it is polled. Ends when the session is closed.
pub struct SessionEvents {
    stream: Pin<Box<dyn Stream<Item = Result<SessionPollResult, StatusCode>> + Send>>,
    /// Security `None` only: the event loop runs under its log filter.
    insecure: Option<Arc<Insecure>>,
}

impl fmt::Debug for SessionEvents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionEvents").finish_non_exhaustive()
    }
}

impl Stream for SessionEvents {
    type Item = Result<SessionPollResult, StatusCode>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        let stream = this.stream.as_mut();
        insecure::quietly(this.insecure.as_deref(), || stream.poll_next(cx))
    }
}

/// Why a session could not be set up, or a service failed.
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// The client's own certificate or key is missing or unreadable.
    #[error(
        "the client certificate {} or its key {} is missing or unreadable; create them with `kyubi cert create --device <id>`",
        cert.display(), key.display()
    )]
    MissingClientCertificate {
        /// Where the certificate is expected.
        cert: PathBuf,
        /// Where the private key is expected.
        key: PathBuf,
    },
    /// The client's own certificate has expired: no session is opened with
    /// it. Replace it (`kyubi cert create --device <id> --replace`)
    /// and the next attempt uses the new one.
    #[error(
        "the client certificate {} expired at {not_after}; make a new one with `kyubi cert create --device <id> --replace` and give it to the server's owner",
        cert.display()
    )]
    ClientCertificateExpired {
        /// The certificate.
        cert: PathBuf,
        /// The end of its validity, RFC 3339.
        not_after: String,
    },
    /// The temporary certificate folder for security `None` could not be
    /// created.
    #[error("cannot create a temporary certificate folder for security mode None")]
    TemporaryCertificateFolder {
        /// Why.
        #[source]
        source: std::io::Error,
    },
    /// The required private Open credential snapshot is absent or incomplete.
    #[error("native login credentials were not delivered through the private Open frame")]
    Credentials,
    /// The certificate store's folders could not be created.
    #[error("cannot prepare the certificate store {}: {reason}", pki_dir.display())]
    CertificateStore {
        /// The device's `pki_dir`.
        pki_dir: PathBuf,
        /// Why, as the library said.
        reason: String,
    },
    /// The server's certificate is not in `trusted/`. It was stored in
    /// `rejected/` for an operator to review and, if genuine, move to
    /// `trusted/`. It may be a new certificate, or a man in the middle.
    #[error(
        "the server certificate {thumbprint} is not trusted; it is in {}: if it is genuine, move it to the trusted/ folder next to it",
        file.display()
    )]
    ServerCertificateUntrusted {
        /// Its thumbprint (SHA-1, hex).
        thumbprint: String,
        /// Where it was stored.
        file: PathBuf,
    },
    /// The server's certificate is trusted but not valid now.
    #[error(
        "the server certificate {thumbprint} is not valid now: valid from {not_before} to {not_after}"
    )]
    ServerCertificateExpired {
        /// Its thumbprint (SHA-1, hex).
        thumbprint: String,
        /// Valid from (RFC 3339).
        not_before: String,
        /// Valid until (RFC 3339).
        not_after: String,
    },
    /// The server's certificate is trusted but does not name the host
    /// connected to.
    #[error(
        "the server certificate {thumbprint} does not name the host {host} connected to; the server's certificate must list it, or connect by a name it lists"
    )]
    ServerCertificateHostname {
        /// Its thumbprint (SHA-1, hex).
        thumbprint: String,
        /// The configured host.
        host: String,
    },
    /// The server's certificate is missing, unreadable, or fails another
    /// check (application URI, key length).
    #[error("the server certificate {thumbprint} is not acceptable: {reason}")]
    ServerCertificateInvalid {
        /// Its thumbprint (SHA-1, hex), or "none".
        thumbprint: String,
        /// Why.
        reason: String,
    },
    /// The user certificate or its key could not be read.
    #[error("cannot read the user certificate or key {}: {reason}", path.display())]
    UserCertificate {
        /// The file.
        path: PathBuf,
        /// Why, as the library said.
        reason: String,
    },
    /// The server offers no endpoint with the configured security and login.
    #[error("{url} offers no endpoint for {wanted}; it offers: {}", offered.join("; "))]
    NoMatchingEndpoint {
        /// The configured URL.
        url: String,
        /// The configured security mode, policy and login.
        wanted: String,
        /// What the server offers, one entry per endpoint.
        offered: Vec<String>,
    },
    /// A step took longer than its configured timeout.
    #[error("OPC UA {step} took longer than {after:?}")]
    TimedOut {
        /// The step.
        step: &'static str,
        /// The timeout.
        after: Duration,
    },
    /// A service answered with something other than what it must return.
    #[error("OPC UA {service} returned {got}")]
    Unexpected {
        /// The service, and what was asked for.
        service: &'static str,
        /// What came back.
        got: String,
    },
    /// A service call failed, including `GetEndpoints` and session setup.
    #[error("OPC UA {service} failed")]
    Service {
        /// The service.
        service: &'static str,
        /// The library's error, with the status code.
        #[source]
        source: opcua::types::Error,
    },
}

impl SessionError {
    fn service(service: &'static str) -> impl FnOnce(opcua::types::Error) -> Self {
        move |source| Self::Service { service, source }
    }
}

/// A close has a budget independent of service, connect and delete timeouts.
async fn close_request(
    budget: Duration,
    request: impl std::future::Future<Output = Result<(), opcua::types::Error>>,
) -> Result<(), SessionError> {
    tokio::time::timeout(budget, request)
        .await
        .map_err(|_| SessionError::TimedOut {
            step: "CloseSession",
            after: budget,
        })?
        .map_err(SessionError::service("CloseSession"))
}

impl ReadOnlySession {
    /// Sets up a session with `device`; nothing is connected until the
    /// returned [`SessionEvents`] are polled.
    ///
    /// Asks the configured URL for its endpoints, picks the one matching the
    /// configured security and login, and connects to the configured URL, not
    /// the one the server advertises (ADR 0008, finding 5).
    ///
    /// Asking for endpoints is one attempt, bounded by `timeouts.connect`: if
    /// the server cannot be reached, this returns an error and the caller
    /// decides when to try again. (The library would otherwise retry it
    /// forever inside this call.) Every address the host resolves to is
    /// tried in turn (finding 13). Once the
    /// session is set up, the library reconnects forever with the configured
    /// backoff and never recreates subscriptions itself (finding 3); the
    /// caller does that on a new session.
    ///
    /// The client's application URI is `urn:kyubi:<edge>:<device>`. No key
    /// pair is ever generated here, and server certificates are never trusted
    /// automatically. With security `None` the library's certificate store
    /// is a temporary folder, removed when the session and its events are
    /// dropped.
    pub async fn connect(
        device: &OpcUaDevice,
        edge: &EdgeId,
    ) -> Result<(Self, SessionEvents), SessionError> {
        let invalid_policy = |reason| SessionError::Service {
            service: "read policy",
            source: opcua::types::Error::new(StatusCode::BadConfigurationError, reason),
        };
        device.read_limits.validate().map_err(invalid_policy)?;
        device.sdk_policy().validate().map_err(invalid_policy)?;
        let probe_interval = device
            .read_limits
            .probe_interval(device.timeouts.dead_session)
            .map_err(invalid_policy)?;
        if let Security::None(_) = device.security {
            tracing::warn!(
                device = %device.id,
                url = device.endpoint.as_str(),
                "OPC UA security mode None: everything is sent unsigned and unencrypted"
            );
        }
        let identity = identity_token(&device.identity, &device.credentials)?;
        let (pki_dir, insecure, client_certificate) =
            certificate_store(&device.security, system_now())?;
        let quiet = insecure.as_deref();
        let setup = |builder: ClientBuilder| {
            insecure::quietly(quiet, || builder.client()).map_err(|problems| {
                SessionError::Service {
                    service: "client setup",
                    source: opcua::types::Error::new(
                        StatusCode::BadConfigurationError,
                        problems.join("; "),
                    ),
                }
            })
        };
        // One attempt only; see above.
        let endpoints_client = setup(
            client_builder(device, edge, pki_dir.clone(), probe_interval).session_retry_limit(0),
        )?;
        let client = setup(client_builder(device, edge, pki_dir, probe_interval))?;
        let offered = tokio::time::timeout(
            device.timeouts.connect,
            insecure::quietly_async(
                quiet,
                endpoints_client.get_server_endpoints_from_url(transport::connector(
                    device.endpoint.as_str(),
                    device.timeouts.connect,
                )),
            ),
        )
        .await
        .map_err(|_| SessionError::TimedOut {
            step: "GetEndpoints",
            after: device.timeouts.connect,
        })?
        .map_err(SessionError::service("GetEndpoints"))?;
        let endpoint = select_endpoint(
            &offered,
            &device.endpoint,
            &device.security,
            &device.identity,
        )?;
        // The library checks the certificate again when it opens the
        // secure channel, but it retries that quietly forever (finding
        // 14); checked here, a rejection is a typed error at once.
        if let Some(pki_dir) = device.security.pki_dir() {
            verify_server_certificate(pki_dir, &endpoint, device.endpoint.host())?;
        }
        let certificates = client.certificate_store().clone();
        let (inner, event_loop) = insecure::quietly(quiet, || {
            client
                .session_builder()
                .with_connector(EachAddress {
                    backoff: Arc::new(Mutex::new(Backoff::doubling(
                        device.reconnect.initial,
                        device.reconnect.max,
                        device.reconnect.jitter,
                    ))),
                    timeout: device.timeouts.connect,
                })
                .connect_to_endpoint_directly(endpoint)?
                .user_identity_token(identity)
                .build(certificates)
        })
        .map_err(SessionError::service("session setup"))?;
        Ok((
            Self {
                inner,
                close_timeout: device.timeouts.session_close,
                read_limits: device.read_limits,
                _insecure: insecure.clone(),
                client_certificate,
            },
            SessionEvents {
                stream: Box::pin(event_loop.enter()),
                insecure,
            },
        ))
    }

    /// Closes the session and its channel, deleting its subscriptions on the
    /// server, and stops reconnecting. The [`SessionEvents`] then end.
    /// Bounded by `timeouts.session_close_ms`: a session that never connected may
    /// never finish closing.
    pub async fn close(&self) -> Result<(), SessionError> {
        close_request(self.close_timeout, self.inner.disconnect()).await
    }

    /// The client certificate this session was opened with; `None` with
    /// security `None`. The session must not outlive it (ADR 0013, step 11).
    pub fn client_certificate(&self) -> Option<&ClientCertificate> {
        self.client_certificate.as_ref()
    }
    /// Non-secret operating limits captured when this session was admitted.
    pub fn read_limits(&self) -> super::ReadLimits {
        self.read_limits
    }

    /// `Browse`: the references of each node. A result may carry a
    /// continuation point for [`browse_next`](Self::browse_next).
    pub async fn browse(
        &self,
        nodes: &[BrowseDescription],
        max_references_per_node: u32,
    ) -> Result<Vec<BrowseResult>, SessionError> {
        self.inner
            .browse(nodes, max_references_per_node, None)
            .await
            .map_err(SessionError::service("Browse"))
    }

    /// `BrowseNext`: continues browses, or releases their continuation
    /// points when `release` is true.
    pub async fn browse_next(
        &self,
        release: bool,
        continuation_points: &[ByteString],
    ) -> Result<Vec<BrowseResult>, SessionError> {
        self.inner
            .browse_next(release, continuation_points)
            .await
            .map_err(SessionError::service("BrowseNext"))
    }

    /// `Read`: attributes of nodes, such as the server's `NamespaceArray` or
    /// a variable's `DataType`. `max_age` 0 asks the server for fresh values.
    pub async fn read(
        &self,
        nodes: &[ReadValueId],
        timestamps: TimestampsToReturn,
        max_age: Duration,
    ) -> Result<Vec<DataValue>, SessionError> {
        self.inner
            .read(nodes, timestamps, max_age.as_secs_f64() * 1_000.0)
            .await
            .map_err(SessionError::service("Read"))
    }

    /// `HistoryRead` of raw values (ADR 0015): `ReadRawModifiedDetails` with
    /// `isReadModified` and `returnBounds` false, at most
    /// `query.chunk_values` per request, following continuation points and
    /// releasing any that are abandoned. Raw only: not processed, at-time or
    /// events. Every request and the whole read are bounded by the query's
    /// timeouts. A server or node without history is
    /// [`HistoryError::NotSupported`].
    pub async fn history_read_raw(
        &self,
        query: &RawHistoryQuery,
    ) -> Result<RawHistory, HistoryError> {
        self.history_handle().history_read_raw(query).await
    }

    /// The server's `NamespaceArray`, read now: namespace URIs by index, to
    /// resolve `nsu=` addresses for this session.
    pub async fn namespaces(&self) -> Result<Namespaces, SessionError> {
        let node = ReadValueId {
            node_id: VariableId::Server_NamespaceArray.into(),
            attribute_id: AttributeId::Value as u32,
            ..Default::default()
        };
        let values = self
            .read(&[node], TimestampsToReturn::Neither, Duration::ZERO)
            .await?;
        let unexpected = |got: String| SessionError::Unexpected {
            service: "Read of NamespaceArray",
            got,
        };
        match values.into_iter().next() {
            Some(DataValue {
                value: Some(Variant::Array(array)),
                ..
            }) => array
                .values
                .into_iter()
                .map(|v| match v {
                    Variant::String(s) => Ok(s.to_string()),
                    other => Err(unexpected(format!(
                        "a namespace that is not a string: {other:?}"
                    ))),
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Namespaces::new),
            other => Err(unexpected(format!("{other:?}"))),
        }
    }

    /// `TranslateBrowsePathsToNodeIds`: node ids for browse paths.
    pub async fn translate_browse_paths(
        &self,
        paths: &[BrowsePath],
    ) -> Result<Vec<BrowsePathResult>, SessionError> {
        self.inner
            .translate_browse_paths_to_node_ids(paths)
            .await
            .map_err(SessionError::service("TranslateBrowsePathsToNodeIds"))
    }

    /// `CreateSubscription`, publishing enabled, priority 0, with the captured
    /// notifications-per-publish budget. `on_notification` receives every
    /// notification the session's event loop takes in.
    pub async fn create_subscription(
        &self,
        settings: SubscriptionSettings,
        on_notification: impl OnSubscriptionNotificationCore + 'static,
    ) -> Result<SubscriptionId, SessionError> {
        self.inner
            .create_subscription(
                settings.publishing_interval,
                settings.lifetime_count,
                settings.max_keep_alive_count,
                self.read_limits.max_notifications_per_publish.get(),
                0,
                true,
                on_notification,
            )
            .await
            .map(SubscriptionId)
            .map_err(SessionError::service("CreateSubscription"))
    }

    /// The settings the server revised a subscription to, as the library
    /// keeps them; `None` for a subscription it does not know. Sends
    /// nothing.
    pub fn revised_subscription(
        &self,
        subscription: SubscriptionId,
    ) -> Option<SubscriptionSettings> {
        self.inner
            .subscription_state()
            .lock()
            .get(subscription.0)
            .map(|s| SubscriptionSettings {
                publishing_interval: s.publishing_interval(),
                max_keep_alive_count: s.max_keep_alive_count(),
                lifetime_count: s.lifetime_count(),
            })
    }

    /// `DeleteSubscriptions`, with a status per subscription.
    pub async fn delete_subscriptions(
        &self,
        ids: &[SubscriptionId],
    ) -> Result<Vec<StatusCode>, SessionError> {
        let ids: Vec<u32> = ids.iter().map(|id| id.0).collect();
        self.inner
            .delete_subscriptions(&ids)
            .await
            .map_err(SessionError::service("DeleteSubscriptions"))
    }

    /// `CreateMonitoredItems` on a subscription, with a result per item in
    /// request order.
    pub async fn create_monitored_items(
        &self,
        subscription: SubscriptionId,
        timestamps: TimestampsToReturn,
        items: Vec<MonitoredItemCreateRequest>,
    ) -> Result<Vec<MonitoredItemCreateResult>, SessionError> {
        self.inner
            .create_monitored_items(subscription.0, timestamps, items)
            .await
            .map(|created| created.into_iter().map(|c| c.result).collect())
            .map_err(SessionError::service("CreateMonitoredItems"))
    }

    /// `DeleteMonitoredItems` on a subscription, with a status per item.
    pub async fn delete_monitored_items(
        &self,
        subscription: SubscriptionId,
        items: &[MonitoredItemId],
    ) -> Result<Vec<StatusCode>, SessionError> {
        let items: Vec<u32> = items.iter().map(|id| id.0).collect();
        self.inner
            .delete_monitored_items(subscription.0, &items)
            .await
            .map_err(SessionError::service("DeleteMonitoredItems"))
    }

    /// Sends publish requests now instead of at the next interval. Needed
    /// after a reactivated session, where publishing otherwise never
    /// resumes (ADR 0008, finding 4), and by the stall watchdog.
    pub fn trigger_publish_now(&self) {
        self.inner.trigger_publish_now();
    }

    /// The session's encoding context, for re-encoding values as OPC UA
    /// Binary (`map_data_value`).
    pub fn encoding_context(&self) -> Arc<RwLock<ContextOwned>> {
        self.inner.context()
    }
}

/// A cheap, shareable handle on a session that can only send `HistoryRead`
/// (ADR 0015): what the backfill worker reads through while the source's
/// driver keeps the session itself.
#[derive(Clone)]
pub struct HistoryHandle {
    #[expect(
        clippy::disallowed_types,
        reason = "holds the library's session for the one HistoryRead (ADR 0008)"
    )]
    inner: Arc<opcua::client::Session>,
}

impl fmt::Debug for HistoryHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryHandle").finish_non_exhaustive()
    }
}

impl HistoryHandle {
    /// `HistoryRead` of raw values; see [`ReadOnlySession::history_read_raw`].
    pub async fn history_read_raw(
        &self,
        query: &RawHistoryQuery,
    ) -> Result<RawHistory, HistoryError> {
        history::read_raw(self, query).await
    }
}

impl ReadOnlySession {
    /// A handle that reads history through this session, for another task.
    /// It stops working once the session is closed.
    pub fn history_handle(&self) -> HistoryHandle {
        HistoryHandle {
            inner: self.inner.clone(),
        }
    }
}

/// The one `HistoryRead` the connector sends: raw values, read only.
impl HistoryTransport for HistoryHandle {
    async fn read(
        &self,
        details: &ReadRawModifiedDetails,
        node: &NodeId,
        continuation: &ByteString,
        release: bool,
    ) -> Result<HistoryReadResult, opcua::types::Error> {
        let mut results = self
            .inner
            .history_read(
                HistoryReadAction::ReadRawModifiedDetails(details.clone()),
                TimestampsToReturn::Both,
                release,
                &[HistoryReadValueId {
                    node_id: node.clone(),
                    continuation_point: continuation.clone(),
                    ..Default::default()
                }],
            )
            .await?;
        if results.len() == 1 {
            Ok(results.remove(0))
        } else {
            Err(opcua::types::Error::new(
                StatusCode::BadUnexpectedError,
                format!(
                    "HistoryRead for one node returned {} results",
                    results.len()
                ),
            ))
        }
    }
}

/// The certificate store's folder, the log filter that comes with a
/// temporary one, and the client certificate in it.
type Store = (PathBuf, Option<Arc<Insecure>>, Option<ClientCertificate>);

/// Where the library keeps certificates: the configured `pki_dir` once the
/// client's key pair is known to be there and valid at `now` (with the
/// certificate), or, without security, a fresh temporary folder that comes
/// with the log filter (`insecure.rs`).
fn certificate_store(security: &Security, now: TimestampMs) -> Result<Store, SessionError> {
    match security {
        Security::Sign { pki_dir, .. } | Security::SignAndEncrypt { pki_dir, .. } => {
            let certificate = check_client_certificate(pki_dir, now)?;
            // `trusted/` and `rejected/`: without them every server
            // certificate fails with an unexpected error, not a rejection.
            CertificateStore::new(pki_dir)
                .ensure_pki_path()
                .map_err(|reason| SessionError::CertificateStore {
                    pki_dir: pki_dir.clone(),
                    reason,
                })?;
            Ok((pki_dir.clone(), None, Some(certificate)))
        }
        Security::None(_) => {
            let insecure = Insecure::new()
                .map_err(|source| SessionError::TemporaryCertificateFolder { source })?;
            Ok((
                insecure.pki_dir().to_owned(),
                Some(Arc::new(insecure)),
                None,
            ))
        }
    }
}

/// The client configuration for one device.
fn client_builder(
    device: &OpcUaDevice,
    edge: &EdgeId,
    pki_dir: PathBuf,
    probe_interval: Duration,
) -> ClientBuilder {
    let name = format!("kyubi:{edge}:{}", device.id);
    let builder = ClientBuilder::new()
        .application_name("Kyubi")
        .application_uri(format!("urn:{name}"))
        .product_uri("urn:kyubi")
        .session_name(name)
        .pki_dir(pki_dir)
        .create_sample_keypair(false)
        .trust_server_certs(false)
        .verify_server_certs(true)
        .recreate_subscriptions(false)
        .session_retry_limit(-1)
        .session_retry_initial(device.reconnect.initial)
        .session_retry_max(device.reconnect.max)
        // Each success shows the session alive (ADR 0013); failures alone
        // never close it: the driver decides from what it hears.
        .keep_alive_interval(probe_interval)
        .max_failed_keep_alive_count(0);
    device.sdk_policy().apply(builder)
}

/// Checks the server certificate offered with `endpoint` against the
/// certificate store in `pki_dir`, as the library does when it opens the
/// channel: trusted (an unknown one is stored in `rejected/`), valid now,
/// naming `host`, and naming the server's application URI.
/// [`ReadOnlySession::connect`] calls it for every secured connect.
pub fn verify_server_certificate(
    pki_dir: &Path,
    endpoint: &EndpointDescription,
    host: &str,
) -> Result<(), SessionError> {
    let store = CertificateStore::new(pki_dir);
    let cert = X509::from_byte_string(&endpoint.server_certificate).map_err(|e| {
        SessionError::ServerCertificateInvalid {
            thumbprint: "none".to_owned(),
            reason: format!("the server sent no readable certificate ({e})"),
        }
    })?;
    let thumbprint = cert.thumbprint().as_hex_string();
    let policy = SecurityPolicy::from_uri(endpoint.security_policy_uri.as_ref());
    let application_uri = endpoint.server.application_uri.as_ref();
    let Err(error) = store.validate_or_reject_application_instance_cert(
        &cert,
        policy,
        Some(host),
        Some(application_uri),
    ) else {
        return Ok(());
    };
    let rejected = store
        .rejected_certs_dir()
        .join(CertificateStore::cert_file_name(&cert));
    let unknown = |_| "unknown".to_owned();
    Err(match error.status() {
        // Unknown, or already in `rejected/` from an earlier attempt.
        StatusCode::BadCertificateUntrusted | StatusCode::BadSecurityChecksFailed
            if rejected.is_file() =>
        {
            SessionError::ServerCertificateUntrusted {
                thumbprint,
                file: rejected,
            }
        }
        StatusCode::BadCertificateTimeInvalid => SessionError::ServerCertificateExpired {
            thumbprint,
            not_before: cert.not_before().map_or_else(unknown, |d| d.to_rfc3339()),
            not_after: cert.not_after().map_or_else(unknown, |d| d.to_rfc3339()),
        },
        StatusCode::BadCertificateHostNameInvalid => SessionError::ServerCertificateHostname {
            thumbprint,
            host: host.to_owned(),
        },
        _ => SessionError::ServerCertificateInvalid {
            thumbprint,
            reason: error.to_string(),
        },
    })
}

/// A secured connection needs the client's own key pair, made beforehand by
/// `kyubi cert create`; the library would otherwise only log it. An
/// expired one is refused too: no session is opened with it (ADR 0013,
/// step 11).
fn check_client_certificate(
    pki_dir: &Path,
    now: TimestampMs,
) -> Result<ClientCertificate, SessionError> {
    let store = CertificateStore::new(pki_dir);
    let cert_path = store.own_certificate_path();
    let key_path = store.own_private_key_path();
    let missing = || SessionError::MissingClientCertificate {
        cert: cert_path.clone(),
        key: key_path.clone(),
    };
    let (Ok(cert), Ok(_)) = (store.read_own_cert(), store.read_own_pkey()) else {
        return Err(missing());
    };
    let certificate =
        certificate::describe(&cert, cert_path.clone(), key_path.clone()).map_err(|_| missing())?;
    if certificate.expires_within(now, Duration::ZERO) {
        return Err(SessionError::ClientCertificateExpired {
            cert: certificate.cert,
            not_after: certificate.not_after_text,
        });
    }
    Ok(certificate)
}

/// The system's wall clock.
fn system_now() -> TimestampMs {
    SystemClock::new().wall()
}

/// The login, with its secrets read from their files.
fn identity_token(
    identity: &Identity,
    credentials: &kyubi_core::credentials::CredentialValues,
) -> Result<IdentityToken, SessionError> {
    Ok(match identity {
        Identity::Anonymous => IdentityToken::Anonymous,
        Identity::UserName { .. } => {
            let user = credentials
                .get("username")
                .ok_or(SessionError::Credentials)?;
            let password = credentials
                .get("password")
                .ok_or(SessionError::Credentials)?;
            IdentityToken::UserName(user.expose().to_owned(), Password::new(password.expose()))
        }
        Identity::X509 { cert, key } => IdentityToken::X509(
            Box::new(CertificateStore::read_cert(cert).map_err(unreadable(cert))?),
            Box::new(CertificateStore::read_pkey(key).map_err(unreadable(key))?),
        ),
    })
}

fn unreadable(path: &Path) -> impl FnOnce(String) -> SessionError + '_ {
    move |reason| SessionError::UserCertificate {
        path: path.to_owned(),
        reason,
    }
}

/// The endpoint to connect to: the first one the server offers with the
/// configured security mode and policy that accepts the configured login,
/// with its URL replaced by the configured one (ADR 0008, finding 5). The
/// advertised URL is never used: behind port mapping its host or port is
/// wrong. Without a configured policy, the strongest offered is taken
/// ([`Policy::PREFERENCE`]).
fn select_endpoint(
    offered: &[EndpointDescription],
    url: &EndpointUrl,
    security: &Security,
    identity: &Identity,
) -> Result<EndpointDescription, SessionError> {
    let (mode, choice) = match security {
        Security::None(_) => (MessageSecurityMode::None, None),
        Security::Sign { policy, .. } => (MessageSecurityMode::Sign, Some(*policy)),
        Security::SignAndEncrypt { policy, .. } => {
            (MessageSecurityMode::SignAndEncrypt, Some(*policy))
        }
    };
    let policies: Vec<SecurityPolicy> = match choice {
        None => vec![SecurityPolicy::None],
        Some(PolicyChoice::Only(policy)) => vec![security_policy(policy)],
        Some(PolicyChoice::Strongest) => Policy::PREFERENCE
            .iter()
            .map(|p| security_policy(*p))
            .collect(),
    };
    let token = match identity {
        Identity::Anonymous => UserTokenType::Anonymous,
        Identity::UserName { .. } => UserTokenType::UserName,
        Identity::X509 { .. } => UserTokenType::Certificate,
    };
    let accepts_login = |endpoint: &EndpointDescription| match &endpoint.user_identity_tokens {
        Some(tokens) => tokens.iter().any(|t| t.token_type == token),
        // No token policies listed: only an anonymous login can be assumed.
        None => token == UserTokenType::Anonymous,
    };
    policies
        .iter()
        .find_map(|&policy| {
            offered.iter().find(|e| {
                e.security_mode == mode
                    && SecurityPolicy::from_uri(e.security_policy_uri.as_ref()) == policy
                    && accepts_login(e)
            })
        })
        .map(|e| EndpointDescription {
            endpoint_url: url.as_str().into(),
            ..e.clone()
        })
        .ok_or_else(|| {
            let names: Vec<&str> = policies.iter().map(|p| policy_name(*p)).collect();
            SessionError::NoMatchingEndpoint {
                url: url.as_str().to_owned(),
                wanted: format!("{mode:?} {} with {token:?} login", names.join(" or ")),
                offered: offered.iter().map(describe).collect(),
            }
        })
}

fn security_policy(policy: Policy) -> SecurityPolicy {
    match policy {
        Policy::Basic256Sha256 => SecurityPolicy::Basic256Sha256,
        Policy::Aes128Sha256RsaOaep => SecurityPolicy::Aes128Sha256RsaOaep,
        Policy::Aes256Sha256RsaPss => SecurityPolicy::Aes256Sha256RsaPss,
    }
}

/// One offered endpoint, for an error message.
fn describe(endpoint: &EndpointDescription) -> String {
    let tokens: Vec<String> = endpoint
        .user_identity_tokens
        .iter()
        .flatten()
        .map(|t| format!("{:?}", t.token_type))
        .collect();
    format!(
        "{:?} {} [{}]",
        endpoint.security_mode,
        policy_name(SecurityPolicy::from_uri(
            endpoint.security_policy_uri.as_ref()
        )),
        tokens.join(", ")
    )
}

/// A policy as `channels.toml` spells it (the end of its OPC UA URI).
fn policy_name(policy: SecurityPolicy) -> &'static str {
    match policy {
        SecurityPolicy::None => "None",
        SecurityPolicy::Basic256Sha256 => Policy::Basic256Sha256.name(),
        SecurityPolicy::Aes128Sha256RsaOaep => Policy::Aes128Sha256RsaOaep.name(),
        SecurityPolicy::Aes256Sha256RsaPss => Policy::Aes256Sha256RsaPss.name(),
        SecurityPolicy::Basic128Rsa15 => "Basic128Rsa15",
        SecurityPolicy::Basic256 => "Basic256",
        SecurityPolicy::Unknown => "an unknown policy",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn captured_sdk_policy_reaches_both_client_builder_uses_and_keeps_legacy_defaults() {
        use crate::opcua::SdkLimits;
        let legacy = OpcUaDevice::builder("sdk-default", "opc.tcp://127.0.0.1:9")
            .build()
            .unwrap();
        assert!(legacy.sdk.is_none());
        let edge = EdgeId::new("sdk-test").unwrap();
        let capture = |device: &OpcUaDevice| {
            toml::Value::try_from(
                client_builder(
                    device,
                    &edge,
                    PathBuf::from("unused-test-pki"),
                    Duration::from_secs(1),
                )
                .into_config(),
            )
            .unwrap()
        };
        let old = capture(&legacy);
        let pinned = toml::Value::try_from(ClientBuilder::new().into_config()).unwrap();
        assert_eq!(old["decoding_options"], pinned["decoding_options"]);
        for key in [
            "channel_lifetime",
            "session_timeout",
            "request_timeout",
            "publish_timeout",
            "min_publish_interval",
        ] {
            assert_eq!(old[key], pinned[key], "frozen 0.19.0 interpretation: {key}");
        }
        let sdk = SdkLimits {
            max_array_length: 777,
            max_string_length: 32768,
            max_byte_string_length: 49152,
            max_chunk_count: 8,
            max_chunk_size: 16384,
            max_incoming_chunk_size: 24576,
            max_message_size: 131072,
            channel_lifetime_ms: 120000,
            session_lease_ms: 45000,
            request_timeout_ms: 9000,
            publish_timeout_ms: 11000,
            min_publish_interval_ms: 37,
            ..Default::default()
        };
        let device = OpcUaDevice::builder("sdk-explicit", "opc.tcp://127.0.0.1:9")
            .sdk_limits(sdk)
            .build()
            .unwrap();
        let actual = capture(&device);
        for (key, value) in [
            ("max_array_length", 777),
            ("max_string_length", 32768),
            ("max_byte_string_length", 49152),
            ("max_chunk_count", 8),
            ("max_chunk_size", 16384),
            ("max_incoming_chunk_size", 24576),
            ("max_message_size", 131072),
        ] {
            assert_eq!(actual["decoding_options"][key].as_integer(), Some(value));
        }
        assert_eq!(actual["channel_lifetime"].as_integer(), Some(120000));
        assert_eq!(actual["session_timeout"].as_integer(), Some(45000));
        assert_eq!(actual["request_timeout"]["secs"].as_integer(), Some(9));
        assert_eq!(actual["publish_timeout"]["secs"].as_integer(), Some(11));
        assert_eq!(
            actual["min_publish_interval"]["nanos"].as_integer(),
            Some(37_000_000)
        );
        for key in [
            "trust_server_certs",
            "create_sample_keypair",
            "recreate_subscriptions",
        ] {
            assert_eq!(
                actual[key].as_bool(),
                Some(false),
                "SDK policy must not grant {key}"
            );
        }
        assert_eq!(actual["verify_server_certs"].as_bool(), Some(true));
    }

    use kyubi_core::PayloadEncoding;
    use opcua::types::{UAString, UserTokenPolicy};

    use super::*;
    use crate::opcua::OpcUaDeviceBuilder;

    const CONFIGURED: &str = "opc.tcp://localhost:50000";

    fn offered(
        mode: MessageSecurityMode,
        policy: SecurityPolicy,
        tokens: &[UserTokenType],
    ) -> EndpointDescription {
        EndpointDescription {
            // As a server in a container advertises itself: its own host
            // name and its port inside the container.
            endpoint_url: UAString::from("opc.tcp://opcplc-7f9c:50000"),
            security_mode: mode,
            security_policy_uri: policy.to_uri().into(),
            user_identity_tokens: Some(
                tokens
                    .iter()
                    .map(|&token_type| UserTokenPolicy {
                        token_type,
                        ..Default::default()
                    })
                    .collect(),
            ),
            ..Default::default()
        }
    }

    fn device(builder: OpcUaDeviceBuilder) -> OpcUaDevice {
        builder
            .channel("i=2258", PayloadEncoding::Bytes)
            .build()
            .unwrap()
    }

    fn insecure() -> OpcUaDevice {
        device(OpcUaDevice::builder("plc-1", CONFIGURED))
    }

    fn secured(identity_user: bool) -> OpcUaDevice {
        let builder = OpcUaDevice::builder("plc-1", CONFIGURED).secured(
            true,
            Policy::Aes256Sha256RsaPss,
            "/var/lib/kyubi/pki",
        );
        device(if identity_user {
            builder.user("test:username", "test:password")
        } else {
            builder
        })
    }

    fn select(offered: &[EndpointDescription], device: &OpcUaDevice) -> EndpointDescription {
        select_endpoint(
            offered,
            &device.endpoint,
            &device.security,
            &device.identity,
        )
        .unwrap()
    }

    #[test]
    fn connects_to_the_configured_url_not_the_advertised_one() {
        use MessageSecurityMode as M;
        let list = [
            offered(M::None, SecurityPolicy::None, &[UserTokenType::Anonymous]),
            offered(
                M::SignAndEncrypt,
                SecurityPolicy::Aes256Sha256RsaPss,
                &[UserTokenType::Anonymous],
            ),
        ];
        for device in [insecure(), secured(false)] {
            let chosen = select(&list, &device);
            assert_eq!(chosen.endpoint_url.as_ref(), CONFIGURED);
        }
    }

    #[test]
    fn picks_the_endpoint_with_the_configured_mode_policy_and_login() {
        use MessageSecurityMode as M;
        use SecurityPolicy as P;
        use UserTokenType as T;
        let list = [
            offered(M::Sign, P::Aes256Sha256RsaPss, &[T::UserName]),
            offered(M::SignAndEncrypt, P::Basic256Sha256, &[T::UserName]),
            offered(M::SignAndEncrypt, P::Aes256Sha256RsaPss, &[T::Anonymous]),
            offered(M::SignAndEncrypt, P::Aes256Sha256RsaPss, &[T::UserName]),
        ];
        let chosen = select(&list, &secured(true));
        assert_eq!(chosen.security_mode, M::SignAndEncrypt);
        assert_eq!(
            P::from_uri(chosen.security_policy_uri.as_ref()),
            P::Aes256Sha256RsaPss
        );
        assert_eq!(
            chosen.user_identity_tokens.unwrap()[0].token_type,
            T::UserName
        );
    }

    #[test]
    fn without_a_configured_policy_the_strongest_offered_is_taken() {
        use MessageSecurityMode as M;
        use SecurityPolicy as P;
        use UserTokenType as T;
        let strongest =
            device(OpcUaDevice::builder("plc-1", CONFIGURED).secured_strongest(true, "/pki"));
        let policy = |list: &[EndpointDescription]| {
            P::from_uri(select(list, &strongest).security_policy_uri.as_ref())
        };
        // Listed weakest first; PSS is taken wherever it is offered.
        let all = [
            offered(M::SignAndEncrypt, P::Basic256Sha256, &[T::Anonymous]),
            offered(M::SignAndEncrypt, P::Aes128Sha256RsaOaep, &[T::Anonymous]),
            offered(M::SignAndEncrypt, P::Aes256Sha256RsaPss, &[T::Anonymous]),
        ];
        assert_eq!(policy(&all), P::Aes256Sha256RsaPss);
        assert_eq!(policy(&all[..2]), P::Aes128Sha256RsaOaep);
        assert_eq!(policy(&all[..1]), P::Basic256Sha256);
    }

    #[test]
    fn the_strongest_choice_never_takes_none_or_a_deprecated_policy() {
        use MessageSecurityMode as M;
        use SecurityPolicy as P;
        use UserTokenType as T;
        // Everything a server could offer that Kyubi must not use, in
        // every mode, with every login.
        let logins = [T::Anonymous, T::UserName, T::Certificate];
        let mut unacceptable = Vec::new();
        for mode in [M::None, M::Sign, M::SignAndEncrypt] {
            for policy in [P::None, P::Basic128Rsa15, P::Basic256] {
                unacceptable.push(offered(mode, policy, &logins));
            }
        }
        for encrypt in [false, true] {
            let builder =
                OpcUaDevice::builder("plc-1", CONFIGURED).secured_strongest(encrypt, "/pki");
            for device in [
                device(builder.clone()),
                device(builder.user("test:username", "test:password")),
            ] {
                let error = select_endpoint(
                    &unacceptable,
                    &device.endpoint,
                    &device.security,
                    &device.identity,
                )
                .unwrap_err();
                assert!(
                    matches!(error, SessionError::NoMatchingEndpoint { .. }),
                    "{error}"
                );
                // The error names the acceptable policies and what was offered.
                let text = error.to_string();
                assert!(
                    text.contains(
                        "Aes256_Sha256_RsaPss or Aes128_Sha256_RsaOaep or Basic256Sha256"
                    ),
                    "{text}"
                );
                for name in ["None None", "Basic128Rsa15", "SignAndEncrypt Basic256 "] {
                    assert!(text.contains(name), "{name} in {text}");
                }
            }
        }
        // Among them, one acceptable endpoint is still found.
        unacceptable.push(offered(
            M::SignAndEncrypt,
            P::Basic256Sha256,
            &[T::Anonymous],
        ));
        let device =
            device(OpcUaDevice::builder("plc-1", CONFIGURED).secured_strongest(true, "/pki"));
        let chosen = select(&unacceptable, &device);
        assert_eq!(
            P::from_uri(chosen.security_policy_uri.as_ref()),
            P::Basic256Sha256
        );
    }

    #[test]
    fn an_endpoint_without_token_policies_accepts_only_anonymous() {
        let mut bare = offered(MessageSecurityMode::None, SecurityPolicy::None, &[]);
        bare.user_identity_tokens = None;
        select(std::slice::from_ref(&bare), &insecure());

        let secured_bare = EndpointDescription {
            security_mode: MessageSecurityMode::SignAndEncrypt,
            security_policy_uri: SecurityPolicy::Aes256Sha256RsaPss.to_uri().into(),
            ..bare
        };
        let device = secured(true);
        let result = select_endpoint(
            &[secured_bare],
            &device.endpoint,
            &device.security,
            &device.identity,
        );
        assert!(matches!(
            result,
            Err(SessionError::NoMatchingEndpoint { .. })
        ));
    }

    #[test]
    fn no_matching_endpoint_names_what_was_wanted_and_offered() {
        let list = [offered(
            MessageSecurityMode::None,
            SecurityPolicy::None,
            &[UserTokenType::Anonymous],
        )];
        let device = secured(false);
        let error = select_endpoint(&list, &device.endpoint, &device.security, &device.identity)
            .unwrap_err();
        let text = error.to_string();
        assert!(text.contains(CONFIGURED), "{text}");
        assert!(
            text.contains("SignAndEncrypt Aes256_Sha256_RsaPss"),
            "{text}"
        );
        assert!(text.contains("None None [Anonymous]"), "{text}");
    }

    #[test]
    fn a_secured_device_without_a_client_certificate_is_refused_before_connecting() {
        let pki = tempfile::tempdir().unwrap();
        let device = device(OpcUaDevice::builder("plc-1", CONFIGURED).secured(
            false,
            Policy::Basic256Sha256,
            pki.path(),
        ));
        match certificate_store(&device.security, system_now()) {
            Err(SessionError::MissingClientCertificate { cert, key }) => {
                assert!(cert.starts_with(pki.path()), "{}", cert.display());
                assert!(key.starts_with(pki.path()), "{}", key.display());
            }
            Err(other) => panic!("expected MissingClientCertificate, got {other:?}"),
            Ok(_) => panic!("expected MissingClientCertificate, got a store"),
        }
        // Nothing was generated.
        assert!(!pki.path().join("own").exists());
    }

    #[test]
    fn an_expired_client_certificate_is_refused_before_connecting() {
        let pki = tempfile::tempdir().unwrap();
        let device = device(OpcUaDevice::builder("plc-1", CONFIGURED).secured(
            false,
            Policy::Basic256Sha256,
            pki.path(),
        ));
        let edge = EdgeId::new("edge-1").unwrap();
        let made = super::super::create_client_certificate(&device, &edge, 1, false).unwrap();
        // Valid now: the session knows it.
        match certificate_store(&device.security, system_now()) {
            Ok((_, None, Some(cert))) => assert_eq!(cert, made),
            Ok(_) => panic!("expected the client certificate"),
            Err(e) => panic!("refused a valid certificate: {e}"),
        }
        // At its expiry: refused.
        match certificate_store(&device.security, made.not_after) {
            Err(SessionError::ClientCertificateExpired { cert, not_after }) => {
                assert_eq!(cert, made.cert);
                assert_eq!(not_after, made.not_after_text);
            }
            Err(other) => panic!("expected ClientCertificateExpired, got {other:?}"),
            Ok(_) => panic!("expected ClientCertificateExpired, got a store"),
        }
    }

    #[test]
    fn long_private_temp_root_builds_an_insecure_client() {
        let temp = tempfile::tempdir().unwrap();
        let mut root = temp.path().to_owned();
        while root.as_os_str().len() <= 260 {
            root = root.join("disposable-private-session-temp");
        }
        std::fs::create_dir_all(&root).unwrap();
        let temporary = Insecure::new_in(root).unwrap();
        let device = insecure();
        let client = insecure::quietly(Some(&temporary), || {
            client_builder(
                &device,
                &EdgeId::new("fixture").unwrap(),
                temporary.pki_dir().to_owned(),
                device
                    .read_limits
                    .probe_interval(device.timeouts.dead_session)
                    .unwrap(),
            )
            .client()
        });
        assert!(client.is_ok(), "{:?}", client.err());
    }

    #[test]
    fn a_client_without_security_logs_no_missing_certificate_error() {
        let errors = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let subscriber = CountErrors(errors.clone());
        let pki = tracing::subscriber::with_default(subscriber, || {
            let device = insecure();
            let (pki_dir, insecure, _) = certificate_store(&device.security, system_now()).unwrap();
            let edge = EdgeId::new("edge-1").unwrap();
            let client = insecure::quietly(insecure.as_deref(), || {
                client_builder(
                    &device,
                    &edge,
                    pki_dir.clone(),
                    device
                        .read_limits
                        .probe_interval(device.timeouts.dead_session)
                        .unwrap(),
                )
                .client()
            });
            assert!(client.is_ok());
            assert!(pki_dir.is_dir());
            pki_dir
        });
        assert_eq!(errors.load(std::sync::atomic::Ordering::SeqCst), 0);
        // Nothing generated, and the folder is gone with the session's parts.
        assert!(!pki.exists());
    }

    /// Counts ERROR events.
    struct CountErrors(Arc<std::sync::atomic::AtomicUsize>);

    impl tracing::Subscriber for CountErrors {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            if *event.metadata().level() == tracing::Level::ERROR {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    #[tokio::test]
    async fn a_close_request_to_a_black_hole_has_its_own_budget() {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut socket = tokio::net::TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (_peer, _) = listener.accept().await.unwrap();
        let budget = Duration::from_millis(100);
        let began = tokio::time::Instant::now();
        let result = close_request(budget, async {
            let _ = socket.read_u8().await;
            Ok(())
        })
        .await;
        assert!(matches!(
            result,
            Err(SessionError::TimedOut {
                step: "CloseSession",
                ..
            })
        ));
        assert!(began.elapsed() >= budget);
        assert!(began.elapsed() < budget + Duration::from_secs(1));
    }

    #[tokio::test]
    async fn a_real_session_close_does_not_wait_for_a_black_hole_peer() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let device = OpcUaDevice::builder(
            "plc-close",
            format!("opc.tcp://{}", listener.local_addr().unwrap()),
        )
        .session_close_timeout(Duration::from_millis(100))
        .build()
        .unwrap();
        let edge = EdgeId::new("close-test").unwrap();
        let (pki, quiet, cert) = certificate_store(&device.security, system_now()).unwrap();
        let client = insecure::quietly(quiet.as_deref(), || {
            client_builder(
                &device,
                &edge,
                pki,
                device
                    .read_limits
                    .probe_interval(device.timeouts.dead_session)
                    .unwrap(),
            )
            .client()
        })
        .unwrap();
        let mut endpoint = offered(
            MessageSecurityMode::None,
            SecurityPolicy::None,
            &[UserTokenType::Anonymous],
        );
        endpoint.endpoint_url = device.endpoint.as_str().into();
        let (inner, events) = client
            .session_builder()
            .connect_to_endpoint_directly(endpoint)
            .unwrap()
            .user_identity_token(IdentityToken::Anonymous)
            .build(client.certificate_store().clone())
            .unwrap();
        let session = ReadOnlySession {
            inner,
            close_timeout: device.timeouts.session_close,
            read_limits: device.read_limits,
            _insecure: quiet,
            client_certificate: cert,
        };
        let poller = tokio::spawn(async move {
            let mut events = Box::pin(events.enter());
            while std::future::poll_fn(|cx| events.as_mut().poll_next(cx))
                .await
                .is_some()
            {}
        });
        let (_peer, _) = tokio::time::timeout(Duration::from_secs(2), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let began = tokio::time::Instant::now();
        let closed = tokio::time::timeout(Duration::from_secs(1), session.close())
            .await
            .expect("close uses its own 100 ms budget, not the 30 s service timeout");
        assert!(began.elapsed() < Duration::from_secs(1));
        assert!(
            matches!(
                closed,
                Err(SessionError::TimedOut {
                    step: "CloseSession",
                    ..
                })
            ),
            "{closed:?}"
        );
        poller.abort();
        let _ = poller.await;
        drop(session);
    }

    #[tokio::test]
    async fn an_unreachable_server_fails_connect_instead_of_retrying() {
        // A port nothing listens on: bound, then closed.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let device = device(OpcUaDevice::builder(
            "plc-1",
            format!("opc.tcp://127.0.0.1:{port}"),
        ));
        let edge = EdgeId::new("edge-1").unwrap();
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            ReadOnlySession::connect(&device, &edge),
        )
        .await
        .expect("connect returns instead of retrying");
        assert!(
            matches!(
                result,
                Err(SessionError::Service {
                    service: "GetEndpoints",
                    ..
                })
            ),
            "{result:?}"
        );
    }
}

#[cfg(test)]
mod credential_snapshot_tests {
    use super::*;
    #[test]
    fn native_login_uses_the_registered_provider_snapshot_and_never_resolves_in_the_adapter() {
        use kyubi_core::credentials::{CredentialDeclaration, CredentialPurpose};
        let nz = std::num::NonZeroUsize::new(128).unwrap();
        let requirements = [
            CredentialDeclaration {
                field: "username".into(),
                purpose: CredentialPurpose::Username,
                value_max_bytes: nz,
            },
            CredentialDeclaration {
                field: "password".into(),
                purpose: CredentialPurpose::Password,
                value_max_bytes: nz,
            },
        ];
        let draft = kyubi_core::connection_setup::SetupDraft {
            adapter: "fixture".into(),
            values: [
                ("username".into(), "test:username".into()),
                ("password".into(), "test:password".into()),
            ]
            .into(),
        };
        let values = kyubi_security::credentials::capture(
            &requirements,
            &draft,
            &crate::credential_tests::provider(),
            std::num::NonZeroUsize::new(256).unwrap(),
        )
        .unwrap();
        let identity = Identity::UserName {
            user: "test:username".into(),
            password: "test:password".into(),
        };
        match identity_token(&identity, &values).unwrap() {
            IdentityToken::UserName(user, Password(password)) => {
                assert_eq!(user, crate::credential_tests::CANARY);
                assert_eq!(password, crate::credential_tests::CANARY);
            }
            _ => panic!("expected native username token"),
        }
        assert!(matches!(
            identity_token(&identity, &Default::default()),
            Err(SessionError::Credentials)
        ));
        assert!(!format!("{values:?}").contains(crate::credential_tests::CANARY));
    }
}
