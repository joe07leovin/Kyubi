//! Installed GraphQL mutation package.
fn main() -> std::process::ExitCode {
    kyubi_http_common::package::write_main::<native_graphql::installed::Mutation>()
}
