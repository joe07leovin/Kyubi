//! When each label took effect, proven by the definitions log (docs/designs/thesaurus.md, "When a
//! label took effect"). Whenever the label of a meaning in a language changes, for any cause
//! (the site's decision, a pack installed or upgraded, the first load), the collector seals one
//! `LabelInForce` record where it takes that change ([`seal_site`]: its start, and each change
//! of the workspace it sees), whether or not an output is running. An output only reads the
//! records: a label's time is its record's, never a guess, and never when an output opened.
//! Only what changes is sealed: a label already in force seals nothing, so a restart re-uses the
//! records sealed before.

use anyhow::{Result, anyhow};
use kyubi_context::label_record::{LabelCause, LabelInForce};
use kyubi_context_contract::ConceptLabel;
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

/// A label's meaning and language.
pub type Key = (NonZeroU32, Option<String>);

/// The labels in force of one site, followed from its definitions log: each look reads only the
/// records sealed since the one before, so what it costs does not grow with the log.
pub struct InForce {
    config: PathBuf,
    followed: std::sync::Mutex<Followed>,
}

#[derive(Default)]
struct Followed {
    /// Built at the first look that finds the log: the edge it names is fixed until a restart.
    wal: Option<kyubi_wal::WalConfig>,
    after: Option<kyubi_core::SeqId>,
    held: BTreeMap<Key, LabelInForce>,
    /// Records read from the log, all looks together.
    read: u64,
}

impl InForce {
    pub fn new(config: &Path) -> Self {
        Self {
            config: config.to_owned(),
            followed: std::sync::Mutex::default(),
        }
    }

    /// The labels in force now: the records sealed since the last look folded in.
    fn follow(&self, page: kyubi_core::Limit) -> Result<std::sync::MutexGuard<'_, Followed>> {
        let mut followed = self
            .followed
            .lock()
            .map_err(|_| anyhow!("the labels in force failed while being read"))?;
        if !crate::definitions_log::dir(&self.config).exists() {
            return Ok(followed);
        }
        let wal = match &followed.wal {
            Some(wal) => wal.clone(),
            None => {
                let wal = crate::definitions_log::wal(&self.config)?;
                followed.wal = Some(wal.clone());
                wal
            }
        };
        let reader = kyubi_wal::WalReader::open_detached(wal)
            .map_err(|e| anyhow!("cannot open the definitions log: {e}"))?;
        loop {
            let rows = reader.rows_since_blocking(followed.after, page)?;
            if rows.is_empty() {
                break;
            }
            for row in rows {
                followed.read += 1;
                if let Some(opened) = row.record().open::<LabelInForce>() {
                    // The position stays before a damaged record: every look refuses it again.
                    let record = opened.map_err(|e| {
                        anyhow!("a label record in the definitions log is damaged: {e}")
                    })?;
                    fold(&mut followed.held, record);
                }
                followed.after = Some(row.id());
            }
        }
        Ok(followed)
    }

    /// Each meaning and language's label in force, by the records sealed so far.
    ///
    /// # Errors
    /// The log cannot be read, or a label record is damaged (refused, never guessed).
    pub fn held(&self, page: kyubi_core::Limit) -> Result<BTreeMap<Key, LabelInForce>> {
        Ok(self.follow(page)?.held.clone())
    }

    /// When each of `labels` took effect, by meaning and language: the time of its record.
    ///
    /// # Errors
    /// The log cannot be read, a record is damaged, or a label is not in force yet (the change
    /// that brings it is not sealed yet: the reader waits for it, never dates it itself).
    pub fn since(
        &self,
        page: kyubi_core::Limit,
        labels: &[ConceptLabel],
    ) -> Result<BTreeMap<Key, i64>> {
        let followed = self.follow(page)?;
        labels
            .iter()
            .map(|label| {
                let key = (label.concept, label.language.clone());
                match followed.held.get(&key) {
                    Some(held) if same(held, label) => Ok((key, held.at_ms)),
                    _ => Err(anyhow!(
                        "the label \"{}\" is not in force yet: its change is not sealed",
                        label.text
                    )),
                }
            })
            .collect()
    }

    /// Seal each of `labels` not in force yet. Its time is `now_ms`, or for the site's decision
    /// the time the site signed it (`decided`), never before the record it follows nor after
    /// `now_ms`; its cause the first load when no label of its meaning was sealed yet, else
    /// what `cause` says. The check and the seal hold the log's writer, so one change is one
    /// record.
    ///
    /// # Errors
    /// The log cannot be read or written, or a record is damaged.
    pub fn seal(
        &self,
        log: &crate::definitions_log::Writing,
        page: kyubi_core::Limit,
        labels: &[ConceptLabel],
        cause: impl Fn(&ConceptLabel) -> LabelCause,
        decided: impl Fn(&ConceptLabel) -> Result<Option<i64>>,
        now_ms: i64,
    ) -> Result<()> {
        log.seal_if(
            || {
                let followed = self.follow(page)?;
                let mut sealed: BTreeMap<Key, LabelInForce> = BTreeMap::new();
                let mut records = Vec::new();
                for label in labels {
                    let key = (label.concept, label.language.clone());
                    let before = sealed.get(&key).or_else(|| followed.held.get(&key));
                    if before.is_some_and(|b| same(b, label)) {
                        continue;
                    }
                    let known = |held: &BTreeMap<Key, LabelInForce>| {
                        held.keys().any(|(concept, _)| *concept == label.concept)
                    };
                    let cause = if known(&followed.held) || known(&sealed) {
                        cause(label)
                    } else {
                        LabelCause::FirstLoad
                    };
                    let at = match cause {
                        LabelCause::SiteDecision => {
                            decided(label)?.map_or(now_ms, |at| at.min(now_ms))
                        }
                        LabelCause::FirstLoad | LabelCause::Pack => now_ms,
                    };
                    let record = LabelInForce {
                        concept: label.concept,
                        language: label.language.clone(),
                        text: label.text.clone(),
                        source: label.source,
                        cause,
                        at_ms: before.map_or(at, |b| at.max(b.at_ms)),
                    };
                    records.push(kyubi_core::Record::of(&record)?);
                    sealed.insert(key, record);
                }
                Ok((records, ()))
            },
            |e| e,
        )
    }

    #[cfg(test)]
    fn records_read(&self) -> u64 {
        self.followed.lock().map_or(0, |f| f.read)
    }
}

