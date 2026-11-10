//! The `[opcua]` section of `channels.toml`: what is accepted, what is
//! refused, and why (ADR 0008).

// Test-only file: fixtures are valid by construction.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::time::Duration;

use kyubi_connectors::opcua::{
    ConfigError, ConfigWarning, DELIVERY_QUEUE_FLOOR, DELIVERY_QUEUE_MARGIN, DeliveryQueueSize,
    Identity, Jitter, MAX_KEEP_ALIVE_COUNT, MIN_DEAD_SESSION_MS, MIN_LIFETIME_COUNT,
    NodeAddressError, OpcUaConfig, OpcUaDevice, OpcUaSection, PasswordSource, Policy, PolicyChoice,
    Problem, QUEUE_SIZE_CAP, QueueSizeOrigin, Security, create_client_certificate,
    delivery_queue_minimum, queue_size_for, values_per_publish,
};
use kyubi_core::{EdgeId, PayloadEncoding, TimestampMs};
use serde::Deserialize;

/// The file around the section, as `kyubi-bin` will read it.
#[derive(Deserialize)]
struct File {
    opcua: OpcUaSection,
}

fn parse(text: &str) -> Result<File, toml::de::Error> {
    toml::from_str(text)
}

fn load(text: &str) -> Result<OpcUaConfig, ConfigError> {
    parse(text).expect("valid TOML").opcua.validate()
}

/// One device with security none and one channel, plus `extra` device lines.
fn device_with(extra: &str) -> String {
    format!(
        r#"
[[opcua.device]]
id = "plc-1"
endpoint = "opc.tcp://plc-1.site.local:4840"
security = {{ mode = "none", acknowledge_insecure = true }}
{extra}

[[opcua.device.channel]]
node = "nsu=urn:plc-1:model;s=Tank1.Level"
encoding = "f64be"
"#
    )
}

#[test]
fn declared_delivery_policy_controls_file_validation_and_initial_sizing() {
    let config = load(&device_with(
        "delivery_queue_min_values = 96\ndelivery_queue_publish_margin = 6",
    ))
    .unwrap();
    let device = &config.devices[0];
    assert_eq!(device.delivery_queue_policy.minimum_values().get(), 96);
    assert_eq!(device.delivery_queue_policy.publish_margin().get(), 6);
    assert_eq!(device.initial_delivery_queue_size().get(), 96);
    assert_eq!(device.delivery_queue_policy.minimum(40).get(), 240);
    assert_eq!(
        device.delivery_queue_policy.minimum(usize::MAX).get(),
        usize::MAX
    );
    assert!(
        load(&device_with(
            "delivery_queue_min_values = 96\ndelivery_queue_size = 64"
        ))
        .is_err()
    );
    for extra in [
        "delivery_queue_min_values = 0",
        "delivery_queue_publish_margin = 0",
    ] {
        assert!(load(&device_with(extra)).is_err());
    }
    let small = load(&device_with(
        "delivery_queue_min_values = 1\ndelivery_queue_publish_margin = 1\ndelivery_queue_size = 1",
    ))
    .unwrap();
    assert_eq!(small.devices[0].initial_delivery_queue_size().get(), 1);
}

/// One secured device, with `security` and `extra` device lines.
fn secured_with(security: &str, extra: &str) -> String {
    format!(
        r#"
[[opcua.device]]
id = "plc-1"
endpoint = "opc.tcp://plc-1.site.local:4840"
security = {security}
{extra}
"#
    )
}

fn problem(text: &str) -> Problem {
    load(text).unwrap_err().problem
}

// --- Accepted ---

#[test]
fn the_adapter_private_example_is_valid() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/device-settings.toml"
    );
    let config = load(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(config.devices.len(), 1);
    let plc = &config.devices[0];
    assert_eq!(plc.id.as_str(), "opc-plc");
    assert!(matches!(plc.security, Security::None(_)));
    let nodes: Vec<String> = plc.channels.iter().map(|c| c.node.to_string()).collect();
    assert_eq!(
        nodes,
        [
            "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp",
            "nsu=http://microsoft.com/Opc/OpcPlc/;s=AlternatingBoolean",
            "nsu=http://microsoft.com/Opc/OpcPlc/;s=RandomSignedInt32",
        ]
    );
}

