//! The local channel's request handling: bytes in, bytes out, with the caller's identity taken
//! from the operating system (the channel's `Peer`), never from the request.

use crate::protocol::{Reply, Request};
use crate::service::PeopleService;
use kyubi_security::local::Peer;
use kyubi_security::people::By;

fn wall_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Answer one request from `peer`. A request that does not parse is a refusal, never a panic.
pub fn handle(service: &PeopleService, peer: &Peer, bytes: &[u8]) -> Vec<u8> {
    let reply = match serde_json::from_slice::<Request>(bytes) {
        Ok(request) => service.admin(
            &request,
            &By::BoxLocal {
                os_account: peer.os_account.clone(),
                os_id: peer.os_id.clone(),
                how: "channel".into(),
            },
            wall_ms(),
        ),
        Err(_) => Reply::refused("bad_request", "not a request this service knows"),
    };
    reply.to_bytes().to_vec()
}

/// Serve the local channel on a unix socket until `stop` is set. Who may ask: root, and in
/// container mode (`local_admin = "service-account"`) the service's own account.
///
/// # Errors
/// The listener fails.
#[cfg(unix)]
pub fn serve_unix(
    service: &PeopleService,
    listener: std::os::unix::net::UnixListener,
    stop: &std::sync::atomic::AtomicBool,
) -> std::io::Result<()> {
    use kyubi_security::local::unix::{Server, own_uid};
    use kyubi_security::people::LocalAdmin;
    let policy = service.policy();
    let mut allowed = vec![0_u32];
    if policy.local_admin == LocalAdmin::ServiceAccount {
        allowed.push(own_uid());
    }
    Server {
        listener,
        allowed,
        frame_bytes: policy.frame_bytes,
        deadline: std::time::Duration::from_millis(policy.deadline_ms),
    }
    .run(stop, &|peer, bytes| handle(service, peer, bytes))
}
