//! One executable for installed HTTP JSON signal profiles on the source contract.
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    kyubi_http_json_reader::source::command(&args).map_or_else(
        |error| {
            eprintln!("HTTP JSON reader stopped: {error}");
            std::process::ExitCode::FAILURE
        },
        |_| std::process::ExitCode::SUCCESS,
    )
}
