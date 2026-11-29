//! What an output's signed map and its screen answer are, sealed in the site's definitions log
//! (docs/designs/output-map-gate.md, "Screens from every output"). The files beside the hosts
//! (`<state>/kokonoe/output-contracts/<output>.json`, `<output>.screen.json`) are caches of these
//! records: a file that differs from its record is refused, never trusted.
//!
//! - `OutputMapSigned` (kind 40): who signed which version of an output's map, and its digest.
//! - `ScreenAnswerSealed` (kind 41): what a generated screen reads from an output, computed by
//!   the output's own package, keyed by four digests: the signed map, the output's settings, the
//!   mapped rows delivery opens with, and the package. Another site or the cloud copy that holds
//!   the sealed records generates from them without the package.
use anyhow::{Context as _, Result, anyhow, ensure};
use kyubi_adapter_contract::adapter_sink::{MappingRow, ScreenAnswer};
use kyubi_core::{DecodeError, Decoder, Encoder, Record};
use sha2::{Digest as _, Sha256};
use std::path::Path;

/// One signed version of one output's map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputMapSigned {
    /// The output.
    pub output: String,
    /// The map's version, from 1.
    pub version: u32,
    /// The signed map's digest (`Contract::digest`).
    pub digest: String,
    /// Who signed it.
    pub by: String,
    /// When, in milliseconds since 1970.
    pub at_ms: i64,
}

/// What a screen answer was made from: the four digests that must all still hold.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MadeFrom {
    /// The signed map's digest.
    pub map: String,
    /// The output's settings (credential references only, never values).
    pub settings: String,
    /// The mapped rows delivery opens with.
    pub mapping: String,
    /// The installed package (its manifest digest, which binds its files, and its version).
    pub package: String,
}

impl MadeFrom {
    /// Which of the four differs from `now`, as the reason a stored answer is refused.
    #[must_use]
    pub fn stale(&self, now: &Self) -> Option<&'static str> {
        [
            (self.map != now.map, "made from an older map"),
            (
                self.settings != now.settings,
                "made from older output settings",
            ),
            (self.mapping != now.mapping, "made from an older mapping"),
            (
                self.package != now.package,
                "made from another package version",
            ),
        ]
        .into_iter()
        .find_map(|(differs, why)| differs.then_some(why))
    }
}

/// One output's screen answer, as its package computed it, and what it was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenAnswerSealed {
    /// The output.
    pub output: String,
    /// The four digests.
    pub made_from: MadeFrom,
    /// The answer, canonical JSON (bounded when it is made: see [`make`]).
    pub answer: String,
    /// When, in milliseconds since 1970.
    pub at_ms: i64,
}

/// A name a record carries is never empty and never spans lines (the log's frame bounds its
/// size; the answer's size is bounded by the settings when it is made, see [`make`]).
fn name_ok(what: &str, value: &str) -> Result<(), String> {
    if value.is_empty() || value.contains(['\n', '\r']) {
        return Err(format!("{what} is empty or spans lines"));
    }
    Ok(())
}

fn refused(kind: &str, reason: String) -> DecodeError {
    DecodeError::InvalidValue(kyubi_core::ValueError::RefusedByOwner {
        kind: kind.into(),
        reason,
    })
}

impl kyubi_core::RecordKind for OutputMapSigned {
    const NAMES: &'static [&'static str] = &["OutputMapSigned"];
    fn check(&self) -> Result<(), String> {
        name_ok("the output", &self.output)?;
        name_ok("who signed it", &self.by)?;
        name_ok("the digest", &self.digest)?;
        if self.version == 0 {
            return Err("a map version starts at 1".into());
        }
        Ok(())
    }
    fn encode_body(&self, enc: &mut Encoder) {
        enc.text(&self.output)
            .u32(self.version)
            .text(&self.digest)
            .text(&self.by)
            .i64(self.at_ms);
    }
    fn decode_body(_: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let value = Self {
            output: dec.text()?.to_owned(),
            version: dec.u32()?,
            digest: dec.text()?.to_owned(),
            by: dec.text()?.to_owned(),
            at_ms: dec.i64()?,
        };
        kyubi_core::RecordKind::check(&value).map_err(|r| refused("OutputMapSigned", r))?;
        Ok(value)
    }
}

