//! Signed site wording changes for one dictionary and exact language.
use kyubi_context::dictionary_pack::WordSource;
use kyubi_engine_api as api;
use sha2::{Digest as _, Sha256};
use std::{
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

#[derive(serde::Serialize, serde::Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Contents {
    decisions: Vec<api::SiteWordingDecision>,
}

/// One version of the signed wording decisions for a dictionary and language.
pub struct SiteLanguage {
    path: PathBuf,
    contents: Contents,
    limit: NonZeroUsize,
    file_digest: [u8; 32],
    /// Revision checked when applying a reviewed change.
    pub revision: api::Digest,
}

pub(crate) fn folder(state: &Path) -> PathBuf {
    state.join("language-decisions")
}

fn location(
    state_dir: &Path,
    dictionary: &str,
    language: &str,
) -> Result<([u8; 32], PathBuf), api::Error> {
    let scope = serde_json::to_vec(&(dictionary, language)).map_err(|_| api::Error::Unavailable)?;
    let digest = Sha256::digest(scope);
    let name = kyubi_fs::hex::encode(&digest);
    let path = folder(state_dir).join(format!("{name}.toml"));
    Ok((digest.into(), path))
}

fn read(path: &Path, limit: NonZeroUsize) -> Result<(Vec<u8>, Contents), api::Error> {
    let (bytes, contents) = match kyubi_fs::read_bounded(path, limit) {
        Ok(bytes) => {
            let contents =
                toml::from_str(std::str::from_utf8(&bytes).map_err(|_| api::Error::Unavailable)?)
                    .map_err(|_| api::Error::Unavailable)?;
            (bytes, contents)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Vec::new(), Contents::default()),
        Err(_) => return Err(api::Error::Unavailable),
    };
    Ok((bytes, contents))
}

/// Apply signed site wording to a freshly loaded pack for source naming and output labels.
/// Returns, in plain words, each signed spelling not taken because another meaning of the same
/// kind already has it (signed before that check existed); the caller says them.
///
/// # Errors
/// An unreadable decision file prevents using a partial site vocabulary.
pub fn apply_words(
    dictionary: &mut kyubi_context::dictionary_pack::Dictionary,
    state: &Path,
    limit: NonZeroUsize,
) -> Result<Vec<String>, api::Error> {
    let mut read = Vec::new();
    for tag in languages(dictionary) {
        let (digest, contents) = decisions_of(state, &dictionary.id, &tag, limit)?;
        read.push((tag, digest, contents));
    }
    Ok(apply_languages(
        dictionary,
        read.iter()
            .filter(|(_, _, contents)| !contents.decisions.is_empty())
            .map(|(tag, _, contents)| (tag.as_str(), contents)),
    ))
}

/// Every language the dictionary has files for.
fn languages(dictionary: &kyubi_context::dictionary_pack::Dictionary) -> Vec<String> {
    dictionary
        .language_coverage()
        .into_keys()
        .map(str::to_owned)
        .collect()
}

/// One language's signed decisions and the digest of the file they were read from (all zero
/// when there is no file).
fn decisions_of(
    state: &Path,
    dictionary: &str,
    tag: &str,
    limit: NonZeroUsize,
) -> Result<([u8; 32], Contents), api::Error> {
    let (_, path) = location(state, dictionary, tag)?;
    #[cfg(test)]
    READS.with(|reads| reads.set(reads.get() + 1));
    let (bytes, contents) = read(&path, limit)?;
    let digest = if bytes.is_empty() {
        [0; 32]
    } else {
        Sha256::digest(&bytes).into()
    };
    Ok((digest, contents))
}

/// When the site signed `label` as the word of `concept` in `tag`: its last decision, not
/// refused, that gave it; None when no decision did (the packs' word).
pub(crate) fn signed_at(
    state: &Path,
    dictionary: &str,
    tag: &str,
    concept: std::num::NonZeroU32,
    label: &str,
    limit: NonZeroUsize,
) -> Result<Option<i64>, api::Error> {
    let (_, contents) = decisions_of(state, dictionary, tag, limit)?;
    Ok(contents
        .decisions
        .iter()
        .rev()
        .filter(|decision| !decision.refused && decision.language == tag)
        .find(|decision| {
            decision
                .rows
                .iter()
                .any(|row| row.id == concept && row.wording.label == label)
        })
        .map(|decision| decision.signed.at_ms))
}

