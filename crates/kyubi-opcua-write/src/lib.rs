//! Thin one-attempt OPC UA driver. Only this opt-in adapter may call Write.
//! Two profiles (docs/designs/write-ownership.md, decision 5): the simulator profile, anonymous
//! and unsecured, only on a literal loopback endpoint with explicit consent; and the production
//! profile, the only one off loopback: a signed and encrypted session, the server
//! certificate checked against the trust store, this box's own certificate, and a login that is
//! not anonymous.
//!
//! Fence (docs/designs/write-ownership.md): with the method-call form the write is one Call of
//! the method the profile names, its arguments the generation, the sequence, the request (each
//! UInt64) and the value, so the server's logic sees all four or none and applies the value only
//! above the pair it keeps; its status answers accepted or refused.
#![allow(
    clippy::disallowed_types,
    reason = "opt-in write adapter owns its own session; never linked into the read process"
)]
pub mod package;

use futures_core::Stream;
use kyubi_command_contract::write::{
    FencePair, Fencing, Keeps, NativeStatus, NativeWrite, NotSentReason, WriteDriver, WriteOutcome,
};
use kyubi_core::{BoxFuture, SourceChannel};
use kyubi_opcua_common::secure::{Identity, SecuredMode, WriteSecurity};
use kyubi_opcua_common::{
    Namespaces, NodeAddress, native_sdk::SdkLimits, write_settings::WriteSettings,
};
use opcua::client::{ClientBuilder, IdentityToken};
use opcua::types::{
    AttributeId, CallMethodRequest, DataValue, MessageSecurityMode, NodeId, NumericRange,
    ReadValueId, TimestampsToReturn, VariableId, Variant, WriteValue,
};
use std::sync::Arc;
use std::time::Duration;
/// Independently owned native driver; no WAL, command policy or MQTT client.
pub struct OpcUaWriteDriver {
    endpoint: String,
    target: SourceChannel,
    pki: std::path::PathBuf,
    settings: WriteSettings,
    profile: Profile,
    fence: Option<MethodFence>,
    /// The tags its requests travel as (`None`: no random key; no fenced write goes).
    tags: Option<kyubi_write_process::fence::Tags>,
}

/// The fence form this package offers.
pub const FORM: &str = "method-call";

/// A point's method-call fence: the object and the method (node addresses, as the point's) the
/// server's logic exposes; the server keeps its last pair retentively.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodFence {
    pub object: NodeAddress,
    pub method: NodeAddress,
}

