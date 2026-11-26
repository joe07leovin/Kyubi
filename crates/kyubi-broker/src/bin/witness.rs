//! `kyubi-broker-witness`: the witness package a box's write gateway runs (audit N02). The lease
//! frame contract on stdin and stdout; Kyubi's broker on the network. Its settings and the
//! box's password arrive in the open frame, never in its environment.
use std::num::NonZeroUsize;
use std::time::Duration;

use kyubi_broker::witness::{BrokerLease, Settings};

/// The settings the gateway's `[lease.broker]` hands over.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Opened {
    host: String,
    port: u16,
    lease: String,
    #[serde(default)]
    ca_pem: Option<String>,
    call_ms: u64,
    max_packet_bytes: usize,
    #[serde(default)]
    plaintext_fixture: bool,
    frame_bytes: usize,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    // The open frame is bounded by the host's own frame limit, read here before the settings.
    let first_limit = NonZeroUsize::new(64 * 1024).unwrap_or(NonZeroUsize::MIN);
    kyubi_lease_contract::frames::serve(
        tokio::io::stdin(),
        tokio::io::stdout(),
        first_limit,
        |holder, settings, secret| async move {
            let opened: Opened = serde_json::from_value(settings)
                .map_err(|e| format!("the witness package's settings: {e}"))?;
            let witness = BrokerLease::new(Settings {
                host: opened.host,
                port: opened.port,
                lease: opened.lease,
                user: holder,
                password: secret,
                ca_pem: opened.ca_pem.map(String::into_bytes),
                call: Duration::from_millis(opened.call_ms),
                max_packet_bytes: opened.max_packet_bytes.min(opened.frame_bytes.max(1024)),
                plaintext_fixture: opened.plaintext_fixture,
            })
            .map_err(|e| e.to_string())?;
            Ok(Box::new(witness) as Box<dyn kyubi_lease_contract::Witness>)
        },
    )
    .await
    .map_err(|e| e.to_string())
}
