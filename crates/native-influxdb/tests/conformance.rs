//! Same installed sink suite plus remote receipt and lost-confirmation checks.
#![allow(clippy::unwrap_used)]
use kyubi_sql_sink::qualification::Installed;
use std::{path::Path, sync::Arc};
fn fixture(version: Option<&str>) -> Arc<Installed> {
    Installed::new(
        Path::new(env!("CARGO_BIN_EXE_native-influxdb")),
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../connectors/native-influxdb/simulate.py"),
        &native_influxdb::DOCUMENTS,
        native_influxdb::manifest,
        version,
    )
}
/// `n` readings of one point of the sample log: the records its write profile writes.
fn readings(n: i64) -> Vec<kyubi_core::Envelope> {
    let mut chain = kyubi_core::Chain::new(kyubi_core::testing::sample_log());
    (1..=n)
        .map(|i| {
            chain
                .append(kyubi_context_contract::testing::reading(1000 + i, i, true))
                .unwrap()
        })
        .collect()
}
#[tokio::test]
async fn installed_sink_shared_contract() {
    kyubi_sink_process::conformance::contract(fixture(None), fixture(None), fixture(None)).await;
}
#[tokio::test]
async fn replay_and_lost_confirmation_keep_exact_remote_rows() {
    // Readings, the records its write profile writes; each receipt is the sealed record's hash
    // its line's audit set carries.
    kyubi_sql_sink::qualification::replay_with(fixture(None), &readings(4), |e| {
        e.hash().to_string()
    })
    .await;
}
#[tokio::test]
async fn undeclared_shape_is_refused_before_connect() {
    let mut settings = native_influxdb::DOCUMENTS
        .declaration()
        .unwrap()
        .initial_draft()
        .unwrap();
    settings.values.insert("format".into(), "undeclared".into());
    assert!(native_influxdb::DOCUMENTS.validate(&settings).is_err());
}
/// An InfluxDB output saved before hole 60, in either form it served (readable evidence, or
/// sealed lines) and with either layout, carries into this version's one format setting, by the
/// package's data; as saved it does not load. The new package keeps the shapes it carries (its
/// upgrade is admitted).
#[test]
fn a_saved_influxdb_output_of_either_earlier_form_carries_into_the_format() {
    use kyubi_adapter_contract::adapter_versions::{Compatibility, FORMAT};
    let declaration = native_influxdb::DOCUMENTS.declaration().unwrap();
    let compatibility = native_influxdb::DOCUMENTS.compatibility().unwrap();
    for old in ["readable-evidence-v2", "sealed-line-v1"] {
        for layout in ["shipped", "context"] {
            let mut saved = declaration.initial_draft().unwrap();
            saved.values.remove(FORMAT).unwrap();
            saved.values.insert("payload_shape".into(), old.into());
            saved.values.insert("layout".into(), layout.into());
            assert!(declaration.validate_draft_details(&saved).is_err());
            let (carried, said) = compatibility.carry(&declaration, &saved).unwrap().unwrap();
            native_influxdb::DOCUMENTS.validate(&carried).unwrap();
            assert_eq!(carried.values[FORMAT], "influx-row@3", "{said:?}");
            assert!(!carried.values.contains_key("layout"));
        }
    }
    let earlier: Compatibility = toml::from_str(
        r#"
[[speaks]]
label = "InfluxDB write API"
accepted = ["v2"]
[[serves]]
level = "v2"
shape = "readable-evidence-v2"
[[serves]]
level = "v2"
shape = "sealed-line-v1"
"#,
    )
    .unwrap();
    compatibility.preserves(&earlier).unwrap();
}
#[tokio::test]
async fn missing_confirmation_never_advances_remote_rows() {
    kyubi_sql_sink::qualification::blocked_with(fixture(None), &readings(4)).await;
}
#[tokio::test]
async fn http_failure_and_redirect_never_confirm() {
    use kyubi_sink_process::DeliveryFactory;
    let f = fixture(None);
    let log = kyubi_core::testing::sample_log();
    let bytes = readings(1)
        .iter()
        .map(kyubi_core::Envelope::to_wire)
        .collect::<Vec<_>>();
    for mode in ["reject", "redirect"] {
        f.control(mode);
        let mut session = f.open(&log).await.unwrap();
        assert!(session.deliver(bytes.clone()).await.is_err());
        assert!(f.rows().is_empty());
        let _ = session.close().await;
    }
}
/// A record line protocol cannot carry (a point name ending in a backslash, or holding a line
/// break: no tag can hold it) ends its batch: the records before it are written and confirmed,
/// it is refused with why, for the host to set aside, and the records after it go on in the
/// next batch. Nothing after it is written in the refused batch.
#[tokio::test]
async fn a_record_the_wire_cannot_carry_is_refused_after_the_ones_before_it_land() {
    use kyubi_core::{ChannelAddress, Record};
    use kyubi_sink_process::DeliveryFactory;
    let bad = ["tank\\", "tank\nlevel"]
        .into_iter()
        .find_map(|a| ChannelAddress::new(a).ok())
        .expect("an address no line protocol tag can hold");
    let mut chain = kyubi_core::Chain::new(kyubi_core::testing::sample_log());
    let records: Vec<_> = (1..=3)
        .map(|i| {
            let mut record = kyubi_context_contract::testing::reading(1000 + i, i, true);
            if i == 2
                && let Record::RawPayload(reading) = &mut record
            {
                reading.channel.address = bad.clone();
            }
            chain.append(record).unwrap()
        })
        .collect();
    let f = fixture(None);
    let log = kyubi_core::testing::sample_log();
    let wire = |e: &[kyubi_core::Envelope]| e.iter().map(kyubi_core::Envelope::to_wire).collect();
    let mut session = f.open(&log).await.unwrap();
    let refused = session.deliver(wire(&records)).await.unwrap_err();
    assert!(refused.to_string().contains("cannot carry"), "{refused}");
    let landed: Vec<u64> = f
        .rows()
        .iter()
        .map(|r| r["sequence"].as_u64().unwrap())
        .collect();
    assert_eq!(landed, [1], "only the record before the refused one");
    assert_eq!(session.deliver(wire(&records[2..])).await.unwrap().get(), 3);
    let landed: Vec<u64> = f
        .rows()
        .iter()
        .map(|r| r["sequence"].as_u64().unwrap())
        .collect();
    assert_eq!(landed, [1, 3]);
    session.close().await.unwrap();
}
/// A value written as no value (NaN where InfluxDB has none) is counted when the delivery is
/// confirmed, and handed to the host with the confirmation through the package's own pipe;
/// a delivery whose confirmation was lost counts nothing.
#[tokio::test]
async fn a_non_finite_number_is_counted_as_a_lost_value_on_delivery() {
    use kyubi_clr::seal::Typed;
    let records = kyubi_clr::writer::matrix::readings_in_context(&[
        Typed::F64(1.5),
        Typed::F64(f64::NAN),
        Typed::F64(2.5),
    ]);
    let lost = kyubi_sql_sink::qualification::lost_on_delivery(fixture(None), &records)
        .await
        .unwrap();
    assert_eq!(lost.values, 1, "{lost:?}");
    assert_eq!(lost.at, 3, "the NaN's record");
    assert_eq!(lost.reason, "a non-finite number written as no value");
    // Finite values in context lose nothing.
    let records = kyubi_clr::writer::matrix::readings_in_context(&[Typed::F64(1.5)]);
    assert_eq!(
        kyubi_sql_sink::qualification::lost_on_delivery(fixture(None), &records).await,
        None
    );
}
