#![expect(
    clippy::unwrap_used,
    reason = "Fixture construction deliberately panics on invalid test data"
)]
//! The business presentation travels as a section of the adapter declaration: stored by the
//! contract as data, decoded and checked only by the business type that registers it.
use kyubi_adapter_contract::{
    adapter::{AdapterManifest, ManifestError},
    configuration::PackagesPolicy,
};
use kyubi_business::business_presentation::Declaration;
use kyubi_core::DeclarationSection;

fn manifest() -> AdapterManifest {
    template_business::manifest("template-business".into(), "ab".repeat(32), 1).unwrap()
}

#[test]
fn business_section_reads_back_after_a_toml_round_trip() {
    let manifest = manifest();
    let section = manifest.section::<Declaration>().unwrap().unwrap();
    assert!(!section.resources.is_empty());
    assert!(manifest.sections.contains_key(Declaration::NAME));
    let text = toml::to_string(&manifest).unwrap();
    let back: AdapterManifest = toml::from_str(&text).unwrap();
    back.validate(PackagesPolicy::default()).unwrap();
    assert_eq!(back.section::<Declaration>().unwrap(), Some(section));
}

#[test]
fn a_section_the_business_type_refuses_is_refused_when_read() {
    let mut manifest = manifest();
    let resources = manifest.sections.get_mut(Declaration::NAME).unwrap()["resources"]
        .as_object_mut()
        .unwrap();
    let (_, resource) = resources.iter_mut().next().unwrap();
    resource["identifier"] = serde_json::json!("not a pointer");
    assert!(matches!(
        manifest.section::<Declaration>(),
        Err(ManifestError::Section { name, .. }) if name == Declaration::NAME
    ));
    // A display order naming a field the resource does not have is refused before storing.
    let mut broken = Declaration::default();
    broken.resources.insert(
        "equipment".into(),
        kyubi_business::business_presentation::Resource {
            label: "Assets".into(),
            identifier: None,
            status: None,
            fields: Default::default(),
            order: vec!["missing".into()],
        },
    );
    assert!(manifest.set_section(&broken).is_err());
}

#[test]
fn a_section_that_is_not_a_named_table_is_refused_at_validation() {
    for (name, value) in [
        ("odd", serde_json::json!(7)),
        (" ", serde_json::json!({})),
        ("a\u{7}", serde_json::json!({})),
    ] {
        let mut manifest = manifest();
        manifest.sections.insert(name.into(), value);
        assert!(matches!(
            manifest.validate(PackagesPolicy::default()),
            Err(ManifestError::Section { .. })
        ));
    }
}
