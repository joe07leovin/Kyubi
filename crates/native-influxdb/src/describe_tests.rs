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
    let got = described(&time, keys(), &only, &tags, &fields);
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
    let tags_only = described(&[], keys(), &["tag".to_owned()], &tags, &fields);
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

/// The whole describe against a local HTTP answerer that speaks the two InfluxDB 2.x
/// endpoints (no InfluxDB server is installed where this runs): the bucket list, then the tag
/// and field questions; a removed bucket is said, not taken for an empty one.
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
                } else if text.contains("schema.tagKeys") {
                    ",result,table,_value\r\n,_result,0,site\r\n".to_owned()
                } else {
                    assert!(text.contains(r#"from(bucket: "evidence")"#), "{text}");
                    ",result,table,_field,_value\r\n,_result,0,value,long\r\n".to_owned()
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
    bucket_there.store(false, std::sync::atomic::Ordering::SeqCst);
    let gone = native.describe(vec!["tag".into()]).await.unwrap_err();
    assert!(
        gone.to_string().contains("bucket evidence does not exist"),
        "{gone}"
    );
}
