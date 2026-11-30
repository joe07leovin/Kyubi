//! The bucket's own description (hole 49): its answers read, keys mapped, a removed bucket said.
use super::*;
use kyubi_adapter_contract::adapter_sink::{DescribedField, DescribedSource, MappedLine};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn a_flux_answer_is_read_table_by_table_and_quoted_cells_kept() {
    let text = "#datatype,string,long,string,string\r\n,result,table,_field,_value\r\n,_result,0,value,double\r\n,_result,0,\"a,b\",long\r\n\r\n,result,table,_field,_value\r\n,_result,1,quality,long\r\n";
    assert_eq!(
        csv_pairs(text, "_field", "_value").unwrap(),
        [
            ("value".to_owned(), "double".to_owned()),
            ("a,b".to_owned(), "long".to_owned()),
            ("quality".to_owned(), "long".to_owned()),
        ]
    );
    assert!(csv_pairs(",result,table,other\n,_r,0,x\n", "_field", "_value").is_err());
}

#[test]
fn every_path_is_joined_under_the_endpoint_so_a_proxy_prefix_is_kept() {
    let behind = reqwest::Url::parse("https://proxy.example/influx/").unwrap();
    assert_eq!(
        under(&behind, "api/v2/buckets").unwrap().as_str(),
        "https://proxy.example/influx/api/v2/buckets"
    );
    assert_eq!(
        under(&behind, "/api/v2/query").unwrap().as_str(),
        "https://proxy.example/influx/api/v2/query"
    );
    let root = reqwest::Url::parse("http://127.0.0.1:8086/").unwrap();
    assert_eq!(
        under(&root, "api/v2/write").unwrap().as_str(),
        "http://127.0.0.1:8086/api/v2/write"
    );
}

#[test]
fn a_bucket_name_cannot_leave_its_flux_string() {
    assert_eq!(flux_text(r#"a"b\c"#).unwrap(), r#"a\"b\\c"#);
    assert!(flux_text("a\nb").is_err());
}

fn keys() -> Vec<kyubi_sql_sink::mapped::InfluxKey> {
    use kyubi_sql_sink::layout::Type;
    let key = |field: &str, tag, key: &str, written| kyubi_sql_sink::mapped::InfluxKey {
        field: field.into(),
        tag,
        key: key.into(),
        written,
    };
    vec![
        key("tag.site", true, "site", Type::Text),
        key("tag.kind", true, "kind", Type::Text),
        key("field.value", false, "value", Type::Float),
        key("field.quality", false, "quality", Type::Signed),
        key("field.unit", false, "unit", Type::Text),
    ]
}

/// What the writer writes under `lines`: the shipped layout reshaped by them, as `describe`
/// derives it.
fn writes(lines: &[MappedLine]) -> BTreeSet<(String, String)> {
    let settings = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    let layout = kyubi_sql_sink::layout::Layout::selected(&settings).unwrap();
    kyubi_sql_sink::mapped::influx_emitted(&kyubi_sql_sink::mapped::apply(&layout, lines).unwrap())
        .unwrap()
}

/// A line outside any container is answered only where the writer really writes it: the
/// point's own time, from the part it stamps points with. A top-level line it never writes
/// there (`point`: the signal is written as a tag) gets no answer, so it shows as gone.
#[test]
fn a_top_level_line_the_writer_does_not_write_is_not_answered() {
    let line = |part: &str, field: &str| MappedLine {
        part: part.into(),
        field: field.into(),
        layout_column: false,
    };
    let lines = [
        line("time", "time"),
        line("signal", "point"),
        line("value", "field.value"),
    ];
    let written = writes(&lines);
    let got = described(
        &lines,
        &written,
        Vec::new(),
        &["field".to_owned()],
        &BTreeSet::new(),
        &BTreeMap::new(),
    );
    assert_eq!(got, [DescribedField::self_made("time")], "{got:?}");
    // The time slot named for a part points are never stamped with: gone too.
    let value_as_time = [line("value", "time"), line("site", "tag.site")];
    let none = described(
        &value_as_time,
        &writes(&value_as_time),
        Vec::new(),
        &["tag".to_owned()],
        &BTreeSet::new(),
        &BTreeMap::new(),
    );
    assert!(none.is_empty(), "{none:?}");
}

#[test]
fn held_keys_report_their_type_and_missing_ones_are_created_never_gone() {
    let tags = BTreeSet::from(["site".to_owned()]);
    let fields = BTreeMap::from([
        ("value".to_owned(), BTreeSet::from(["double".to_owned()])),
        // Written as an integer, held as both: the other type is what the check sees.
        (
            "quality".to_owned(),
            BTreeSet::from(["long".to_owned(), "string".to_owned()]),
        ),
    ]);
    let only = ["tag".to_owned(), "field".to_owned()];
    let time = [MappedLine {
        part: "time".into(),
        field: "time".into(),
        layout_column: false,
    }];
    let written = writes(&time);
    let got = described(&time, &written, keys(), &only, &tags, &fields);
    assert_eq!(
        got,
        [
            DescribedField::target("tag.site", "string"),
            DescribedField::created("tag.kind"),
            DescribedField::target("field.value", "double"),
            DescribedField::target("field.quality", "string"),
            DescribedField::created("field.unit"),
            // The point's own time: no container the bucket describes, so unchecked.
            DescribedField::self_made("time"),
        ]
    );
    // Only the asked containers are answered.
    let tags_only = described(&[], &written, keys(), &["tag".to_owned()], &tags, &fields);
    assert!(tags_only.iter().all(|f| f.name.starts_with("tag.")));
    assert!(
        got.iter()
            .filter(|f| f.source == DescribedSource::Created)
            .all(|f| f.native.is_empty())
    );
}

/// One HTTP exchange of the local answerer: the request's text, read by its length.
async fn exchange(socket: &mut tokio::net::TcpStream) -> String {
    use tokio::io::AsyncReadExt;
    let mut request = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = socket.read(&mut buf).await.unwrap();
        request.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&request).to_string();
        if let Some(end) = text.find("\r\n\r\n") {
            let length = text[..end]
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap())
                })
                .unwrap_or(0);
            if request.len() >= end + 4 + length {
                return text;
            }
        }
        if n == 0 {
            return text;
        }
    }
}