/// Index the given languages' accepted words again: each from the pack's words with the site's
/// decisions over them (none: the pack's own). Other languages are left as they are.
fn apply_languages<'a>(
    dictionary: &mut kyubi_context::dictionary_pack::Dictionary,
    languages: impl IntoIterator<Item = (&'a str, &'a Contents)>,
) -> Vec<String> {
    let mut accepted = Vec::new();
    for (tag, contents) in languages {
        #[cfg(test)]
        INDEXED.with(|indexed| indexed.borrow_mut().push(tag.to_owned()));
        let decisions = super::language_words::Decisions::for_language(tag, &contents.decisions);
        let signed: std::collections::BTreeSet<_> = decisions.ids().collect();
        let words: Vec<_> = dictionary
            .concept_ids
            .after(None)
            .filter_map(|(id, _, _)| {
                let wording =
                    super::language_words::exact(dictionary, tag, id, &decisions)?.accepted?;
                let source = if signed.contains(&id) {
                    WordSource::Signed
                } else {
                    WordSource::Shipped
                };
                Some((id, wording.label, wording.synonyms, source))
            })
            .collect();
        accepted.push((tag.to_owned(), words));
    }
    let mut not_taken = Vec::new();
    for (tag, words) in accepted {
        not_taken.extend(dictionary.set_accepted_words(&tag, words));
    }
    not_taken
}

/// The site dictionary (docs/designs/thesaurus.md): the selected packs with the site's signed
/// words, and how the site's screens and outputs label meanings. Built once per workspace
/// revision (the packs, each language's decisions, the label policy) and shared by every reader
/// that needs words: mapping import, the screens, outputs, the generator.
#[derive(Debug)]
pub struct SiteWords {
    /// The packs with the site's signed words applied.
    pub dictionary: std::sync::Arc<kyubi_context::dictionary_pack::Dictionary>,
    /// The label policy read with it.
    pub labels: LabelPolicy,
}

/// A site dictionary built: from which packs (their revision), under which decisions (each
/// language's file as it was read, and its digest) and policy.
struct Built {
    revision: kyubi_context::dictionary_pack::Revision,
    languages: std::collections::BTreeMap<String, Read>,
    words: std::sync::Arc<SiteWords>,
}

/// One language's decisions file as it was read: the evidence that it is unchanged since (taken
/// before it was read) and the digest of its bytes (all zero when there was no file).
struct Read {
    path: PathBuf,
    seen: Seen,
    digest: [u8; 32],
}

/// What is known of a decisions file since it was read.
enum Seen {
    /// There was no file.
    Absent,
    /// The file, unchanged while this holds.
    Held(kyubi_fs::Unchanged),
    /// The platform offers no evidence: read again each time.
    Unknown,
}

impl Seen {
    /// Taken before the file is read, at `now`, so a change after it is seen at the next look.
    fn take(path: &Path, now: std::time::SystemTime) -> Result<Self, api::Error> {
        match kyubi_fs::Unchanged::take(path, now) {
            Ok(Some(held)) => Ok(Self::Held(held)),
            Ok(None) => Ok(Self::Unknown),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::Absent),
            Err(_) => Err(api::Error::Unavailable),
        }
    }

    /// Whether the file at `path` is still as it was read; any doubt is `false`.
    fn holds(&self, path: &Path) -> bool {
        match self {
            Self::Absent => std::fs::symlink_metadata(path)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
            Self::Held(held) => held.holds(path),
            Self::Unknown => false,
        }
    }
}

/// The site dictionaries a reader has built: one per state folder (a workspace), built again on
/// its new revision; one whose folder is gone is dropped when another is built. Made where the
/// reader is composed (the screens, an output host, a command) and passed in.
pub struct SiteWordsCache {
    built: std::sync::Mutex<std::collections::BTreeMap<PathBuf, Built>>,
    /// The clock a decisions file's last change is measured against before its evidence is
    /// kept ([`kyubi_fs::Unchanged::take`]); the system clock unless [`Self::clocked`].
    clock: fn() -> std::time::SystemTime,
}

