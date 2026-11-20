//! Shared adapter proof; wall-clock measurements are evidence, not production logic.
use crate::{
    Error,
    profile::{Language, Wire},
};
use std::time::{Duration, Instant};
#[derive(Debug)]
/// Comparable measured translation and transport costs.
pub struct Measurement {
    /// Number of measured representative messages.
    pub messages: usize,
    /// Measured decode plus encode time per message.
    pub translation_per_message: Duration,
    /// Measured adapter step time per message.
    pub adapter_per_message: Duration,
    /// Declared lossless or normalization guarantee.
    pub fidelity: &'static str,
}
/// Run the same round-trip and relative cost proof for any language implementation.
/// Passes over the workload; each step's cost is its best pass.
const PASSES: usize = 3;

/// The adapter step must execute real representative work, including its usual I/O.
/// # Errors
/// Round trip changes model values, a sample fails, or translation is the slowest step.
pub fn check(
    language: &dyn Language,
    samples: &[Wire],
    mut adapter_step: impl FnMut(&Wire) -> Result<(), Error>,
) -> Result<Measurement, Error> {
    if samples.is_empty() {
        return Err(Error::Document("empty proof workload"));
    }
    // Each step's time is the best of several passes: the minimum is what the step costs,
    // the rest is scheduler and disk noise.
    let mut translation = Duration::MAX;
    let mut adapter = Duration::MAX;
    for _ in 0..PASSES {
        let (mut t, mut a) = (Duration::ZERO, Duration::ZERO);
        for sample in samples {
            let start = Instant::now();
            adapter_step(sample)?;
            a += start.elapsed();
            let start = Instant::now();
            let model = language.decode_all(sample)?;
            let encoded = language.encode_all(&model)?;
            t += start.elapsed();
            if language.lossless() && encoded != *sample {
                return Err(Error::Wire("lossless language changed wire bytes"));
            }
            let again = language.decode_all(&encoded)?;
            if serde_json::to_vec(&model)? != serde_json::to_vec(&again)? {
                return Err(Error::Wire("round trip changed a declared value"));
            }
        }
        translation = translation.min(t);
        adapter = adapter.min(a);
    }
    let count = u32::try_from(samples.len()).map_err(|_| Error::Budget("proof samples"))?;
    let measured = Measurement {
        messages: samples.len(),
        translation_per_message: translation / count,
        adapter_per_message: adapter / count,
        fidelity: language.fidelity(),
    };
    eprintln!("translation proof: {measured:?}");
    // Relative cost means something only in an optimised build; a debug build measures and
    // prints, and the nightly release run of the proof kit enforces it.
    if !cfg!(debug_assertions) && translation > adapter {
        return Err(Error::Wire("translation is the slowest measured step"));
    }
    Ok(measured)
}

/// Adapter-provided concrete routes and representative messages for the shared suite.
#[derive(Debug)]
pub struct Case {
    /// Language exercised by the round-trip and relative-cost check.
    pub language: std::sync::Arc<dyn Language>,
    /// A representative, ordered stream, with at least two messages.
    pub samples: Vec<Wire>,
    /// Initial reviewed table.
    pub initial: std::sync::Arc<crate::table::Table>,
    /// Independently compiled replacement table.
    pub replacement: std::sync::Arc<crate::table::Table>,
    /// Source identity used only if a fixture unexpectedly falls back to raw.
    pub source: kyubi_core::SourceChannel,
    /// Malformed profile documents the adapter expects refused before connect.
    pub hostile_profiles: Vec<Vec<u8>>,
    /// Malformed company packs the adapter expects refused before connect.
    pub hostile_packs: Vec<Vec<u8>>,
}
/// Run the common proof in one adapter-test call: round trip, relative cost, hostile
/// admission, and a revision swap while the bounded stream is delivered at its measured rate.
/// The supplied store can be the existing memory fixture or the real supported WAL.
/// # Errors
/// Any translation, durable append, hostile admission or ordering assertion fails.
pub async fn contract<S: kyubi_core::LogStore>(
    store: S,
    case: Case,
    adapter_step: impl FnMut(&Wire) -> Result<(), Error>,
) -> Result<Measurement, Error> {
    use crate::{
        profile::Profile,
        runtime::{Runtime, Stamp},
        table::Pack,
    };
    use kyubi_core::{ActorId, MonoNs, Record, RunId, TimestampMs};
    if case.samples.len() < 2 || case.hostile_profiles.is_empty() || case.hostile_packs.is_empty() {
        return Err(Error::Document("incomplete proof fixture"));
    }
    for document in &case.hostile_profiles {
        if Profile::load(document, case.initial.limits.clone()).is_ok() {
            return Err(Error::Document("hostile profile admitted"));
        }
    }
    for document in &case.hostile_packs {
        if Pack::load(document, &case.initial.limits).is_ok() {
            return Err(Error::Document("hostile pack admitted"));
        }
    }
    let measured = check(case.language.as_ref(), &case.samples, adapter_step)?;
    let author = ActorId::new("adapter-proof")?;
    let runtime = Runtime::start(
        store,
        case.initial.clone(),
        author.clone(),
        TimestampMs::new(0),
        "proof initial".into(),
    )
    .await?;
    let start = Instant::now();
    let mut previous = None;
    let mut count = 0;
    for (index, wire) in case.samples.iter().enumerate() {
        if index == case.samples.len() / 2 {
            runtime
                .swap(
                    case.replacement.clone(),
                    author.clone(),
                    TimestampMs::new(index as i64),
                    "proof replacement".into(),
                )
                .await?;
        }
        let output = runtime
            .ingest(
                wire,
                case.source.clone(),
                Stamp {
                    run: RunId::new(1),
                    wall: TimestampMs::new(index as i64),
                    mono: MonoNs::new(index as u64),
                },
            )
            .await?;
        if output.len() != 1 {
            return Err(Error::Wire("lost or duplicated reading"));
        }
        let row = &output[0];
        let expected_table = if index < case.samples.len() / 2 {
            &case.initial
        } else {
            &case.replacement
        };
        let expected = expected_table
            .ingress(&wire.path)
            .ok_or(Error::Document("proof message lacks compiled route"))?;
        let Record::RawPayload(reading) = row.record() else {
            return Err(Error::Wire("expected reading"));
        };
        if reading.channel.id() != expected.channel.id()
            || previous.is_some_and(|id| row.id().get() <= id)
        {
            return Err(Error::Wire("swap changed order or selected wrong table"));
        }
        let model: crate::profile::Model = serde_json::from_slice(reading.payload.as_bytes())?;
        if serde_json::to_vec(&model)? != serde_json::to_vec(&case.language.decode(wire)?)? {
            return Err(Error::Wire("swap changed message"));
        }
        previous = Some(row.id().get());
        count += 1;
    }
    use futures_util::StreamExt;
    let store = runtime.into_store();
    let mut stream = store.replay(kyubi_core::SeqId::new(1)?);
    let mut active = None;
    let mut seen = 0;
    while let Some(row) = stream.next().await {
        match row?.record() {
            Record::TranslationTableRevision(r) => active = Some(r.digest),
            Record::RawPayload(_) => {
                let expected = if seen < case.samples.len() / 2 {
                    case.initial.digest()
                } else {
                    case.replacement.digest()
                };
                if active != Some(expected) {
                    return Err(Error::Wire("last revision does not match reading"));
                }
                seen += 1;
            }
            _ => return Err(Error::Wire("unexpected proof record")),
        }
    }
    if seen != count {
        return Err(Error::Wire("durable count differs from receipts"));
    }
    eprintln!(
        "translation swap proof: messages={seen} messages_per_second={}",
        seen as f64 / start.elapsed().as_secs_f64()
    );
    Ok(measured)
}