/// The text between `start` and the next `"` after it in a Flux question.
fn quoted_after<'a>(flux: &'a str, start: &str) -> Option<&'a str> {
    let from = flux.find(start)? + start.len();
    flux[from..].split('"').next()
}

/// A small InfluxDB stand-in for one bucket: it answers each Flux question by reading it (the
/// bucket, and the measurement it filters to), from what each measurement holds. No InfluxDB 2
/// server runs where these tests run (no arm64 build is published and the x86 one needs
/// Rosetta), so the questions are answered as the server would, from their own text.
/// One measurement the stand-in holds: its name, its field keys with their types, its tag keys.
type Held<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a [&'a str]);

fn answer(flux: &str, holds: &[Held<'_>]) -> String {
    let bucket = quoted_after(flux, "bucket: \"").unwrap_or_default();
    assert_eq!(bucket, "evidence", "{flux}");
    let measurement = quoted_after(flux, "measurement: \"")
        .or_else(|| quoted_after(flux, "r._measurement == \""))
        .expect("each question names its measurement");
    let held = holds.iter().find(|(name, _, _)| *name == measurement);
    if flux.contains("measurementTagKeys") {
        let mut out = ",result,table,_value\r\n".to_owned();
        for tag in held.map(|(_, _, tags)| *tags).unwrap_or_default() {
            out.push_str(&format!(",_result,0,{tag}\r\n"));
        }
        return out;
    }
    let mut out = ",result,table,_field,_value\r\n".to_owned();
    for (field, kind) in held.map(|(_, fields, _)| *fields).unwrap_or_default() {
        out.push_str(&format!(",_result,0,{field},{kind}\r\n"));
    }
    out
}

/// The whole describe against the stand-in ([`answer`]): the bucket list, then the tag and
/// field questions of the measurement the readings are written to; a key another measurement
/// holds with another type is no break; a removed bucket is said, not taken for an empty one.
#[tokio::test]
async fn describe_asks_the_bucket_and_a_removed_bucket_is_said() {
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let bucket_there = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let there = bucket_there.clone();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let there = there.clone();
            tokio::spawn(async move {
                let text = exchange(&mut socket).await;
                assert!(
                    text.to_ascii_lowercase()
                        .contains("authorization: token secret-token"),
                    "{text}"
                );
                let body = if text.starts_with("GET /api/v2/buckets") {
                    if there.load(std::sync::atomic::Ordering::SeqCst) {
                        r#"{"buckets":[{"name":"evidence"}]}"#.to_owned()
                    } else {
                        r#"{"buckets":[]}"#.to_owned()
                    }
                } else {
                    // The readings' measurement holds the value as an integer; another
                    // measurement holds a key of the same name as text.
                    let flux = text.split("\r\n\r\n").nth(1).unwrap_or_default();
                    answer(
                        flux,
                        &[
                            ("kyubi_readings", &[("value", "long")], &["site"]),
                            (
                                "site_notes",
                                &[("value", "string"), ("site", "string")],
                                &["note"],
                            ),
                        ],
                    )
                };
                let reply = format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(reply.as_bytes()).await.unwrap();
            });
        }
    });
    let mut settings = DOCUMENTS.declaration().unwrap().initial_draft().unwrap();
    settings
        .values
        .insert("endpoint".into(), format!("http://127.0.0.1:{port}/"));
    let mut credentials = CredentialValues::new();
    credentials.insert(
        "token".into(),
        kyubi_credentials::SecretValue::new(
            "secret-token".into(),
            std::num::NonZeroUsize::new(64).unwrap(),
        )
        .unwrap(),
    );
    let mut native = Native::default();
    native
        .open(
            kyubi_core::testing::sample_log(),
            settings,
            Vec::new(),
            credentials,
        )
        .await
        .unwrap();
    native.lines(vec![
        MappedLine {
            part: "site".into(),
            field: "tag.site".into(),
            layout_column: false,
        },
        MappedLine {
            part: "value".into(),
            field: "field.value".into(),
            layout_column: false,
        },
    ]);
    let got = native
        .describe(vec!["tag".into(), "field".into()])
        .await
        .unwrap();
    // The bucket holds the value as an integer: reported, so the check sees the conflict.
    assert!(
        got.contains(&DescribedField::target("tag.site", "string")),
        "{got:?}"
    );
    assert!(
        got.contains(&DescribedField::target("field.value", "long")),
        "{got:?}"
    );
    kyubi_sink_process::conformance::describe_claims_only_what_is_written(
        &manifest(
            "native-influxdb".into(),
            "0000000000000000000000000000000000000000000000000000000000000000".into(),
            1,
        )
        .unwrap(),
        &mut native,
        MappedLine {
            part: "value".into(),
            field: "field.value".into(),
            layout_column: false,
        },
        vec!["tag".into(), "field".into()],
    )
    .await;
    bucket_there.store(false, std::sync::atomic::Ordering::SeqCst);
    let gone = native.describe(vec!["tag".into()]).await.unwrap_err();
    assert!(
        gone.to_string().contains("bucket evidence does not exist"),
        "{gone}"
    );
}
