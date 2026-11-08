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
    let legacy_asset = "src/opcua/sdk-legacy-019.toml";
    println!("cargo:rerun-if-changed={legacy_asset}");
    let legacy: toml::Table = toml::from_str(&std::fs::read_to_string(legacy_asset)?)?;
    if legacy.get("version").and_then(toml::Value::as_integer) != Some(1) {
        return Err("Invalid frozen SDK policy version".into());
    }
    let mut current_sdk = String::new();
    let mut legacy_sdk = String::new();
    let mut sdk_count = 0;
    for field in fields.iter().filter(|field| {
        field["id"]
            .as_str()
            .is_some_and(|id| id.starts_with("sdk_"))
    }) {
        let id = field["id"].as_str().ok_or("Missing SDK field identity")?;
        let key = id
            .strip_prefix("sdk_")
            .ok_or("Invalid SDK field identity")?;
        let current: u64 = default(id)?.parse()?;
        let previous = legacy
            .get(key)
            .and_then(toml::Value::as_integer)
            .ok_or("Missing frozen SDK value")?;
        let previous = u64::try_from(previous)?;
        for value in [current, previous] {
            let min = field["kind"]["min"]
                .as_integer()
                .ok_or("Missing SDK minimum")? as u64;
            let max = field["kind"]["max"]
                .as_integer()
                .ok_or("Missing SDK maximum")? as u64;
            if !(min..=max).contains(&value) {
                return Err("SDK default exceeds its declaration".into());
            }
        }
        current_sdk.push_str(&format!("{key}:{current},\n"));
        legacy_sdk.push_str(&format!("{key}:{previous},\n"));
        sdk_count += 1;
    }
    if sdk_count == 0 || legacy.len() != sdk_count + 1 {
        return Err("SDK compatibility fields differ from the declaration".into());
    }
    std::fs::write(
        std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("sdk_defaults.rs"),
        format!(
            "const DEFAULT_SDK_LIMITS:SdkLimits=SdkLimits{{version:SDK_POLICY_VERSION,{current_sdk}}};\nconst LEGACY_SDK_LIMITS:SdkLimits=SdkLimits{{version:1,{legacy_sdk}}};\n"
        ),
    )?;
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
    let typed_fields =
        |definitions: &[(&str, &str, &str)]| -> Result<String, Box<dyn std::error::Error>> {
            let mut generated = String::new();
            for &(key, field, primitive) in definitions {
                if primitive == "bool" {
                    let value: bool = default(key)?.parse()?;
                    generated.push_str(&format!("{field}: {value},\n"));
                    continue;
                }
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
    let history_fields = typed_fields(&[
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
        (
            "certificate_check_interval_ms",
            "certificate_check_interval_ms",
            "u32",
        ),
        (
            "certificate_warning_days",
            "certificate_warning_days",
            "u32",
        ),
        (
            "subscription_keep_alive_count",
            "subscription_keep_alive_count",
            "u32",
        ),
        ("channel_queue_cap", "channel_queue_cap", "u32"),
        (
            "browse_references_per_node",
            "browse_references_per_node",
            "u32",
        ),
        (
            "browse_nodes_per_request",
            "browse_nodes_per_request",
            "usize",
        ),
        ("browse_supertype_depth", "browse_supertype_depth", "u32"),
        ("history_retry_count", "history_retry_count", "u32"),
        ("session_probe_divisor", "session_probe_divisor", "u32"),
        ("minimum_dead_session_ms", "minimum_dead_session_ms", "u32"),
        (
            "minimum_probe_interval_ms",
            "minimum_probe_interval_ms",
            "u32",
        ),
        (
            "browse_exclude_namespace_zero",
            "browse_exclude_namespace_zero",
            "bool",
        ),
        (
            "mapping_exclude_namespace_zero",
            "mapping_exclude_namespace_zero",
            "bool",
        ),
        ("stall_publish_margin", "stall_publish_margin", "u32"),
        (
            "stall_windows_before_resubscribe",
            "stall_windows_before_resubscribe",
            "u32",
        ),
    ];
    let read_fields = typed_fields(&read_definitions)?;
    let mut read_labels = Vec::new();
    for (id, _, _) in read_definitions {
        let field = fields
            .iter()
            .find(|field| field["id"].as_str() == Some(id))
            .ok_or("missing adapter field")?;
        read_labels.push((
            field["label"].as_str().ok_or("missing adapter label")?,
            field
                .get("kind")
                .and_then(|kind| kind.get("unit"))
                .and_then(toml::Value::as_str)
                .unwrap_or(""),
        ));
    }
    let read_keys = read_definitions.map(|(key, _, _)| key);
    let read_presentation = format!(
        "pub(crate) const READ_LIMIT_FIELDS: [(&str, &str); {}] = {read_labels:?};\npub(crate) const READ_LIMIT_KEYS:[&str; {}]={read_keys:?};\n",
        read_labels.len(),
        read_keys.len()
    );
    let read_limits = format!(
        "pub(crate) const READ_LIMITS: crate::opcua::ReadLimits = crate::opcua::ReadLimits {{ {read_fields} }};\n"
    );
    let history = format!(
        "pub(crate) const HISTORY_POLICY: crate::opcua::HistoryReadPolicy = crate::opcua::HistoryReadPolicy {{ {history_fields} }};\n"
    );
    let mut subject_fields = String::new();
    let mut subject_labels = Vec::new();
    for field in [
        "common_name",
        "organization",
        "organizational_unit",
        "country",
        "state",
    ] {
        let id = format!("certificate_subject_{field}");
        let value = default(&id)?;
        subject_fields.push_str(&format!("{field}: {value:?}.to_owned(),\n"));
        let declaration = fields
            .iter()
            .find(|entry| entry["id"].as_str() == Some(&id))
            .ok_or("Missing certificate subject field")?;
        let label = declaration["label"]
            .as_str()
            .ok_or("Missing certificate subject label")?;
        subject_labels.push((field, label));
    }
    let subject_presentation = format!(
        "pub(crate) const CERTIFICATE_SUBJECT_LABELS: &[(&str,&str)] = &{subject_labels:?};\n"
    );
    let subject = format!(
        "pub(crate) fn certificate_subject_default() -> crate::opcua::CertificateSubject {{ crate::opcua::CertificateSubject {{ {subject_fields} }} }}\n"
    );
    std::fs::write(
        std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("adapter_defaults.rs"),
        format!(
            "pub(super) const ROOT:&str={root:?};\npub(super) const DEPTH:u32={depth};\npub(super) const NODES:u32={nodes};\n{numeric}{history}{read_limits}{read_presentation}{subject}{subject_presentation}"
        ),
    )?;
    Ok(())
}
