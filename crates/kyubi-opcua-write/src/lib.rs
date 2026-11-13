//! Installed OPC UA write package: one bounded attempt behind the write contract.
//! Only this opt-in package may call Write; the gateway owns approval, audit and
//! readback. Demo mode is restricted to a loopback endpoint with explicit consent.
#![allow(
    clippy::disallowed_types,
    reason = "opt-in write adapter owns its own session; never linked into the read process"
)]
use futures_core::Stream;
use kyubi_core::adapter::{AdapterManifest, PackageFile};
use kyubi_core::adapter_write::{Declaration, NotSent, Outcome, Target};
use kyubi_core::{BoxFuture, SourceChannel};
use kyubi_opcua_common::{
    Namespaces, NodeAddress, native_sdk::SdkLimits, write_settings::WriteSettings,
};
use opcua::client::{ClientBuilder, IdentityToken};
use opcua::types::{
    AttributeId, DataValue, MessageSecurityMode, NumericRange, ReadValueId, TimestampsToReturn,
    VariableId, Variant, WriteValue,
};
use std::sync::Arc;
use std::time::Duration;
/// Independently owned native driver; no WAL, command policy or intake client.
pub struct OpcUaWriteDriver {
    endpoint: String,
    target: SourceChannel,
    pki: std::path::PathBuf,
    settings: WriteSettings,
}
/// Native driver configuration failure.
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
        let valid = endpoint
            .strip_prefix("opc.tcp://")
            .and_then(|s| s.split('/').next())
            .is_some_and(|host| {
                ["127.0.0.1:", "localhost:", "[::1]:"].iter().any(|prefix| {
                    host.strip_prefix(prefix)
                        .is_some_and(|port| port.parse::<u16>().is_ok_and(|p| p != 0))
                })
            });
        let address = target
            .address
            .as_str()
            .parse::<NodeAddress>()
            .map_err(|_| DriverConfigError)?;
        if !valid
            || !acknowledge
            || target.adapter != "opcua"
            || address.to_string() != target.address.as_str()
        {
            return Err(DriverConfigError);
        }
        Ok(Self {
            endpoint,
            target,
            pki,
            settings,
        })
    }
    async fn once(&mut self, value: i16) -> Outcome {
        let builder = ClientBuilder::new()
            .application_name("Kyubi isolated write demo")
            .application_uri("urn:kyubi:write-demo")
            .product_uri("urn:kyubi")
            .pki_dir(self.pki.clone())
            .create_sample_keypair(false)
            .verify_server_certs(false)
            .trust_server_certs(false)
            .session_retry_limit(0);
        let client = match self.settings.sdk.apply(builder).client() {
            Ok(c) => c,
            Err(_) => return not_sent(NotSent::NotConnected),
        };
        let endpoints = match client
            .get_server_endpoints_from_url(self.endpoint.as_str())
            .await
        {
            Ok(e) => e,
            Err(_) => return not_sent(NotSent::NotConnected),
        };
        let Some(mut endpoint) = endpoints
            .into_iter()
            .find(|e| e.security_mode == MessageSecurityMode::None)
        else {
            return not_sent(NotSent::NotConnected);
        };
        endpoint.endpoint_url = self.endpoint.clone().into();
        let builder = match client
            .session_builder()
            .connect_to_endpoint_directly(endpoint)
        {
            Ok(b) => b,
            Err(_) => return not_sent(NotSent::NotConnected),
        };
        let (session, events) = match builder
            .user_identity_token(IdentityToken::Anonymous)
            .build(client.certificate_store().clone())
        {
            Ok(x) => x,
            Err(_) => return not_sent(NotSent::NotConnected),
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
            return not_sent(NotSent::NotConnected);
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
            Err(_) => return not_sent(NotSent::UnsupportedTarget),
        };
        let Some(DataValue {
            value: Some(Variant::Array(array)),
            ..
        }) = values.into_iter().next()
        else {
            return not_sent(NotSent::UnsupportedTarget);
        };
        let mut uris = Vec::new();
        for value in array.values {
            if let Variant::String(uri) = value {
                uris.push(uri.to_string());
            } else {
                return not_sent(NotSent::UnsupportedTarget);
            }
        }
        let address = match self.target.address.as_str().parse::<NodeAddress>() {
            Ok(a) => a,
            Err(_) => return not_sent(NotSent::UnsupportedTarget),
        };
        let node = match Namespaces::new(uris).node_id(&address) {
            Ok(n) => n,
            Err(_) => return not_sent(NotSent::UnsupportedTarget),
        };
        let value = WriteValue {
            node_id: node,
            attribute_id: AttributeId::Value as u32,
            index_range: NumericRange::None,
            value: DataValue {
                value: Some(Variant::Int16(value)),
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
                    Outcome::Accepted {
                        status: status.bits(),
                    }
                } else {
                    Outcome::Rejected {
                        status: status.bits(),
                    }
                }
            }
            _ => Outcome::Uncertain {},
        };
        finish_disconnect(self.settings, guard.session.disconnect()).await;
        outcome
    }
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
fn not_sent(reason: NotSent) -> Outcome {
    Outcome::NotSent { reason }
}
/// What this package can write and how the gateway reads it back.
pub fn declaration() -> Result<Declaration, String> {
    let declaration: Declaration = toml::from_str(include_str!(
        "../../../connectors/native-opcua-write/write.toml"
    ))
    .map_err(|e| e.to_string())?;
    declaration.validate()?;
    Ok(declaration)
}
/// Standard write manifest for exact artifact bytes.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    kyubi_write_process::package::manifest(
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        toml::from_str(include_str!(
            "../../../connectors/native-opcua-write/setup.toml"
        ))
        .map_err(|e| e.to_string())?,
        declaration()?.namespace,
        Default::default(),
    )
}
/// Package backend: resolves reviewed settings, captures one target, writes once.
#[derive(Default)]
pub struct Package {
    driver: Option<OpcUaWriteDriver>,
}
impl kyubi_write_process::server::Backend for Package {
    fn declaration(&self) -> Declaration {
        declaration().unwrap_or_else(|_| Declaration {
            namespace: String::new(),
            encodings: Vec::new(),
            minimum: 0,
            maximum: -1,
            deadline_min_ms: 0,
            deadline_max_ms: 0,
            readback: kyubi_core::adapter_write::Readback::NormalSource,
            frame_bytes: std::num::NonZeroUsize::MIN,
            settings_owner: None,
        })
    }
    fn resolve(
        &mut self,
        document: &str,
        saved: Option<&kyubi_core::connection_setup::SetupDraft>,
    ) -> Result<String, String> {
        use kyubi_core::connection_setup::ConfigurationSettingsOwner as _;
        use kyubi_opcua_common::write_settings::WriteSettingsOwner;
        let owner = WriteSettingsOwner;
        let document = match saved {
            Some(draft) => owner.restore_saved(document, draft)?,
            None => document.to_owned(),
        };
        let requested = owner.read(&document)?;
        let settings = WriteSettings::from_draft(&requested)?;
        serde_json::to_string(&settings).map_err(|e| e.to_string())
    }
    fn open<'a>(
        &'a mut self,
        target: &'a Target,
        operating: Option<&'a str>,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let settings = match operating {
                Some(text) => serde_json::from_str(text).map_err(|e| e.to_string())?,
                None => WriteSettings::legacy_019(),
            };
            let channel = SourceChannel {
                device: kyubi_core::DeviceId::new(&target.device).map_err(|e| e.to_string())?,
                adapter: declaration()?.namespace,
                address: kyubi_core::ChannelAddress::new(&target.address)
                    .map_err(|e| e.to_string())?,
                encoding: kyubi_core::PayloadEncoding::from_name(&target.encoding)
                    .ok_or("undeclared encoding")?,
            };
            // The client identity lives in the gateway-provided package data directory.
            let pki = std::env::var_os(kyubi_core::adapter_source::DATA_DIRECTORY_ENV)
                .map_or_else(|| std::path::PathBuf::from("pki"), std::path::PathBuf::from);
            self.driver = Some(
                OpcUaWriteDriver::demo_with_settings(
                    target.endpoint.clone(),
                    channel,
                    pki,
                    true,
                    settings,
                )
                .map_err(|e| e.to_string())?,
            );
            Ok(())
        })
    }
    fn write<'a>(&'a mut self, value: i64, timeout: Duration) -> BoxFuture<'a, Outcome> {
        Box::pin(async move {
            let (Some(driver), Ok(value)) = (self.driver.as_mut(), i16::try_from(value)) else {
                return not_sent(NotSent::InvalidValue);
            };
            // Cancellation/timeout is conservatively uncertain; the background loop
            // is aborted by SessionGuard, and no request is automatically replayed.
            tokio::time::timeout(timeout, driver.once(value))
                .await
                .unwrap_or(Outcome::Uncertain {})
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    mod f {
        pub fn target() -> kyubi_core::SourceChannel {
            let mut target = kyubi_core::testing::command::target();
            target.adapter = "opcua".into();
            target
        }
    }
    #[test]
    fn simulator_profile_requires_literal_loopback_consent_and_exact_target() {
        for url in [
            "opc.tcp://127.0.0.1.evil:50000",
            "opc.tcp://localhost:0",
            "opc.tcp://localhost:50000@evil",
            "opc.tcp://10.0.0.1:50000",
        ] {
            assert!(OpcUaWriteDriver::demo(url.into(), f::target(), "pki".into(), true).is_err());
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
    #[tokio::test(start_paused = true)]
    async fn reviewed_disconnect_deadline_reaches_the_actual_cleanup_wait() {
        use kyubi_core::connection_setup::ConfigurationSettingsOwner as _;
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
        let outcome = tokio::time::timeout(Duration::from_millis(500), driver.once(1))
            .await
            .unwrap_or(Outcome::Uncertain {});
        assert!(matches!(
            outcome,
            Outcome::NotSent { .. } | Outcome::Uncertain {}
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
        let driver = OpcUaWriteDriver::demo(
            format!("opc.tcp://127.0.0.1:{port}"),
            f::target(),
            dir.path().into(),
            true,
        )
        .unwrap();
        let started = std::time::Instant::now();
        let mut package = Package {
            driver: Some(driver),
        };
        use kyubi_write_process::server::Backend as _;
        assert!(matches!(
            package.write(1, Duration::from_millis(100)).await,
            Outcome::Uncertain {}
        ));
        assert!(started.elapsed() < Duration::from_secs(1));
        peer.abort();
    }
}