#[test]
fn the_site_example_from_adr_0008_is_valid() {
    let config = load(
        r#"
[[opcua.device]]
id = "plc-salts-01"
endpoint = "opc.tcp://plc-salts-01.site.local:4840"
security = { mode = "sign_and_encrypt", policy = "Basic256Sha256" }
identity = { kind = "username", user = "kyubi-ro", password_file = "/run/secrets/opcua-salts" }
pki_dir = "/var/lib/kyubi/pki/plc-salts-01"
publishing_interval_ms = 1000
reconnect = { initial_ms = 500, max_ms = 30000 }
gap_heartbeat_s = 60
browse = { root = "i=85", max_depth = 10, max_nodes = 10000 }

[[opcua.device.channel]]
node = "nsu=urn:plc-salts-01:model;s=Tank1.Level"
encoding = "f64be"
sampling_interval_ms = 500
queue_size = 10
"#,
    )
    .unwrap();
    let plc = &config.devices[0];
    assert_eq!(
        plc.security,
        Security::SignAndEncrypt {
            policy: PolicyChoice::Only(Policy::Basic256Sha256),
            pki_dir: PathBuf::from("/var/lib/kyubi/pki/plc-salts-01"),
        }
    );
    assert_eq!(
        plc.identity,
        Identity::UserName {
            user: "kyubi-ro".into(),
            password: PasswordSource::File(PathBuf::from("/run/secrets/opcua-salts")),
        }
    );
    let channel = &plc.channels[0];
    assert_eq!(channel.encoding, PayloadEncoding::F64Be);
    assert_eq!(channel.sampling_interval, Duration::from_millis(500));
    assert_eq!(channel.queue_size.get(), 10);
}

