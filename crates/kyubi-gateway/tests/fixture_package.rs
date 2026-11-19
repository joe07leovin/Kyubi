//! Test fixture, not a test: an installable copy of the OPC UA write-driver and
//! MQTT intake package entry points, so the gateway's own tests install and run
//! real packages without another crate's executable. Run by cargo with no
//! arguments it does nothing.
#![allow(clippy::unwrap_used)]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let runtime = || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    };
    match args.first().map(String::as_str) {
        Some("--serve-driver") => {
            let policy = kyubi_opcua_write::package::policy().unwrap();
            runtime()
                .block_on(kyubi_write_process::package::serve_driver(
                    tokio::io::stdin(),
                    tokio::io::stdout(),
                    &policy.adapter,
                    policy.frame_bytes,
                    |channel, open| async move { kyubi_opcua_write::package::open(channel, &open) },
                ))
                .unwrap();
        }
        Some("--serve-intake") => {
            let policy = kyubi_command_mqtt::package::policy().unwrap();
            runtime()
                .block_on(kyubi_write_process::package::serve_intake(
                    tokio::io::stdin(),
                    tokio::io::stdout(),
                    policy.frame_bytes,
                    kyubi_command_mqtt::package::open,
                ))
                .unwrap();
        }
        _ => {}
    }
}
