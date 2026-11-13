#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;

const ALL: &[Field] = &[
    Field::Log,
    Field::Sequence,
    Field::Key,
    Field::Kind,
    Field::Evidence,
    Field::SourceTime,
    Field::ObservedTime,
];
fn no_comma(name: &str) -> Result<(), String> {
    if name.contains(',') {
        Err("a comma is not allowed".into())
    } else {
        Ok(())
    }
}
const RULES: Rules = Rules {
    allowed: ALL,
    required: &[Field::Sequence, Field::Evidence],
    name: no_comma,
};
const RENAMED: &str = r#"
[[output]]
name = "position"
field = "sequence"
[[output]]
name = "sealed"
field = "evidence"
[[output]]
name = "device time"
field = "source_time"
"#;

#[test]
fn a_layout_keeps_its_names_and_order() {
    let layout = Layout::parse(RENAMED, &RULES).unwrap();
    let names: Vec<_> = layout.outputs().iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["position", "sealed", "device time"]);
    assert_eq!(layout.name(Field::Evidence), Some("sealed"));
    assert_eq!(layout.position(Field::SourceTime), Some(2));
    assert_eq!(layout.name(Field::Log), None);
}

#[test]
fn refusals_name_their_cause() {
    let refused = |text: &str| Layout::parse(text, &RULES).unwrap_err();
    let twice = "[[output]]\nname = \"a\"\nfield = \"sequence\"\n[[output]]\nname = \"a\"\nfield = \"evidence\"\n";
    assert!(refused(twice).contains("used twice"), "{}", refused(twice));
    let field_twice = "[[output]]\nname = \"a\"\nfield = \"sequence\"\n[[output]]\nname = \"b\"\nfield = \"sequence\"\n[[output]]\nname = \"c\"\nfield = \"evidence\"\n";
    assert!(refused(field_twice).contains("named twice"));
    let unknown = "[[output]]\nname = \"a\"\nfield = \"temperature\"\n";
    assert!(
        refused(unknown).contains("unknown variant"),
        "{}",
        refused(unknown)
    );
    let extra = "[[output]]\nname = \"a\"\nfield = \"sequence\"\ntype = \"int\"\n";
    assert!(
        refused(extra).contains("unknown field"),
        "{}",
        refused(extra)
    );
    let drops = "[[output]]\nname = \"a\"\nfield = \"sequence\"\n";
    assert!(refused(drops).contains("drops field evidence"));
    let comma = "[[output]]\nname = \"a,b\"\nfield = \"sequence\"\n";
    assert!(refused(comma).contains("comma"));
    let empty = "[[output]]\nname = \"\"\nfield = \"sequence\"\n";
    assert!(refused(empty).contains("1 to 128 bytes"));
    let narrow = Rules {
        allowed: &[Field::Sequence],
        required: &[],
        name: no_comma,
    };
    assert!(
        Layout::parse(RENAMED, &narrow)
            .unwrap_err()
            .contains("cannot be written")
    );
}

#[test]
fn a_site_document_replaces_the_shipped_layout() {
    let shipped = "[[output]]\nname = \"seq\"\nfield = \"sequence\"\n[[output]]\nname = \"evidence\"\nfield = \"evidence\"\n";
    // Inside the child the package data holds a replacement and a site's own document.
    if !crate::testing::with_documents(
        "tests::a_site_document_replaces_the_shipped_layout",
        &[("layout.toml", RENAMED), ("site.toml", RENAMED)],
    ) {
        // Without package data the shipped layout is the compiled default.
        for key in ["", SHIPPED] {
            assert_eq!(
                Layout::load(key, shipped, &RULES)
                    .unwrap()
                    .name(Field::Sequence),
                Some("seq")
            );
        }
        assert!(
            Layout::load("site.toml", shipped, &RULES)
                .unwrap_err()
                .contains("not in this package's reviewed data")
        );
        assert!(
            Layout::load("", "[[output]]\n", &RULES)
                .unwrap_err()
                .starts_with("Layout layout.toml: ")
        );
        return;
    }
    for key in ["", SHIPPED, "site.toml"] {
        let site = Layout::load(key, shipped, &RULES).unwrap();
        assert_eq!(site.name(Field::Sequence), Some("position"));
    }
    for path in [
        "/etc/layout.toml",
        "..\\layout.toml",
        "C:layout.toml",
        ".hidden",
    ] {
        assert!(
            Layout::load(path, shipped, &RULES)
                .unwrap_err()
                .contains("never a path"),
            "{path}"
        );
    }
}

mod keys {
    use super::*;
    use kyubi_core::{
        Chain,
        testing::{sample_log, sealed_chain, strategies},
    };
    use proptest::prelude::*;

    #[test]
    fn a_log_wide_record_is_keyed_by_its_log() {
        let log = sample_log();
        for envelope in sealed_chain(&log, 3) {
            assert_eq!(key(&log, &envelope), log.to_string());
            assert_eq!(times(&envelope), (None, None));
        }
    }

    proptest! {
        #[test]
        fn a_reading_is_keyed_by_its_channel(reading in strategies::reading()) {
            let log = sample_log();
            let expected = (reading.channel.id().to_string(), reading.t_origin, reading.t_wall);
            let envelope = Chain::new(log.clone()).append(Record::RawPayload(reading)).unwrap();
            prop_assert_eq!(key(&log, &envelope), expected.0);
            prop_assert_eq!(times(&envelope), (expected.1, Some(expected.2)));
            prop_assert_eq!(time(Field::ObservedTime, &envelope), Some(expected.2.get()));
            prop_assert_eq!(kind(&envelope), "RawPayload");
        }

        #[test]
        fn a_gap_is_keyed_by_its_channel(gap in strategies::data_gap()) {
            let log = sample_log();
            let expected = (gap.channel.to_string(), gap.detected_at);
            let envelope = Chain::new(log.clone()).append(Record::DataGap(gap)).unwrap();
            prop_assert_eq!(key(&log, &envelope), expected.0);
            prop_assert_eq!(times(&envelope), (Some(expected.1), Some(expected.1)));
        }
    }
}
