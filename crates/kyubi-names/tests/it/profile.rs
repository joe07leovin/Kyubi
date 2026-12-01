//! A different XML family is a profile, without engine or parser edits.
#![allow(clippy::unwrap_used)]
#[test]
fn profile_owns_names_scope_fields_and_version() {
    let limits: kyubi_names::Limits = toml::from_str(include_str!(
        "../../../../connectors/template-names/policy.toml"
    ))
    .unwrap();
    let declaration = r#"
references = ["https://example.test/public-layout/v1"]
root = "catalogue"
namespace = "urn:fixture"
entry = "point"
parents = ["points"]
origin_elements = ["block"]
origin_attribute = "id"
name_attribute = "label"
address_attribute = "address"
scoped_address = "{origin}::{address}"
excluded = ["opaque"]
missing_address_reason = "Unassigned address; retained raw"
[root_attributes]
version = "one"
[comment]
path = ["description"]
[data_type]
attribute = "type"
[unit]
path = ["unit"]
[unit.attributes]
operand = ""
"#;
    let xml = r#"<catalogue xmlns="urn:fixture" version="one"><block id="Main"><points><point address="A" label="Label" type="Number"><description>Source <b>comment</b></description><unit operand="member">other</unit><unit operand="">bar</unit></point></points><opaque><points><point address="hidden" label="Hidden"/></points></opaque></block></catalogue>"#;
    let extract = |text: &str| {
        kyubi_names::profile::extract(text, toml::from_str(declaration).unwrap(), limits)
    };
    let out = extract(xml).unwrap();
    assert_eq!(out.points.len(), 1);
    assert_eq!(out.points[0].channel.address, "Main::A");
    let names = out.points[0].hints.names.as_ref().unwrap();
    assert_eq!(names.comment.as_deref(), Some("Source comment"));
    assert_eq!(names.unit.as_deref(), Some("bar"));
    assert_eq!(names.data_type.as_deref(), Some("Number"));
    assert_eq!(names.sort, None);
    assert!(extract(&xml.replace("version=\"one\"", "version=\"two\"")).is_err());
    let renamed_profile = declaration.replace("label", "caption");
    let out = kyubi_names::profile::extract(
        &xml.replace("label=", "caption="),
        toml::from_str(&renamed_profile).unwrap(),
        limits,
    )
    .unwrap();
    assert_eq!(out.points[0].name, "Label");
}
