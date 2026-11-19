//! What the line-protocol language seals (every field of the reader's output that becomes
//! the sealed sample), compared with the golden recorded before its decoder moved into the
//! shared translation core.
#![allow(clippy::unwrap_used)]
use native_mqtt_in::{
    language::Out,
    package::{DOCUMENTS, language},
};

#[test]
fn line_messages_seal_what_the_golden_recorded() {
    let policy = DOCUMENTS.policy().unwrap();
    let loaded = language("influx-line.json", &policy).unwrap();
    let mut reader = loaded.reader();
    let long_key = format!("m,t={} x=1i", "k".repeat(policy.limits.text_bytes));
    let messages: Vec<(&str, Vec<u8>)> = vec![
        ("telegraf", r#"machine\ room,site=west\,wing,a=1 temp\ field=12.5,ok=true,no=F,signed=-9i,unsigned=18446744073709551615u,text="a\"b\\c ü" -1"#.as_bytes().to_vec()),
        ("telegraf", b"cpu,host=a usage=0.1,idle=99i 1700000000123456789\r\ncpu usage=1e300 \n\n# comment\n   \ncpu x=-0.0".to_vec()),
        ("telegraf", b"weather,location=us\\ west temperature=82.5,count=7i 1465839830100400200".to_vec()),
        ("telegraf", b"m x=\"'; DROP TABLE readings;--\",y=\"../../etc\" 0".to_vec()),
        ("telegraf", b"m,t=1,t=2 x=1i".to_vec()),
        ("telegraf", b"cpu x=1i,x=2i".to_vec()),
        ("telegraf", b"cpu\ncpu x=1i".to_vec()),
        ("telegraf", b"cpu x=1i trailing junk".to_vec()),
        ("telegraf", b"cpu x=99999999999999999999i".to_vec()),
        ("telegraf", b"end\\".to_vec()),
        ("telegraf", vec![b'c', 0xff, b' ', b'x', b'=', b'1']),
        ("telegraf", b"".to_vec()),
        ("telegraf", b"# only a comment".to_vec()),
        ("other/topic", b"cpu x=1i".to_vec()),
        ("", b"cpu x=1i".to_vec()),
        ("telegraf", long_key.into_bytes()),
        (
            "telegraf",
            (0..=policy.limits.channels)
                .map(|i| format!("cpu f{i}=1i"))
                .collect::<Vec<_>>()
                .join("\n")
                .into_bytes(),
        ),
        ("telegraf", vec![b'a'; policy.limits.message_bytes + 1]),
    ];
    let mut out = String::new();
    for (topic, payload) in messages {
        out += &format!(
            "message {topic:?} bytes={} {:?}\n",
            payload.len(),
            String::from_utf8_lossy(&payload)
                .chars()
                .take(200)
                .collect::<String>()
        );
        let mut outputs = Vec::new();
        reader.accept(topic, &payload, &mut outputs);
        for o in outputs {
            match o {
                Out::Reading(p) => {
                    out += &format!(
                        "  reading key={} value={} time={:?} quality={:?} unit={:?} status={:?} point_status={} names={:?}\n",
                        p.model.key,
                        p.model.value.get(),
                        p.model.time_ms,
                        p.model.quality,
                        p.model.unit,
                        p.model.status,
                        p.status,
                        p.names.is_some()
                    );
                }
                other => out += &format!("  {other:?}\n"),
            }
        }
    }
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/line_golden.txt");
    kyubi_clr::proof::golden(&path, &out).unwrap();
}
