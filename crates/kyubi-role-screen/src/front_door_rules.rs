//! Rule changes behind the front door's rules port. The rule book belongs to the rules role
//! (kyubi-base's RuleBook port): this file only holds a reviewed change until it is applied,
//! like set-up and mapping. A change is checked on the view it was made on when it is
//! reviewed, checked again when its job runs, and sealed as a record by the rule book; the
//! person who asked for a version cannot approve it alone.
use super::{Ports, Work};
use async_trait::async_trait;
use kyubi_engine_api as api;
use sha2::{Digest as _, Sha256};
use std::sync::Arc;

impl Ports {
    /// The rule book, or `Unsupported` when no installed role keeps rules.
    pub(super) fn book(&self) -> Result<Arc<dyn kyubi_base::role::RuleBook>, api::Error> {
        self.rule_book
            .lock()
            .map_err(|_| api::Error::Unavailable)?
            .clone()
            .ok_or(api::Error::Unsupported)
    }

    #[cfg(test)]
    pub(super) fn use_rule_book(&self, book: Arc<dyn kyubi_base::role::RuleBook>) {
        if let Ok(mut held) = self.rule_book.lock() {
            *held = Some(book);
        }
    }

    pub(super) fn rule_review_now(
        &self,
        caller: &api::Caller,
        change: api::RuleChangeRequest,
    ) -> Result<api::ReviewResult, api::Error> {
        let person = caller.person.as_ref().ok_or(api::Error::Unauthorized)?;
        let book = self.book()?;
        let approval_required = book.check(&self.config, person.as_str(), &change)?;
        // A version is approved only when its sentence names nothing red, the same check the
        // screen shows: the engine refuses it, not only the screen's button.
        if let Some(sentence) = sent_sentence(&*book, &self.config, &change)?
            && !self.rule_names(&sentence)?.errors.is_empty()
        {
            return Err(api::Reason::RuleNamesUnknown.into());
        }
        let now = (self.now)().get();
        let mut hasher = Sha256::new();
        hasher.update(change.candidate.digest.0.as_bytes());
        hasher.update(person.as_str().as_bytes());
        // shape: a change that cannot be written as JSON.
        hasher.update(serde_json::to_vec(&change).map_err(|_| api::Error::InvalidRequest)?);
        hasher.update(now.to_be_bytes());
        let key: [u8; 32] = hasher.finalize().into();
        let reviewed = self.pend(
            key,
            caller,
            api::Group::Context,
            Work::Rule {
                change,
                approval_required,
            },
        )?;
        Ok(match reviewed {
            api::ReviewResult::Ready(review) => api::ReviewResult::Ready(api::Review {
                approval_required,
                signing: None,
                ..review
            }),
            other => other,
        })
    }
}

#[async_trait]
impl api::Rules for Ports {
    async fn review(
        &self,
        caller: &api::Caller,
        change: api::RuleChangeRequest,
    ) -> Result<api::ReviewResult, api::Error> {
        let me = self.me.upgrade().ok_or(api::Error::Unavailable)?;
        let caller = caller.clone();
        tokio::task::spawn_blocking(move || me.rule_review_now(&caller, change))
            .await
            .map_err(|_| api::Error::Unavailable)?
    }

    async fn apply(
        &self,
        caller: &api::Caller,
        reviewed: api::Apply,
    ) -> Result<api::JobHandle, api::Error> {
        let pending = self.take(caller, &reviewed, api::Group::Context)?;
        let Work::Rule {
            change,
            approval_required,
        } = pending.work
        else {
            return Err(api::Error::UnknownReview);
        };
        if approval_required {
            return Err(api::Error::ApprovalRequired);
        }
        let person = caller
            .person
            .as_ref()
            .ok_or(api::Error::Unauthorized)?
            .as_str()
            .to_owned();
        let book = self.book()?;
        self.submit(caller, api::Group::Context, move |me| {
            let sentence = sent_sentence(&*book, &me.config, &change)?;
            let names = sentence
                .as_deref()
                .map(|s| me.rule_names(s))
                .transpose()?
                .unwrap_or_default();
            if !names.errors.is_empty() {
                return Err(api::Reason::RuleNamesUnknown.into());
            }
            book.record(&me.definitions, &person, &change, (me.now)().get())?;
            // Approved with names the model does not have yet: Kyubi holds it until they exist.
            if !names.waiting_for.is_empty() {
                book.hold(
                    &me.definitions,
                    change.candidate.id.as_str(),
                    &names.waiting_for,
                    (me.now)().get(),
                )?;
            }
            Ok(())
        })
        .await
    }
}

/// The sentence of the version `change` approves (Send), or None for any other change.
fn sent_sentence(
    book: &dyn kyubi_base::role::RuleBook,
    config: &std::path::Path,
    change: &api::RuleChangeRequest,
) -> Result<Option<String>, api::Error> {
    let api::RuleChange::Send { version } = &change.change else {
        return Ok(None);
    };
    let view = book.rule(config, change.candidate.id.as_str())?;
    Ok(match &view.proposed {
        Some(p) if p.version == *version => Some(p.asked.clone()),
        _ if view.version == *version => view.asked.map(|a| a.sentence),
        _ => None,
    })
}

impl Ports {
    /// Start every rule Kyubi holds whose tags are all in the model now; each start is sealed.
    pub(crate) fn wake_waiting_rules(&self) -> Result<usize, api::Error> {
        let Ok(book) = self.book() else {
            return Ok(0);
        };
        let rules = book.rules(&self.config, usize::MAX)?;
        let waiting: Vec<_> = rules
            .items
            .into_iter()
            .filter(|r| r.state == api::RuleState::Waiting && !r.waiting_for.is_empty())
            .collect();
        if waiting.is_empty() {
            return Ok(0);
        }
        let names = self.model_names()?;
        let mut started = 0;
        for rule in waiting {
            if rule.waiting_for.iter().all(|n| names.contains(n))
                && book.hold(&self.definitions, &rule.id, &[], (self.now)().get())?
            {
                tracing::info!(rule = %rule.id, "a rule held for its tags starts: they are in the model");
                started += 1;
            }
        }
        Ok(started)
    }
}
