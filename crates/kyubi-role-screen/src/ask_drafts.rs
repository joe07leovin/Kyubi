//! What every screen Ask shares: the site's reviewed providers (`[ask]` in site.toml) and the
//! front door's bounded store of drafts, each its caller's alone. A draft is never kept by
//! itself; a person uses it.

use kyubi_engine_api as api;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The part of the site's `[ask]` settings every asking feature reads.
#[derive(Debug, Deserialize)]
struct AskSettings {
    provider: String,
    #[serde(default)]
    fallback: Option<String>,
    providers: BTreeMap<String, kyubi_ask_contract::factory::Reviewed>,
    limits: AskLimits,
}

#[derive(Debug, Deserialize)]
struct AskLimits {
    sentence_bytes: usize,
    request_bytes: usize,
    response_bytes: usize,
    timeout_seconds: u64,
    retries: u16,
    /// Longest refusal reason kept from a provider, in characters.
    #[serde(default = "cannot_chars")]
    cannot_chars: usize,
}

/// Today's default: a provider's refusal reason, in characters.
fn cannot_chars() -> usize {
    240
}

#[derive(Debug, Deserialize)]
struct SiteFile {
    ask: Option<AskSettings>,
}

/// The site's drafting providers (first, then the fallback) and limits, for `sentence`.
///
/// # Errors
/// Ask is not set up, its settings are invalid, a provider cannot be reached, or the sentence
/// is empty or over the limit.
pub(crate) fn providers(
    config: &Path,
    sentence: &str,
    credentials: &dyn kyubi_credentials::CredentialProvider,
    factory: &dyn kyubi_ask_contract::factory::Factory,
) -> Result<
    (
        Vec<Box<dyn kyubi_ask_contract::Drafter>>,
        kyubi_ask_contract::Limits,
    ),
    String,
> {
    let base = config.parent().unwrap_or(Path::new("."));
    let limit = kyubi_collector::settings::bootstrap()
        .runtime
        .runtime_input_max_bytes;
    let bytes = kyubi_fs::read_bounded(&base.join("site.toml"), limit)
        .map_err(|_| "Ask is not set up here".to_owned())?;
    let site: SiteFile = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|t| toml::from_str(t).ok())
        .ok_or("Invalid Ask site settings")?;
    let ask = site.ask.ok_or("Ask is not set up here")?;
    if sentence.trim().is_empty() || sentence.len() > ask.limits.sentence_bytes {
        return Err("Enter a sentence within the configured byte limit".into());
    }
    let mut providers = Vec::new();
    for name in std::iter::once(ask.provider.as_str()).chain(ask.fallback.as_deref()) {
        let (drafter, _) = factory
            .drafter(kyubi_ask_contract::factory::Selection {
                reviewed: &ask.providers,
                name,
                base,
                file_bytes: limit,
                credentials,
                request_bytes: ask.limits.request_bytes,
                response_bytes: ask.limits.response_bytes,
            })
            .map_err(|e| format!("{e:#}"))?;
        providers.push(drafter);
    }
    Ok((
        providers,
        kyubi_ask_contract::Limits {
            request_bytes: ask.limits.request_bytes,
            response_bytes: ask.limits.response_bytes,
            timeout_seconds: ask.limits.timeout_seconds,
            retries: ask.limits.retries,
            cannot_chars: ask.limits.cannot_chars,
        },
    ))
}

struct Entry {
    owner: api::Caller,
    view: api::SchemaDraftView,
    started: Instant,
}

/// A front door's drafts of one kind, bounded: the oldest goes first.
pub(crate) struct Drafts {
    kind: &'static str,
    pub(crate) config: PathBuf,
    pub(crate) credentials: Arc<dyn kyubi_credentials::CredentialProvider>,
    pub(crate) factory: Arc<dyn kyubi_ask_contract::factory::Factory>,
    drafts: Arc<Mutex<BTreeMap<String, Entry>>>,
    next: AtomicU64,
    max: usize,
}

fn ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

impl Drafts {
    pub(crate) fn new(
        kind: &'static str,
        config: PathBuf,
        credentials: Arc<dyn kyubi_credentials::CredentialProvider>,
        factory: Arc<dyn kyubi_ask_contract::factory::Factory>,
        max: usize,
    ) -> Self {
        Self {
            kind,
            config,
            credentials,
            factory,
            drafts: Arc::default(),
            next: AtomicU64::new(1),
            max,
        }
    }

    /// The sentence, trimmed, or a refusal when it is empty or holds control characters.
    pub(crate) fn sentence(text: &str) -> Result<String, api::Error> {
        let text = text.trim().to_owned();
        if text.is_empty() || text.chars().any(char::is_control) {
            return Err(api::Error::InvalidRequest);
        }
        Ok(text)
    }

    /// Start drafting `sentence` with `work` (the drafted text and its provider, or why not).
    pub(crate) fn start(
        &self,
        caller: &api::Caller,
        sentence: String,
        work: impl Future<Output = Result<(String, String), String>> + Send + 'static,
    ) -> Result<api::JobHandle, api::Error> {
        let id = format!(
            "{}-{}",
            self.kind,
            self.next.fetch_add(1, Ordering::Relaxed)
        );
        let handle = api::JobHandle {
            id: api::Name::new(id.clone())?,
        };
        {
            let mut drafts = self.drafts.lock().map_err(|_| api::Error::Unavailable)?;
            while drafts.len() >= self.max {
                let Some(oldest) = drafts.keys().next().cloned() else {
                    break;
                };
                drafts.remove(&oldest);
            }
            drafts.insert(
                id.clone(),
                Entry {
                    owner: caller.clone(),
                    view: api::SchemaDraftView {
                        sentence,
                        state: api::AskState::Drafting,
                        text: None,
                        provider: None,
                        elapsed_ms: 0,
                        problem: None,
                    },
                    started: Instant::now(),
                },
            );
        }
        let drafts = self.drafts.clone();
        tokio::spawn(async move {
            let result = work.await;
            if let Ok(mut drafts) = drafts.lock()
                && let Some(entry) = drafts.get_mut(&id)
            {
                entry.view.elapsed_ms = ms(entry.started);
                match result {
                    Ok((text, provider)) => {
                        entry.view.state = api::AskState::Ready;
                        entry.view.text = Some(text);
                        entry.view.provider = Some(provider);
                    }
                    Err(problem) => {
                        entry.view.state = api::AskState::Failed;
                        entry.view.problem = Some(problem);
                    }
                }
            }
        });
        Ok(handle)
    }

    /// The draft as it stands; another caller's draft is not found.
    pub(crate) fn get(
        &self,
        caller: &api::Caller,
        job: &api::JobHandle,
    ) -> Result<api::SchemaDraftView, api::Error> {
        let drafts = self.drafts.lock().map_err(|_| api::Error::Unavailable)?;
        let entry = drafts
            .get(job.id.as_str())
            .filter(|e| e.owner == *caller)
            .ok_or(api::Error::NotFound)?;
        let mut view = entry.view.clone();
        if view.state == api::AskState::Drafting {
            view.elapsed_ms = ms(entry.started);
        }
        Ok(view)
    }
}