/// The one Call a fenced write is: the pair, the request and the value as its arguments.
pub fn fence_call(
    object: NodeId,
    method: NodeId,
    fence: FencePair,
    request: u64,
    value: Variant,
) -> CallMethodRequest {
    CallMethodRequest {
        object_id: object,
        method_id: method,
        input_arguments: Some(vec![
            Variant::UInt64(fence.generation),
            Variant::UInt64(fence.sequence),
            Variant::UInt64(request),
            value,
        ]),
    }
}
enum Profile {
    /// Anonymous, mode None, loopback only.
    Simulator,
    /// Secured, with its login's resolved values for a user name login.
    Production {
        security: WriteSecurity,
        login: Option<(String, String)>,
    },
}
#[derive(Debug, thiserror::Error)]
#[error("production write profile refused: {0}")]
pub struct ProductionConfigError(String);
#[derive(Debug, thiserror::Error)]
#[error("write demo requires explicit consent, a canonical target and loopback opc.tcp endpoint")]
pub struct DriverConfigError;
impl OpcUaWriteDriver {
    /// Constructs only the explicitly consented loopback simulator profile.
    /// Anonymous/unencrypted production writes are deliberately unsupported.
    pub fn demo(
        endpoint: String,
        target: SourceChannel,
        pki: std::path::PathBuf,
        acknowledge: bool,
    ) -> Result<Self, DriverConfigError> {
        Self::demo_with_sdk(endpoint, target, pki, acknowledge, SdkLimits::legacy_019())
    }
    /// Capture a validated native SDK policy; loopback consent and one-attempt rules remain fixed.
    pub fn demo_with_sdk(
        endpoint: String,
        target: SourceChannel,
        pki: std::path::PathBuf,
        acknowledge: bool,
        sdk: SdkLimits,
    ) -> Result<Self, DriverConfigError> {
        Self::demo_with_settings(
            endpoint,
            target,
            pki,
            acknowledge,
            WriteSettings {
                sdk,
                ..WriteSettings::legacy_019()
            },
        )
    }
    /// Capture reviewed operating limits; this never grants approval or retries.
    pub fn demo_with_settings(
        endpoint: String,
        target: SourceChannel,
        pki: std::path::PathBuf,
        acknowledge: bool,
        settings: WriteSettings,
    ) -> Result<Self, DriverConfigError> {
        settings.validate().map_err(|_| DriverConfigError)?;
        // Mode None is plain text: the shared rule decides (consent and a loopback host).
        let valid = endpoint
            .strip_prefix("opc.tcp://")
            .and_then(|s| s.split('/').next())
            .and_then(|authority| authority.rsplit_once(':'))
            .is_some_and(|(host, port)| {
                port.parse::<u16>().is_ok_and(|p| p != 0)
                    && kyubi_adapter_contract::adapter_write::plain_text_allowed(acknowledge, host)
                        .is_ok()
            });
        let address = target
            .address
            .as_str()
            .parse::<NodeAddress>()
            .map_err(|_| DriverConfigError)?;
        if !valid || target.adapter != "opcua" || address.to_string() != target.address.as_str() {
            return Err(DriverConfigError);
        }
        Ok(Self {
            endpoint,
            target,
            pki,
            settings,
            profile: Profile::Simulator,
            fence: None,
            tags: kyubi_write_process::fence::Tags::random(),
        })
    }
    /// The production profile: a secured session to any `opc.tcp` host, with a login that is not
    /// anonymous. `login` is the user name and password, resolved, for a user name login.
    ///
    /// # Errors
    /// Invalid settings, an unusable endpoint or target, an anonymous login, or a user name login
    /// without its values.
    pub fn production(
        endpoint: String,
        target: SourceChannel,
        settings: WriteSettings,
        security: WriteSecurity,
        login: Option<(String, String)>,
    ) -> Result<Self, ProductionConfigError> {
        let refuse = |why: &str| ProductionConfigError(why.to_owned());
        settings.validate().map_err(ProductionConfigError)?;
        if !endpoint.starts_with("opc.tcp://")
            || kyubi_opcua_common::secure::endpoint_host(&endpoint).is_empty()
        {
            return Err(refuse("the endpoint must be opc.tcp://host:port"));
        }
        let address = target
            .address
            .as_str()
            .parse::<NodeAddress>()
            .map_err(|_| refuse("the target is not a canonical node address"))?;
        if target.adapter != "opcua" || address.to_string() != target.address.as_str() {
            return Err(refuse("the target is not a canonical OPC UA node"));
        }
        match (&security.identity, &login) {
            (Identity::Anonymous, _) => return Err(refuse("an anonymous login")),
            (Identity::UserName { .. }, None) => {
                return Err(refuse("the user name login's values were not delivered"));
            }
            (Identity::X509 { .. }, Some(_)) => {
                return Err(refuse("a certificate login takes no user name"));
            }
            _ => {}
        }
        Ok(Self {
            endpoint,
            target,
            pki: security.pki_dir.clone(),
            settings,
            profile: Profile::Production { security, login },
            fence: None,
            tags: kyubi_write_process::fence::Tags::random(),
        })
    }
    #[must_use]
    pub fn with_fence(mut self, fence: MethodFence) -> Self {
        self.fence = Some(fence);
        self
    }
    async fn once(&mut self, command: &NativeWrite) -> WriteOutcome {
        if command.target() != &self.target {
            return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget);
        }
        let secured = match &self.profile {
            Profile::Simulator => None,
            Profile::Production { security, login } => {
                // This box's own key pair must be there and valid: no session opens without it.
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
                if let Err(error) =
                    kyubi_opcua_common::secure::valid_own_certificate(&security.pki_dir, now)
                {
                    eprintln!("write not sent: {error}");
                    return WriteOutcome::NotSent(NotSentReason::NotConnected);
                }
                // `trusted/` and `rejected/`: without them every server certificate fails with
                // an unexpected error, not a rejection.
                if let Err(error) =
                    opcua::crypto::CertificateStore::new(&security.pki_dir).ensure_pki_path()
                {
                    eprintln!("write not sent: certificate store: {error}");
                    return WriteOutcome::NotSent(NotSentReason::NotConnected);
                }
                let token = match kyubi_opcua_common::secure::identity_token(
                    &security.identity,
                    login.as_ref().map(|(u, p)| (u.as_str(), p.as_str())),
                ) {
                    Ok(token) => token,
                    Err(error) => {
                        eprintln!("write not sent: {error}");
                        return WriteOutcome::NotSent(NotSentReason::NotConnected);
                    }
                };
                Some((security, token))
            }
        };
        let builder = ClientBuilder::new()
            .application_name("Kyubi write")
            .application_uri(if secured.is_some() {
                "urn:kyubi:write"
            } else {
                "urn:kyubi:write-demo"
            })
            .product_uri("urn:kyubi")
            .pki_dir(self.pki.clone())
            .create_sample_keypair(false)
            // A secured session checks the server certificate; an unknown one is stored in
            // rejected/ for a person, never trusted here.
            .verify_server_certs(secured.is_some())
            .trust_server_certs(false)
            .session_retry_limit(0);
        let client = match self.settings.sdk.apply(builder).client() {
            Ok(c) => c,
            Err(_) => return WriteOutcome::NotSent(NotSentReason::NotConnected),
        };
        let endpoints = match client
            .get_server_endpoints_from_url(self.endpoint.as_str())
            .await
        {
            Ok(e) => e,
            Err(_) => return WriteOutcome::NotSent(NotSentReason::NotConnected),
        };
        let (endpoint, token) = match secured {
            None => {
                let Some(mut endpoint) = endpoints
                    .into_iter()
                    .find(|e| e.security_mode == MessageSecurityMode::None)
                else {
                    return WriteOutcome::NotSent(NotSentReason::NotConnected);
                };
                endpoint.endpoint_url = self.endpoint.clone().into();
                (endpoint, IdentityToken::Anonymous)
            }
            Some((security, token)) => {
                let mode = match security.mode {
                    SecuredMode::SignAndEncrypt => MessageSecurityMode::SignAndEncrypt,
                };
                let chosen = kyubi_opcua_common::secure::select_endpoint(
                    &endpoints,
                    &self.endpoint,
                    mode,
                    Some(security.policy),
                    &security.identity,
                )
                .and_then(|endpoint| {
                    kyubi_opcua_common::secure::verify_server_certificate(
                        &security.pki_dir,
                        &endpoint,
                        kyubi_opcua_common::secure::endpoint_host(&self.endpoint),
                    )
                    .map(|()| endpoint)
                });
                match chosen {
                    Ok(endpoint) => (endpoint, token),
                    Err(error) => {
                        eprintln!("write not sent: {error}");
                        return WriteOutcome::NotSent(NotSentReason::NotConnected);
                    }
                }
            }
        };
        let builder = match client
            .session_builder()
            .connect_to_endpoint_directly(endpoint)
        {
            Ok(b) => b,
            Err(_) => return WriteOutcome::NotSent(NotSentReason::NotConnected),
        };
        let (session, events) = match builder
            .user_identity_token(token)
            .build(client.certificate_store().clone())
        {
            Ok(x) => x,
            Err(_) => return WriteOutcome::NotSent(NotSentReason::NotConnected),
        };
        let task = tokio::spawn(async move {
            let mut stream = Box::pin(events.enter());
            while std::future::poll_fn(|cx| stream.as_mut().poll_next(cx))
                .await
                .is_some()
            {}
        });
        let guard = SessionGuard { session, task };
        if !guard.session.wait_for_connection().await {
            return WriteOutcome::NotSent(NotSentReason::NotConnected);
        }
        let namespace_node = ReadValueId {
            node_id: VariableId::Server_NamespaceArray.into(),
            attribute_id: AttributeId::Value as u32,
            ..Default::default()
        };
        let values = match guard
            .session
            .read(&[namespace_node], TimestampsToReturn::Neither, 0.0)
            .await
        {
            Ok(v) => v,
            Err(_) => return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget),
        };
        let Some(DataValue {
            value: Some(Variant::Array(array)),
            ..
        }) = values.into_iter().next()
        else {
            return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget);
        };
        let mut uris = Vec::new();
        for value in array.values {
            if let Variant::String(uri) = value {
                uris.push(uri.to_string());
            } else {
                return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget);
            }
        }
        let address = match command.target().address.as_str().parse::<NodeAddress>() {
            Ok(a) => a,
            Err(_) => return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget),
        };
        let namespaces = Namespaces::new(uris);
        let node = match namespaces.node_id(&address) {
            Ok(n) => n,
            Err(_) => return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget),
        };
        // The command's typed value, in the OPC UA type its encoding names.
        let Some(variant) = variant(command.target().encoding, command.scalar()) else {
            return WriteOutcome::NotSent(NotSentReason::InvalidValue);
        };
        if let Some(fence) = &self.fence {
            let (Ok(object), Ok(method)) = (
                namespaces.node_id(&fence.object),
                namespaces.node_id(&fence.method),
            ) else {
                return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget);
            };
            let Some(request) = self.tags.as_ref().map(|t| t.tag(command.id().as_str())) else {
                return WriteOutcome::NotSent(NotSentReason::Fenced);
            };
            let call = fence_call(object, method, command.fence(), request, variant);
            // Exactly one service call, the fence and the value in it.
            #[allow(
                clippy::disallowed_methods,
                reason = "the single allowed fenced write (a method call) in the isolated gateway adapter"
            )]
            let outcome = match guard.session.call_one(call).await {
                Ok(result) if result.status_code.is_good() => {
                    WriteOutcome::Accepted(NativeStatus::new(result.status_code.bits()))
                }
                Ok(result) => WriteOutcome::Rejected(NativeStatus::new(result.status_code.bits())),
                Err(_) => WriteOutcome::Uncertain,
            };
            finish_disconnect(self.settings, guard.session.disconnect()).await;
            return outcome;
        }
        let value = WriteValue {
            node_id: node,
            attribute_id: AttributeId::Value as u32,
            index_range: NumericRange::None,
            value: DataValue {
                value: Some(variant),
                ..Default::default()
            },
        };
        // Exactly one service call; library reconnect/retry is disabled.
        #[allow(
            clippy::disallowed_methods,
            reason = "the single allowed native Write call in the isolated gateway adapter"
        )]
        let outcome = match guard.session.write(&[value]).await {
            Ok(statuses) if statuses.len() == 1 => {
                let status = statuses[0];
                if status.is_good() {
                    WriteOutcome::Accepted(NativeStatus::new(status.bits()))
                } else {
                    WriteOutcome::Rejected(NativeStatus::new(status.bits()))
                }
            }
            _ => WriteOutcome::Uncertain,
        };
        finish_disconnect(self.settings, guard.session.disconnect()).await;
        outcome
    }
}
/// The OPC UA value for a command's typed value in its target's encoding; `None` when the
/// encoding has no OPC UA scalar (text, JSON, bytes) or the value does not fit it.
fn variant(
    encoding: kyubi_core::PayloadEncoding,
    value: Option<kyubi_core::ScalarValue>,
) -> Option<Variant> {
    use kyubi_core::{PayloadEncoding as E, ScalarValue as S};
    Some(match (encoding, value?) {
        (E::Bool, S::Boolean(v)) => Variant::Boolean(v),
        (E::I8, S::Signed(v)) => Variant::SByte(i8::try_from(v).ok()?),
        (E::I16Be, S::Signed(v)) => Variant::Int16(i16::try_from(v).ok()?),
        (E::I32Be, S::Signed(v)) => Variant::Int32(i32::try_from(v).ok()?),
        (E::I64Be, S::Signed(v)) => Variant::Int64(v),
        (E::U8, S::Unsigned(v)) => Variant::Byte(u8::try_from(v).ok()?),
        (E::U16Be, S::Unsigned(v)) => Variant::UInt16(u16::try_from(v).ok()?),
        (E::U32Be, S::Unsigned(v)) => Variant::UInt32(u32::try_from(v).ok()?),
        (E::U64Be, S::Unsigned(v)) => Variant::UInt64(v),
        (E::F32Be, S::Float32(v)) => Variant::Float(v),
        (E::F64Be, S::Float64(v)) => Variant::Double(v),
        _ => return None,
    })
}
async fn finish_disconnect(settings: WriteSettings, disconnect: impl std::future::Future) {
    let _ = tokio::time::timeout(
        Duration::from_millis(settings.disconnect_timeout_ms),
        disconnect,
    )
    .await;
}
struct SessionGuard {
    session: Arc<opcua::client::Session>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for SessionGuard {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl WriteDriver for OpcUaWriteDriver {
    fn write<'a>(&'a mut self, command: &'a NativeWrite) -> BoxFuture<'a, WriteOutcome> {
        Box::pin(async move {
            // Cancellation/timeout is conservatively uncertain; the background loop
            // is aborted by SessionGuard, and no request is automatically replayed.
            tokio::time::timeout(command.timeout().duration(), self.once(command))
                .await
                .unwrap_or(WriteOutcome::Uncertain)
        })
    }
    fn fencing(&self) -> Fencing {
        match self.fence {
            Some(_) => Fencing::Fenced {
                form: FORM.into(),
                keeps: Keeps::Retentive,
            },
            None => Fencing::Unfenced {
                reason: "the point's settings name no fence method".into(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyubi_command_contract::write::WriteTimeout;
    mod f {
        pub fn target() -> kyubi_core::SourceChannel {
            let mut target = kyubi_command_contract::testing::target();
            target.adapter = "opcua".into();
            target
        }
        pub fn request(id: &str) -> kyubi_command_contract::command::CommandRequest {
            let original = kyubi_command_contract::testing::request(id);
            kyubi_command_contract::command::CommandRequest::new(
                kyubi_command_contract::command::CommandId::new(id).unwrap(),
                target(),
                original.value(),
                original.context().clone(),
            )
            .unwrap()
        }
    }
    #[test]
    fn simulator_profile_requires_literal_loopback_consent_and_exact_target() {
        for url in [
            "opc.tcp://127.0.0.1.evil:50000",
            "opc.tcp://127.0.0.1:0",
            "opc.tcp://127.0.0.1:50000@evil",
            "opc.tcp://10.0.0.1:50000",
            // A name is never trusted, `localhost` included: the hosts file can redirect it.
            "opc.tcp://localhost:50000",
        ] {
            assert!(OpcUaWriteDriver::demo(url.into(), f::target(), "pki".into(), true).is_err());
        }
        for url in ["opc.tcp://127.0.0.2:50000", "opc.tcp://[::1]:50000"] {
            assert!(
                OpcUaWriteDriver::demo(url.into(), f::target(), "pki".into(), true).is_ok(),
                "{url}"
            );
        }
        assert!(
            OpcUaWriteDriver::demo(
                "opc.tcp://127.0.0.1:50000".into(),
                f::target(),
                "pki".into(),
                false
            )
            .is_err()
        );
    }
    fn secured(identity: &str) -> WriteSecurity {
        WriteSecurity::from_document(&format!(
            "[opcua_write_security]\nmode = 'sign_and_encrypt'\npki_dir = '{}'\n{identity}",
            std::env::temp_dir()
                .join("kyubi-write-pki")
                .display()
                .to_string()
                .replace('\\', "/")
        ))
        .unwrap()
    }
    #[test]
    fn production_profile_reaches_any_host_only_secured_and_signed_in() {
        let user = "username = 'env:W_USER'\npassword = 'env:W_PASSWORD'\n";
        let login = Some(("writer".to_owned(), "secret".to_owned()));
        // A plant address: refused by the simulator profile, taken by the production profile.
        let plant = "opc.tcp://10.0.0.1:4840";
        assert!(OpcUaWriteDriver::demo(plant.into(), f::target(), "pki".into(), true).is_err());
        let driver = OpcUaWriteDriver::production(
            plant.into(),
            f::target(),
            WriteSettings::default(),
            secured(user),
            login.clone(),
        )
        .unwrap();
        assert!(matches!(driver.profile, Profile::Production { .. }));
        // A user name login without its values, a certificate login with one, a bad endpoint
        // or target: refused.
        for (endpoint, target, security, login) in [
            (plant, f::target(), secured(user), None),
            (
                plant,
                f::target(),
                secured("user_cert = '/c'\nuser_key = '/k'\n"),
                login.clone(),
            ),
            (
                "http://10.0.0.1:4840",
                f::target(),
                secured(user),
                login.clone(),
            ),
            (
                plant,
                kyubi_command_contract::testing::target(),
                secured(user),
                login.clone(),
            ),
        ] {
            assert!(
                OpcUaWriteDriver::production(
                    endpoint.into(),
                    target,
                    WriteSettings::default(),
                    security,
                    login
                )
                .is_err()
            );
        }
        // Anonymous never reaches the production profile.
        let mut anonymous = secured(user);
        anonymous.identity = Identity::Anonymous;
        assert!(
            OpcUaWriteDriver::production(
                plant.into(),
                f::target(),
                WriteSettings::default(),
                anonymous,
                None
            )
            .is_err()
        );
    }
    #[tokio::test]
    async fn production_profile_without_its_own_certificate_sends_nothing() {
        let pki = tempfile::tempdir().unwrap();
        let mut security = secured("user_cert = '/c'\nuser_key = '/k'\n");
        security.pki_dir = pki.path().to_owned();
        let mut driver = OpcUaWriteDriver::production(
            "opc.tcp://127.0.0.1:9".into(),
            f::target(),
            WriteSettings::default(),
            security,
            None,
        )
        .unwrap();
        let request = f::request("no-cert");
        let write = NativeWrite::from_request(&request, WriteTimeout::from_millis(500).unwrap());
        assert_eq!(
            driver.write(&write).await,
            WriteOutcome::NotSent(NotSentReason::NotConnected)
        );
    }
    #[tokio::test(start_paused = true)]
    async fn reviewed_disconnect_deadline_reaches_the_actual_cleanup_wait() {
        use kyubi_adapter_contract::connection_setup::ConfigurationSettingsOwner as _;
        use kyubi_opcua_common::write_settings::WriteSettingsOwner;
        for ms in [7, 19] {
            let owner = WriteSettingsOwner;
            let mut draft = owner.read("").unwrap();
            draft
                .values
                .insert("disconnect_timeout_ms".into(), ms.to_string());
            let policy = WriteSettings::from_draft(&draft).unwrap();
            let driver = OpcUaWriteDriver::demo_with_settings(
                "opc.tcp://127.0.0.1:50000".into(),
                f::target(),
                "pki".into(),
                true,
                policy,
            )
            .unwrap();
            let start = tokio::time::Instant::now();
            finish_disconnect(driver.settings, std::future::pending::<()>()).await;
            assert_eq!(start.elapsed(), Duration::from_millis(ms));
        }
        let sdk = SdkLimits {
            publish_timeout_ms: 37,
            ..SdkLimits::legacy_019()
        };
        assert!(
            OpcUaWriteDriver::demo_with_sdk(
                "opc.tcp://127.0.0.1:50000".into(),
                f::target(),
                "pki".into(),
                true,
                sdk
            )
            .is_ok()
        );
    }
    #[tokio::test]
    async fn isolated_driver_uses_shared_sdk_limits_in_its_real_hello() {
        use tokio::io::AsyncReadExt as _;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("opc.tcp://{}", listener.local_addr().unwrap());
        let peer = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut header = [0u8; 8];
            socket.read_exact(&mut header).await.unwrap();
            assert_eq!(&header[..4], b"HELF");
            let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
            assert!(len < 1024);
            let mut body = vec![0; len - header.len()];
            socket.read_exact(&mut body).await.unwrap();
            body
        });
        let dir = tempfile::tempdir().unwrap();
        let sdk = SdkLimits {
            max_chunk_size: 16384,
            max_incoming_chunk_size: 24576,
            max_message_size: 131072,
            max_chunk_count: 8,
            ..SdkLimits::legacy_019()
        };
        let requested = WriteSettings {
            sdk,
            disconnect_timeout_ms: 7,
        }
        .draft()
        .unwrap();
        let captured = WriteSettings::from_draft(&requested).unwrap();
        let mut driver = OpcUaWriteDriver::demo_with_settings(
            endpoint,
            f::target(),
            dir.path().into(),
            true,
            captured,
        )
        .unwrap();
        let command = NativeWrite::from_request(
            &f::request("sdk-hello"),
            WriteTimeout::from_millis(500).unwrap(),
        );
        let outcome = driver.write(&command).await;
        assert!(matches!(
            outcome,
            WriteOutcome::NotSent(_) | WriteOutcome::Uncertain
        ));
        let hello = peer.await.unwrap();
        let word = |offset| u32::from_le_bytes(hello[offset..offset + 4].try_into().unwrap());
        assert_eq!(word(4), sdk.max_incoming_chunk_size as u32);
        assert_eq!(word(8), sdk.max_chunk_size as u32);
        assert_eq!(word(12), sdk.max_message_size as u32);
        assert_eq!(word(16), sdk.max_chunk_count as u32);
        let mut invalid = sdk;
        invalid.max_chunk_count = 0;
        assert!(
            OpcUaWriteDriver::demo_with_sdk(
                "opc.tcp://127.0.0.1:9".into(),
                f::target(),
                dir.path().into(),
                true,
                invalid
            )
            .is_err()
        );
    }
    #[tokio::test]
    async fn a_tcp_peer_which_never_answers_is_bounded_and_uncertain() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = tokio::spawn(async move {
            let (_socket, _) = listener.accept().await.unwrap();
            std::future::pending::<()>().await;
        });
        let dir = tempfile::tempdir().unwrap();
        let mut driver = OpcUaWriteDriver::demo(
            format!("opc.tcp://127.0.0.1:{port}"),
            f::target(),
            dir.path().into(),
            true,
        )
        .unwrap();
        let operation =
            NativeWrite::from_request(&f::request("hang"), WriteTimeout::from_millis(100).unwrap());
        let started = std::time::Instant::now();
        assert_eq!(driver.write(&operation).await, WriteOutcome::Uncertain);
        assert!(started.elapsed() < Duration::from_secs(1));
        peer.abort();
    }
}

#[cfg(test)]
mod value_tests {
    use super::*;
    use kyubi_core::{PayloadEncoding as E, ScalarValue as S};

    #[test]
    fn each_typed_value_goes_out_as_the_opc_ua_type_its_encoding_names() {
        assert_eq!(
            variant(E::F32Be, Some(S::Float32(21.5))),
            Some(Variant::Float(21.5))
        );
        assert_eq!(
            variant(E::F64Be, Some(S::Float64(-0.1))),
            Some(Variant::Double(-0.1))
        );
        assert_eq!(
            variant(E::U32Be, Some(S::Unsigned(7))),
            Some(Variant::UInt32(7))
        );
        assert_eq!(
            variant(E::Bool, Some(S::Boolean(true))),
            Some(Variant::Boolean(true))
        );
        assert_eq!(
            variant(E::I16Be, Some(S::Signed(-5))),
            Some(Variant::Int16(-5))
        );
        assert_eq!(variant(E::I16Be, Some(S::Signed(40_000))), None);
        assert_eq!(variant(E::Utf8, Some(S::Signed(1))), None);
        assert_eq!(variant(E::F32Be, None), None);
    }
}
