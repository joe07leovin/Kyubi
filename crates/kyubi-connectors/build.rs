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
    let positive_fields =
        |definitions: &[(&str, &str, &str)]| -> Result<String, Box<dyn std::error::Error>> {
            let mut generated = String::new();
            for &(key, field, primitive) in definitions {
                let value: u64 = default(key)?.parse()?;
                let nonzero = match primitive {
                    "u32" => {
                        std::num::NonZeroU32::new(u32::try_from(value)?)
                            .ok_or("Adapter defaults must be positive")?;
                        "std::num::NonZeroU32"
                    }
                    "usize" => {
                        std::num::NonZeroUsize::new(usize::try_from(value)?)
                            .ok_or("Adapter defaults must be positive")?;
                        "std::num::NonZeroUsize"
                    }
                    "u64" => {
                        std::num::NonZeroU64::new(value)
                            .ok_or("Adapter defaults must be positive")?;
                        "std::num::NonZeroU64"
                    }
                    _ => return Err("Unknown adapter default primitive".into()),
                };
                generated.push_str(&format!("{field}: match {nonzero}::new({value}) {{ Some(value) => value, None => panic!(\"Invalid generated adapter default\") }},\n"));
            }
            Ok(generated)
        };
    let history_fields = positive_fields(&[
        ("history_chunk_values", "chunk_values", "u32"),
        ("history_max_requests_per_s", "max_requests_per_s", "u32"),
        (
            "history_max_values_per_chunk",
            "max_values_per_chunk",
            "usize",
        ),
        ("history_retry_after_ms", "retry_after_ms", "u64"),
        ("history_pause_poll_ms", "pause_poll_ms", "u64"),
        ("history_request_timeout_ms", "request_timeout_ms", "u64"),
        ("history_overall_timeout_ms", "overall_timeout_ms", "u64"),
        (
            "history_emitted_key_capacity",
            "emitted_key_capacity",
            "usize",
        ),
    ])?;
    let read_definitions = [
        ("source_output_capacity", "source_output_capacity", "usize"),
        (
            "source_control_capacity",
            "source_control_capacity",
            "usize",
        ),
        (
            "monitored_items_per_call",
            "monitored_items_per_call",
            "usize",
        ),
        ("history_tags_per_read", "history_tags_per_read", "usize"),
        (
            "max_notifications_per_publish",
            "max_notifications_per_publish",
            "u32",
        ),
    ];
    let read_fields = positive_fields(&read_definitions)?;
    let mut read_labels = Vec::new();
    for (id, _, _) in read_definitions {
        let field = fields
            .iter()
            .find(|field| field["id"].as_str() == Some(id))
            .ok_or("missing adapter field")?;
        read_labels.push((
            field["label"].as_str().ok_or("missing adapter label")?,
            field["kind"]["unit"]
                .as_str()
                .ok_or("missing read-budget unit")?,
        ));
    }
    let read_presentation = format!(
        "pub(crate) const READ_LIMIT_FIELDS: [(&str, &str); {}] = {read_labels:?};\n",
        read_labels.len()
    );
    let read_limits = format!(
        "pub(crate) const READ_LIMITS: crate::opcua::ReadLimits = crate::opcua::ReadLimits {{ {read_fields} }};\n"
    );
    let history = format!(
        "pub(crate) const HISTORY_POLICY: crate::opcua::HistoryReadPolicy = crate::opcua::HistoryReadPolicy {{ {history_fields} }};\n"
    );
    std::fs::write(
        std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("adapter_defaults.rs"),
        format!(
            "pub(super) const ROOT:&str={root:?};\npub(super) const DEPTH:u32={depth};\npub(super) const NODES:u32={nodes};\n{numeric}{history}{read_limits}{read_presentation}"
        ),
    )?;
    Ok(())
}
