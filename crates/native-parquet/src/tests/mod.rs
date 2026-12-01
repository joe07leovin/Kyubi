//! Archive tests (rules 14): load, failure and hostile input, through the storage seam.
mod bucket;
mod commit;
pub(crate) mod fake;
mod hostile;
mod kat;
mod load;
mod sweep;

use crate::archive::{Archive, Config};
use crate::storage::Store;
use crate::*;
use fake::{Clock, Memory};
use kyubi_core::{
    Chain, ChannelAddress, DataGap, DeviceId, GapCause, Lost, MonoNs, Payload, PayloadEncoding,
    QualityClass, RawReading, Record, RunId, SourceChannel, SourceQuality, TimestampMs,
    testing::sample_log,
};
use std::path::Path;

pub fn draft(destination: &str) -> SetupDraft {
    let mut d = declaration().unwrap().initial_draft().unwrap();
    for (k, v) in [
        ("destination", destination),
        ("plaintext", "approved"),
        ("window_ms", "1000"),
    ] {
        d.values.insert(k.into(), v.into());
    }
    d
}

/// An archive over `store` with the shipped policy, then `tune` applied to it.
pub fn archive(
    store: impl Store + 'static,
    clock: Clock,
    tune: impl FnOnce(&mut Archive),
) -> Archive {
    archive_with(store, writer(&draft("/unused")).unwrap(), clock, tune)
}

/// The same under another writer (a format of its own), as a restart under a changed format.
pub fn archive_with(
    store: impl Store + 'static,
    mut writer: kyubi_clr::writer::Writer,
    clock: Clock,
    tune: impl FnOnce(&mut Archive),
) -> Archive {
    writer.open(sample_log());
    writer.contract(Some("agrees@1"));
    let mut a = Archive::new(
        Box::new(store),
        writer,
        Config {
            log: sample_log().to_string(),
            genesis: sample_log().genesis().to_string(),
            window_ms: 1000,
            file_bytes: policy().unwrap().max_file_bytes,
            evidence: None,
        },
        policy().unwrap(),
        Box::new(crate::hold::Signers::parse("").unwrap()),
        Box::new(clock),
    )
    .unwrap();
    tune(&mut a);
    a
}

pub fn channel(address: &str) -> SourceChannel {
    SourceChannel {
        device: DeviceId::new("pump-7").unwrap(),
        adapter: "fixture".into(),
        address: ChannelAddress::new(address).unwrap(),
        encoding: PayloadEncoding::I64Be,
    }
}

pub fn reading(n: i64, at: i64) -> Record {
    Record::RawPayload(RawReading {
        channel: channel(&format!("p{}", n % 5)),
        payload: Payload::from(n.to_be_bytes().to_vec()),
        run: RunId::new(1),
        t_wall: TimestampMs::new(at),
        t_origin: Some(TimestampMs::new(at)),
        t_mono: MonoNs::new(0),
        source_id: None,
        source_quality: Some(SourceQuality {
            class: QualityClass::Good,
            native: Some(192),
        }),
        late: None,
    })
}

pub fn gap(at: i64) -> Record {
    Record::DataGap(DataGap {
        channel: channel("p0").id(),
        cause: GapCause::Overflow,
        last_seen: TimestampMs::new(at),
        detected_at: TimestampMs::new(at),
        lost: Some(Lost {
            values: 4,
            first: TimestampMs::new(at),
            last: TimestampMs::new(at),
        }),
    })
}

/// `n` readings and gaps, no context sets: an archive reopened mid-log needs no context in
/// force.
pub fn plain(n: usize) -> Vec<Envelope> {
    let mut chain = Chain::new(sample_log());
    (0..n)
        .map(|i| {
            let at = 1_700_000_000_000 + i as i64 * 700;
            let record = if i % 7 == 6 {
                gap(at)
            } else {
                reading(i as i64, at)
            };
            chain.append(record).unwrap()
        })
        .collect()
}

/// `n` records of every disposition the format gives: the context fixture's sets and readings,
/// then readings over many receipt windows, a gap every 7th and a check result (declared not
/// sent) every 5th.
pub fn mixed(n: usize) -> Vec<Envelope> {
    let mut chain = Chain::new(sample_log());
    let mut out: Vec<Envelope> = kyubi_context_contract::testing::evidence()
        .iter()
        .map(|e| chain.append(e.record().clone()).unwrap())
        .collect();
    let mut checks = kyubi_core::testing::sample_records(1..(n as u64 + 2)).into_iter();
    let mut i = 0i64;
    while out.len() < n {
        i += 1;
        let at = 1_700_000_000_000 + i * 700;
        let record = if i % 5 == 0 {
            checks.next().unwrap()
        } else if i % 7 == 0 {
            gap(at)
        } else {
            reading(i, at)
        };
        out.push(chain.append(record).unwrap());
    }
    out.truncate(n);
    out
}

/// The folder a log's archive lives in under `dir`.
pub fn folder(dir: &Path) -> std::path::PathBuf {
    dir.join(digest(sample_log().to_string().as_bytes()))
}

/// A bucket's objects laid out as the folder they would be (for the offline check).
pub fn spill(bucket: &Memory, dir: &Path) -> std::path::PathBuf {
    let root = folder(dir);
    for name in bucket.names() {
        let path = root.join(&name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bucket.bytes(&name).unwrap()).unwrap();
    }
    root
}

/// The offline rebuild check (`tests/readback.py`) on a log folder: its words, and whether it
/// held.
pub fn rebuild(dir: &Path, extra: &[&str]) -> (bool, String) {
    let python = std::env::var_os("KYUBI_PARQUET_DUCKDB_PYTHON")
        .expect("KYUBI_PARQUET_DUCKDB_PYTHON names a Python with duckdb (tools/build-tools.toml)");
    let out = std::process::Command::new(python)
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/readback.py"))
        .arg(dir)
        .args(extra)
        .output()
        .unwrap();
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

/// Deliver `envelopes` in batches of `size`, as a host would: a refusal sets the record aside
/// and the next batch starts after it.
pub async fn run(a: &mut Archive, envelopes: &[Envelope], size: usize) -> Vec<SeqId> {
    let mut refused = Vec::new();
    let mut at = 0;
    while at < envelopes.len() {
        let end = (at + size).min(envelopes.len());
        match a.deliver(&envelopes[at..end]).await {
            Ok(through) => {
                assert_eq!(through, envelopes[end - 1].id());
                at = end;
            }
            Err(e) => match e.downcast::<kyubi_sink_process::Error>() {
                Ok(boxed) => match *boxed {
                    kyubi_sink_process::Error::Refused { at: r, .. } => {
                        refused.push(r);
                        at = envelopes.iter().position(|e| e.id() == r).unwrap() + 1;
                    }
                    other => panic!("{other}"),
                },
                Err(other) => panic!("{other}"),
            },
        }
    }
    refused
}

/// The manifest as it is now.
pub async fn manifest_of(a: &Archive) -> crate::manifest::Manifest {
    a.manifest().await.unwrap().unwrap().1
}
