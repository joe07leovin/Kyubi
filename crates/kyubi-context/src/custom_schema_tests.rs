use super::*;
use kyubi_context_contract::context::{Level, Path as CtxPath, ResolvedContext};

fn row(device: &str, address: &str, levels: &[(&str, &str)], signal: &str) -> ChannelMapping {
    ChannelMapping {
        device: kyubi_core::DeviceId::new(device).unwrap(),
        address: kyubi_core::ChannelAddress::new(address).unwrap(),
        path: Some(ResolvedContext {
            path: CtxPath::levels(
                levels
                    .iter()
                    .map(|(id, segment)| Level {
                        id: (*id).into(),
                        segment: (*segment).into(),
                    })
                    .collect(),
            )
            .unwrap(),
            topic: String::new(),
            owner: None,
            name: Some(signal.into()),
            role: None,
            edition: None,
        }),
        display_name: None,
        uom: None,
        uom_ucum: Some("Hz".into()),
        range: None,
        measure: Some("frequency".into()),
    }
}

fn vsd() -> ChannelMapping {
    row(
        "plc-1",
        "D:100",
        &[
            ("site", "Site A"),
            ("area", "Pumping"),
            ("equipment", "VSD-1"),
        ],
        "Output Frequency",
    )
}

const LAKE: &str = "id = \"data-lake\"\ntitle = \"Data lake\"\ntemplate = \"plants.{site}.{area}.{equipment}.{signal}\"\ncase = \"snake\"\nmax_bytes = 128\n";

#[test]
fn one_signal_is_named_in_each_schema_from_the_model() {
    let lake = Schema::parse(LAKE).unwrap();
    assert_eq!(
        lake.name(&vsd()).unwrap(),
        "plants.site_a.pumping.vsd_1.output_frequency"
    );
    let isa = Schema::parse(
        &LAKE
            .replace("data-lake", "isa")
            .replace(
                "plants.{site}.{area}.{equipment}.{signal}",
                "{site}/{area}/{equipment}/{signal}",
            )
            .replace("snake", "as_is"),
    )
    .unwrap();
    assert_eq!(
        isa.name(&vsd()).unwrap(),
        "Site A/Pumping/VSD-1/Output Frequency"
    );
    let oee = Schema::parse(
        &LAKE
            .replace(
                "plants.{site}.{area}.{equipment}.{signal}",
                "{equipment}-{measure}-{unit}",
            )
            .replace("snake", "kebab"),
    )
    .unwrap();
    assert_eq!(oee.name(&vsd()).unwrap(), "vsd-1-frequency-hz");
}

#[test]
fn bad_schemas_are_refused_with_the_reason() {
    for (bad, why) in [
        (LAKE.replace("data-lake", "Data Lake"), "not a schema id"),
        (LAKE.replace("data-lake", "../x"), "not a schema id"),
        (LAKE.replace("{signal}", "{sig nal}"), "not a field name"),
        (LAKE.replace("{signal}", "{signal"), "unclosed"),
        (LAKE.replace("{signal}", "signal}"), "closing brace"),
        (
            LAKE.replace("plants.{site}.{area}.{equipment}.{signal}", "fixed"),
            "names no field",
        ),
        (
            LAKE.replace("max_bytes = 128", "max_bytes = 0"),
            "above zero",
        ),
        (LAKE.replace("snake", "shouting"), "unknown variant"),
        (LAKE.to_owned() + "extra = 1\n", "unknown field"),
    ] {
        let refused = Schema::parse(&bad).unwrap_err().to_string();
        assert!(refused.contains(why), "{bad}: {refused}");
    }
}

#[test]
fn a_signal_that_cannot_be_named_is_refused_with_its_reason() {
    let lake = Schema::parse(LAKE).unwrap();
    let no_area = row(
        "plc-1",
        "D:101",
        &[("site", "Site A"), ("equipment", "P-1")],
        "Speed",
    );
    assert!(
        lake.name(&no_area)
            .unwrap_err()
            .to_string()
            .contains("no area")
    );
    let wildcard = row(
        "plc-1",
        "D:102",
        &[("site", "Site A"), ("area", "Pump#"), ("equipment", "P-1")],
        "Speed",
    );
    assert!(
        lake.name(&wildcard)
            .unwrap_err()
            .to_string()
            .contains("cannot carry")
    );
    let short = Schema::parse(&LAKE.replace("128", "10")).unwrap();
    assert!(
        short
            .name(&vsd())
            .unwrap_err()
            .to_string()
            .contains("over 10 bytes")
    );
}

#[test]
fn names_map_both_ways_and_apply_only_what_changed() {
    let lake = Schema::parse(LAKE).unwrap();
    let other = row(
        "plc-1",
        "D:200",
        &[
            ("site", "Site A"),
            ("area", "Pumping"),
            ("equipment", "VSD-2"),
        ],
        "Output Frequency",
    );
    let mut names = Names::build(&lake, &[vsd(), other.clone()]).unwrap();
    let vsd1 = Signal::of(&vsd());
    assert_eq!(
        names.signal("plants.site_a.pumping.vsd_1.output_frequency"),
        Some(&vsd1)
    );
    assert_eq!(
        names.signal("plants.site_a.pumping.vsd_9.output_frequency"),
        None
    );
    // Rename a machine once in the model: its name follows, the other signal is untouched.
    let renamed = row(
        "plc-1",
        "D:100",
        &[
            ("site", "Site A"),
            ("area", "Pumping"),
            ("equipment", "Drive 1"),
        ],
        "Output Frequency",
    );
    names.apply(&lake, &[renamed], &[]).unwrap();
    assert_eq!(
        names.name(&vsd1),
        Some("plants.site_a.pumping.drive_1.output_frequency")
    );
    assert_eq!(
        names.signal("plants.site_a.pumping.vsd_1.output_frequency"),
        None
    );
    assert_eq!(names.len(), 2);
    // Two signals with one name: refused, both named, nothing changed.
    let clash = row(
        "plc-1",
        "D:300",
        &[
            ("site", "Site A"),
            ("area", "Pumping"),
            ("equipment", "VSD-2"),
        ],
        "output-frequency",
    );
    let before = names.clone();
    let refused = names.apply(&lake, &[clash], &[]).unwrap_err().to_string();
    assert!(
        refused.contains("plc-1/D:200") && refused.contains("plc-1/D:300"),
        "{refused}"
    );
    assert_eq!(names, before);
    names.apply(&lake, &[], &[Signal::of(&other)]).unwrap();
    assert_eq!(names.len(), 1);
}

#[test]
fn a_folder_of_schemas_is_read_bounded_and_ids_are_unique() {
    let dir = tempfile::tempdir().unwrap();
    assert!(
        read_dir(&dir.path().join("none"), 8, 4096)
            .unwrap()
            .is_empty()
    );
    std::fs::write(dir.path().join("data-lake.toml"), LAKE).unwrap();
    assert_eq!(read_dir(dir.path(), 8, 4096).unwrap().len(), 1);
    assert!(
        read_dir(dir.path(), 8, 10)
            .unwrap_err()
            .to_string()
            .contains("over 10 bytes")
    );
    std::fs::write(dir.path().join("b.toml"), LAKE).unwrap();
    assert!(
        read_dir(dir.path(), 8, 4096)
            .unwrap_err()
            .to_string()
            .contains("name it data-lake.toml")
    );
    assert!(
        read_dir(dir.path(), 1, 4096)
            .unwrap_err()
            .to_string()
            .contains("more than 1")
    );
}
