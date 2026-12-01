//! `kyubi people` on Windows: glue between the command, the service and the local channel's
//! pipe (made by the service host, kyubi-security `local::windows`).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use kyubi_security::local::ChannelError;
use kyubi_security::local::windows as channel;

/// One request to the service, over its pipe, checked before anything is sent.
pub(crate) fn call(
    _config: &Path,
    request: &[u8],
    frame_bytes: usize,
    deadline: Duration,
) -> Result<Vec<u8>, ChannelError> {
    let account = kyubi_fs::Account::resolve(channel::SERVICE_ACCOUNT)?;
    channel::call(
        channel::SERVICE_PIPE,
        &channel::Expect {
            server: channel::ServerProcess::Service(channel::SERVICE_NAME.to_owned()),
            user: Some(account.sid().to_vec()),
        },
        request,
        frame_bytes,
        deadline,
    )
}

/// Serve the pipe the service host passed in, on a thread, until `stop`.
pub(crate) fn serve_channel(
    _config: &Path,
    service: &Arc<kyubi_people_service::PeopleService>,
    endpoint: &kyubi_security::local::PassedEndpoint,
    stop: Arc<AtomicBool>,
) {
    // Taken (not inheritable) and the process hardened at program start: kyubi-bin's main.
    let pipe = match endpoint.take() {
        Ok(Some(pipe)) => pipe,
        Ok(None) => {
            tracing::info!(
                "no local channel was passed by the service host: `kyubi people` works offline only"
            );
            return;
        }
        Err(e) => {
            tracing::warn!("the local channel was refused: {e}");
            return;
        }
    };
    let service = service.clone();
    let spawned = std::thread::Builder::new()
        .name("kyubi-people-channel".into())
        .spawn(move || {
            let policy = service.policy();
            let server = channel::Server {
                pipe,
                frame_bytes: policy.frame_bytes,
                deadline: Duration::from_millis(policy.deadline_ms),
                admit: channel::Token::elevated_administrator,
            };
            if let Err(e) = server.run(&stop, &|peer, bytes| {
                kyubi_people_service::serve::handle(&service, peer, bytes)
            }) {
                tracing::warn!("the local channel stopped: {e}");
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("the local channel could not start: {e}");
    }
}
