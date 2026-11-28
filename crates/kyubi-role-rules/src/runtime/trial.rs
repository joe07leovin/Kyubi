//! A rule version's stored tests: readings a person wrote or copied from a real moment, and
//! whether the rule fires over them. Each test is run by the rules engine's derived-time replay
//! over the site's current context and the test's own readings, never the live rules log; a
//! version is approved only when every one of its tests passes.
//!
//! The tests are kept as canonical JSON (a list of [`api::RuleTestCase`]) in a sealed
//! `RuleTests` record beside the version, and their digest goes into the version's definition.

use super::{Settings, Tests, live};
use kyubi_core::{
    ChannelAddress, DeviceId, Envelope, Hash32, LogId, MonoNs, PayloadEncoding, RawReading, Record,
    RunId, ScalarValue, SeqId, SourceChannel, TimestampMs,
};
use kyubi_engine_api as api;
use std::path::Path;

/// The tests as they are sealed: canonical JSON, keys in order.
pub(crate) fn canonical(cases: &[api::RuleTestCase]) -> Result<Vec<u8>, api::Error> {
    serde_json::to_value(cases)
        .and_then(|v| serde_json::to_vec(&v))
        // shape: test cases that cannot be written as JSON.
        .map_err(|_| api::Error::InvalidRequest)
}

/// The tests in sealed `bytes`; none for a version without tests.
pub(crate) fn parse(bytes: &[u8]) -> Vec<api::RuleTestCase> {
    if bytes.is_empty() {
        return Vec::new();
    }
    serde_json::from_slice(bytes).unwrap_or_default()
}

/// Refuse tests a person could not have meant, or more than the site keeps.
pub(crate) fn check(cases: &[api::RuleTestCase], bounds: Tests) -> Result<(), api::Error> {
    if cases.len() > bounds.cases {
        return Err(api::Error::Budget);
    }
    let mut names = std::collections::BTreeSet::new();
    for case in cases {
        let plain = |text: &str| !text.trim().is_empty() && !text.chars().any(char::is_control);
        if !plain(&case.name)
            || case.name.trim() != case.name
            || !plain(&case.why)
            || !names.insert(case.name.as_str())
        {
            return Err(api::Reason::RuleTestInvalid.into());
        }
        if case.readings.len() > bounds.readings_per_case {
            return Err(api::Error::Budget);
        }
        if case.readings.is_empty()
            || case.readings.windows(2).any(|w| w[1].at_ms < w[0].at_ms)
            || case.readings.iter().any(|r| reading(r).is_none())
        {
            return Err(api::Reason::RuleTestInvalid.into());
        }
    }
    Ok(())
}

/// A reading's channel as its source names it.
fn channel(r: &api::RuleTestReading) -> Option<SourceChannel> {
    let channel = SourceChannel {
        device: DeviceId::new(r.device.as_str()).ok()?,
        adapter: r.adapter.clone(),
        address: ChannelAddress::new(r.address.as_str()).ok()?,
        encoding: PayloadEncoding::from_name(&r.encoding)?,
    };
    channel.validate().ok()?;
    Some(channel)
}

/// `value` as the source would have sent it; None for a value the encoding cannot hold or an
/// encoding without numbers.
fn payload(encoding: PayloadEncoding, value: &str) -> Option<Vec<u8>> {
    use PayloadEncoding as E;
    let signed = || value.parse::<i64>().ok();
    let unsigned = || value.parse::<u64>().ok();
    Some(match encoding {
        E::F32Be => {
            let v = value.parse::<f32>().ok().filter(|v| v.is_finite())?;
            v.to_be_bytes().to_vec()
        }
        E::F64Be => {
            let v = value.parse::<f64>().ok().filter(|v| v.is_finite())?;
            v.to_be_bytes().to_vec()
        }
        E::I8 => i8::try_from(signed()?).ok()?.to_be_bytes().to_vec(),
        E::I16Be => i16::try_from(signed()?).ok()?.to_be_bytes().to_vec(),
        E::I32Be => i32::try_from(signed()?).ok()?.to_be_bytes().to_vec(),
        E::I64Be => signed()?.to_be_bytes().to_vec(),
        E::U8 => u8::try_from(unsigned()?).ok()?.to_be_bytes().to_vec(),
        E::U16Be => u16::try_from(unsigned()?).ok()?.to_be_bytes().to_vec(),
        E::U32Be => u32::try_from(unsigned()?).ok()?.to_be_bytes().to_vec(),
        E::U64Be => unsigned()?.to_be_bytes().to_vec(),
        E::Bool => match value {
            "0" => vec![0],
            "1" => vec![1],
            _ => return None,
        },
        E::Json | E::Utf8 | E::Bytes => return None,
    })
}

/// A sealed reading's value as a test keeps it.
fn value(encoding: PayloadEncoding, bytes: &[u8]) -> Option<String> {
    Some(match encoding.decode_scalar(bytes)? {
        ScalarValue::Float32(v) => v.to_string(),
        ScalarValue::Float64(v) => v.to_string(),
        ScalarValue::Signed(v) => v.to_string(),
        ScalarValue::Unsigned(v) => v.to_string(),
        ScalarValue::Boolean(v) => if v { "1" } else { "0" }.to_owned(),
    })
}