impl Case {
    /// Build the common raw-context fixture from an adapter's actual language and samples.
    /// Adapter-specific semantic packs can instead supply Case fields directly.
    /// # Errors
    /// A sample cannot decode, the fixture exceeds its policy or routes collide.
    pub fn from_profile(
        language: std::sync::Arc<dyn Language>,
        samples: Vec<Wire>,
        source: kyubi_core::SourceChannel,
        limits: crate::Limits,
    ) -> Result<Self, Error> {
        use crate::{
            digest,
            table::{Binding, Pack, Table},
        };
        use std::{
            collections::{BTreeMap, BTreeSet},
            num::NonZeroUsize,
            sync::Arc,
        };
        limits.validate()?;
        let mut bindings = BTreeMap::new();
        for wire in &samples {
            let model = language.decode(wire)?;
            let mut channel = source.clone();
            channel.address = kyubi_core::ChannelAddress::new(&model.key)?;
            let binding = Binding {
                key: model.key,
                wire_key: wire.path.clone(),
                profile: "language".into(),
                channel,
                fields: BTreeMap::new(),
                confirmed: BTreeSet::new(),
            };
            if let Some(old) = bindings.insert(wire.path.clone(), binding.clone())
                && old.channel != binding.channel
            {
                return Err(Error::Collision(wire.path.clone()));
            }
        }
        let profiles = BTreeMap::from([("language".into(), language.clone())]);
        let bindings = bindings.into_values().collect::<Vec<_>>();
        let pack = Pack { rules: vec![] };
        let resolver = kyubi_context::schema_pack::Engine::empty(
            NonZeroUsize::new(limits.text_bytes).ok_or(Error::Budget("text bytes"))?,
        );
        let initial = Arc::new(Table::compile(
            &profiles,
            &pack,
            &bindings,
            &resolver,
            digest(b"translation-proof-initial"),
            limits.clone(),
        )?);
        let replacement = Arc::new(Table::compile(
            &profiles,
            &pack,
            &bindings,
            &resolver,
            digest(b"translation-proof-replacement"),
            limits,
        )?);
        Ok(Self {
            language,
            samples,
            initial,
            replacement,
            source,
            hostile_profiles: vec![b"{}".to_vec()],
            hostile_packs: vec![b"{}".to_vec()],
        })
    }
}

/// Compare what a reader seals for a fixed run with its recorded golden file, byte for byte.
/// Set `KYUBI_GOLDEN_RECORD=1` to write a missing golden from the current code; an existing
/// golden is never rewritten, so a changed result fails until the owner replaces the file.
/// # Errors
/// The golden is missing (and recording was not asked for), unreadable or differs.
pub fn golden(path: &std::path::Path, actual: &str) -> Result<(), Error> {
    match std::fs::read_to_string(path) {
        Ok(expected) if expected == actual => Ok(()),
        Ok(expected) => {
            let line = expected
                .lines()
                .zip(actual.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(expected.lines().count().min(actual.lines().count()));
            eprintln!(
                "golden {} differs at line {}:\n  expected {:?}\n  actual   {:?}",
                path.display(),
                line + 1,
                expected.lines().nth(line),
                actual.lines().nth(line)
            );
            Err(Error::Wire("sealed output differs from the golden"))
        }
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound
                && std::env::var_os("KYUBI_GOLDEN_RECORD").is_some() =>
        {
            std::fs::write(path, actual).map_err(Error::Pin)
        }
        Err(error) => Err(Error::Pin(error)),
    }
}
