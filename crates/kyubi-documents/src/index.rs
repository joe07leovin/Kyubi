//! The passage index: a read side rebuilt from the document store. Each page is split into
//! passages; each passage is embedded on the CPU, on site, behind [`Embedder`]; search ranks
//! passages by cosine similarity and always returns their document version and page.
//!
//! The shipped model is `hashed-ngram`: a deterministic embedding (word stems and character
//! trigrams hashed into `dims` signed buckets). It finds a passage worded differently when the
//! words share stems or spelling (pressures / pressure, tripping / trip), not one that shares no
//! words; a learned local model is the follow-up, behind the same interface, as a pack.
use crate::{Kind, Refused, Settings};
use std::collections::{BTreeMap, BinaryHeap};
use std::sync::Arc;

/// An embedding model: text in, a unit vector of `dims` out. Deterministic for a version.
pub trait Embedder: Send + Sync {
    /// Its pack name.
    fn name(&self) -> &str;
    /// Its vector size.
    fn dims(&self) -> usize;
    /// The vector of `text`, unit length (zero for text with no words).
    fn embed(&self, text: &str) -> Vec<f32>;
}

/// The embedder the settings name, or none.
pub fn embedder(settings: &Settings) -> Option<Box<dyn Embedder>> {
    match settings.embedding.as_str() {
        "hashed-ngram" => Some(Box::new(Hashed {
            dims: settings.dims,
        })),
        _ => None,
    }
}

/// The shipped deterministic CPU embedding.
#[derive(Debug, Clone, Copy)]
pub struct Hashed {
    /// Vector size.
    pub dims: usize,
}

/// FNV-1a, stable across builds and machines.
fn hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// A light stem: plural and verb endings off long words.
fn stem(word: &str) -> &str {
    for end in ["ing", "ed", "es", "s"] {
        if word.len() > end.len() + 3
            && let Some(rest) = word.strip_suffix(end)
        {
            return rest;
        }
    }
    word
}

/// Words too common to say what a passage is about.
const STOP: &[&str] = &[
    "the", "a", "an", "of", "to", "and", "or", "is", "are", "at", "on", "in", "for", "with", "by",
    "be", "it", "its", "this", "that", "what", "when", "does", "do", "from", "as",
];

impl Embedder for Hashed {
    fn name(&self) -> &str {
        "hashed-ngram"
    }
    fn dims(&self) -> usize {
        self.dims
    }
    fn embed(&self, text: &str) -> Vec<f32> {
        let mut v = vec![0.0_f32; self.dims];
        let lower = text.to_lowercase();
        let mut add = |feature: &[u8], weight: f32| {
            let h = hash(feature);
            let at = usize::try_from(h % self.dims as u64).unwrap_or(0);
            v[at] += if h >> 63 == 0 { weight } else { -weight };
        };
        for word in lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty() && !STOP.contains(w))
        {
            let stemmed = stem(word);
            add(stemmed.as_bytes(), 1.0);
            let padded: Vec<char> = format!("^{stemmed}$").chars().collect();
            for gram in padded.windows(3) {
                add(gram.iter().collect::<String>().as_bytes(), 0.35);
            }
        }
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 0.0 {
            v.iter_mut().for_each(|x| *x /= norm);
        }
        v
    }
}

/// A document's passages: (page, text), page 1-based for PDFs, the first line for text.
///
/// # Errors
/// The document is refused by its reader.
pub fn passages(
    kind: Kind,
    bytes: &[u8],
    settings: &Settings,
) -> Result<Vec<(u32, String)>, Refused> {
    if bytes.len() > settings.document_bytes {
        return Err(Refused("the document is larger than document_bytes".into()));
    }
    let pages: Vec<(u32, String)> = match kind {
        Kind::Datasheet | Kind::Pid => crate::pdf::pages(bytes, settings)?
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                // A page's annotations are searched with its text: a person's note is evidence too.
                let mut text = p.text;
                for note in p.notes {
                    text.push('\n');
                    text.push_str(&note.text);
                }
                (u32::try_from(i + 1).unwrap_or(u32::MAX), text)
            })
            .collect(),
        // Programs, register tables and SCADA exports are searched by their lines, as text:
        // nothing here parses them.
        Kind::Logbook | Kind::Registers | Kind::Scada | Kind::Plc => {
            let text = std::str::from_utf8(bytes)
                .map_err(|_| Refused("the logbook is not UTF-8 text".into()))?;
            return Ok(split(
                text.lines()
                    .enumerate()
                    .map(|(i, l)| (u32::try_from(i + 1).unwrap_or(u32::MAX), l.to_owned())),
                settings,
            ));
        }
        Kind::Dexpi => {
            let findings = crate::dexpi::read(bytes, settings)?;
            let text = findings
                .iter()
                .map(|f| format!("{} {} {} ({})", f.kind, f.subject, f.value, f.place))
                .collect::<Vec<_>>()
                .join("\n");
            vec![(0, text)]
        }
    };
    let mut out = Vec::new();
    for (page, text) in pages {
        out.extend(split(text.lines().map(|l| (page, l.to_owned())), settings));
    }
    Ok(out)
}

