//! Custom schemas through the real engine's door ports: read, then put and remove a schema on
//! the view it was read from; a stale view, invalid text and a schema in use are refused and
//! nothing is written.
use super::*;

const LAKE: &str = "id = \"data-lake\"\ntitle = \"Data lake\"\ntemplate = \"plants.{site}.{signal}\"\ncase = \"snake\"\nmax_bytes = 128\n";

fn site(dir: &Path) -> PathBuf {
    let config = config_in(dir);
    std::fs::write(
        kyubi_collector::output_schemas::file(&config),
        "[limits]\nschemas = 4\ntext_bytes = 4096\npage_records = 64\n[outputs]\nuns = \"data-lake\"\n",
    )
    .unwrap();
    // The schema is a sealed record in the definitions log, never a file.
    let record = kyubi_core::Record::of(&kyubi_context::schema_record::SchemaDefinition {
        id: "data-lake".into(),
        version: 1,
        text: Some(LAKE.into()),
        by: "anna".into(),
        at_ms: 1,
    })
    .unwrap();
    kyubi_collector::definitions_log::Writing::definitions(&config)
        .seal(vec![record])
        .unwrap();
    config
}

fn view(ports: &Ports) -> api::SchemasView {
    match ports
        .look_now(api::LookQuery::Schemas {}, budget())
        .unwrap()
    {
        api::LookReply::Schemas(view) => view,
        other => panic!("{other:?}"),
    }
}

fn change(view: api::Digest, id: &str, change: api::SchemaChange) -> api::SchemaChangeRequest {
    api::SchemaChangeRequest {
        candidate: api::Artifact {
            id: api::Name::new(id).unwrap(),
            digest: view,
        },
        change,
    }
}

async fn apply(
    ports: &Ports,
    who: &api::Caller,
    c: api::SchemaChangeRequest,
) -> Result<api::Progress, api::Error> {
    let api::ReviewResult::Ready(review) = api::Schemas::review(ports, who, c).await? else {
        panic!("reviews are immediate");
    };
    let job = api::Schemas::apply(
        ports,
        who,
        api::Apply {
            digest: review.digest,
            approvals: vec![],
            signature: None,
        },
    )
    .await?;
    loop {
        match api::Jobs::progress(ports, who, &job).await {
            Ok(api::Progress::Queued) => tokio::time::sleep(Duration::from_millis(10)).await,
            other => return other,
        }
    }
}

#[test]
fn a_schema_is_read_added_and_removed_on_its_view() {
    let dir = TempDir::new().unwrap();
    let config = site(dir.path());
    let ports = ports(&config);
    let first = view(&ports);
    assert_eq!(first.items[0].id, "data-lake");
    assert_eq!(first.items[0].outputs, ["uns"]);
    let alice = person("alice");
    run(async {
        let oee = LAKE.replace("data-lake", "oee").replace("Data lake", "OEE");
        assert_eq!(
            apply(
                &ports,
                &alice,
                change(first.view, "oee", api::SchemaChange::Put { text: oee })
            )
            .await,
            Ok(api::Progress::Complete { result: None })
        );
        let second = view(&ports);
        assert_eq!(second.items.len(), 2);
        // The first view is stale now: refused, nothing written.
        let stale = change(first.view, "oee", api::SchemaChange::Remove {});
        assert_eq!(
            api::Schemas::review(&*ports, &alice, stale).await.err(),
            Some(api::Error::Conflict)
        );
        // In use by an output: refused. Not a schema, or another id in the text: refused.
        let in_use = change(second.view, "data-lake", api::SchemaChange::Remove {});
        assert_eq!(
            api::Schemas::review(&*ports, &alice, in_use).await.err(),
            Some(api::Error::Conflict)
        );
        for text in ["id = 1", LAKE, &LAKE.replace("{signal}", "{signal")] {
            let bad = change(
                second.view,
                "oee",
                api::SchemaChange::Put { text: text.into() },
            );
            assert_eq!(
                api::Schemas::review(&*ports, &alice, bad).await.err(),
                Some(api::Error::InvalidRequest),
                "{text}"
            );
        }
        assert_eq!(
            apply(
                &ports,
                &alice,
                change(second.view, "oee", api::SchemaChange::Remove {})
            )
            .await,
            Ok(api::Progress::Complete { result: None })
        );
    });
    assert_eq!(view(&ports).items.len(), 1);
    let names = ports
        .look_now(
            api::LookQuery::SignalNames {
                signal: api::SignalRef {
                    source: "plc".into(),
                    address: "D:1".into(),
                },
            },
            budget(),
        )
        .unwrap();
    let api::LookReply::SignalNames(names) = names else {
        panic!()
    };
    assert_eq!(names.names[0].schema, "data-lake");
    assert_eq!(
        names.names[0].name, None,
        "an unconfirmed signal has no name"
    );
}
