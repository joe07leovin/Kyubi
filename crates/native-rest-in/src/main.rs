//! Compatibility launcher for a data profile of the generic HTTP JSON reader.
fn main() -> std::process::ExitCode {
    kyubi_http_json_reader::source::command(&std::env::args().skip(1).collect::<Vec<_>>())
        .map_or_else(
            |_| std::process::ExitCode::FAILURE,
            |_| std::process::ExitCode::SUCCESS,
        )
}
