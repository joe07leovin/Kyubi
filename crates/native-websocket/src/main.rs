//! Installed WebSocket subscription executable.
fn main() -> std::process::ExitCode {
    kyubi_http_common::package::source_main::<native_websocket::Peer>()
}
