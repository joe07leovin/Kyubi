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
        Kind::Engineering | Kind::Logbook | Kind::Registers | Kind::Scada | Kind::Plc => {
            let text = std::str::from_utf8(bytes)
                .map_err(|_| Refused("the logbook is not UTF-8 text".into()))?;
            return Ok(split(
                text.lines()
                    .enumerate()
                    .map(|(i, l)| (u32::try_from(i + 1).unwrap_or(u32::MAX), l.to_owned())),
                settings,
            ));
        }
        Kind::Dexpi | Kind::Drawing => {
            let findings = crate::read(kind, bytes, settings)?.findings;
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

// The heap's greatest item is the worst retained hit. For equal scores, the later
// document/page/sequence loses, preserving the previous stable BTreeMap order.
struct Candidate<'a> {
    key: &'a (String, u32, u32),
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
        other
            .score
            .total_cmp(&self.score)
            .then_with(|| self.key.cmp(other.key))
    }
}

/// The passage index.
pub struct Index {
    embedder: Box<dyn Embedder>,
    limit: usize,
    /// (version, page, sequence) → (text, vector): independent of the order documents arrive,
    /// so a rebuild equals the index built one document at a time.
    passages: BTreeMap<(String, u32, u32), (String, Vec<f32>)>,
    not_kept: u64,
}

impl std::fmt::Debug for Index {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Index")
            .field("embedding", &self.embedder.name())
            .field("passages", &self.passages.len())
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
            embedder: embedder(settings)
                .ok_or_else(|| Refused(format!("no embedding model {}", settings.embedding)))?,
            limit: settings.passages,
            passages: BTreeMap::new(),
            not_kept: 0,
        })
    }

    /// Its model's pack name.
    pub fn model(&self) -> &str {
        self.embedder.name()
    }

    /// Passages held.
    pub fn len(&self) -> usize {
        self.passages.len()
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.passages.is_empty()
    }

    /// Passages beyond the budget, not indexed.
    pub fn not_kept(&self) -> u64 {
        self.not_kept
    }

    /// Whether a version is indexed.
    pub fn has(&self, version: &str) -> bool {
        self.passages
            .range((version.to_owned(), 0, 0)..)
            .next()
            .is_some_and(|((v, _, _), _)| v == version)
    }

    /// Add one document version's passages (again: nothing changes).
    pub fn add(&mut self, version: &str, passages: &[(u32, String)]) {
        if self.has(version) {
            return;
        }
        for (seq, (page, text)) in passages.iter().enumerate() {
            if self.passages.len() >= self.limit {
                self.not_kept += 1;
                continue;
            }
            let vector = self.embedder.embed(text);
            self.passages.insert(
                (
                    version.to_owned(),
                    *page,
                    u32::try_from(seq).unwrap_or(u32::MAX),
                ),
                (text.clone(), vector),
            );
        }
    }

    /// The `limit` passages closest to `question`, best first; ties in document order.
    /// Retains at most min(limit, indexed passages) borrowed candidates and copies only winners.
    pub fn search(&self, question: &str, limit: usize) -> Vec<Hit> {
        self.ranked(question, limit)
            .into_sorted_vec()
            .into_iter()
            .map(|hit| Hit {
                version: hit.key.0.clone(),
                page: hit.key.1,
                text: hit.text.to_owned(),
                score: hit.score,
            })
            .collect()
    }

    fn ranked(&self, question: &str, limit: usize) -> BinaryHeap<Candidate<'_>> {
        let limit = limit.min(self.passages.len());
        let mut best = BinaryHeap::with_capacity(limit);
        if limit == 0 {
            return best;
        }
        let q = self.embedder.embed(question);
        for (key, (text, vector)) in &self.passages {
            let score = vector.iter().zip(&q).map(|(a, b)| a * b).sum();
            if score > 0.0 {
                let candidate = Candidate { key, text, score };
                if best.len() < limit {
                    best.push(candidate);
                } else if let Some(mut worst) = best.peek_mut()
                    && candidate < *worst
                {
                    *worst = candidate;
                }
            }
        }
        best
    }

    /// Bytes the index holds in memory (vectors, text and keys), for the budget.
    pub fn memory_bytes(&self) -> usize {
        self.passages
            .iter()
            .map(|((v, _, _), (t, vec))| {
                v.capacity() + 8 + t.capacity() + vec.capacity() * 4 + 3 * 24 + 48
            })
            .sum()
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
                .get(ring, version)
                .map_err(|e| Refused(e.to_string()))?;
            index.add(version, &passages(*kind, &bytes, settings)?);
        }
        Ok(index)
    }
}

impl PartialEq for Index {
    fn eq(&self, other: &Self) -> bool {
        self.embedder.name() == other.embedder.name() && self.passages == other.passages
    }
}

#[cfg(test)]
#[path = "index_search_tests.rs"]
mod search_tests;