fn same(held: &LabelInForce, label: &ConceptLabel) -> bool {
    held.text == label.text && held.source == label.source
}

/// A record moves its label only when it changes it: a copy of the label in force (two hosts
/// sealing one change) keeps the first one's time.
fn fold(held: &mut BTreeMap<Key, LabelInForce>, record: LabelInForce) {
    let key = (record.concept, record.language.clone());
    if held
        .get(&key)
        .is_some_and(|now| now.text == record.text && now.source == record.source)
    {
        return;
    }
    held.insert(key, record);
}

/// How many records one read of the log takes: the site's inspection page.
///
/// # Errors
/// The settings cannot be read.
pub fn page(config: &Path) -> Result<kyubi_core::Limit> {
    Ok(kyubi_core::Limit::new(
        u32::try_from(
            crate::settings::effective(config)?
                .inspection
                .page_records
                .get(),
        )
        .unwrap_or(u32::MAX)
        .min(kyubi_core::Limit::MAX),
    )?)
}

/// Why `label` would change in `dictionary` now: the site's decision when its words are the
/// site's (a language's label that is not the one the packs ship), else the packs.
pub fn cause_in(
    dictionary: &kyubi_context::dictionary_pack::Dictionary,
) -> impl Fn(&ConceptLabel) -> LabelCause + '_ {
    use kyubi_context_contract::LabelSource;
    move |label| match (label.source, label.language.as_deref()) {
        (LabelSource::Output | LabelSource::Site, Some(tag))
            if dictionary
                .wording(tag, label.concept)
                .is_none_or(|shipped| shipped.label != label.text) =>
        {
            LabelCause::SiteDecision
        }
        _ => LabelCause::Pack,
    }
}

