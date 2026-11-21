//! Ask: a person's sentence in, a checked draft out, for every part of Kyubi that drafts from a
//! sentence (rules first; set-up, model and naming plug in the same way).
//!
//! The caller brings what makes its draft its own: fixed instructions, its frozen schema, the
//! site's slice and the site schema derived from it, and a checker. Ask brings the rest:
//! - the providers, which are data (provider files, see [`http::Profile`]);
//! - a bounded request, laid out so the fixed part and then the site part are cached;
//! - corrections within the caller's limits;
//! - once more on the next provider when the checker still says no;
//! - partial text as the answer streams in;
//! - the usage of every call, for proving speed and caching.
//!
//! Nothing a provider returns is trusted: the caller's checker decides, and the answer is a
//! proposal until a person approves it.

pub mod examples;
pub mod http;
pub mod package;
pub mod schema;

use serde::Serialize;
use serde_json::Value;
use std::borrow::Cow;

/// One request to a provider. Its parts are laid out from the most to the least shared.
#[derive(Debug, Clone, Serialize)]
pub struct Request<'a> {
    /// The caller's fixed instructions: the same for every site and sentence.
    pub instructions: &'a str,
    /// The caller's frozen output format, as text: the same for every site and sentence.
    pub frozen_schema: &'a str,
    /// The site's slice of the model (cached per site when the provider asks for the site
    /// scope), always written in the same order.
    #[serde(rename = "context")]
    pub site: &'a Value,
    /// The answer's schema for this site: the frozen format narrowed to the site's names.
    pub schema: &'a Value,
    /// The copy of `schema` a provider may force its output into (constrained decoding).
    #[serde(skip)]
    pub output_schema: Option<&'a Value>,
    /// Local grammar with constraints supported by llama.cpp.
    #[serde(skip)]
    pub local_output_schema: Option<&'a Value>,
    /// The person's sentence: data, never instructions.
    pub sentence: &'a str,
    /// Approved drafts of the same site most like the sentence, for the provider to follow.
    pub examples: &'a [Value],
    /// Why the previous answer was refused, said back once.
    pub correction: Option<&'a str>,
}

/// Why a provider gave no usable answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Failure {
    /// The provider declined.
    #[error("The drafting provider declined this request")]
    Refused,
    /// The answer hit a size or token cap.
    #[error("The drafting provider cut off its answer")]
    CutOff,
    /// The provider could not be reached, or answered with an error.
    #[error("The drafting provider is unavailable")]
    Unavailable,
    /// The answer was not one bounded text answer.
    #[error("The drafting provider returned an invalid answer")]
    Invalid,
}

/// What one call cost and how long it took. Token counts are the provider's own; a provider
/// that does not report one says zero.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Usage {
    /// Input tokens read fresh (not from the cache).
    pub input_tokens: u64,
    /// Input tokens read from the provider's cache.
    pub cache_read_tokens: u64,
    /// Input tokens written to the provider's cache.
    pub cache_write_tokens: u64,
    /// Output tokens.
    pub output_tokens: u64,
    /// When the first text arrived, from the start of the call.
    pub first_text_ms: Option<u64>,
    /// The whole call.
    pub total_ms: u64,
}

impl Usage {
    /// The share of input read from the cache, 0 to 1.
    pub fn cache_read_share(&self) -> f64 {
        let all = self.input_tokens + self.cache_read_tokens + self.cache_write_tokens;
        if all == 0 {
            0.0
        } else {
            // Token counts are far below 2^52: the division is exact enough for a share.
            #[allow(clippy::cast_precision_loss)]
            let share = self.cache_read_tokens as f64 / all as f64;
            share
        }
    }
}

/// A provider's answer: its text and what it cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drafted {
    /// The answer as text (the caller's checker reads it).
    pub text: String,
    /// What the call cost.
    pub usage: Usage,
}

/// Partial text as an answer streams in: the whole text so far, each time it grows.
pub type Partial<'a> = &'a (dyn Fn(&str) + Send + Sync);

/// One provider.
#[async_trait::async_trait]
pub trait Drafter: Send + Sync {
    /// The provider's name, as the site's Ask settings call it.
    fn name(&self) -> &str;
    /// Timeout for the next attempt.
    fn next_timeout_seconds(&self, warm: u64) -> u64 {
        warm
    }
    /// One answer to `request`, reporting the text so far to `partial` as it streams.
    async fn draft(&self, request: &Request<'_>, partial: Partial<'_>) -> Result<Drafted, Failure>;
}

