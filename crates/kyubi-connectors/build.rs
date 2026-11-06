//! Compile adapter-owned defaults without runtime metadata parsing or file I/O.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let asset = "src/opcua/setup.toml";
    println!("cargo:rerun-if-changed={asset}");
    let declaration: toml::Table = toml::from_str(&std::fs::read_to_string(asset)?)?;
    let fields = declaration["adapter"]["fields"]
        .as_array()
        .ok_or("missing fields")?;
    let default = |id: &str| -> Result<&str, Box<dyn std::error::Error>> {
        let field = fields
            .iter()
            .find(|field| field["id"].as_str() == Some(id))
            .ok_or("missing adapter declaration")?;
        Ok(field["default"].as_str().ok_or("missing adapter default")?)
    };
    let root = default("browse_root")?;
    let depth: std::num::NonZeroU32 = default("browse_max_depth")?.parse()?;
    let nodes: std::num::NonZeroU32 = default("browse_max_nodes")?.parse()?;
    let mut numeric = String::new();
    for key in [
        "publishing_interval_ms",
        "subscription_lifetime_s",
        "reconnect_initial_ms",
        "reconnect_max_ms",
        "reconnect_jitter_percent",
        "connect_timeout_ms",
        "session_timeout_ms",
        "subscription_close_timeout_ms",
        "session_close_ms",
        "dead_session_ms",
        "gap_heartbeat_s",
        "delivery_queue_max_mib",
        "delivery_queue_min_values",
        "delivery_queue_publish_margin",
    ] {
        let value: u64 = default(key)?.parse()?;
        let kind = if matches!(
            key,
            "delivery_queue_min_values" | "delivery_queue_publish_margin"
        ) {
            std::num::NonZeroUsize::new(usize::try_from(value)?)
                .ok_or("Delivery sizing defaults must be positive")?;
            "usize"
        } else if key == "reconnect_jitter_percent" {
            "u8"
        } else {
            "u64"
        };
        if kind == "u8" {
            u8::try_from(value)?;
        }
        numeric.push_str(&format!(
            "pub(super) const {}:{kind}={value};\n",
            key.to_ascii_uppercase()
        ));
    }
    std::fs::write(
        std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("adapter_defaults.rs"),
        format!(
            "pub(super) const ROOT:&str={root:?};\npub(super) const DEPTH:u32={depth};\npub(super) const NODES:u32={nodes};\n{numeric}"
        ),
    )?;
    Ok(())
}