impl kyubi_core::RecordKind for ScreenAnswerSealed {
    const NAMES: &'static [&'static str] = &["ScreenAnswerSealed"];
    fn check(&self) -> Result<(), String> {
        name_ok("the output", &self.output)?;
        for (what, digest) in [
            ("the map digest", &self.made_from.map),
            ("the settings digest", &self.made_from.settings),
            ("the mapping digest", &self.made_from.mapping),
            ("the package digest", &self.made_from.package),
        ] {
            name_ok(what, digest)?;
        }
        serde_json::from_str::<ScreenAnswer>(&self.answer)
            .map(drop)
            .map_err(|e| format!("the answer is not a screen answer: {e}"))
    }
    fn encode_body(&self, enc: &mut Encoder) {
        let m = &self.made_from;
        enc.text(&self.output)
            .text(&m.map)
            .text(&m.settings)
            .text(&m.mapping)
            .text(&m.package)
            .text(&self.answer)
            .i64(self.at_ms);
    }
    fn decode_body(_: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let output = dec.text()?.to_owned();
        let made_from = MadeFrom {
            map: dec.text()?.to_owned(),
            settings: dec.text()?.to_owned(),
            mapping: dec.text()?.to_owned(),
            package: dec.text()?.to_owned(),
        };
        let value = Self {
            output,
            made_from,
            answer: dec.text()?.to_owned(),
            at_ms: dec.i64()?,
        };
        kyubi_core::RecordKind::check(&value).map_err(|r| refused("ScreenAnswerSealed", r))?;
        Ok(value)
    }
}

/// Milliseconds since 1970, now.
#[must_use]
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The SHA-256 of `value`'s canonical JSON, hex.
///
/// # Errors
/// `value` does not serialise.
pub fn digest_of<T: serde::Serialize>(value: &T) -> Result<String> {
    Ok(kyubi_fs::hex::encode(&Sha256::digest(serde_json::to_vec(
        value,
    )?)))
}

/// What an output's answer is made from now, on a host that has the output installed.
///
/// # Errors
/// A value does not serialise.
pub fn made_from(
    map: &str,
    settings: &kyubi_adapter_contract::connection_setup::SetupDraft,
    mappings: &[MappingRow],
    package: &kyubi_adapter_contract::adapter::InstalledAdapter,
) -> Result<MadeFrom> {
    Ok(MadeFrom {
        map: map.to_owned(),
        settings: digest_of(settings)?,
        mapping: digest_of(&mappings)?,
        package: digest_of(&(&package.digest, &package.manifest.version))?,
    })
}

/// A sealable answer, refused when its canonical JSON is over `max_bytes` (the output-mapping
/// settings' limit, data).
///
/// # Errors
/// The answer is over the limit or does not serialise.
pub fn make(
    output: &str,
    made_from: MadeFrom,
    answer: &ScreenAnswer,
    max_bytes: usize,
) -> Result<ScreenAnswerSealed> {
    let text = serde_json::to_string(answer)?;
    ensure!(
        text.len() <= max_bytes,
        "the screen answer of {output} is {} bytes, over the {max_bytes} bytes a stored answer may hold",
        text.len()
    );
    Ok(ScreenAnswerSealed {
        output: output.to_owned(),
        made_from,
        answer: text,
        at_ms: now_ms(),
    })
}

/// The latest sealed record of kind `T` for `output`, oldest-first replay of the definitions log.
fn latest_for<T: kyubi_core::RecordKind>(
    config: &Path,
    output: &str,
    of: impl Fn(&T) -> &str,
) -> Result<Option<T>> {
    let page = crate::settings::effective(config)?
        .runtime
        .import_history_scan
        .get();
    let rows = crate::definitions_log::read(config, kyubi_core::Limit::new(page)?)?;
    let mut found = None;
    for row in &rows {
        if let Some(opened) = row.record().open::<T>() {
            let value = opened.map_err(|e| anyhow!("a sealed output record is damaged: {e}"))?;
            if of(&value) == output {
                found = Some(value);
            }
        }
    }
    Ok(found)
}

