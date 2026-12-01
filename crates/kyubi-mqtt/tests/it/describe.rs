//! "Describe yourself" for both MQTT formats (hole 49): a broker keeps no schema, so a field
//! is the publisher's own (unchecked). JSON writes from the contract's lines, so a rename is its
//! own; Sparkplug does not take them, so a rename it ignores is never claimed.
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
async fn sparkplug_answers_only_what_its_metrics_carry_and_json_its_own_lines() {
    let hash = "0".repeat(64);
    for format in [Format::Sparkplug, Format::Json] {
        let sparkplug = matches!(format, Format::Sparkplug);
        let mut p = package(format);
        let written = if sparkplug {
            line("value", "metric.value")
        } else {
            line("value", "payload.value")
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
        }
    }
}
