//! Installed gRPC source executable.
fn main() -> std::process::ExitCode {
    kyubi_http_common::package::source_main::<native_grpc::source::Peer>()
}