/// Lines into passages of at most `passage_chars`, each keeping its first line's page.
fn split(lines: impl Iterator<Item = (u32, String)>, settings: &Settings) -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = Vec::new();
    let mut current: Option<(u32, String)> = None;
    for (page, line) in lines {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let line: String = line.chars().take(settings.passage_chars).collect();
        match current.as_mut() {
            Some((at, text))
                if *at == page
                    && text.chars().count() + 1 + line.chars().count()
                        <= settings.passage_chars =>
            {
                text.push('\n');
                text.push_str(&line);
            }
            _ => {
                if let Some(done) = current.take() {
                    out.push(done);
                }
                current = Some((page, line));
            }
        }
    }
    out.extend(current);
    out
}

/// One passage found by a search.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// The document version it is in.
    pub version: String,
    /// Its page (or first line).
    pub page: u32,
    /// Its text.
    pub text: String,
    /// Cosine similarity to the question.
    pub score: f32,
}

/// One document's prepared embeddings, not yet published to the read side.
/// The bounded preparer owns it until the sealed receipt permits publication.
pub struct Prepared {
    model: String,
    dims: usize,
    version: String,
    rows: Vec<(u32, u32, String, Vec<f32>)>,
    not_kept: u64,
}
impl Prepared {
    /// Perform CPU work without holding the live index or its owner's lock.
    /// `room` is a captured remaining passage allowance, rechecked on publication.
    ///
    /// # Errors
    /// The captured settings name no available embedding model.
    pub fn build(
        settings: &Settings,
        version: &str,
        passages: &[(u32, String)],
        room: usize,
    ) -> Result<Self, Refused> {
        let model = embedder(settings)
            .ok_or_else(|| Refused(format!("no embedding model {}", settings.embedding)))?;
        Ok(Self::using(
            &*model,
            version,
            passages,
            room.min(settings.passages),
        ))
    }
    fn using(model: &dyn Embedder, version: &str, passages: &[(u32, String)], room: usize) -> Self {
        let rows = passages
            .iter()
            .take(room)
            .enumerate()
            .map(|(seq, (page, text))| {
                (
                    *page,
                    u32::try_from(seq).unwrap_or(u32::MAX),
                    text.clone(),
                    model.embed(text),
                )
            })
            .collect::<Vec<_>>();
        Self {
            model: model.name().to_owned(),
            dims: model.dims(),
            version: version.to_owned(),
            not_kept: u64::try_from(passages.len().saturating_sub(rows.len())).unwrap_or(u64::MAX),
            rows,
        }
    }
}

type StoredPassage = (String, Vec<f32>);
type PassageRows = BTreeMap<(u32, u32), StoredPassage>;

fn passage_bytes((text, vector): &StoredPassage) -> usize {
    text.capacity()
        .saturating_add(vector.capacity().saturating_mul(std::mem::size_of::<f32>()))
        .saturating_add(std::mem::size_of::<(u32, u32)>())
}

#[derive(Clone, Default)]
struct Indexed {
    // Immutable document-sized chunks: readers share them, while a publisher only copies
    // the bounded version-to-chunk map if a search still owns its preceding snapshot.
    documents: BTreeMap<String, Arc<PassageRows>>,
    len: usize,
    payload_bytes: usize,
}

