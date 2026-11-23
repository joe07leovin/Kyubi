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
    hostile(language, samples)?;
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
            kyubi_fs::save(path, actual.as_bytes()).map_err(Error::Pin)
        }
        Err(error) => Err(Error::Pin(error)),
    }
}

/// Hostile-input settings (fuzz.toml), overridable for a long run by `KYUBI_FUZZ_ROUNDS`.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fuzz {
    /// Mutations tried per representative message.
    pub rounds: usize,
    /// The most bytes one mutation adds.
    pub max_added_bytes: usize,
}

impl Fuzz {
    /// The shipped settings, with `KYUBI_FUZZ_ROUNDS` when set.
    ///
    /// # Errors
    /// The shipped file is not valid.
    pub fn load() -> Result<Self, Error> {
        let mut fuzz: Self = kyubi_process::data::toml("fuzz.toml", include_str!("../fuzz.toml"))
            .map_err(|_| Error::Document("fuzz.toml is not valid"))?;
        if let Some(rounds) = std::env::var("KYUBI_FUZZ_ROUNDS")
            .ok()
            .and_then(|r| r.parse().ok())
        {
            fuzz.rounds = rounds;
        }
        Ok(fuzz)
    }
}

/// A small deterministic generator: the same seeds always try the same mutations, so a
/// finding is reproduced by running the test again.
struct Mix(u64);
impl Mix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            usize::try_from(self.next() % (n as u64)).unwrap_or(0)
        }
    }
}

/// One hostile variant of a representative message: cut short, bits flipped, bytes inserted,
/// boundary values written over it, repeated, emptied, or its path changed.
fn mutate(sample: &Wire, mix: &mut Mix, max_added: usize) -> Wire {
    let mut bytes = sample.bytes.clone();
    let mut path = sample.path.clone();
    match mix.below(7) {
        0 => bytes.truncate(mix.below(bytes.len() + 1)),
        1 => {
            for _ in 0..=mix.below(8) {
                if !bytes.is_empty() {
                    let at = mix.below(bytes.len());
                    bytes[at] ^= 1 << mix.below(8);
                }
            }
        }
        2 => {
            let at = mix.below(bytes.len() + 1);
            let added: Vec<u8> = (0..mix.below(max_added + 1))
                .map(|_| (mix.next() & 0xFF) as u8)
                .collect();
            bytes.splice(at..at, added);
        }
        3 => {
            for _ in 0..=mix.below(4) {
                if !bytes.is_empty() {
                    let at = mix.below(bytes.len());
                    bytes[at] = [0x00, 0xFF, 0x7F, 0x80][mix.below(4)];
                }
            }
        }
        4 => {
            let copy = bytes.clone();
            for _ in 0..=mix.below(4) {
                if bytes.len() + copy.len() > sample.bytes.len() + max_added {
                    break;
                }
                bytes.extend_from_slice(&copy);
            }
        }
        5 => bytes.clear(),
        _ => {
            let at = mix.below(path.len() + 1);
            if path.is_char_boundary(at) {
                path.insert(at, ['/', '{', '\u{0}', '%', '\u{202e}'][mix.below(5)]);
            }
        }
    }
    Wire { path, bytes }
}

/// Hostile inputs against a language: every mutation of every sample is decoded (and, when it
/// decodes, encoded again); a panic, or more records than bytes, fails the proof and prints the
/// input that did it.
///
/// # Errors
/// A mutation made the language panic or answer without bound.
pub fn hostile(language: &dyn Language, samples: &[Wire]) -> Result<(), Error> {
    let fuzz = Fuzz::load()?;
    for (i, sample) in samples.iter().enumerate() {
        let mut mix = Mix(i as u64);
        for _ in 0..fuzz.rounds {
            let wire = mutate(sample, &mut mix, fuzz.max_added_bytes);
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match language
                .decode_all(&wire)
            {
                Ok(models) => {
                    let _ = language.encode_all(&models);
                    models.len() <= wire.bytes.len() + 1
                }
                Err(_) => true,
            }));
            if !matches!(outcome, Ok(true)) {
                eprintln!(
                    "hostile input path {:?} bytes {:02x?}",
                    wire.path, wire.bytes
                );
                return Err(Error::Wire(if outcome.is_err() {
                    "a hostile input made the language panic"
                } else {
                    "a hostile input decoded into more records than bytes"
                }));
            }
        }
    }
    Ok(())
}

/// Hostile bytes against any parser outside the language port (a protocol frame codec, a
/// document translator): every mutation of every seed is handed to `parse`, which must not
/// panic and must answer `true` (its result within the bound it promises).
///
/// # Errors
/// A mutation made the parser panic or break its bound; the input is printed.
pub fn hostile_bytes(seeds: &[Vec<u8>], mut parse: impl FnMut(&[u8]) -> bool) -> Result<(), Error> {
    let fuzz = Fuzz::load()?;
    for (i, seed) in seeds.iter().enumerate() {
        let sample = Wire {
            path: String::new(),
            bytes: seed.clone(),
        };
        let mut mix = Mix(i as u64);
        for _ in 0..fuzz.rounds {
            let wire = mutate(&sample, &mut mix, fuzz.max_added_bytes);
            let outcome =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| parse(&wire.bytes)));
            if !matches!(outcome, Ok(true)) {
                eprintln!("hostile input bytes {:02x?}", wire.bytes);
                return Err(Error::Wire(if outcome.is_err() {
                    "a hostile input made the parser panic"
                } else {
                    "a hostile input broke the parser's bound"
                }));
            }
        }
    }
    Ok(())
}
