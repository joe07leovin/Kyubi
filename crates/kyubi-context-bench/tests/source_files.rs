//! Only counts are public for every generated role.
#![allow(clippy::unwrap_used)]
#[test]
fn files_add_observations_without_answer_leakage() {
    let temp = tempfile::tempdir().unwrap();
    let counts =
        kyubi_context_bench::files_baseline(&kyubi_context_bench::default_root(), temp.path())
            .unwrap();
    assert!(!counts.is_empty());
    for modes in counts.values() {
        assert!(modes["files"].right > modes["addresses"].right);
        let cells = |mode: &str| {
            let c = &modes[mode];
            c.right + c.wrong + c.unsure
        };
        assert_eq!(cells("files"), cells("addresses"));
    }
    fn inspect(dir: &std::path::Path) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                inspect(&path);
            } else if path.file_name().unwrap() == "tags.csv" {
                let mut reader = csv::Reader::from_path(&path).unwrap();
                for row in reader.deserialize::<kyubi_context_bench::Tag>() {
                    let tag = row.unwrap();
                    assert_eq!(tag.name, tag.id);
                    assert_eq!(tag.path, "[]");
                    assert!(tag.unit.is_empty());
                }
            }
        }
    }
    inspect(temp.path());
    let json = serde_json::to_string(&counts).unwrap();
    assert!(!json.contains("concept"));
    assert!(!json.contains("token"));
}