/// One captured search policy: requests never silently truncate work or change ranking.
#[derive(Debug, Clone, Copy)]
pub struct SearchPolicy {
    /// Largest UTF-8 query, in bytes.
    pub query_bytes: std::num::NonZeroUsize,
    /// Most vector components compared for one query.
    pub vector_ops: std::num::NonZeroUsize,
    /// Largest requested result count.
    pub results: std::num::NonZeroUsize,
}

/// Stable, shared passage data. Cloning a snapshot copies no passage text, vectors or keys.
#[derive(Clone)]
pub struct SearchSnapshot {
    embedder: Arc<dyn Embedder>,
    indexed: Arc<Indexed>,
    policy: SearchPolicy,
}

/// The passage index.
pub struct Index {
    embedder: Arc<dyn Embedder>,
    limit: usize,
    indexed: Arc<Indexed>,
    policy: SearchPolicy,
    not_kept: u64,
}

impl std::fmt::Debug for Index {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Index")
            .field("embedding", &self.embedder.name())
            .field("passages", &self.len())
            .finish_non_exhaustive()
    }
}

impl Index {
    /// An empty index with the settings' model and budget.
    ///
    /// # Errors
    /// The settings name no known model.
    pub fn new(settings: &Settings) -> Result<Self, Refused> {
        Ok(Self {
            embedder: Arc::from(
                embedder(settings)
                    .ok_or_else(|| Refused(format!("no embedding model {}", settings.embedding)))?,
            ),
            limit: settings.passages,
            indexed: Arc::default(),
            policy: SearchPolicy {
                query_bytes: settings.query_bytes,
                vector_ops: settings.query_vector_ops,
                results: settings.query_results,
            },
            not_kept: 0,
        })
    }

    /// Its model's pack name.
    pub fn model(&self) -> &str {
        self.embedder.name()
    }

    /// Passages held.
    pub fn len(&self) -> usize {
        self.indexed.len
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.indexed.len == 0
    }

    /// Passages beyond the budget, not indexed.
    pub fn not_kept(&self) -> u64 {
        self.not_kept
    }

    /// Whether a version is indexed.
    pub fn has(&self, version: &str) -> bool {
        self.indexed.documents.contains_key(version)
    }

    /// Remaining captured allowance; preparation does not copy the corpus.
    pub fn room(&self) -> usize {
        self.limit.saturating_sub(self.len())
    }
    /// Add one document version's passages (again: nothing changes).
    pub fn add(&mut self, version: &str, passages: &[(u32, String)]) {
        if self.has(version) {
            return;
        }
        let prepared = Prepared::using(&*self.embedder, version, passages, self.room());
        self.insert_prepared(prepared);
    }
    /// Publish already-computed embeddings only after their document records are sealed.
    ///
    /// # Errors
    /// The captured model differs from this index's startup policy.
    pub fn add_prepared(&mut self, prepared: Prepared) -> Result<(), Refused> {
        if prepared.model != self.model() || prepared.dims != self.embedder.dims() {
            return Err(Refused(
                "prepared document model differs from the active index".into(),
            ));
        }
        self.insert_prepared(prepared);
        Ok(())
    }
    fn insert_prepared(&mut self, prepared: Prepared) {
        if self.has(&prepared.version) {
            return;
        }
        self.not_kept = self.not_kept.saturating_add(prepared.not_kept);
        let indexed = Arc::make_mut(&mut self.indexed);
        let mut rows = BTreeMap::new();
        for (page, seq, text, vector) in prepared.rows {
            if indexed.len >= self.limit {
                self.not_kept = self.not_kept.saturating_add(1);
                continue;
            }
            let stored = (text, vector);
            let bytes = passage_bytes(&stored);
            let previous = rows.insert((page, seq), stored);
            indexed.payload_bytes = indexed
                .payload_bytes
                .saturating_sub(previous.as_ref().map_or(0, passage_bytes))
                .saturating_add(bytes);
            if previous.is_none() {
                indexed.len += 1;
            }
        }
        if !rows.is_empty() {
            indexed.payload_bytes = indexed.payload_bytes.saturating_add(prepared.version.len());
            indexed.documents.insert(prepared.version, Arc::new(rows));
        }
    }

    /// Capture immutable data before releasing a caller's global metadata lock.
    pub fn snapshot(&self) -> SearchSnapshot {
        SearchSnapshot {
            embedder: self.embedder.clone(),
            indexed: self.indexed.clone(),
            policy: self.policy,
        }
    }

