//! Adapter declaration defaults, validation and discovery consumer options.
#![allow(clippy::unwrap_used)] // Disposable, valid-by-construction test fixtures.
use kyubi_connectors::opcua::{OpcUaDevice, SetupBrowse};

#[test]
fn declared_defaults_and_explicit_options_reach_the_device() {
    let defaults = SetupBrowse::from_settings(&Default::default()).unwrap();
    let declaration: toml::Value =
        toml::from_str(kyubi_connectors::opcua::SETUP_DECLARATION).unwrap();
    let fields = declaration["adapter"]["fields"].as_array().unwrap();
    for (key, actual) in [
        ("browse_root", defaults.root),
        ("browse_max_depth", defaults.max_depth.to_string()),
        ("browse_max_nodes", defaults.max_nodes.to_string()),
    ] {
        assert_eq!(
            fields
                .iter()
                .find(|field| field["id"].as_str() == Some(key))
                .unwrap()["default"]
                .as_str(),
            Some(actual.as_str())
        );
    }
    let settings = [
        ("browse_root".into(), "i=84".into()),
        ("browse_max_depth".into(), "3".into()),
        ("browse_max_nodes".into(), "17".into()),
    ]
    .into();
    let browse = SetupBrowse::from_settings(&settings).unwrap();
    let roundtrip: SetupBrowse = toml::from_str(&toml::to_string(&browse).unwrap()).unwrap();
    let device = roundtrip
        .apply(OpcUaDevice::builder("fixture", "opc.tcp://localhost:4840"))
        .build()
        .unwrap();
    assert_eq!(device.browse.root.to_string(), "i=84");
    assert_eq!(device.browse.max_depth.get(), 3);
    assert_eq!(device.browse.max_nodes.get(), 17);
}

#[test]
fn invalid_or_unknown_options_fail_without_echoing_values() {
    for (key, value) in [
        ("browse_max_depth", "0"),
        ("browse_max_nodes", "4294967296"),
        ("browse_root", "private-marker-invalid-address"),
        ("password", "private-marker"),
    ] {
        let error = SetupBrowse::from_settings(&[(key.into(), value.into())].into()).unwrap_err();
        assert!(!error.contains("private-marker"));
    }
}
