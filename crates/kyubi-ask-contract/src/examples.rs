//! Site examples: a few approved drafts of the same site, the ones most like the sentence, sent
//! with it so the provider follows how this site writes. Likeness is shared words (Jaccard over
//! lower-case words), so the same sentence and the same approved drafts always pick the same
//! examples, in the same order.

use serde_json::Value;
use std::collections::BTreeSet;

/// One approved draft of the site and the words it is known by (its sentence and description).
#[derive(Debug, Clone, PartialEq)]
pub struct Example {
    /// What it is known by: the sentence it was asked with and its description.
    pub words: String,
    /// The approved draft, as the provider should see it.
    pub draft: Value,
}

fn words(text: &str) -> BTreeSet<String> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| word.chars().count() > 1)
        .map(str::to_lowercase)
        .collect()
}

/// How alike two texts are, 0 to 1: shared words over all words.
pub fn likeness(a: &str, b: &str) -> f64 {
    let (a, b) = (words(a), words(b));
    let all = a.union(&b).count();
    if all == 0 {
        return 0.0;
    }
    // Word counts are tiny: the division is exact enough for a ranking.
    #[allow(clippy::cast_precision_loss)]
    let share = a.intersection(&b).count() as f64 / all as f64;
    share
}

/// Up to `most` examples most like `sentence` that share at least one word with it, most alike
/// first; ties keep the order they were given in.
pub fn pick(sentence: &str, examples: &[Example], most: usize) -> Vec<Value> {
    let mut ranked: Vec<(f64, usize)> = examples
        .iter()
        .enumerate()
        .map(|(at, example)| (likeness(sentence, &example.words), at))
        .filter(|(score, _)| *score > 0.0)
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    ranked
        .into_iter()
        .take(most)
        .filter_map(|(_, at)| examples.get(at).map(|e| e.draft.clone()))
        .collect()
}
