//! Verify that a pack sees the selected resolver's output.
#![allow(clippy::unwrap_used)]
use std::{fs, path::Path};

#[test]
fn changing_the_publication_template_changes_only_the_generated_address() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let schema = dir.join("schema");
    let state = dir.join("state");
    let pack = dir.join("probe");
    for folder in [&schema, &state, &pack] {
        fs::create_dir(folder).unwrap();
    }
    let source = root.join("context/schema");
    fs::copy(source.join("common.toml"), schema.join("common.toml")).unwrap();
    let definition = fs::read_to_string(source.join("isa88.toml")).unwrap();
    fs::write(state.join("mapping.csv"), "device,address,unit,equipment,signal,status,tag_name\nfixture,level,proof,tank,level,confirmed,level\n").unwrap();
    let policy = fs::read_to_string(root.join("config/source-process-defaults.toml")).unwrap();
    let config = dir.join("channels.toml");
    fs::write(&config, format!(
        "[edge]\nid='site'\nstate_dir={state:?}\n[context]\npacks=['isa88']\ndirectory={schema:?}\n[[source]]\nid='fixture'\nadapter='fixture'\nversion='1.0.0'\ndigest='{}'\nenabled=true\n[source.settings]\nadapter='fixture'\nvalues={{}}\n[source.policy]\n{}\n[[source.channels]]\nprotocol={{namespace='fixture'}}\naddress='level'\nencoding='f64be'\nsettings={{}}\n",
        "ab".repeat(32), policy.replace("[recovery]", "[source.policy.recovery]")
    )).unwrap();
    fs::write(pack.join("pack.toml"), "name='probe'\nversion='1'\nlicence='Apache-2.0'\ndescription='address projection'\n[views]\nsignals=1\n[[file]]\ntemplate='probe.json'\nout='addresses.json'\n").unwrap();
    fs::write(pack.join("probe.json"), "[{{#each signals as s}}[{{s.name}},{{s.publication_path}}]{{#if s_more}},{{/if}}{{/each}}]").unwrap();
    let original = "{unit}/{equipment}/{signal}";
    for (index, (template, expected)) in [
        (original, "proof/tank/level"),
        ("{equipment}/{unit}/{signal}", "tank/proof/level"),
    ]
    .iter()
    .enumerate()
    {
        fs::write(
            schema.join("isa88.toml"),
            definition.replace(original, template),
        )
        .unwrap();
        let output = dir.join(index.to_string());
        kyubi_role_generate::write_set(
            &config,
            &root.join("generate"),
            pack.to_str().unwrap(),
            &output,
        )
        .unwrap();
        let content: serde_json::Value =
            serde_json::from_slice(&fs::read(output.join("addresses.json")).unwrap()).unwrap();
        assert_eq!(content, serde_json::json!([["proof/tank/level", expected]]));
    }
}
