//! The packages that came with the program behind the front door, after the first run as in it:
//! offered as their cards, installed by a reviewed change (the set-up group's rights; its access
//! record names who) as a job, through the same pinned install as the first run, one result per
//! package, every refusal or failure logged with its reason. Only packages that came with the
//! program are installed here.
use super::{Ports, Work};
use async_trait::async_trait;
use kyubi_engine_api as api;
use kyubi_front_door::{Outcome, PluginResult, Plugins};
use sha2::{Digest as _, Sha256};
use std::sync::{Arc, Mutex};

/// The packages beside the program, when it has them, and the last install of some.
#[derive(Default)]
pub(crate) struct Packages {
    bundled: Mutex<Option<Arc<dyn Plugins>>>,
    /// Whether an install runs, and each package's result of the last one.
    last: Mutex<(bool, Vec<api::InstallResultView>)>,
}

fn outcome(outcome: Outcome) -> api::InstallOutcome {
    match outcome {
        Outcome::Waiting => api::InstallOutcome::Waiting,
        Outcome::Installed => api::InstallOutcome::Installed,
        Outcome::AlreadyInstalled => api::InstallOutcome::AlreadyInstalled,
        Outcome::Refused => api::InstallOutcome::Refused,
        Outcome::Failed => api::InstallOutcome::Failed,
    }
}

impl Ports {
    /// Offer the packages beside the program (set by the composition root).
    pub(crate) fn offer_packages(&self, bundled: Arc<dyn Plugins>) {
        if let Ok(mut slot) = self.packages.bundled.lock() {
            *slot = Some(bundled);
        }
    }

    fn bundled(&self) -> Result<Option<Arc<dyn Plugins>>, api::Error> {
        Ok(self
            .packages
            .bundled
            .lock()
            .map_err(|_| api::Error::Unavailable)?
            .clone())
    }

    pub(super) fn packages_view(&self) -> Result<api::PackagesView, api::Error> {
        let bundled = match self.bundled()? {
            Some(plugins) => plugins.offer().map_err(|e| {
                tracing::warn!("the packages that came with the program cannot be offered: {e}");
                api::Error::Unavailable
            })?,
            None => Vec::new(),
        };
        let mut hasher = Sha256::new();
        for card in &bundled {
            hasher.update(card.id.as_bytes());
            hasher.update([0]);
            hasher.update(card.version.as_bytes());
            hasher.update([0, u8::from(card.installed)]);
        }
        let (installing, last) = self
            .packages
            .last
            .lock()
            .map_err(|_| api::Error::Unavailable)?
            .clone();
        Ok(api::PackagesView {
            view: api::Digest(kyubi_core::Hash32::from_bytes(hasher.finalize().into())),
            bundled: bundled
                .into_iter()
                .map(|c| api::BundledPackageView {
                    id: c.id,
                    title: c.title,
                    version: c.version,
                    group: c.group,
                    description: c.description,
                    icon: c.icon,
                    tags: c.tags,
                    suggested: c.ticked && !c.installed,
                    installed: c.installed,
                })
                .collect(),
            installing,
            last,
        })
    }

    fn packages_review_now(
        &self,
        caller: &api::Caller,
        change: api::PackagesChange,
    ) -> Result<api::ReviewResult, api::Error> {
        let person = caller.person.as_ref().ok_or(api::Error::Unauthorized)?;
        let view = self.packages_view()?;
        if change.view != view.view {
            return Err(api::Error::Conflict);
        }
        if view.installing {
            return Err(api::Error::TryLater);
        }
        // Each once, each one that came with the program.
        let mut seen = std::collections::BTreeSet::new();
        if change.install.is_empty()
            || !change
                .install
                .iter()
                .all(|id| seen.insert(id) && view.bundled.iter().any(|b| &b.id == id))
        {
            return Err(api::Error::InvalidRequest);
        }
        let now = (self.now)().get();
        let mut hasher = Sha256::new();
        hasher.update(view.view.0.as_bytes());
        hasher.update(person.as_str().as_bytes());
        for id in &change.install {
            hasher.update(id.as_bytes());
            hasher.update([0]);
        }
        hasher.update(now.to_be_bytes());
        self.pend(
            hasher.finalize().into(),
            caller,
            api::Group::SetUp,
            Work::Packages {
                view: view.view,
                ids: change.install,
            },
        )
    }

    /// Install `ids`, each result kept as it comes and logged; the install held by this one.
    fn install_packages(&self, view: api::Digest, ids: &[String]) -> Result<(), api::Error> {
        let plugins = self.bundled()?.ok_or(api::Error::NotFound)?;
        {
            let mut last = self
                .packages
                .last
                .lock()
                .map_err(|_| api::Error::Unavailable)?;
            if last.0 {
                return Err(api::Error::TryLater);
            }
            // Chosen on what was offered then: refused if that changed meanwhile.
            drop(last);
            if self.packages_view()?.view != view {
                return Err(api::Error::Conflict);
            }
            last = self
                .packages
                .last
                .lock()
                .map_err(|_| api::Error::Unavailable)?;
            *last = (
                true,
                ids.iter()
                    .map(|id| api::InstallResultView {
                        id: id.clone(),
                        result: api::InstallOutcome::Waiting,
                        reason: None,
                    })
                    .collect(),
            );
        }
        let mut record = |result: PluginResult| {
            kyubi_front_door::log_install("packages", &result);
            if let Ok(mut last) = self.packages.last.lock()
                && let Some(entry) = last
                    .1
                    .iter_mut()
                    .find(|e| e.id == result.id && e.result == api::InstallOutcome::Waiting)
            {
                entry.result = outcome(result.result);
                entry.reason = result.reason;
            }
        };
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            plugins.install(ids, &mut record);
        }));
        let reason = if ran.is_err() {
            tracing::error!("packages: the install stopped unexpectedly");
            "the install stopped before this package"
        } else {
            "the installer gave no result for this package"
        };
        let mut last = self
            .packages
            .last
            .lock()
            .map_err(|_| api::Error::Unavailable)?;
        for entry in &mut last.1 {
            if entry.result == api::InstallOutcome::Waiting {
                tracing::warn!(package = %entry.id, "packages: package not installed: {reason}");
                entry.result = api::InstallOutcome::Failed;
                entry.reason = Some(reason.to_owned());
            }
        }
        last.0 = false;
        Ok(())
    }
}

#[async_trait]
impl api::Packages for Ports {
    async fn review(
        &self,
        caller: &api::Caller,
        change: api::PackagesChange,
    ) -> Result<api::ReviewResult, api::Error> {
        let me = self.me.upgrade().ok_or(api::Error::Unavailable)?;
        let caller = caller.clone();
        tokio::task::spawn_blocking(move || me.packages_review_now(&caller, change))
            .await
            .map_err(|_| api::Error::Unavailable)?
    }

    async fn apply(
        &self,
        caller: &api::Caller,
        reviewed: api::Apply,
    ) -> Result<api::JobHandle, api::Error> {
        let pending = self.take(caller, &reviewed, api::Group::SetUp)?;
        let Work::Packages { view, ids } = pending.work else {
            return Err(api::Error::UnknownReview);
        };
        let by = caller
            .person
            .as_ref()
            .ok_or(api::Error::Unauthorized)?
            .as_str()
            .to_owned();
        self.submit(caller, api::Group::SetUp, move |me| {
            tracing::info!("packages: {} chosen by {by}", ids.len());
            me.install_packages(view, &ids)
        })
        .await
    }
}