/// The languages the site's outputs label in: each signed contract's. An output with no
/// signed contract labels nothing; one whose contract does not read is left to its own check,
/// which holds it with why.
///
/// # Errors
/// The delivery state folder cannot be named.
pub fn languages(
    channels: &crate::channels::Channels,
    config: &Path,
) -> Result<std::collections::BTreeSet<Option<String>>> {
    let root = std::path::absolute(crate::state::dir(config).join(crate::run_kokonoe::DIR))?;
    let mut languages = std::collections::BTreeSet::new();
    // Only each contract's language is read here: its format pin is checked by the output's own
    // delivery, which holds it with why when the pin no longer holds.
    let unchecked: crate::output_contracts::Writes =
        Err("only the contract's language is read here".into());
    for output in channels.kokonoe.iter().flatten() {
        match crate::output_contracts::check(&root, &output.id, &unchecked) {
            Ok(Some(contract)) => {
                languages.insert(contract.language().map(str::to_owned));
            }
            Ok(None) => {}
            Err(e) => {
                tracing::warn!(output = %output.id, "its labels wait for its contract: {e:#}");
            }
        }
    }
    Ok(languages)
}

/// Every measure's label in each of `languages`, by the site's words and label policy.
pub fn shown(
    words: &crate::site_language::SiteWords,
    languages: &std::collections::BTreeSet<Option<String>>,
) -> Vec<ConceptLabel> {
    let group = kyubi_context::dictionary_pack::ConceptGroup::SignalProperty;
    let mut labels = Vec::new();
    for language in languages {
        for (_, _, alias) in words
            .dictionary
            .concept_ids
            .after(None)
            .filter(|(_, g, _)| *g == group)
        {
            labels.extend(words.labels.concept_label(
                &words.dictionary,
                group,
                alias,
                language.as_deref(),
            ));
        }
    }
    labels
}

/// Seal every label the site's outputs show that is not in force yet: called where the
/// collector takes a change of the site's words (its start, and each workspace change it sees),
/// so a label's time is the change's, whether its outputs run, wait or are held.
///
/// # Errors
/// The site's words, its decisions or the log cannot be read, or the log cannot be written.
pub fn seal_site(
    in_force: &InForce,
    log: &crate::definitions_log::Writing,
    channels: &crate::channels::Channels,
    config: &Path,
    cache: &crate::site_language::SiteWordsCache,
    now_ms: i64,
) -> Result<()> {
    let Some(words) = channels
        .site_words(config, cache)
        .map_err(|why| anyhow!(why))?
    else {
        return Ok(());
    };
    seal_words(
        in_force,
        log,
        &words,
        &languages(channels, config)?,
        &crate::state::dir(config),
        now_ms,
    )
}

/// Seal the labels `words` give in `languages` that are not in force yet, at `now_ms`; a site
/// decision dated when the site signed it (its decisions under `state`).
///
/// # Errors
/// The site's decisions or the log cannot be read, or the log cannot be written.
pub fn seal_words(
    in_force: &InForce,
    log: &crate::definitions_log::Writing,
    words: &crate::site_language::SiteWords,
    languages: &std::collections::BTreeSet<Option<String>>,
    state: &Path,
    now_ms: i64,
) -> Result<()> {
    let config = log.config();
    let limit = crate::settings::effective(config)?
        .runtime
        .operations_max_bytes;
    in_force.seal(
        log,
        page(config)?,
        &shown(words, languages),
        cause_in(&words.dictionary),
        |label| {
            let Some(tag) = label.language.as_deref() else {
                return Ok(None);
            };
            crate::site_language::signed_at(
                state,
                &words.dictionary.id,
                tag,
                label.concept,
                &label.text,
                limit,
            )
            .map_err(|e| anyhow!("the site's signed words in {tag} cannot be read: {e}"))
        },
        now_ms,
    )
}

/// Whether the labels wait for a seal that failed. The collector seals at each change it sees;
/// one that fails is sealed again at its next look, changed or not, until it succeeds, so an
/// output that waits for its labels never waits for another change.
#[derive(Default)]
pub struct Unsealed(std::sync::atomic::AtomicBool);

impl Unsealed {
    /// Whether a seal before failed and has not succeeded since.
    pub fn waiting(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Run `seal` when the workspace `changed` or a seal before failed. One that fails (or
    /// stops) leaves the labels waiting for the next look; says why.
    pub fn seal(&self, changed: bool, seal: impl FnOnce() -> Result<()>) {
        use std::sync::atomic::Ordering;
        if !changed && !self.waiting() {
            return;
        }
        self.0.store(true, Ordering::Release);
        match seal() {
            Ok(()) => self.0.store(false, Ordering::Release),
            Err(e) => tracing::warn!(
                "labels coming into force cannot be sealed; outputs that show them wait: {e:#}"
            ),
        }
    }
}

#[cfg(test)]
#[path = "labels_in_force_tests.rs"]
mod tests;