/// The raw record a test's reading stands for: read at its time, as the device said.
fn reading(r: &api::RuleTestReading) -> Option<Record> {
    let channel = channel(r)?;
    let payload = payload(channel.encoding, &r.value)?;
    Some(Record::RawPayload(RawReading {
        channel,
        payload: payload.into(),
        run: RunId::new(1),
        t_wall: TimestampMs::new(r.at_ms),
        t_origin: Some(TimestampMs::new(r.at_ms)),
        t_mono: MonoNs::new(0),
        source_id: None,
        source_quality: None,
        late: None,
    }))
}

/// When rule `id` became true over one test: the context snapshot, then the test's readings,
/// sealed as a raw log of their own.
fn fired(
    config: &Path,
    settings: &Settings,
    raw: &LogId,
    context: &Envelope,
    id: &str,
    rule: &[u8],
    case: &api::RuleTestCase,
) -> Result<Vec<i64>, String> {
    let mut rows = Vec::with_capacity(case.readings.len() + 1);
    let mut prev = raw.genesis();
    let records =
        std::iter::once(Some(context.record().clone())).chain(case.readings.iter().map(reading));
    for (n, record) in (1u64..).zip(records) {
        let record = record.ok_or("a reading the source could not have sent")?;
        let seq = SeqId::new(n).map_err(|e| e.to_string())?;
        let envelope = Envelope::seal(seq, prev, record);
        prev = *envelope.hash();
        rows.push(envelope);
    }
    live::fired_over(config, settings, raw, id, rule, rows)
}

/// Test results with what they were worked out from: the rule, its tests, the raw log head.
pub(crate) type Ran = ((Hash32, Hash32, u64), Vec<api::RuleTestResult>);

/// How each of `cases` does against rule `id` (`rule`, its canonical document). Remembered
/// per rule, document, tests and raw log head, so a screen that asks again does not run again.
pub(crate) fn run(
    config: &Path,
    id: &str,
    rule: &[u8],
    cases: &[api::RuleTestCase],
) -> Vec<api::RuleTestResult> {
    if cases.is_empty() {
        return Vec::new();
    }
    let not_run = |note: &str| {
        cases
            .iter()
            .map(|case| api::RuleTestResult {
                case: case.clone(),
                outcome: api::RuleTestOutcome::NotRun,
                fired_at_ms: Vec::new(),
                note: Some(note.to_owned()),
            })
            .collect()
    };
    let Ok(settings) = Settings::load(config) else {
        return not_run("the rules runtime settings cannot be read");
    };
    let Some((raw, reader)) = live::raw_log(config) else {
        return not_run("Kyubi has kept no readings here yet");
    };
    let head = reader
        .durable_head()
        .ok()
        .flatten()
        .map_or(0, |h| h.id().get());
    let key = (
        kyubi_rules_contract::rules::definition_hash(rule),
        canonical(cases).map_or(Hash32::from_bytes([0; 32]), |c| {
            kyubi_rules_contract::rules::tests_digest(&c)
        }),
        head,
    );
    if let Some(results) = live::recall(id, |r| {
        r.tests
            .as_ref()
            .filter(|(at, _)| *at == key)
            .map(|(_, results)| results.clone())
    }) {
        return results;
    }
    // The site's model as it is now: the newest context snapshot the raw log keeps.
    let Some(context) = live::raw_tail(&settings, &reader)
        .into_iter()
        .rev()
        .find(live::is_context)
    else {
        return not_run("the site's model is not in the readings Kyubi keeps yet");
    };
    let results: Vec<_> = cases
        .iter()
        .map(
            |case| match fired(config, &settings, &raw, &context, id, rule, case) {
                Ok(at) => api::RuleTestResult {
                    case: case.clone(),
                    outcome: match (case.expect, at.is_empty()) {
                        (api::RuleTestExpect::Fires, false)
                        | (api::RuleTestExpect::Quiet, true) => api::RuleTestOutcome::Passed,
                        _ => api::RuleTestOutcome::Failed,
                    },
                    fired_at_ms: at,
                    note: None,
                },
                Err(why) => api::RuleTestResult {
                    case: case.clone(),
                    outcome: api::RuleTestOutcome::NotRun,
                    fired_at_ms: Vec::new(),
                    note: Some(why),
                },
            },
        )
        .collect();
    live::keep(&settings, id, |r| r.tests = Some((key, results.clone())));
    results
}

/// Every test passed: a version with tests that did not all pass is not approved.
pub(crate) fn passed(results: &[api::RuleTestResult]) -> bool {
    results
        .iter()
        .all(|r| r.outcome == api::RuleTestOutcome::Passed)
}