/// The latest signed map record of `output`.
///
/// # Errors
/// The log cannot be read or a record is damaged.
pub fn signed_record(config: &Path, output: &str) -> Result<Option<OutputMapSigned>> {
    latest_for::<OutputMapSigned>(config, output, |r| &r.output)
}

/// The latest sealed screen answer of `output`.
///
/// # Errors
/// The log cannot be read or a record is damaged.
pub fn answer_record(config: &Path, output: &str) -> Result<Option<ScreenAnswerSealed>> {
    latest_for::<ScreenAnswerSealed>(config, output, |r| &r.output)
}

/// Seal a signed map: called before its file is written, so a file without a record is never
/// one Kyubi signed.
///
/// # Errors
/// The log cannot be written.
pub fn seal_signed(
    log: &crate::definitions_log::Writing,
    contract: &kyubi_output_mapping::Contract,
    by: &str,
) -> Result<()> {
    let record = OutputMapSigned {
        output: contract.output.clone(),
        version: contract.version,
        digest: contract.digest(),
        by: by.to_owned(),
        at_ms: now_ms(),
    };
    log.seal(vec![Record::of(&record).map_err(|e| anyhow!("{e}"))?])
}

/// Seal a screen answer and keep its cache file beside the contract.
///
/// # Errors
/// The log or the cache cannot be written.
pub fn seal_answer(
    log: &crate::definitions_log::Writing,
    folder: &Path,
    sealed: &ScreenAnswerSealed,
) -> Result<()> {
    log.seal(vec![Record::of(sealed).map_err(|e| anyhow!("{e}"))?])?;
    std::fs::create_dir_all(folder)?;
    kyubi_fs::save(
        &cache_path(folder, &sealed.output),
        sealed.answer.as_bytes(),
    )
    .with_context(|| format!("the screen answer of {} was not kept", sealed.output))
}

/// Where the cached answer of `output` is kept.
#[must_use]
pub fn cache_path(folder: &Path, output: &str) -> std::path::PathBuf {
    folder.join(format!("{output}.screen.json"))
}

