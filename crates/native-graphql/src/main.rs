//! Installed GraphQL source.
fn main() -> std::process::ExitCode {
    kyubi_http_common::package::source_main::<native_graphql::installed::Peer>()
}
