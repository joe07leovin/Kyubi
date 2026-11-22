#![allow(clippy::unwrap_used)]
use super::*;

fn shipped() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../context/schema")
}

const LIMIT: NonZeroUsize = NonZeroUsize::new(1 << 20).unwrap();

fn offered() -> Vec<SchemaChoice> {
    choices(&shipped(), &[], &BTreeMap::new(), LIMIT, 50).unwrap()
}

#[test]
fn every_pack_is_offered_with_its_own_card_and_the_recommended_one_first() {
    let all = offered();
    assert!(all.len() >= 4, "{all:?}");
    assert!(all[0].recommended, "the recommended pack leads");
    assert_eq!(all.iter().filter(|c| c.recommended).count(), 1);
    for c in &all {
        assert!(
            !c.title.is_empty() && !c.line.is_empty() && !c.icon.is_empty(),
            "{} has no card",
            c.id
        );
        assert!(
            !c.machine_types.is_empty(),
            "{} starts with no machine type",
            c.id
        );
    }
}

/// The example name is the pack's own template filled from the pack's own card example.
#[test]
fn the_example_reads_in_the_chosen_schema() {
    let all = offered();
    let isa95 = all.iter().find(|c| c.id == "isa95").unwrap();
    assert_eq!(isa95.example, "Group/Site A/Pumping/Line 1/P-101/speed");
    let isa88 = all.iter().find(|c| c.id == "isa88").unwrap();
    assert_eq!(isa88.example, "Reactor 1/Agitator/speed");
}