impl Default for SiteWordsCache {
    fn default() -> Self {
        Self {
            built: std::sync::Mutex::default(),
            clock: std::time::SystemTime::now,
        }
    }
}

impl SiteWordsCache {
    /// The same cache measuring a file's age with `clock` (a test shows decisions files as long
    /// settled, or as changed within the tick, without waiting).
    #[must_use]
    pub fn clocked(self, clock: fn() -> std::time::SystemTime) -> Self {
        Self { clock, ..self }
    }
}

#[cfg(test)]
thread_local! {
    /// The languages this thread indexed, for the tests.
    static INDEXED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The decisions files this thread read, for the tests.
    static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One language's decisions, read now with the evidence taken before.
fn read_language(
    state: &Path,
    dictionary: &str,
    tag: &str,
    limit: NonZeroUsize,
    clock: fn() -> std::time::SystemTime,
) -> Result<(Read, Contents), String> {
    let failed = |e: api::Error| format!("the site's signed words in {tag} cannot be read: {e}");
    let (_, path) = location(state, dictionary, tag).map_err(failed)?;
    let seen = Seen::take(&path, clock()).map_err(failed)?;
    let (digest, contents) = decisions_of(state, dictionary, tag, limit).map_err(failed)?;
    Ok((Read { path, seen, digest }, contents))
}

/// The site dictionary for these packs (`base`, as loaded), the site's decisions under `state`
/// and the policy beside `config`: the one already built when none of them changed; only the
/// languages whose decisions changed indexed again when only those did. A call that finds
/// nothing changed reads no decisions file and compares no dictionaries: it looks whether each
/// language's file is still the one read (one look per language) and compares the packs'
/// revision numbers.
///
/// # Errors
/// A decisions file or the label policy cannot be read, with why: never a partial site
/// vocabulary. Only a reader that needs words gets this.
pub fn site_words(
    cache: &SiteWordsCache,
    base: &kyubi_context::dictionary_pack::Dictionary,
    state: &Path,
    config: &Path,
    limit: NonZeroUsize,
) -> Result<std::sync::Arc<SiteWords>, String> {
    let labels = LabelPolicy::for_config(config, limit)
        .map_err(|e| format!("the site's label settings cannot be read: {e:#}"))?;
    let mut built = cache
        .built
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(b) = built
        .get_mut(state)
        .filter(|b| b.revision.same(&base.revision()))
    {
        let mut changed = Vec::new();
        for (tag, read) in &b.languages {
            if read.seen.holds(&read.path) {
                continue;
            }
            let (now, contents) = read_language(state, &base.id, tag, limit, cache.clock)?;
            changed.push((tag.clone(), now, contents));
        }
        let reindex: Vec<_> = changed
            .iter()
            .filter(|(tag, now, _)| b.languages.get(tag).is_none_or(|r| r.digest != now.digest))
            .map(|(tag, _, contents)| (tag.as_str(), contents))
            .collect();
        let dictionary = if reindex.is_empty() {
            if b.words.labels == labels {
                for (tag, now, _) in changed {
                    b.languages.insert(tag, now);
                }
                return Ok(b.words.clone());
            }
            b.words.dictionary.clone()
        } else {
            let mut dictionary = (*b.words.dictionary).clone();
            let not_taken = apply_languages(&mut dictionary, reindex);
            // Said once per build: a spelling signed before the check, or a later shipped clash.
            for word in not_taken {
                tracing::warn!("site word not taken: {word}");
            }
            std::sync::Arc::new(dictionary)
        };
        for (tag, now, _) in changed {
            b.languages.insert(tag, now);
        }
        b.words = std::sync::Arc::new(SiteWords { dictionary, labels });
        return Ok(b.words.clone());
    }
    let mut read = std::collections::BTreeMap::new();
    for tag in languages(base) {
        let (now, contents) = read_language(state, &base.id, &tag, limit, cache.clock)?;
        read.insert(tag, (now, contents));
    }
    let mut dictionary = base.clone();
    let not_taken = apply_languages(
        &mut dictionary,
        read.iter()
            .filter(|(_, (_, contents))| !contents.decisions.is_empty())
            .map(|(tag, (_, contents))| (tag.as_str(), contents)),
    );
    for word in not_taken {
        tracing::warn!("site word not taken: {word}");
    }
    let words = std::sync::Arc::new(SiteWords {
        dictionary: std::sync::Arc::new(dictionary),
        labels,
    });
    built.retain(|folder, _| folder.exists());
    built.insert(
        state.to_owned(),
        Built {
            revision: base.revision(),
            languages: read.into_iter().map(|(tag, (now, _))| (tag, now)).collect(),
            words: words.clone(),
        },
    );
    Ok(words)
}

/// Fallback policy shared by outputs that display dictionary concepts.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct LabelPolicy {
    order: Vec<kyubi_context_contract::LabelSource>,
    site_language: Option<String>,
}