#[test]
fn every_accepted_policy_and_both_secured_modes_load() {
    for policy in [
        Policy::Basic256Sha256,
        Policy::Aes128Sha256RsaOaep,
        Policy::Aes256Sha256RsaPss,
    ] {
        for (mode, encrypt) in [("sign", false), ("sign_and_encrypt", true)] {
            let security = format!(r#"{{ mode = "{mode}", policy = "{}" }}"#, policy.name());
            let config = load(&secured_with(&security, r#"pki_dir = "/pki""#)).unwrap();
            let pki_dir = PathBuf::from("/pki");
            let policy = PolicyChoice::Only(policy);
            let expected = if encrypt {
                Security::SignAndEncrypt { policy, pki_dir }
            } else {
                Security::Sign { policy, pki_dir }
            };
            assert_eq!(config.devices[0].security, expected);
        }
    }
}

#[test]
fn a_secured_mode_without_a_policy_takes_the_strongest_offered() {
    let config = load(&secured_with(
        r#"{ mode = "sign_and_encrypt" }"#,
        r#"pki_dir = "/pki""#,
    ))
    .unwrap();
    assert_eq!(
        config.devices[0].security,
        Security::SignAndEncrypt {
            policy: PolicyChoice::Strongest,
            pki_dir: PathBuf::from("/pki"),
        }
    );
    // ADR 0008's RSA conditions: PSS first.
    assert_eq!(
        Policy::PREFERENCE,
        [
            Policy::Aes256Sha256RsaPss,
            Policy::Aes128Sha256RsaOaep,
            Policy::Basic256Sha256
        ]
    );
}

#[test]
fn each_secured_device_needs_its_own_certificate_store() {
    let device = |id: &str| {
        format!(
            r#"
[[opcua.device]]
id = "{id}"
endpoint = "opc.tcp://{id}:4840"
security = {{ mode = "sign_and_encrypt" }}
pki_dir = "/var/lib/kyubi/pki/shared"
"#
        )
    };
    let error = load(&format!("{}{}", device("plc-1"), device("plc-2"))).unwrap_err();
    assert_eq!(error.device, "plc-2");
    assert_eq!(
        error.problem,
        Problem::SharedPkiDir {
            other: "plc-1".into()
        }
    );
}

#[test]
fn a_password_comes_from_a_file_or_an_environment_variable() {
    let sign = r#"{ mode = "sign" }"#;
    let with =
        |identity: &str| secured_with(sign, &format!("pki_dir = \"/pki\"\nidentity = {identity}"));
    let config = load(&with(
        r#"{ kind = "username", user = "ro", password_env = "PLC1_PASSWORD" }"#,
    ))
    .unwrap();
    assert_eq!(
        config.devices[0].identity,
        Identity::UserName {
            user: "ro".into(),
            password: PasswordSource::Env("PLC1_PASSWORD".into()),
        }
    );
    for both_or_neither in [
        r#"{ kind = "username", user = "ro" }"#,
        r#"{ kind = "username", user = "ro", password_file = "/p", password_env = "P" }"#,
    ] {
        assert_eq!(
            problem(&with(both_or_neither)),
            Problem::PasswordSource,
            "{both_or_neither}"
        );
    }
    assert_eq!(
        problem(&with(
            r#"{ kind = "username", user = "ro", password_env = "" }"#
        )),
        Problem::EmptySetting {
            field: "identity.password_env"
        }
    );
}

#[test]
fn defaults_follow_adr_0008() {
    let device = &load(&device_with("")).unwrap().devices[0];
    assert_eq!(device.identity, Identity::Anonymous);
    assert_eq!(device.publishing_interval, Duration::from_millis(1000));
    // 60 s at one publish per second.
    assert_eq!(device.subscription_lifetime_count, 60);
    assert_eq!(device.reconnect.initial, Duration::from_millis(500));
    assert_eq!(device.reconnect.max, Duration::from_secs(30));
    assert_eq!(device.reconnect.jitter, Jitter::percent(50).unwrap());
    assert_eq!(device.gap_heartbeat, Duration::from_secs(60));
    assert_eq!(device.timeouts.connect, Duration::from_secs(10));
    assert_eq!(device.timeouts.session, Duration::from_secs(30));
    assert_eq!(device.timeouts.close, Duration::from_secs(30));
    // Sized from the server; until then, one channel sampled once per
    // publish gets the floor.
    assert_eq!(device.values_per_publish(), 1);
    assert_eq!(device.delivery_queue_size, DeliveryQueueSize::FromServer);
    assert_eq!(device.initial_delivery_queue_size().get(), 32);
    assert_eq!(device.browse.root.to_string(), "i=85");
    assert_eq!(device.browse.max_depth.get(), 10);
    assert_eq!(device.browse.max_nodes.get(), 10_000);
    let channel = &device.channels[0];
    // Sized to the dead-session bound: 15 s at 1 s sampling.
    assert_eq!(channel.queue_size.get(), 15);
    assert_eq!(channel.queue_size_origin, QueueSizeOrigin::DeadSession);
    assert_eq!(
        channel.sampling_interval, device.publishing_interval,
        "sampling defaults to the publishing interval"
    );
}

#[test]
fn a_left_out_queue_size_holds_the_dead_session_bound() {
    let queue = |extra: &str| {
        let text = format!("{}{extra}\n", device_with(""));
        load(&text).unwrap().devices[0].channels[0].queue_size.get()
    };
    // 15 s at 100 ms; at 30 s; every change gets the cap; never above it.
    assert_eq!(queue("sampling_interval_ms = 100"), 150);
    assert_eq!(queue("sampling_interval_ms = 30000"), 1);
    assert_eq!(queue("sampling_interval_ms = 0"), QUEUE_SIZE_CAP);
    assert_eq!(queue("sampling_interval_ms = 10"), QUEUE_SIZE_CAP);
    assert_eq!(
        queue_size_for(Duration::from_secs(15), Duration::from_millis(250)).get(),
        60
    );
}

#[test]
fn a_configured_queue_size_below_the_bound_is_kept_with_a_warning() {
    let text = format!(
        "{}sampling_interval_ms = 100\nqueue_size = 50\n",
        device_with("")
    );
    let config = load(&text).unwrap();
    let channel = &config.devices[0].channels[0];
    assert_eq!(channel.queue_size.get(), 50);
    assert_eq!(channel.queue_size_origin, QueueSizeOrigin::Configured);
    let warnings = config.startup_warnings();
    assert!(
        warnings.iter().any(|w| matches!(
            w,
            ConfigWarning::QueueSizeBelowDeadSession {
                configured: 50,
                needed: 150,
                ..
            }
        )),
        "{warnings:?}"
    );
    // Enough: no warning.
    let text = format!(
        "{}sampling_interval_ms = 100\nqueue_size = 150\n",
        device_with("")
    );
    assert!(load(&text).unwrap().startup_warnings().is_empty());
}

#[test]
fn a_device_without_channels_is_valid_for_browsing() {
    let config = load(&secured_with(
        r#"{ mode = "none", acknowledge_insecure = true }"#,
        "",
    ))
    .unwrap();
    assert!(config.devices[0].channels.is_empty());
}

#[test]
fn an_empty_section_has_no_devices() {
    assert_eq!(load("[opcua]").unwrap().devices, []);
}

#[test]
fn endpoints_with_ip_addresses_ports_and_paths_are_accepted() {
    for endpoint in [
        "opc.tcp://10.0.0.5:4840",
        "opc.tcp://plc",
        "opc.tcp://[::1]:4840",
        "opc.tcp://[fe80::1]",
        "opc.tcp://localhost:53530/OPCUA/SimulationServer",
    ] {
        OpcUaDevice::builder("plc-1", endpoint)
            .build()
            .unwrap_or_else(|e| panic!("{endpoint}: {e}"));
    }
}

// --- The channel's identity ---

#[test]
fn a_channel_is_an_opc_ua_source_channel_with_its_canonical_address() {
    let device = OpcUaDevice::builder("plc-1", "opc.tcp://plc-1:4840")
        .channel(
            "nsu=http://opcfoundation.org/UA/;i=2258",
            PayloadEncoding::Bytes,
        )
        .build()
        .unwrap();
    let channel = device.channels[0].source_channel(&device.id);
    assert_eq!(channel.adapter, "opcua");
    assert_eq!(channel.address.as_str(), "i=2258");
    assert_eq!(channel.device, device.id);
}

#[test]
fn the_channel_id_does_not_depend_on_how_the_node_was_written() {
    let id = |node: &str| {
        let device = OpcUaDevice::builder("plc-1", "opc.tcp://plc-1:4840")
            .channel(node, PayloadEncoding::Bytes)
            .build()
            .unwrap();
        device.channels[0].source_channel(&device.id).id()
    };
    assert_eq!(
        id("nsu=urn:x;g=09087E75-8E5E-499B-954F-F2A9603DB28A"),
        id("nsu=urn:x;g=09087e75-8e5e-499b-954f-f2a9603db28a")
    );
    assert_eq!(id("nsu=http://opcfoundation.org/UA/;i=85"), id("i=85"));
    assert_ne!(id("nsu=urn:x;s=A"), id("nsu=urn:y;s=A"));
}

// --- Refused: structure (serde) ---

#[test]
fn unknown_fields_are_refused_everywhere() {
    let cases = [
        device_with("colour = \"red\""),
        device_with("reconnect = { initial_ms = 1, max_ms = 2, jitter = true }"),
        device_with("browse = { depth = 3 }"),
        device_with(r#"identity = { kind = "anonymous", user = "x" }"#),
        secured_with(
            r#"{ mode = "none", acknowledge_insecure = true, verify = false }"#,
            "",
        ),
        format!("{}queue = 3\n", device_with("")),
        "[opcua]\nservers = []".to_owned(),
    ];
    for text in cases {
        let err = parse(&text)
            .err()
            .unwrap_or_else(|| panic!("accepted:\n{text}"));
        assert!(err.to_string().contains("unknown"), "{err}");
    }
}

#[test]
fn unknown_modes_and_identity_kinds_are_refused() {
    assert!(parse(&secured_with(r#"{ mode = "encrypt" }"#, "")).is_err());
    assert!(parse(&device_with(r#"identity = { kind = "kerberos" }"#)).is_err());
    assert!(parse(&device_with("")).is_ok());
}

// --- Refused: rules ---

#[test]
fn namespace_indexes_are_refused() {
    let text = device_with("").replace("nsu=urn:plc-1:model", "ns=3");
    assert_eq!(
        problem(&text),
        Problem::InvalidNode {
            field: "node",
            source: NodeAddressError::NamespaceIndex,
        }
    );
    assert!(matches!(
        problem(&device_with(r#"browse = { root = "ns=2;i=5" }"#)),
        Problem::InvalidNode {
            field: "browse.root",
            ..
        }
    ));
}

#[test]
fn security_none_must_be_acknowledged() {
    for security in [
        r#"{ mode = "none" }"#,
        r#"{ mode = "none", acknowledge_insecure = false }"#,
    ] {
        assert_eq!(
            problem(&secured_with(security, "")),
            Problem::InsecureNotAcknowledged
        );
    }
}

#[test]
fn security_settings_must_match_the_mode() {
    let none = r#"{ mode = "none", acknowledge_insecure = true }"#;
    let sign = r#"{ mode = "sign", policy = "Basic256Sha256" }"#;
    for (security, extra, expected) in [
        (
            r#"{ mode = "sign", policy = "Basic256Sha256", acknowledge_insecure = true }"#,
            r#"pki_dir = "/pki""#,
            Problem::AcknowledgeWithSecureMode,
        ),
        (
            r#"{ mode = "none", acknowledge_insecure = true, policy = "Basic256Sha256" }"#,
            "",
            Problem::PolicyWithNone,
        ),
        (sign, "", Problem::PkiDirRequired),
        (
            sign,
            r#"pki_dir = """#,
            Problem::EmptySetting { field: "pki_dir" },
        ),
        (none, r#"pki_dir = "/pki""#, Problem::PkiDirWithNone),
    ] {
        assert_eq!(
            problem(&secured_with(security, extra)),
            expected,
            "{security} {extra}"
        );
    }
}

#[test]
fn deprecated_and_unknown_policies_are_refused() {
    for policy in ["Basic128Rsa15", "Basic256"] {
        let security = format!(r#"{{ mode = "sign", policy = "{policy}" }}"#);
        assert_eq!(
            problem(&secured_with(&security, r#"pki_dir = "/pki""#)),
            Problem::DeprecatedPolicy {
                policy: policy.into()
            }
        );
    }
    let security = r#"{ mode = "sign_and_encrypt", policy = "basic256sha256" }"#;
    assert_eq!(
        problem(&secured_with(security, r#"pki_dir = "/pki""#)),
        Problem::UnknownPolicy {
            policy: "basic256sha256".into()
        }
    );
}

#[test]
fn a_password_never_crosses_an_unsecured_channel() {
    let text =
        device_with(r#"identity = { kind = "username", user = "ro", password_file = "/p" }"#);
    assert_eq!(problem(&text), Problem::PasswordWithoutSecurity);
    let built = OpcUaDevice::builder("plc-1", "opc.tcp://plc-1")
        .user("ro", "/p")
        .build();
    assert_eq!(built.unwrap_err().problem, Problem::PasswordWithoutSecurity);
}

#[test]
fn identities_need_their_settings() {
    let sign = r#"{ mode = "sign", policy = "Basic256Sha256" }"#;
    for (identity, field) in [
        (
            r#"{ kind = "username", user = "", password_file = "/p" }"#,
            "identity.user",
        ),
        (
            r#"{ kind = "username", user = "ro", password_file = "" }"#,
            "identity.password_file",
        ),
        (
            r#"{ kind = "x509", cert = "", key = "/k" }"#,
            "identity.cert",
        ),
        (
            r#"{ kind = "x509", cert = "/c", key = "" }"#,
            "identity.key",
        ),
    ] {
        let extra = format!("pki_dir = \"/pki\"\nidentity = {identity}");
        assert_eq!(
            problem(&secured_with(sign, &extra)),
            Problem::EmptySetting { field },
            "{identity}"
        );
    }
}

#[test]
fn a_configured_delivery_queue_holds_at_least_four_publishes() {
    // Publishing every second. Channels sampled every 100 ms (10 per
    // publish), every 250 ms with queue_size 3 (4 per publish, capped at
    // 3), and every 2 s (rounds up to 1): 14 per publish, so 56 at least.
    let channels = r#"
[[opcua.device.channel]]
node = "s=A"
encoding = "f64be"
sampling_interval_ms = 100

[[opcua.device.channel]]
node = "s=B"
encoding = "f64be"
sampling_interval_ms = 250
queue_size = 3

[[opcua.device.channel]]
node = "s=C"
encoding = "f64be"
sampling_interval_ms = 2000
"#;
    let text = |extra: &str| {
        format!(
            "{}{extra}\n{channels}",
            device_with("")
                .split("[[opcua.device.channel]]")
                .next()
                .unwrap()
        )
    };
    let device = &load(&text("")).unwrap().devices[0];
    assert_eq!(device.values_per_publish(), 14);
    // Left out, it is sized from the server; until then, from the
    // configured rates.
    assert_eq!(device.delivery_queue_size, DeliveryQueueSize::FromServer);
    assert_eq!(device.initial_delivery_queue_size().get(), 56);
    let configured = &load(&text("delivery_queue_size = 56")).unwrap().devices[0];
    assert_eq!(
        configured.delivery_queue_size,
        DeliveryQueueSize::Configured(NonZeroUsize::new(56).unwrap())
    );
    assert_eq!(configured.initial_delivery_queue_size().get(), 56);
    let error = load(&text("delivery_queue_size = 55")).unwrap_err();
    assert_eq!(
        error.problem,
        Problem::DeliveryQueueTooSmall {
            size: 55,
            per_publish: 14,
            minimum: 56
        }
    );
    let message = error.to_string();
    assert!(message.contains("at least 56"), "{message}");
    assert!(
        message.contains("leave it out to size it from the server"),
        "{message}"
    );
}

#[test]
fn the_delivery_queue_minimum_is_four_publishes_and_never_below_the_floor() {
    assert_eq!(DELIVERY_QUEUE_MARGIN, 4);
    assert_eq!(DELIVERY_QUEUE_FLOOR, 32);
    assert_eq!(delivery_queue_minimum(14).get(), 56);
    assert_eq!(delivery_queue_minimum(8).get(), 32);
    assert_eq!(delivery_queue_minimum(1).get(), 32);
    assert_eq!(delivery_queue_minimum(usize::MAX).get(), usize::MAX);
    // A configured size below the floor is refused even for one channel
    // sampled once per publish.
    assert_eq!(
        problem(&device_with("delivery_queue_size = 31")),
        Problem::DeliveryQueueTooSmall {
            size: 31,
            per_publish: 1,
            minimum: 32
        }
    );
    // A device without channels still gets a queue.
    let empty = device_with("")
        .split("[[opcua.device.channel]]")
        .next()
        .unwrap()
        .to_owned();
    assert_eq!(
        load(&empty).unwrap().devices[0]
            .initial_delivery_queue_size()
            .get(),
        32
    );
}

#[test]
fn values_per_publish_counts_revised_rates_too() {
    let second = Duration::from_secs(1);
    let ms = Duration::from_millis;
    // As revised by a server: 100 ms with queue 10, 250 ms with queue 2.
    assert_eq!(
        values_per_publish(second, [(ms(100), 10), (ms(250), 2)]),
        12
    );
    // An interval of 0 (the server's fastest) is capped by the queue size.
    assert_eq!(values_per_publish(second, [(Duration::ZERO, 5)]), 5);
    // A queue size of 0 counts as 1; no items still count 1.
    assert_eq!(values_per_publish(second, [(ms(100), 0)]), 1);
    assert_eq!(values_per_publish(second, []), 1);
}

#[test]
fn reconnect_jitter_is_a_percentage() {
    let text = device_with("reconnect = { jitter_percent = 0 }");
    assert_eq!(
        load(&text).unwrap().devices[0].reconnect.jitter,
        Jitter::NONE
    );
    assert_eq!(
        problem(&device_with("reconnect = { jitter_percent = 101 }")),
        Problem::JitterAbove100 { percent: 101 }
    );
}

#[test]
fn timeouts_are_configurable_per_device() {
    let text = device_with("timeouts = { connect_ms = 5000, session_ms = 15000, close_ms = 2000 }");
    let timeouts = load(&text).unwrap().devices[0].timeouts;
    assert_eq!(timeouts.connect, Duration::from_secs(5));
    assert_eq!(timeouts.session, Duration::from_secs(15));
    assert_eq!(timeouts.close, Duration::from_secs(2));
    // A dead session within 15 s by default (ADR 0013), keep-alive every
    // third of it.
    assert_eq!(timeouts.dead_session, Duration::from_secs(15));
    assert_eq!(timeouts.keep_alive_interval(), Duration::from_secs(5));
    let text = device_with("timeouts = { dead_session_ms = 6000 }");
    let timeouts = load(&text).unwrap().devices[0].timeouts;
    assert_eq!(timeouts.dead_session, Duration::from_secs(6));
    assert_eq!(timeouts.keep_alive_interval(), Duration::from_secs(2));
    // Unknown fields are refused here too.
    assert!(parse(&device_with("timeouts = { read_ms = 1 }")).is_err());
}

#[test]
fn a_dead_session_bound_below_one_second_is_refused() {
    for ms in [0, MIN_DEAD_SESSION_MS - 1] {
        assert_eq!(
            problem(&device_with(&format!(
                "timeouts = {{ dead_session_ms = {ms} }}"
            ))),
            Problem::DeadSessionTooShort { ms }
        );
    }
    let text = device_with(&format!(
        "timeouts = {{ dead_session_ms = {MIN_DEAD_SESSION_MS} }}"
    ));
    assert!(load(&text).is_ok());
}

#[test]
fn the_subscription_lifetime_is_counted_in_publishing_intervals() {
    let count =
        |extra: &str| load(&device_with(extra)).unwrap().devices[0].subscription_lifetime_count;
    assert_eq!(
        count("publishing_interval_ms = 250\nsubscription_lifetime_s = 60"),
        240
    );
    // Rounded up: 100 s at 3 s per publish is 33.3 intervals.
    assert_eq!(
        count("publishing_interval_ms = 3000\nsubscription_lifetime_s = 100"),
        34
    );
    // Never below three keep-alive periods.
    assert_eq!(MIN_LIFETIME_COUNT, 3 * MAX_KEEP_ALIVE_COUNT);
    assert_eq!(
        count("publishing_interval_ms = 1000\nsubscription_lifetime_s = 5"),
        MIN_LIFETIME_COUNT
    );
    assert_eq!(
        count("publishing_interval_ms = 10000\nsubscription_lifetime_s = 60"),
        MIN_LIFETIME_COUNT
    );
}

#[test]
fn a_subscription_lifetime_beyond_what_opc_ua_can_count_is_refused() {
    assert_eq!(
        problem(&device_with(
            "publishing_interval_ms = 1\nsubscription_lifetime_s = 4294968"
        )),
        Problem::SubscriptionLifetimeTooLong { seconds: 4_294_968 }
    );
    let text = device_with("publishing_interval_ms = 1\nsubscription_lifetime_s = 4294967");
    assert_eq!(
        load(&text).unwrap().devices[0].subscription_lifetime_count,
        4_294_967_000
    );
}

#[test]
fn zero_intervals_counts_and_limits_are_refused() {
    for (extra, field) in [
        ("publishing_interval_ms = 0", "publishing_interval_ms"),
        ("subscription_lifetime_s = 0", "subscription_lifetime_s"),
        ("reconnect = { initial_ms = 0 }", "reconnect.initial_ms"),
        ("gap_heartbeat_s = 0", "gap_heartbeat_s"),
        ("timeouts = { connect_ms = 0 }", "timeouts.connect_ms"),
        ("timeouts = { session_ms = 0 }", "timeouts.session_ms"),
        ("timeouts = { close_ms = 0 }", "timeouts.close_ms"),
        ("browse = { max_depth = 0 }", "browse.max_depth"),
        ("browse = { max_nodes = 0 }", "browse.max_nodes"),
    ] {
        assert_eq!(
            problem(&device_with(extra)),
            Problem::Zero { field },
            "{extra}"
        );
    }
    let text = format!("{}queue_size = 0\n", device_with(""));
    assert_eq!(
        problem(&text),
        Problem::Zero {
            field: "queue_size"
        }
    );
}

#[test]
fn a_sampling_interval_of_zero_asks_for_every_change() {
    let text = format!("{}sampling_interval_ms = 0\n", device_with(""));
    let device = &load(&text).unwrap().devices[0];
    assert_eq!(device.channels[0].sampling_interval, Duration::ZERO);
    // Sized as the server's fastest: at most the queue per publish.
    assert!(device.values_per_publish() >= 1);
}

#[test]
fn reconnect_backoff_cannot_shrink() {
    assert_eq!(
        problem(&device_with(
            "reconnect = { initial_ms = 5000, max_ms = 1000 }"
        )),
        Problem::ReconnectMaxBelowInitial
    );
}

#[test]
fn unknown_encodings_are_refused_with_the_known_ones_listed() {
    let text = device_with("").replace("\"f64be\"", "\"float\"");
    let err = load(&text).unwrap_err();
    assert_eq!(
        err.problem,
        Problem::UnknownEncoding {
            encoding: "float".into()
        }
    );
    assert!(err.to_string().contains("f64be, i32be"), "{err}");
}

#[test]
fn malformed_endpoints_are_refused() {
    for endpoint in [
        "",
        "plc-1:4840",
        "http://plc-1:4840",
        "opc.tcp://",
        "opc.tcp://:4840",
        "opc.tcp://plc-1:0",
        "opc.tcp://plc-1:70000",
        "opc.tcp://plc-1:port",
        "opc.tcp://plc 1:4840",
    ] {
        let err = OpcUaDevice::builder("plc-1", endpoint).build().unwrap_err();
        assert_eq!(
            err.problem,
            Problem::InvalidEndpoint {
                endpoint: endpoint.into()
            }
        );
    }
}

#[test]
fn device_ids_must_be_present_and_unique() {
    let text = device_with("").replace("\"plc-1\"", "\"\"");
    assert_eq!(problem(&text), Problem::EmptyDeviceId);
    let twice = format!("{}{}", device_with(""), device_with(""));
    assert_eq!(problem(&twice), Problem::DuplicateDevice);
}

#[test]
fn two_spellings_of_one_node_are_one_channel_too_many() {
    let text = format!(
        "{}\n[[opcua.device.channel]]\nnode = \"nsu=http://opcfoundation.org/UA/;i=2258\"\nencoding = \"bytes\"\n\n[[opcua.device.channel]]\nnode = \"i=2258\"\nencoding = \"bytes\"\n",
        device_with("")
    );
    let err = load(&text).unwrap_err();
    assert_eq!(err.channel.as_deref(), Some("i=2258"));
    assert_eq!(
        err.problem,
        Problem::DuplicateChannel {
            node: "i=2258".into()
        }
    );
}

#[test]
fn errors_name_the_device_and_channel() {
    let text = device_with("").replace("\"f64be\"", "\"float\"");
    let message = load(&text).unwrap_err().to_string();
    assert!(
        message.starts_with(
            r#"OPC UA device "plc-1", channel "nsu=urn:plc-1:model;s=Tank1.Level": unknown encoding"#
        ),
        "{message}"
    );
    let message = problem_message(&device_with("publishing_interval_ms = 0"));
    assert_eq!(
        message,
        r#"OPC UA device "plc-1": `publishing_interval_ms` must be greater than zero"#
    );
}

fn problem_message(text: &str) -> String {
    load(text).unwrap_err().to_string()
}

// --- Builder ---

#[test]
fn the_builder_applies_the_same_rules() {
    let device = OpcUaDevice::builder("plc-1", "opc.tcp://plc-1:4840")
        .secured(true, Policy::Aes256Sha256RsaPss, "/pki")
        .user("kyubi-ro", "/run/secrets/plc-1")
        .publishing_interval(Duration::from_millis(250))
        .reconnect(Duration::from_millis(100), Duration::from_secs(5))
        .gap_heartbeat_secs(30)
        .channel("nsu=urn:plc-1;s=Level", PayloadEncoding::F32Be)
        .build()
        .unwrap();
    assert!(matches!(device.security, Security::SignAndEncrypt { .. }));
    assert_eq!(
        device.channels[0].sampling_interval,
        Duration::from_millis(250)
    );

    let err = OpcUaDevice::builder("plc-1", "opc.tcp://plc-1:4840")
        .reconnect(Duration::from_secs(5), Duration::from_secs(1))
        .build()
        .unwrap_err();
    assert_eq!(err.problem, Problem::ReconnectMaxBelowInitial);
    let err = OpcUaDevice::builder("plc-1", "opc.tcp://plc-1:4840")
        .channel("ns=2;s=Level", PayloadEncoding::F32Be)
        .build()
        .unwrap_err();
    assert_eq!(err.channel.as_deref(), Some("ns=2;s=Level"));
}

// --- Startup warnings ---

#[cfg(unix)]
#[test]
fn a_password_file_open_to_group_or_others_is_warned_about() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("password");
    std::fs::write(&file, "secret").unwrap();
    let config = |file: &std::path::Path| OpcUaConfig {
        devices: vec![
            OpcUaDevice::builder("plc-1", "opc.tcp://plc-1:4840")
                .secured(true, Policy::Aes256Sha256RsaPss, "/pki")
                .user("kyubi-ro", file)
                .build()
                .unwrap(),
        ],
    };
    for mode in [0o600, 0o400, 0o700] {
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(config(&file).startup_warnings(), [], "{mode:o}");
    }
    for mode in [0o640, 0o604, 0o644, 0o660, 0o610] {
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        let warnings = config(&file).startup_warnings();
        assert_eq!(
            warnings,
            [ConfigWarning::PasswordFileTooOpen {
                device: "plc-1".into(),
                path: file.clone(),
                mode,
            }],
            "{mode:o}"
        );
    }
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    let message = config(&file).startup_warnings()[0].to_string();
    assert!(message.contains("has mode 644"), "{message}");
    assert!(message.contains("chmod 600"), "{message}");
}

#[test]
fn a_client_certificate_expiring_within_30_days_is_warned_about() {
    let pki = tempfile::tempdir().unwrap();
    let device = OpcUaDevice::builder("plc-1", "opc.tcp://plc-1:4840")
        .secured_strongest(true, pki.path())
        .build()
        .unwrap();
    let config = OpcUaConfig {
        devices: vec![device.clone()],
    };
    // No certificate yet: nothing to warn about; connecting reports it.
    assert_eq!(config.startup_warnings(), []);

    let edge = EdgeId::new("edge-1").unwrap();
    let cert = create_client_certificate(&device, &edge, 60, false).unwrap();
    assert_eq!(config.startup_warnings(), [], "60 days left");
    let day = 24 * 60 * 60 * 1000;
    // 31 days before it expires: no warning; 29 days before: a warning.
    let at = |days_before: i64| TimestampMs::new(cert.not_after.get() - days_before * day);
    assert_eq!(config.startup_warnings_at(at(31)), []);
    let warnings = config.startup_warnings_at(at(29));
    assert_eq!(
        warnings,
        [ConfigWarning::ClientCertificateExpiresSoon {
            device: "plc-1".into(),
            path: cert.cert.clone(),
            days_left: 29,
        }]
    );
    let message = warnings[0].to_string();
    assert!(message.contains("expires in 29 days"), "{message}");
    assert!(
        message.contains("cert create --device plc-1 --replace"),
        "{message}"
    );
    // A non-default horizon reaches the startup warning consumer without changing
    // the certificate or the default configuration's captured policy.
    let mut shorter = config.clone();
    shorter.devices[0].read_limits.certificate_warning_days = std::num::NonZeroU32::new(7).unwrap();
    assert_eq!(shorter.startup_warnings_at(at(8)), []);
    assert!(matches!(
        shorter.startup_warnings_at(at(6)).as_slice(),
        [ConfigWarning::ClientCertificateExpiresSoon { days_left: 6, .. }]
    ));
    assert!(!config.startup_warnings_at(at(8)).is_empty());
    // After it expired.
    let expired = config.startup_warnings_at(TimestampMs::new(cert.not_after.get() + 2 * day));
    assert!(
        expired[0].to_string().contains("has expired"),
        "{}",
        expired[0]
    );
}

#[test]
fn a_missing_password_file_is_left_to_the_connect() {
    let config = OpcUaConfig {
        devices: vec![
            OpcUaDevice::builder("plc-1", "opc.tcp://plc-1:4840")
                .secured(false, Policy::Basic256Sha256, "/pki")
                .user("kyubi-ro", "/nonexistent/password")
                .build()
                .unwrap(),
        ],
    };
    assert_eq!(config.startup_warnings(), []);
}

#[test]
fn session_close_has_its_own_default_and_validated_range() {
    let cfg = load(&device_with("timeouts = { close_ms = 30000 }")).unwrap();
    assert_eq!(
        cfg.devices[0].timeouts.session_close,
        Duration::from_secs(5)
    );
    assert_eq!(cfg.devices[0].timeouts.close, Duration::from_secs(30));
    for ms in [100, 30000] {
        let cfg = load(&device_with(&format!(
            "timeouts = {{ session_close_ms = {ms} }}"
        )))
        .unwrap();
        assert_eq!(
            cfg.devices[0].timeouts.session_close,
            Duration::from_millis(ms)
        );
    }
    for ms in [0, 99, 30001, u64::MAX] {
        assert!(matches!(
            problem(&device_with(&format!(
                "timeouts = {{ session_close_ms = {ms} }}"
            ))),
            Problem::SessionCloseRange { .. }
        ));
    }
}
