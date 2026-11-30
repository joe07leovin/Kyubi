//! "Describe yourself" for both MQTT formats (hole 49): a broker keeps no schema, so a field
//! is the publisher's own (unchecked). JSON answers what its format writes (hole 60): a field the
//! format does not write is never claimed; Sparkplug does not take the lines, so a rename it
//! ignores is never claimed.
#![allow(clippy::unwrap_used)]
use kyubi_adapter_contract::adapter_sink::{DescribedSource, MappedLine};
use kyubi_mqtt::package::{Format, Package, manifest, policy};
use kyubi_sink_process::server::Backend;

fn package(format: Format) -> Package<kyubi_mqtt::MqttKokonoeTransport> {
    Package::new(format, policy().unwrap(), std::path::PathBuf::new(), None)
}

fn line(part: &str, field: &str) -> MappedLine {
    MappedLine {
        part: part.into(),
        field: field.into(),
        layout_column: false,
    }
}

#[tokio::test]
async fn sparkplug_answers_only_what_its_metrics_carry_and_json_what_its_format_writes() {
    let hash = "0".repeat(64);
    for format in [Format::Sparkplug, Format::Json] {
        let sparkplug = matches!(format, Format::Sparkplug);
        let mut p = package(format);
        let written = if sparkplug {
            line("value", "metric.value")
        } else {
            line("value", "readable.value")
        };
        kyubi_sink_process::conformance::describe_claims_only_what_is_written(
            &manifest(format, "kyubi-mqtt".into(), hash.clone(), 1).unwrap(),
            &mut p,
            written.clone(),
            vec![written.field.split_once('.').unwrap().0.to_owned()],
        )
        .await;
        // A Sparkplug map renaming the value's metric field is not honoured: never claimed.
        if sparkplug {
            p.lines(vec![
                line("value", "metric.measured"),
                line("time", "metric.timestamp"),
            ]);
            let got = p.describe(vec!["metric".into()]).await.unwrap();
            let names: Vec<&str> = got.iter().map(|f| f.name.as_str()).collect();
            assert_eq!(names, ["metric.timestamp"]);
            assert!(got.iter().all(|f| f.source == DescribedSource::SelfMade));
        } else {
            // A rename the format does not write is never claimed; the format's own field is.
            p.lines(vec![
                line("value", "readable.measured"),
                line("time", "readable.time"),
            ]);
            let got = p.describe(vec!["readable".into()]).await.unwrap();
            let names: Vec<&str> = got.iter().map(|f| f.name.as_str()).collect();
            assert_eq!(names, ["readable.time"]);
            assert!(got.iter().all(|f| f.source == DescribedSource::SelfMade));
        }
    }
}

/// The set-up's schema preview writes its sample in the format the live-values output writes by
/// default (config/schema-preview.toml names it as data): the two never drift apart.
#[test]
fn the_schema_preview_writes_the_json_outputs_default_format() {
    let preview: toml::Table =
        toml::from_str(include_str!("../../../config/schema-preview.toml")).unwrap();
    assert_eq!(
        preview["format"].as_str().unwrap(),
        kyubi_mqtt::package::json_writer(None)
            .unwrap()
            .profile()
            .cite()
    );
}