/// The sealed answer of `output`, checked against its cache file: a cache that differs from the
/// record (edited, replaced) is refused with why.
///
/// # Errors
/// No answer is sealed, the cache differs, or the log cannot be read.
pub fn verified_answer(
    config: &Path,
    folder: &Path,
    output: &str,
    max_bytes: usize,
) -> Result<Option<(MadeFrom, ScreenAnswer)>> {
    let Some(sealed) = answer_record(config, output)? else {
        return Ok(None);
    };
    let limit = std::num::NonZeroUsize::new(max_bytes).context("max_bytes is zero")?;
    match kyubi_fs::read_bounded(&cache_path(folder, output), limit) {
        Ok(cached) => ensure!(
            cached == sealed.answer.as_bytes(),
            "the stored screen answer of {output} differs from its sealed record: it was changed outside Kyubi"
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).context(format!("cannot read the screen answer of {output}")),
    }
    let answer = serde_json::from_str(&sealed.answer)?;
    Ok(Some((sealed.made_from, answer)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn key() -> MadeFrom {
        MadeFrom {
            map: "m".into(),
            settings: "s".into(),
            mapping: "r".into(),
            package: "p".into(),
        }
    }

    #[test]
    fn both_records_round_trip_and_damaged_ones_are_refused() {
        let signed = OutputMapSigned {
            output: "db".into(),
            version: 2,
            digest: "abc".into(),
            by: "anna".into(),
            at_ms: 5,
        };
        let record = Record::of(&signed).unwrap();
        assert_eq!(record.open::<OutputMapSigned>().unwrap().unwrap(), signed);
        assert!(
            Record::of(&OutputMapSigned {
                version: 0,
                ..signed.clone()
            })
            .is_err()
        );
        let answer = make("db", key(), &ScreenAnswer::default(), 1024).unwrap();
        let record = Record::of(&answer).unwrap();
        assert_eq!(
            record.open::<ScreenAnswerSealed>().unwrap().unwrap(),
            answer
        );
        let hostile = ScreenAnswerSealed {
            answer: "{\"names\":{},\"extra\":1}".into(),
            ..answer
        };
        assert!(Record::of(&hostile).is_err());
    }

    #[test]
    fn an_oversize_answer_is_refused_and_each_stale_digest_says_why() {
        let big = ScreenAnswer {
            names: (0..100)
                .map(|i| (format!("role{i}"), "x".repeat(50)))
                .collect(),
            ..Default::default()
        };
        let err = make("db", key(), &big, 512).unwrap_err().to_string();
        assert!(err.contains("over the 512 bytes"), "{err}");
        let now = key();
        assert_eq!(key().stale(&now), None);
        for (changed, why) in [
            (
                MadeFrom {
                    map: "x".into(),
                    ..key()
                },
                "made from an older map",
            ),
            (
                MadeFrom {
                    settings: "x".into(),
                    ..key()
                },
                "made from older output settings",
            ),
            (
                MadeFrom {
                    mapping: "x".into(),
                    ..key()
                },
                "made from an older mapping",
            ),
            (
                MadeFrom {
                    package: "x".into(),
                    ..key()
                },
                "made from another package version",
            ),
        ] {
            assert_eq!(changed.stale(&now), Some(why));
        }
    }

    /// A site whose definitions log seals its maps and answers (`[edge]` only).
    pub(crate) fn site() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("channels.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]
id = \"edge-test\"
state_dir = {:?}
",
                dir.path().join("state")
            ),
        )
        .unwrap();
        (dir, config)
    }

    /// Hostile input on a real site's log: a map file never sealed, a map file edited after
    /// sealing, and a cached answer edited after sealing are each refused with why; the sealed
    /// ones are used.
    #[test]
    fn only_the_sealed_map_and_the_sealed_answer_are_trusted() {
        let (_dir, config) = site();
        let central = kyubi_output_mapping::Central::shipped().unwrap();
        let (library, settings) = crate::output_contracts::library().unwrap();
        let schema = library.get("postgres-context").unwrap();
        let mut contract = kyubi_output_mapping::Contract::propose("db", schema, &central, None);
        contract.version = 1;
        let folder = crate::output_contracts::folder(&config);
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("db.json");
        let put = |c: &kyubi_output_mapping::Contract| {
            kyubi_fs::save(&file, &serde_json::to_vec(c).unwrap()).unwrap();
        };
        put(&contract);
        let why = format!(
            "{:#}",
            crate::output_contracts::verified(&config, "db", &settings).unwrap_err()
        );
        assert!(why.contains("no sealed record"), "{why}");
        let log = crate::definitions_log::Writing::definitions(&config);
        seal_signed(&log, &contract, "anna").unwrap();
        assert_eq!(
            crate::output_contracts::verified(&config, "db", &settings)
                .unwrap()
                .unwrap(),
            contract
        );
        let mut edited = contract.clone();
        edited.line.pop();
        put(&edited);
        let why = format!(
            "{:#}",
            crate::output_contracts::verified(&config, "db", &settings).unwrap_err()
        );
        assert!(why.contains("differs from its sealed record"), "{why}");
        // The answer: sealed, then its cache edited by hand.
        let answer = ScreenAnswer {
            names: [("table".to_owned(), "readings".to_owned())].into(),
            ..Default::default()
        };
        let sealed = make("db", key(), &answer, settings.max_bytes).unwrap();
        seal_answer(&log, &folder, &sealed).unwrap();
        let (made_from, read) = verified_answer(&config, &folder, "db", settings.max_bytes)
            .unwrap()
            .unwrap();
        assert_eq!((made_from, read), (key(), answer));
        kyubi_fs::save(
            &cache_path(&folder, "db"),
            br#"{"names":{"table":"elsewhere"}}"#,
        )
        .unwrap();
        let why = format!(
            "{:#}",
            verified_answer(&config, &folder, "db", settings.max_bytes).unwrap_err()
        );
        assert!(why.contains("changed outside Kyubi"), "{why}");
    }
}
