#![allow(clippy::unwrap_used)]
//! Proposed levels for a site's naming pattern: from the Sparkplug B profile (data) and from
//! the shape of each position. EXAMPLE names only.
use kyubi_syntax::Settings;
use kyubi_syntax::pattern::{Named, read};
use kyubi_syntax::roles::{Profile, propose};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn profiles() -> Vec<Profile> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../syntax/profiles");
    Profile::load_all(&dir, Settings::shipped().pack_bytes).unwrap()
}

fn isa95_levels() -> Vec<String> {
    [
        "signal_sort",
        "equipment",
        "signal",
        "signal_property",
        "uom",
        "site",
        "area",
        "unit",
        "equipment_class",
    ]
    .map(str::to_owned)
    .to_vec()
}

fn names(list: &[&'static str]) -> Vec<Named<'static>> {
    list.iter()
        .map(|n| Named {
            name: n,
            unit: None,
        })
        .collect()
}

#[test]
fn sparkplug_names_read_by_slash_and_proposed_by_the_profile() {
    let settings = Settings::shipped();
    let list = names(&[
        "ExampleGroup/example-node/ExamplePump1/Speed",
        "ExampleGroup/example-node/ExamplePump1/Pressure",
        "ExampleGroup/example-node/ExamplePump2/Speed",
    ]);
    let reading = read(&list, &settings).unwrap();
    assert_eq!(reading.separator, "/");
    assert_eq!(reading.positions.len(), 4);
    let all = profiles();
    let sparkplug = all.iter().find(|p| p.name == "Sparkplug B").unwrap();
    assert!(sparkplug.applies("native-mqtt-in", &BTreeMap::new()));
    let plain: BTreeMap<String, String> = [("language".into(), "topic-value.json".into())].into();
    assert!(!sparkplug.applies("native-mqtt-in", &plain));
    let roles: Vec<String> = propose(&reading, &isa95_levels(), Some(sparkplug), &settings.roles)
        .into_iter()
        .map(|p| p.role)
        .collect();
    assert_eq!(roles, ["site", "area", "equipment", "signal"]);
}

#[test]
fn without_a_profile_the_shape_proposes_each_level_once() {
    let settings = Settings::shipped();
    let list = names(&[
        "A1-PUMPING-P101-SPEED",
        "A1-PUMPING-P102-SPEED",
        "A1-MIXING-M201-LOAD",
    ]);
    let reading = read(&list, &settings).unwrap();
    let proposed = propose(&reading, &isa95_levels(), None, &settings.roles);
    let roles: Vec<&str> = proposed.iter().map(|p| p.role.as_str()).collect();
    assert_eq!(roles, ["site", "area", "equipment", "signal"]);
    assert!(proposed.iter().all(|p| !p.why.is_empty()));
    // A schema without those levels: nothing proposed, never a level it does not have.
    let none = propose(&reading, &["machine".into()], None, &settings.roles);
    assert!(none.iter().all(|p| p.role.is_empty() && p.why.is_empty()));
}

#[test]
fn a_profile_without_its_package_or_shape_is_refused_or_ignored() {
    assert!(Profile::parse("name = \"x\"\nadapters = []\nseparator = \"/\"\n[[positions]]\nkind = \"a\"\nlevels = []\n").is_err());
    let settings = Settings::shipped();
    let reading = read(&names(&["G/N/D", "G/N/E"]), &settings).unwrap();
    let all = profiles();
    let sparkplug = all.iter().find(|p| p.name == "Sparkplug B").unwrap();
    // Three parts are not the profile's four: the shape decides instead.
    assert!(!sparkplug.fits(&reading));
}
