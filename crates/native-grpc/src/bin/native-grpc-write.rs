//! Approved gRPC write executable.
fn main() -> std::process::ExitCode {
    kyubi_http_common::package::write_main::<native_grpc::write::Driver>()
}
