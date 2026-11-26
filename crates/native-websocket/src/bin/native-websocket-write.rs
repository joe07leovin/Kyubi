//! Gateway-only WebSocket send executable.
fn main() -> std::process::ExitCode {
    kyubi_http_common::package::write_main::<native_websocket::SendDriver>()
}