impl LabelPolicy {
    /// Read the site override or the shipped fallback order.
    ///
    /// # Errors
    /// Refuses an unreadable or malformed policy.
    pub fn for_config(config: &Path, limit: NonZeroUsize) -> anyhow::Result<Self> {
        #[derive(serde::Deserialize)]
        struct ScreenSettings {
            label_fallback: Option<LabelPolicy>,
        }
        let path = config.with_file_name("screens.toml");
        let site = match kyubi_fs::read_bounded(&path, limit) {
            Ok(bytes) => {
                toml::from_str::<ScreenSettings>(std::str::from_utf8(&bytes)?)?.label_fallback
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        match site {
            Some(policy) => Ok(policy),
            None => Ok(serde_json::from_str(include_str!(
                "../../../config/label-fallback.json"
            ))?),
        }
    }

    /// Every meaning as the screens show it (docs/designs/thesaurus.md): its number, frozen key
    /// and label by this policy (the site's accepted word, else the dictionary's, else the key).
    pub fn words(&self, dictionary: &kyubi_context::dictionary_pack::Dictionary) -> api::WordsView {
        api::WordsView::whole(
            self.site_language.clone(),
            dictionary
                .concept_ids
                .after(None)
                .map(|(id, group, key)| api::WordView {
                    id,
                    group: super::language_words::group(group),
                    key: key.to_owned(),
                    label: dictionary
                        .label(id, None, self.site_language.as_deref(), &self.order)
                        .map_or_else(|| key.to_owned(), |(text, _)| text.to_owned()),
                })
                .collect(),
        )
    }

    /// Resolve a concept by its stable alias using the signed output and site preferences.
    pub fn label(
        &self,
        dictionary: &kyubi_context::dictionary_pack::Dictionary,
        group: kyubi_context::dictionary_pack::ConceptGroup,
        alias: &str,
        output: Option<&str>,
    ) -> Option<kyubi_context_contract::RenderedLabel> {
        let id = dictionary.concept_ids.id(group, alias)?;
        let (text, source) =
            dictionary.label(id, output, self.site_language.as_deref(), &self.order)?;
        Some(kyubi_context_contract::RenderedLabel {
            text: text.to_owned(),
            source,
        })
    }

    /// A meaning by its frozen key, as an output keeps it: its number, and apart from it the label
    /// in the output's language.
    pub fn concept_label(
        &self,
        dictionary: &kyubi_context::dictionary_pack::Dictionary,
        group: kyubi_context::dictionary_pack::ConceptGroup,
        alias: &str,
        output: Option<&str>,
    ) -> Option<kyubi_context_contract::ConceptLabel> {
        let concept = dictionary.concept_ids.id(group, alias)?;
        let (text, source) =
            dictionary.label(concept, output, self.site_language.as_deref(), &self.order)?;
        let language = match source {
            kyubi_context_contract::LabelSource::Output => output.map(str::to_owned),
            kyubi_context_contract::LabelSource::Site => self.site_language.clone(),
            kyubi_context_contract::LabelSource::Dictionary
            | kyubi_context_contract::LabelSource::Alias => None,
        };
        Some(kyubi_context_contract::ConceptLabel {
            concept,
            language,
            text: text.to_owned(),
            source,
        })
    }

    /// Resolve the confirmed measurement for a generated signal.
    pub fn measure(
        &self,
        dictionary: &kyubi_context::dictionary_pack::Dictionary,
        alias: &str,
        output: Option<&str>,
    ) -> Option<kyubi_context_contract::RenderedLabel> {
        self.label(
            dictionary,
            kyubi_context::dictionary_pack::ConceptGroup::SignalProperty,
            alias,
            output,
        )
    }
}

impl SiteLanguage {
    /// Open the current decisions and bind their revision to the model being reviewed.
    ///
    /// # Errors
    /// Returns an error if the bounded file cannot be read or decoded.
    pub fn load(
        state_dir: &Path,
        dictionary: &str,
        language: &str,
        base: api::Digest,
        limit: NonZeroUsize,
    ) -> Result<Self, api::Error> {
        let (scope, path) = location(state_dir, dictionary, language)?;
        let (bytes, contents) = read(&path, limit)?;
        let mut hash = Sha256::new();
        hash.update(base.0.as_bytes());
        hash.update(scope);
        let file_digest = Sha256::digest(&bytes).into();
        hash.update(bytes);
        let revision = api::Digest(kyubi_core::Hash32::from_bytes(hash.finalize().into()));
        Ok(Self {
            path,
            contents,
            limit,
            file_digest,
            revision,
        })
    }
    /// Decisions in signed order.
    pub fn decisions(&self) -> &[api::SiteWordingDecision] {
        &self.contents.decisions
    }

    /// Append one reviewed change under the file lease.
    ///
    /// # Errors
    /// Refuses a stale revision, a busy writer, or a file exceeding the site budget.
    pub fn append(mut self, change: api::SiteWordingDecision) -> Result<(), api::Error> {
        self.contents.decisions.push(change);
        let text = toml::to_string(&self.contents).map_err(|_| api::Error::Unavailable)?;
        if text.len() > self.limit.get() {
            return Err(api::Error::Budget);
        }
        let parent = self.path.parent().ok_or(api::Error::Unavailable)?;
        std::fs::create_dir_all(parent).map_err(|_| api::Error::Unavailable)?;
        let _lease = kyubi_fs::FileLease::acquire(&self.path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::WouldBlock {
                api::Error::TryLater
            } else {
                api::Error::Unavailable
            }
        })?;
        let current = match kyubi_fs::read_bounded(&self.path, self.limit) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(_) => return Err(api::Error::Unavailable),
        };
        if <[u8; 32]>::from(Sha256::digest(current)) != self.file_digest {
            return Err(api::Error::Conflict);
        }
        kyubi_fs::save(&self.path, text.as_bytes()).map_err(|_| api::Error::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn signed_site_word_is_available_for_both_naming_and_labels_after_reload() {
        use kyubi_context::dictionary_pack::ConceptGroup;
        use kyubi_context_contract::LabelSource;

        let state = tempfile::tempdir().unwrap();
        let mut pack = crate::ontology::test_dictionary();
        let id = pack
            .concept_ids
            .id(ConceptGroup::EquipmentClass, "centrifugal-pump")
            .unwrap();
        let tag = "de";
        let label = "Werkspumpe";
        let synonym = "Umlaufpumpe";
        let limit = NonZeroUsize::new(8192).unwrap();
        assert!(pack.concepts_for_word(tag, synonym).is_none());
        assert!(
            pack.label(id, Some(tag), None, &[LabelSource::Output])
                .is_none()
        );
        let base = api::Digest(kyubi_core::Hash32::from_bytes([1; 32]));
        let site = SiteLanguage::load(state.path(), &pack.id, tag, base, limit).unwrap();
        site.append(api::SiteWordingDecision {
            language: tag.into(),
            refused: false,
            signed: api::WordingAcceptance {
                by: "operator".into(),
                at_ms: 17,
            },
            rows: vec![api::ResolvedWording {
                id,
                wording: api::LanguageWording {
                    group: api::LanguageTermGroup::EquipmentClass,
                    label: label.into(),
                    synonyms: vec![synonym.into()],
                    back: None,
                    base: false,
                    provenance: vec![],
                },
            }],
        })
        .unwrap();
        apply_words(&mut pack, state.path(), limit).unwrap();
        assert!(pack.concepts_for_word(tag, synonym).unwrap().contains(&id));
        assert_eq!(
            pack.label(id, Some(tag), None, &[LabelSource::Output]),
            Some((label, LabelSource::Output))
        );
    }

    /// A signed word beats a shipped one by where it came from, not by number order: the site
    /// signs a lower-numbered meaning's shipped word on a higher-numbered meaning.
    #[test]
    fn a_signed_word_beats_a_shipped_word_whatever_the_numbers() {
        use kyubi_context::dictionary_pack::ConceptGroup;
        let state = tempfile::tempdir().unwrap();
        let mut pack = crate::ontology::test_dictionary();
        let kinds: Vec<_> = pack
            .concept_ids
            .after(None)
            .filter(|(_, group, _)| *group == ConceptGroup::EquipmentClass)
            .map(|(id, _, _)| id)
            .take(2)
            .collect();
        let (low, high) = (kinds[0], kinds[1]);
        assert!(low < high);
        let tag = "en";
        let word = pack.base_wording(low).unwrap().label.clone();
        let high_label = pack.base_wording(high).unwrap().label.clone();
        let limit = NonZeroUsize::new(8192).unwrap();
        let base = api::Digest(kyubi_core::Hash32::from_bytes([1; 32]));
        SiteLanguage::load(state.path(), &pack.id, tag, base, limit)
            .unwrap()
            .append(api::SiteWordingDecision {
                language: tag.into(),
                refused: false,
                signed: api::WordingAcceptance {
                    by: "operator".into(),
                    at_ms: 17,
                },
                rows: vec![api::ResolvedWording {
                    id: high,
                    wording: api::LanguageWording {
                        group: api::LanguageTermGroup::EquipmentClass,
                        label: high_label,
                        synonyms: vec![word.clone()],
                        back: None,
                        base: false,
                        provenance: vec![],
                    },
                }],
            })
            .unwrap();
        let not_taken = apply_words(&mut pack, state.path(), limit).unwrap();
        let named: Vec<_> = pack
            .concepts_for_word(tag, &word)
            .unwrap()
            .iter()
            .copied()
            .collect();
        assert_eq!(named, [high]);
        assert_eq!(not_taken.len(), 1, "{not_taken:?}");
        assert!(not_taken[0].contains(&format!("not taken for #{low}")));
    }

    /// One signed word in German, for the shared-dictionary tests.
    fn sign(state: &Path, pack: &kyubi_context::dictionary_pack::Dictionary, label: &str) {
        use kyubi_context::dictionary_pack::ConceptGroup;
        let id = pack
            .concept_ids
            .id(ConceptGroup::EquipmentClass, "centrifugal-pump")
            .unwrap();
        let base = api::Digest(kyubi_core::Hash32::from_bytes([1; 32]));
        SiteLanguage::load(
            state,
            &pack.id,
            "de",
            base,
            NonZeroUsize::new(8192).unwrap(),
        )
        .unwrap()
        .append(api::SiteWordingDecision {
            language: "de".into(),
            refused: false,
            signed: api::WordingAcceptance {
                by: "operator".into(),
                at_ms: 17,
            },
            rows: vec![api::ResolvedWording {
                id,
                wording: api::LanguageWording {
                    group: api::LanguageTermGroup::EquipmentClass,
                    label: label.into(),
                    synonyms: vec![],
                    back: None,
                    base: false,
                    provenance: vec![],
                },
            }],
        })
        .unwrap();
    }

    /// Built once per workspace revision and shared; a change to one language's decisions
    /// indexes that language again, nothing else; a label policy change keeps the dictionary.
    #[test]
    fn the_site_dictionary_is_built_once_per_revision_and_only_a_changed_language_again() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let config = root.path().join("channels.toml");
        let pack = crate::ontology::test_dictionary();
        let limit = NonZeroUsize::new(65_536).unwrap();
        let indexed = || INDEXED.with(|i| std::mem::take(&mut *i.borrow_mut()));
        sign(&state, &pack, "Werkspumpe");
        let cache = SiteWordsCache::default();
        let first = site_words(&cache, &pack, &state, &config, limit).unwrap();
        assert_eq!(indexed(), ["de"]);
        let again = site_words(&cache, &pack, &state, &config, limit).unwrap();
        assert!(
            std::sync::Arc::ptr_eq(&first, &again),
            "one build per revision"
        );
        assert!(indexed().is_empty());
        sign(&state, &pack, "Hauspumpe");
        let changed = site_words(&cache, &pack, &state, &config, limit).unwrap();
        assert_eq!(indexed(), ["de"], "only the changed language");
        assert!(
            changed
                .dictionary
                .concepts_for_word("de", "Hauspumpe")
                .is_some()
        );
        std::fs::write(
            config.with_file_name("screens.toml"),
            "[label_fallback]
order = [\"alias\"]
",
        )
        .unwrap();
        let relabelled = site_words(&cache, &pack, &state, &config, limit).unwrap();
        assert!(indexed().is_empty());
        assert!(std::sync::Arc::ptr_eq(
            &relabelled.dictionary,
            &changed.dictionary
        ));
        assert_ne!(relabelled.labels, changed.labels);
    }

    /// A call that finds nothing changed reads no decisions file and compares no dictionaries:
    /// what it built is keyed by the packs' revision and each file as it was read. A file
    /// written again with the same words is read again but not indexed again; another load of
    /// the same packs is built again. The check clock is put well after every write, as if each
    /// file were long settled; [`a_decisions_file_changed_within_the_tick_is_read_again`] shows
    /// the other side.
    #[test]
    fn a_call_that_finds_nothing_changed_reads_no_decisions_file() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let config = root.path().join("channels.toml");
        let pack = crate::ontology::test_dictionary();
        let limit = NonZeroUsize::new(65_536).unwrap();
        let reads = || READS.with(|r| r.replace(0));
        let indexed = || INDEXED.with(|i| std::mem::take(&mut *i.borrow_mut()));
        sign(&state, &pack, "Werkspumpe");
        let cache = SiteWordsCache::default()
            .clocked(|| std::time::SystemTime::now() + std::time::Duration::from_secs(3600));
        reads();
        let first = site_words(&cache, &pack, &state, &config, limit).unwrap();
        assert_eq!(reads(), languages(&pack).len());
        indexed();
        for _ in 0..3 {
            let again = site_words(&cache, &pack, &state, &config, limit).unwrap();
            assert!(std::sync::Arc::ptr_eq(&first, &again));
        }
        assert_eq!(reads(), 0, "a decisions file was read with nothing changed");
        sign(&state, &pack, "Hauspumpe");
        let changed = site_words(&cache, &pack, &state, &config, limit).unwrap();
        assert_eq!(reads(), 1, "only the changed language's file");
        assert_eq!(indexed(), ["de"]);
        let (_, path) = location(&state, &pack.id, "de").unwrap();
        kyubi_fs::save(&path, &std::fs::read(&path).unwrap()).unwrap();
        let same = site_words(&cache, &pack, &state, &config, limit).unwrap();
        assert_eq!(reads(), 1);
        assert!(indexed().is_empty(), "the same words indexed again");
        assert!(std::sync::Arc::ptr_eq(&changed, &same));
        site_words(&cache, &pack, &state, &config, limit).unwrap();
        assert_eq!(reads(), 0);
        let reloaded = crate::ontology::test_dictionary();
        assert_eq!(reloaded, pack, "two loads of the same packs say the same");
        assert!(!reloaded.revision().same(&pack.revision()));
        let rebuilt = site_words(&cache, &reloaded, &state, &config, limit).unwrap();
        assert!(!std::sync::Arc::ptr_eq(&rebuilt, &same));
        assert!(
            rebuilt
                .dictionary
                .concepts_for_word("de", "Hauspumpe")
                .is_some()
        );
    }

    /// A decisions file changed within one timestamp tick of the check gives no evidence that
    /// it is unchanged (a rewrite in the same tick could look the same), so every call reads it
    /// again; once the check is more than a tick after the change, the evidence is kept and a
    /// call that finds nothing changed reads nothing. Unix only: on Windows the kept handle
    /// refuses writers, so evidence is always given.
    #[cfg(unix)]
    #[test]
    fn a_decisions_file_changed_within_the_tick_is_read_again() {
        thread_local! {
            static CHECK_AT: std::cell::Cell<std::time::SystemTime> =
                const { std::cell::Cell::new(std::time::SystemTime::UNIX_EPOCH) };
        }
        use std::os::unix::fs::MetadataExt as _;
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let config = root.path().join("channels.toml");
        let pack = crate::ontology::test_dictionary();
        let limit = NonZeroUsize::new(65_536).unwrap();
        let reads = || READS.with(|r| r.replace(0));
        sign(&state, &pack, "Werkspumpe");
        let (_, path) = location(&state, &pack.id, "de").unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        let changed = std::time::UNIX_EPOCH
            + std::time::Duration::new(
                u64::try_from(meta.ctime()).unwrap(),
                u32::try_from(meta.ctime_nsec()).unwrap(),
            );
        let last = meta.modified().unwrap().max(changed);
        let cache = SiteWordsCache::default().clocked(|| CHECK_AT.with(std::cell::Cell::get));
        CHECK_AT.with(|c| c.set(last + std::time::Duration::from_millis(500)));
        reads();
        let first = site_words(&cache, &pack, &state, &config, limit).unwrap();
        assert_eq!(reads(), languages(&pack).len());
        for _ in 0..3 {
            let again = site_words(&cache, &pack, &state, &config, limit).unwrap();
            assert!(std::sync::Arc::ptr_eq(&first, &again));
            assert_eq!(
                reads(),
                1,
                "a file changed within the tick was trusted unread"
            );
        }
        CHECK_AT.with(|c| c.set(last + std::time::Duration::from_secs(2)));
        site_words(&cache, &pack, &state, &config, limit).unwrap();
        assert_eq!(reads(), 1, "the last unproven look reads it once more");
        site_words(&cache, &pack, &state, &config, limit).unwrap();
        assert_eq!(reads(), 0, "a settled file read again with nothing changed");
    }

    /// A decisions file that cannot be read refuses only the readers that need words, with
    /// why: the workspace still loads.
    #[test]
    fn unreadable_words_refuse_only_the_readers_that_need_them() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        let config = root.path().join("channels.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]
id='words-unreadable'
state_dir={state:?}
"
            ),
        )
        .unwrap();
        let mut channels = crate::channels::Channels::load(&config).unwrap();
        channels.ontology = Some(crate::ontology::test_dictionary());
        let pack = channels.ontology.clone().unwrap();
        let (_, path) = location(&state, &pack.id, "de").unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "decisions = [not toml").unwrap();
        crate::channels::Channels::load(&config).expect("the workspace loads");
        let why = channels
            .site_words(&config, &SiteWordsCache::default())
            .unwrap_err();
        assert!(why.contains("signed words in de cannot be read"), "{why}");
    }

    #[test]
    fn restart_recovers_the_signed_change_only_for_its_dictionary_and_tag() {
        let root = tempfile::tempdir().unwrap();
        let base = api::Digest(kyubi_core::Hash32::from_bytes([1; 32]));
        let load = |dictionary, tag| {
            SiteLanguage::load(
                root.path(),
                dictionary,
                tag,
                base,
                NonZeroUsize::new(8192).unwrap(),
            )
            .unwrap()
        };
        let site = load("plant", "de");
        let original = site.revision;
        let change = api::SiteWordingDecision {
            language: "de".into(),
            refused: false,
            signed: api::WordingAcceptance {
                by: "operator".into(),
                at_ms: 17,
            },
            rows: vec![api::ResolvedWording {
                id: std::num::NonZeroU32::MIN,
                wording: api::LanguageWording {
                    group: api::LanguageTermGroup::Unit,
                    label: "Stunde".into(),
                    synonyms: vec![],
                    back: None,
                    base: false,
                    provenance: vec![],
                },
            }],
        };
        let concurrent = load("plant", "de");
        site.append(change.clone()).unwrap();
        assert!(matches!(
            concurrent.append(change.clone()),
            Err(api::Error::Conflict)
        ));
        let reopened = load("plant", "de");
        assert_ne!(reopened.revision, original);
        assert_eq!(reopened.decisions(), &[change]);
        assert!(load("plant", "de-CH").decisions().is_empty());
        assert!(load("other", "de").decisions().is_empty());
    }
}