    /// The `limit` passages closest to `question`, best first; ties in document order.
    ///
    /// # Errors
    /// The captured query byte/result/work budget is exceeded. No partial ranking is returned.
    pub fn search(&self, question: &str, limit: usize) -> Result<Vec<Hit>, Refused> {
        self.snapshot().search(question, limit)
    }

    /// Owned payload capacity (text, vectors and keys), excluding tree/allocator overhead
    /// and shared snapshots. This is an estimate, not a resident-memory measurement.
    pub fn memory_bytes(&self) -> usize {
        self.indexed.payload_bytes
    }

    /// The index rebuilt from the store: every stored version of `kept`, read again.
    ///
    /// # Errors
    /// The model is unknown, or a stored version does not open.
    pub fn rebuild(
        settings: &Settings,
        store: &crate::store::Store,
        ring: &kyubi_security::keyring::KeyRing,
        kept: &[(String, Kind)],
    ) -> Result<Self, Refused> {
        let mut index = Self::new(settings)?;
        for (version, kind) in kept {
            let bytes = store
                .get_bounded(
                    ring,
                    version,
                    std::num::NonZeroUsize::new(settings.document_bytes)
                        .ok_or_else(|| Refused("invalid document_bytes".into()))?,
                )
                .map_err(|e| Refused(e.to_string()))?;
            index.add(version, &passages(*kind, &bytes, settings)?);
        }
        Ok(index)
    }
}

impl PartialEq for Index {
    fn eq(&self, other: &Self) -> bool {
        self.embedder.name() == other.embedder.name()
            && self.indexed.documents == other.indexed.documents
    }
}

struct Candidate<'a> {
    version: &'a str,
    page: u32,
    sequence: u32,
    text: &'a str,
    score: f32,
}
impl PartialEq for Candidate<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl Eq for Candidate<'_> {}
impl PartialOrd for Candidate<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Candidate<'_> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.score.total_cmp(&other.score).then_with(|| {
            (other.version, other.page, other.sequence).cmp(&(
                self.version,
                self.page,
                self.sequence,
            ))
        })
    }
}

impl SearchSnapshot {
    /// Search an immutable view under its captured policy, retaining only borrowed top-K
    /// candidates. Only the final winners' version names and passage texts are copied.
    ///
    /// # Errors
    /// A request exceeds its byte, result or vector-work budget; the index is not truncated.
    pub fn search(&self, question: &str, limit: usize) -> Result<Vec<Hit>, Refused> {
        if question.len() > self.policy.query_bytes.get()
            || limit > self.policy.results.get()
            || self
                .indexed
                .len
                .checked_mul(self.embedder.dims())
                .is_none_or(|work| work > self.policy.vector_ops.get())
        {
            return Err(Refused(
                "document search exceeds its captured query budget".into(),
            ));
        }
        if limit == 0 || self.indexed.len == 0 {
            return Ok(Vec::new());
        }
        let query = self.embedder.embed(question);
        let mut winners: BinaryHeap<std::cmp::Reverse<Candidate<'_>>> = BinaryHeap::new();
        for (version, passages) in &self.indexed.documents {
            for ((page, sequence), (text, vector)) in passages.iter() {
                let score = vector.iter().zip(&query).map(|(a, b)| a * b).sum::<f32>();
                if score.is_nan() || score <= 0.0 {
                    continue;
                }
                let candidate = Candidate {
                    version,
                    page: *page,
                    sequence: *sequence,
                    text,
                    score,
                };
                if winners.len() < limit {
                    winners.push(std::cmp::Reverse(candidate));
                } else if let Some(mut worst) = winners.peek_mut()
                    && candidate > worst.0
                {
                    *worst = std::cmp::Reverse(candidate);
                }
            }
        }
        let mut winners = winners.into_vec();
        winners.sort_by(|a, b| b.0.cmp(&a.0));
        Ok(winners
            .into_iter()
            .map(|std::cmp::Reverse(hit)| Hit {
                version: hit.version.to_owned(),
                page: hit.page,
                text: hit.text.to_owned(),
                score: hit.score,
            })
            .collect())
    }
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod search_tests;
