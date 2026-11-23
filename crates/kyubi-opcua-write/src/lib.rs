//! Thin one-attempt OPC UA driver. Only this opt-in adapter may call Write.
//! Demo mode is restricted to a loopback endpoint with explicit insecure consent.
#![allow(
    clippy::disallowed_types,
    reason = "opt-in write adapter owns its own session; never linked into the read process"
)]
pub mod package;

use futures_core::Stream;
use kyubi_command_contract::write::{
    NativeStatus, NativeWrite, NotSentReason, WriteDriver, WriteOutcome,
};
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
/// Independently owned native driver; no WAL, command policy or MQTT client.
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
    async fn once(&mut self, command: &NativeWrite) -> WriteOutcome {
        if command.target() != &self.target {
            return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget);
        }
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
            Err(_) => return WriteOutcome::NotSent(NotSentReason::NotConnected),
        };
        let endpoints = match client
            .get_server_endpoints_from_url(self.endpoint.as_str())
            .await
        {
            Ok(e) => e,
            Err(_) => return WriteOutcome::NotSent(NotSentReason::NotConnected),
        };
        let Some(mut endpoint) = endpoints
            .into_iter()
            .find(|e| e.security_mode == MessageSecurityMode::None)
        else {
            return WriteOutcome::NotSent(NotSentReason::NotConnected);
        };
        endpoint.endpoint_url = self.endpoint.clone().into();
        let builder = match client
            .session_builder()
            .connect_to_endpoint_directly(endpoint)
        {
            Ok(b) => b,
            Err(_) => return WriteOutcome::NotSent(NotSentReason::NotConnected),
        };
        let (session, events) = match builder
            .user_identity_token(IdentityToken::Anonymous)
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
        let node = match Namespaces::new(uris).node_id(&address) {
            Ok(n) => n,
            Err(_) => return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget),
        };
        // The command's typed value, in the OPC UA type its encoding names.
        let Some(variant) = variant(command.target().encoding, command.scalar()) else {
            return WriteOutcome::NotSent(NotSentReason::InvalidValue);
        };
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
