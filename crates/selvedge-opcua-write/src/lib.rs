//! Thin one-attempt OPC UA driver. Only this opt-in adapter may call Write.
//! Demo mode is restricted to a loopback endpoint with explicit insecure consent.
#![allow(
    clippy::disallowed_types,
    reason = "opt-in write adapter owns its own session; never linked into the read process"
)]
use futures_core::Stream;
use opcua::client::{ClientBuilder, IdentityToken};
use opcua::types::{
    AttributeId, DataValue, MessageSecurityMode, NumericRange, ReadValueId, TimestampsToReturn,
    VariableId, Variant, WriteValue,
};
use selvedge_command::{NativeStatus, NativeWrite, NotSentReason, WriteDriver, WriteOutcome};
use selvedge_core::{BoxFuture, Protocol, SourceChannel};
use selvedge_opcua_common::{Namespaces, NodeAddress};
use std::sync::Arc;
use std::time::Duration;
/// Independently owned native driver; no WAL, command policy or MQTT client.
pub struct OpcUaWriteDriver {
    endpoint: String,
    target: SourceChannel,
    pki: std::path::PathBuf,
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
            || target.protocol != Protocol::OpcUa
            || address.to_string() != target.address.as_str()
        {
            return Err(DriverConfigError);
        }
        Ok(Self {
            endpoint,
            target,
            pki,
        })
    }
    async fn once(&mut self, command: &NativeWrite) -> WriteOutcome {
        if command.target() != &self.target {
            return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget);
        }
        let client = match ClientBuilder::new()
            .application_name("Selvedge isolated write demo")
            .application_uri("urn:selvedge:write-demo")
            .product_uri("urn:selvedge")
            .pki_dir(self.pki.clone())
            .create_sample_keypair(false)
            .verify_server_certs(false)
            .trust_server_certs(false)
            .session_retry_limit(0)
            .client()
        {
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
        let value = WriteValue {
            node_id: node,
            attribute_id: AttributeId::Value as u32,
            index_range: NumericRange::None,
            value: DataValue {
                value: Some(Variant::Int16(command.value())),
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
        let _ = tokio::time::timeout(Duration::from_millis(500), guard.session.disconnect()).await;
        outcome
    }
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
    use selvedge_command::WriteTimeout;
    use selvedge_core::testing::command as f;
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
