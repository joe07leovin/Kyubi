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
        let approval_required = self.book()?.check(&self.config, person.as_str(), &change)?;
        let now = (self.now)().get();
        let mut hasher = Sha256::new();
        hasher.update(change.candidate.digest.0.as_bytes());
        hasher.update(person.as_str().as_bytes());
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
        let (pending, accepted) = self.take(caller, &reviewed, api::Group::Context)?;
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
        self.submit(caller, api::Group::Context, accepted, move |me| {
            book.record(&me.definitions, &person, &change, (me.now)().get())
        })
        .await
    }
}