/// The readings the site kept from `from_ms` to `to_ms`, oldest first, at most the site's
/// limit: what a test copied from a real moment holds. Only readings with a number are copied.
pub(crate) fn moment(
    config: &Path,
    from_ms: i64,
    to_ms: i64,
) -> Result<api::RuleMomentView, api::Error> {
    let settings = Settings::load(config).map_err(|_| api::Error::Unavailable)?;
    if to_ms < from_ms || to_ms.saturating_sub(from_ms) > settings.tests.moment_ms {
        return Err(api::Reason::SpanInvalid.into());
    }
    let Some((_, reader)) = live::raw_log(config) else {
        return Ok(api::RuleMomentView {
            readings: Vec::new(),
            truncated: false,
        });
    };
    let mut readings: Vec<_> = live::raw_tail(&settings, &reader)
        .iter()
        .filter_map(|e| {
            let at = live::time(e)?;
            let r = kyubi_observation_contract::latest(e.record())
                .ok()
                .flatten()?;
            (from_ms..=to_ms).contains(&at).then_some(())?;
            Some(api::RuleTestReading {
                device: r.channel.device.as_str().to_owned(),
                adapter: r.channel.adapter.clone(),
                address: r.channel.address.as_str().to_owned(),
                encoding: r.channel.encoding.name().to_owned(),
                at_ms: at,
                value: value(r.channel.encoding, r.payload.as_bytes())?,
            })
        })
        .collect();
    readings.sort_by_key(|r| r.at_ms);
    let truncated = readings.len() > settings.tests.moment_readings;
    readings.truncate(settings.tests.moment_readings);
    Ok(api::RuleMomentView {
        readings,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(at_ms: i64, encoding: &str, value: &str) -> api::RuleTestReading {
        api::RuleTestReading {
            device: "tank-plc".into(),
            adapter: "simulator".into(),
            address: "TT201".into(),
            encoding: encoding.into(),
            at_ms,
            value: value.into(),
        }
    }

    fn case(name: &str, readings: Vec<api::RuleTestReading>) -> api::RuleTestCase {
        api::RuleTestCase {
            name: name.into(),
            why: "the tank ran hot on the night shift".into(),
            readings,
            expect: api::RuleTestExpect::Fires,
        }
    }

    #[test]
    fn a_value_goes_back_to_the_bytes_the_source_sent_and_a_value_it_cannot_hold_is_refused() {
        for (encoding, text) in [
            ("f32be", "82.5"),
            ("f64be", "-0.125"),
            ("i16be", "-300"),
            ("u8", "255"),
            ("i64be", "9000000000"),
            ("bool", "1"),
        ] {
            let e = PayloadEncoding::from_name(encoding).unwrap();
            let bytes = payload(e, text).unwrap();
            assert_eq!(value(e, &bytes).as_deref(), Some(text), "{encoding}");
        }
        for (encoding, text) in [
            ("u8", "256"),
            ("i16be", "1.5"),
            ("bool", "2"),
            ("f32be", "inf"),
            ("utf8", "hot"),
        ] {
            let e = PayloadEncoding::from_name(encoding).unwrap();
            assert!(payload(e, text).is_none(), "{encoding} {text}");
        }
    }

    #[test]
    fn tests_a_person_could_not_have_meant_or_more_than_the_site_keeps_are_refused() {
        let bounds = Settings::shipped().tests;
        let good = case("hot", vec![at(1, "i64be", "70"), at(2, "i64be", "90")]);
        assert_eq!(check(std::slice::from_ref(&good), bounds), Ok(()));
        let refused = |cases: &[api::RuleTestCase]| check(cases, bounds).unwrap_err();
        assert_eq!(
            refused(&[good.clone(), good.clone()]),
            api::Error::Refused(api::Reason::RuleTestInvalid)
        );
        let mut unnamed = good.clone();
        unnamed.name = " ".into();
        assert_eq!(
            refused(&[unnamed]),
            api::Error::Refused(api::Reason::RuleTestInvalid)
        );
        let mut why = good.clone();
        why.why = String::new();
        assert_eq!(
            refused(&[why]),
            api::Error::Refused(api::Reason::RuleTestInvalid)
        );
        let backwards = case("back", vec![at(2, "i64be", "70"), at(1, "i64be", "90")]);
        assert_eq!(
            refused(&[backwards]),
            api::Error::Refused(api::Reason::RuleTestInvalid)
        );
        let text = case("text", vec![at(1, "utf8", "hot")]);
        assert_eq!(
            refused(&[text]),
            api::Error::Refused(api::Reason::RuleTestInvalid)
        );
        assert_eq!(
            refused(&[case("none", Vec::new())]),
            api::Error::Refused(api::Reason::RuleTestInvalid)
        );
        let small = Tests {
            cases: 1,
            readings_per_case: 1,
            ..bounds
        };
        assert_eq!(
            check(
                &[good.clone(), case("two", vec![at(1, "i64be", "1")])],
                small
            ),
            Err(api::Error::Budget)
        );
        assert_eq!(check(&[good], small), Err(api::Error::Budget));
    }

    #[test]
    fn the_sealed_form_is_the_contracts_canonical_json_and_reads_back() {
        let cases = vec![case("hot", vec![at(1, "f32be", "82.5")])];
        let bytes = canonical(&cases).unwrap();
        let again: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(serde_json::to_vec(&again).unwrap(), bytes);
        assert_eq!(parse(&bytes), cases);
        assert!(parse(b"").is_empty());
    }
}
