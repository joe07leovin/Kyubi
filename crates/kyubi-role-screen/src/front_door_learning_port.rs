//! Learning changes behind the front door's learning port, held from review to apply like the
//! rules: train a pack's next version, approve or refuse a version. Checked on the view it was
//! made on when reviewed and again when its job runs, after its access record is sealed; the
//! results (version, run, decision) are sealed in the learning log, from which the engine is
//! rebuilt. A rule may use a version only once approved.
use super::{Ports, Work};
use async_trait::async_trait;
use kyubi_engine_api as api;
use kyubi_learning::Refused;
use sha2::{Digest as _, Sha256};

fn refused(why: Refused) -> api::Error {
    match why {
        Refused::UnknownPack | Refused::UnknownModel => api::Error::NotFound,
        Refused::AlreadyDecided => api::Error::Conflict,
        Refused::NotApproved | Refused::NotTrained(_) => api::Error::InvalidRequest,
    }
}

impl Ports {
    pub(super) fn learning_view(&self) -> Result<api::LearningView, api::Error> {
        let prepared = self.prepared()?;
        let units = crate::front_door_learning::units(&prepared.rows, prepared.ontology.units());
        self.reads
            .with_learning(|learning| {
                crate::front_door_learning::view(&learning.engine.look(), &units, &prepared.rows)
            })
            .ok_or(api::Error::Unavailable)
    }

    /// Check a change on the view it names and on what the engine holds now.
    fn learning_check(&self, change: &api::LearningChangeRequest) -> Result<(), api::Error> {
        let view = self.learning_view()?;
        if change.candidate.digest != view.view {
            return Err(api::Error::Conflict);
        }
        let id = change.candidate.id.as_str();
        match (change.resource, &change.change) {
            (api::LearningResource::Pack, api::LearningChange::Answer { seq, .. }) => {
                let sample = view
                    .packs
                    .iter()
                    .find(|p| p.id == id)
                    .into_iter()
                    .flat_map(|p| &p.ranges)
                    .filter_map(|r| r.display.as_ref())
                    .flat_map(|d| &d.outside)
                    .find(|s| s.seq == *seq)
                    .ok_or(api::Error::NotFound)?;
                if sample.fault.is_some() {
                    return Err(api::Error::Conflict);
                }
            }
            (api::LearningResource::Pack, api::LearningChange::Train {}) => {
                let pack = view
                    .packs
                    .iter()
                    .find(|p| p.id == id)
                    .ok_or(api::Error::NotFound)?;
                // Ranges and curves learn as readings arrive; only models are trained.
                let learns_alone = [
                    kyubi_learning::Kind::NormalRange,
                    kyubi_learning::Kind::RelationCurve,
                ]
                .map(crate::front_door_learning::kind);
                if learns_alone.contains(&pack.kind.as_str()) {
                    return Err(api::Error::InvalidRequest);
                }
            }
            (
                api::LearningResource::Model,
                api::LearningChange::Approve {} | api::LearningChange::Refuse {},
            ) => {
                let version = view
                    .packs
                    .iter()
                    .flat_map(|p| &p.versions)
                    .find(|v| v.id == id)
                    .ok_or(api::Error::NotFound)?;
                if version.decision.is_some() {
                    return Err(api::Error::Conflict);
                }
            }
            _ => return Err(api::Error::InvalidRequest),
        }
        Ok(())
    }

    fn learning_review_now(
        &self,
        caller: &api::Caller,
        change: api::LearningChangeRequest,
    ) -> Result<api::ReviewResult, api::Error> {
        let person = caller.person.as_ref().ok_or(api::Error::Unauthorized)?;
        self.learning_check(&change)?;
        let now = (self.now)().get();
        let mut hasher = Sha256::new();
        hasher.update(change.candidate.digest.0.as_bytes());
        hasher.update(person.as_str().as_bytes());
        hasher.update(serde_json::to_vec(&change).map_err(|_| api::Error::InvalidRequest)?);
        hasher.update(now.to_be_bytes());
        let key: [u8; 32] = hasher.finalize().into();
        self.pend(key, caller, api::Group::Context, Work::Learning(change))
    }

    /// Do the change and seal what it made in the learning log.
    fn learning_apply_now(
        &self,
        person: &str,
        change: &api::LearningChangeRequest,
    ) -> Result<(), api::Error> {
        self.learning_check(change)?;
        let now = (self.now)().get();
        let id = change.candidate.id.as_str();
        self.learning.seal_if(
            || {
                let records = self
                    .reads
                    .with_learning(|learning| {
                        match change.change {
                            api::LearningChange::Answer { seq, fault } => {
                                learning.engine.answer(id, seq, fault, person, now)
                            }
                            api::LearningChange::Train {} => {
                                learning.engine.train(id, now).map(|_| ())
                            }
                            api::LearningChange::Approve {} => {
                                learning.engine.decide(id, true, person, now)
                            }
                            api::LearningChange::Refuse {} => {
                                learning.engine.decide(id, false, person, now)
                            }
                        }
                        .map_err(refused)?;
                        Ok::<_, api::Error>(learning.engine.take())
                    })
                    .ok_or(api::Error::Unavailable)??;
                let sealed = records
                    .iter()
                    .map(kyubi_core::Record::of)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| api::Error::Unavailable)?;
                Ok((sealed, ()))
            },
            |e| {
                tracing::warn!("learning: the learning log: {e:#}");
                api::Error::Unavailable
            },
        )
    }
}

#[async_trait]
impl api::Learning for Ports {
    async fn review(
        &self,
        caller: &api::Caller,
        change: api::LearningChangeRequest,
    ) -> Result<api::ReviewResult, api::Error> {
        let me = self.me.upgrade().ok_or(api::Error::Unavailable)?;
        let caller = caller.clone();
        tokio::task::spawn_blocking(move || me.learning_review_now(&caller, change))
            .await
            .map_err(|_| api::Error::Unavailable)?
    }

    async fn apply(
        &self,
        caller: &api::Caller,
        reviewed: api::Apply,
    ) -> Result<api::JobHandle, api::Error> {
        let pending = self.take(caller, &reviewed, api::Group::Context)?;
        let Work::Learning(change) = pending.work else {
            return Err(api::Error::UnknownReview);
        };
        let person = caller
            .person
            .as_ref()
            .ok_or(api::Error::Unauthorized)?
            .as_str()
            .to_owned();
        self.submit(caller, api::Group::Context, move |me| {
            me.learning_apply_now(&person, &change)
        })
        .await
    }
}
