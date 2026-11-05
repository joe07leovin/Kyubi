//! `kyubi browse --device <id>`: browse one OPC UA device and print
//! a `channels.toml` snippet (ADR 0008, "Browse").
//!
//! The snippet goes to standard output, so it can be redirected to a file;
//! progress, warnings and the summary go to standard error.

use std::future::poll_fn;
use std::path::Path;
use std::pin::Pin;

use anyhow::{Context as _, anyhow};
use futures_core::Stream;
use kyubi_connectors::opcua::{
    BrowseOptions, BrowseReport, OpcUaConfig, OpcUaDevice, ReadOnlySession, SessionEvents, browse,
};
use kyubi_core::EdgeId;
use opcua::client::SessionPollResult;
use opcua::types::StatusCode;
use tokio::sync::watch;

#[cfg(test)]
use crate::channels::Channels;
use crate::cli::BrowseArgs;

/// Runs the command.
pub fn run(config: &Path, args: &BrowseArgs) -> anyhow::Result<()> {
    let channels = crate::workspace::load_for_edit(config)?;
    for warning in channels.opcua.startup_warnings() {
        tracing::warn!("{warning}");
    }
    let device = find(&channels.opcua, &args.device)?;
    let edge = channels.edge_id(args.edge.as_deref())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("cannot start the async runtime")?;
    let report = runtime.block_on(browse_device(device, &edge))?;
    print!("{}", report.channels_toml(&device.id));
    eprintln!(
        "{} variables under {} ({} nodes found){}.",
        report.variables.len(),
        report.root,
        report.nodes_found,
        if report.limits_reached.is_empty() {
            ""
        } else {
            "; stopped at a limit, see the snippet's header"
        }
    );
    Ok(())
}

/// The device `id`, or an error listing the configured ones.
pub(crate) fn find<'a>(config: &'a OpcUaConfig, id: &str) -> anyhow::Result<&'a OpcUaDevice> {
    config
        .devices
        .iter()
        .find(|d| d.id.as_str() == id)
        .ok_or_else(|| {
            let known: Vec<&str> = config.devices.iter().map(|d| d.id.as_str()).collect();
            anyhow!(
                "no OPC UA device {id:?} in the configuration; devices: {}",
                if known.is_empty() {
                    "none".to_owned()
                } else {
                    known.join(", ")
                }
            )
        })
}

/// Where the session is, as the event loop reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Connection {
    Connecting { last_failure: Option<StatusCode> },
    Connected,
    Ended,
}

async fn browse_device(device: &OpcUaDevice, edge: &EdgeId) -> anyhow::Result<BrowseReport> {
    with_session(device, edge, async |session| {
        browse(session, &device.browse, BrowseOptions::default())
            .await
            .map_err(anyhow::Error::from)
    })
    .await
}

/// Connects a read-only session to `device`, runs `work` on it once it is
/// connected, and closes it (bounded by `timeouts.close_ms`).
pub(crate) async fn with_session<T>(
    device: &OpcUaDevice,
    edge: &EdgeId,
    work: impl AsyncFnOnce(&ReadOnlySession) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let timeouts = device.timeouts;
    let (session, events) = ReadOnlySession::connect(device, edge)
        .await
        .with_context(|| format!("cannot connect to {}", device.endpoint.as_str()))?;
    let (state, mut watch) = watch::channel(Connection::Connecting { last_failure: None });
    let events = tokio::spawn(poll(events, state));
    let settled = watch.wait_for(|s| !matches!(s, Connection::Connecting { .. }));
    let connected =
        tokio::time::timeout(timeouts.session, async { settled.await.map(|s| *s) }).await;
    let outcome = match connected {
        Ok(Ok(Connection::Connected)) => work(&session).await,
        Ok(_) => Err(anyhow!("the session ended before it connected")),
        Err(_) => {
            let failure = match *watch.borrow() {
                Connection::Connecting {
                    last_failure: Some(status),
                } => format!("; last attempt: {status}"),
                _ => String::new(),
            };
            Err(anyhow!(
                "not connected to {} within {:?} (timeouts.session_ms){failure}",
                device.endpoint.as_str(),
                timeouts.session
            ))
        }
    };
    // Bounded by timeouts.close_ms: a session that never connected may
    // never finish closing.
    if let Err(e) = session.close().await {
        tracing::warn!("closing the session failed: {e}");
    }
    let abort = events.abort_handle();
    if tokio::time::timeout(timeouts.close, events).await.is_err() {
        abort.abort();
        tracing::warn!(
            "the session did not end within {:?} of closing",
            timeouts.close
        );
    }
    outcome
}

/// Polls the session's events until they end, publishing where the session
/// is. Never blocks on the receiver.
async fn poll(mut events: SessionEvents, state: watch::Sender<Connection>) {
    while let Some(event) = poll_fn(|cx| Pin::new(&mut events).poll_next(cx)).await {
        match event {
            Ok(SessionPollResult::Reconnected(_)) => {
                state.send_replace(Connection::Connected);
            }
            Ok(SessionPollResult::ReconnectFailed(status)) | Err(status) => {
                state.send_if_modified(|s| match s {
                    Connection::Connecting { last_failure } => {
                        *last_failure = Some(status);
                        true
                    }
                    _ => false,
                });
            }
            Ok(_) => {}
        }
    }
    state.send_replace(Connection::Ended);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(text: &str) -> OpcUaConfig {
        Channels::parse_for_tests(text).opcua
    }

    const TWO_DEVICES: &str = r#"
[[opcua.device]]
id = "plc-a"
endpoint = "opc.tcp://a:4840"
security = { mode = "none", acknowledge_insecure = true }

[[opcua.device]]
id = "plc-b"
endpoint = "opc.tcp://b:4840"
security = { mode = "none", acknowledge_insecure = true }
"#;

    #[test]
    fn finds_the_device_by_id() {
        let config = config(TWO_DEVICES);
        assert_eq!(find(&config, "plc-b").unwrap().id.as_str(), "plc-b");
    }

    #[test]
    fn an_unknown_device_lists_the_known_ones() {
        let config = config(TWO_DEVICES);
        let error = find(&config, "plc-c").unwrap_err().to_string();
        assert!(error.contains("\"plc-c\""), "{error}");
        assert!(error.contains("plc-a, plc-b"), "{error}");
    }

    #[test]
    fn a_file_without_opcua_has_no_devices() {
        let config = config("");
        let error = find(&config, "plc-a").unwrap_err().to_string();
        assert!(error.contains("devices: none"), "{error}");
    }
}
