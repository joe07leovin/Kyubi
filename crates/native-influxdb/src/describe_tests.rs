//! The bucket's own description (hole 49): its answers read, keys mapped, a removed bucket said.
use super::*;
use kyubi_adapter_contract::adapter_sink::{DescribedField, DescribedSource, MappedLine, asked};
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

fn line(part: &str, field: &str) -> MappedLine {
    MappedLine {
        part: part.into(),
        field: field.into(),
        layout_column: false,
    }
}

/// The shipped output's writer (its default format).
fn shipped() -> kyubi_clr::writer::Writer {
    writer(&DOCUMENTS.declaration().unwrap().initial_draft().unwrap()).unwrap()
}

/// Every type the write profile names for this target has the bucket's name for it.
#[test]
fn every_type_the_profile_writes_here_has_the_buckets_name() {
    let d = describe_data().unwrap();
    let w = shipped();
    let profile = w.profile();
    for f in &profile.profile().fields {
        let t = f.column_type.unwrap();
        let native = profile.native(&d.target, t).unwrap();
        assert!(d.types.contains_key(native), "{} {native}", f.name);
    }
}

/// Only a line whose field the write profile writes is answered: a line the row never holds
/// (an old `tag.site`) gets no answer, so it shows as gone. Tags and fields are checked against
/// the bucket; a key not held yet is created by the next write, never gone; the line's
/// timestamp is the output's own, unchecked.
#[test]
fn held_keys_report_their_type_and_missing_ones_are_created_never_gone() {
    let w = shipped();
    let lines = [
        line("site", "tag.site"),
        line("signal", "point"),
        line("machine", "machine"),
        line("value", "value_f64"),
        line("quality", "quality"),
        line("unit", "unit"),
        line("time", "time_ms"),
    ];
    let tags = BTreeSet::from(["point".to_owned()]);
    let fields = BTreeMap::from([
        (
            "value_f64".to_owned(),
            BTreeSet::from(["double".to_owned()]),
        ),
        // Written as an integer, held as both: the other type is what the check sees.
        (
            "quality".to_owned(),
            BTreeSet::from(["long".to_owned(), "string".to_owned()]),
        ),
    ]);
    let d = describe_data().unwrap();
    let got = described(
        w.profile(),
        w.answered(asked(&lines, &[])),
        &d,
        &tags,
        &fields,
    )
    .unwrap();
    assert_eq!(
        got,
        [
            DescribedField::target("point", "string"),
            DescribedField::created("machine"),
            DescribedField::target("value_f64", "double"),
            DescribedField::target("quality", "string"),
            DescribedField::created("unit"),
            DescribedField::self_made("time_ms"),
        ]
    );
    assert!(
        got.iter()
            .filter(|f| f.source == DescribedSource::Created)
            .all(|f| f.native.is_empty())
    );
    // Describe data that lacks the bucket's name for a type is refused, never guessed.
    let mut partial = describe_data().unwrap();
    partial.types.remove("float");
    assert!(
        described(
            w.profile(),
            w.answered(asked(&lines, &[])),
            &partial,
            &tags,
            &fields
        )
        .is_err()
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
                            ("readings", &[("value_f64", "long")], &["point"]),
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
    native.lines(vec![line("signal", "point"), line("value", "value_f64")]);
    let got = native.describe(Vec::new()).await.unwrap();
    // The bucket holds the value as an integer: reported, so the check sees the conflict.
    assert!(
        got.contains(&DescribedField::target("point", "string")),
        "{got:?}"
    );
    assert!(
        got.contains(&DescribedField::target("value_f64", "long")),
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
        line("value", "value_f64"),
        Vec::new(),
    )
    .await;
    bucket_there.store(false, std::sync::atomic::Ordering::SeqCst);
    let gone = native.describe(Vec::new()).await.unwrap_err();
    assert!(
        gone.to_string().contains("bucket evidence does not exist"),
        "{gone}"
    );
}