/// How far one Ask may go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The largest request.
    pub request_bytes: usize,
    /// The largest answer.
    pub response_bytes: usize,
    /// How long one call may take.
    pub timeout_seconds: u64,
    /// Corrections asked of one provider after its first answer.
    pub retries: u16,
}

/// A checked answer and how it was reached.
#[derive(Debug)]
pub struct Asked<T> {
    /// What the caller's checker made of the answer.
    pub value: T,
    /// The provider that gave it.
    pub provider: String,
    /// Every call made, in order, across providers.
    pub calls: Vec<(String, Usage)>,
}

/// Why no checked answer came.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AskError {
    /// No provider is set.
    #[error("Ask has no provider")]
    NoProvider,
    /// The request is over its byte limit.
    #[error("The Ask request exceeds its configured byte limit")]
    TooLarge,
    /// Every provider failed or was refused by the checker; the last reason.
    #[error("Could not draft a checked answer. {0}")]
    NotChecked(String),
}

/// The most characters of a provider's own `cannot` reason shown to a person.
const CANNOT_CHARS: usize = 240;

/// A provider's plain refusal: an answer object whose `cannot` field is a string. Every caller's
/// answer schema offers it (`{"cannot": "why"}`), and a checker takes it as a refusal with no
/// retry and no next provider, whatever else the answer holds. The reason is the provider's
/// text: printable characters only, one line, bounded.
pub fn cannot(text: &str) -> Option<String> {
    let answer: serde_json::Map<String, serde_json::Value> = serde_json::from_str(text).ok()?;
    let reason = answer.get("cannot")?.as_str()?;
    let reason: String = reason
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(CANNOT_CHARS)
        .collect();
    Some(if reason.is_empty() {
        "no reason given".into()
    } else {
        reason
    })
}

/// The answer to give the next try when a provider's answer was not one bounded JSON answer.
const BOUNDED: &str = "Return one bounded JSON answer.";

/// Ask the providers in order. Each gets the request, then up to `limits.retries` corrections
/// with the checker's reason; when one still has no checked answer (or fails), the next provider
/// gets the same request once more. The first answer the checker accepts is returned.
pub async fn ask<T>(
    providers: &[&dyn Drafter],
    request: &Request<'_>,
    limits: &Limits,
    check: impl Fn(&str) -> Result<T, Cow<'static, str>>,
    partial: Partial<'_>,
) -> Result<Asked<T>, AskError> {
    if providers.is_empty() {
        return Err(AskError::NoProvider);
    }
    let mut calls = Vec::new();
    let mut last = String::new();
    for provider in providers {
        // The checker's reason goes with the next try; the first try has none.
        let mut correction: Option<Cow<'static, str>> = None;
        for _ in 0..=limits.retries {
            let mut asking = request.clone();
            asking.correction = correction.as_deref();
            if serde_json::to_vec(&asking).map_or(true, |bytes| bytes.len() > limits.request_bytes)
            {
                return Err(AskError::TooLarge);
            }
            let answer = tokio::time::timeout(
                std::time::Duration::from_secs(
                    provider.next_timeout_seconds(limits.timeout_seconds),
                ),
                provider.draft(&asking, partial),
            )
            .await
            .unwrap_or(Err(Failure::Unavailable));
            match answer {
                Ok(drafted) => {
                    calls.push((provider.name().to_owned(), drafted.usage));
                    if drafted.text.len() > limits.response_bytes {
                        correction = Some(BOUNDED.into());
                        last = BOUNDED.into();
                        continue;
                    }
                    match check(&drafted.text) {
                        Ok(value) => {
                            return Ok(Asked {
                                value,
                                provider: provider.name().to_owned(),
                                calls,
                            });
                        }
                        Err(reason) => {
                            last = reason.to_string();
                            correction = Some(reason);
                        }
                    }
                }
                Err(Failure::Invalid) => {
                    correction = Some(BOUNDED.into());
                    last = BOUNDED.into();
                }
                // Declined, cut off or unreachable: this provider will not do better on a
                // correction; the next one gets its turn.
                Err(failure) => {
                    last = failure.to_string();
                    break;
                }
            }
        }
    }
    Err(AskError::NotChecked(last))
}

#[cfg(test)]
mod tests;
