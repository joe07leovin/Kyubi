//! Ask's setup and uploads behind the front door. Choosing a provider is held from review to
//! apply like a set-up edit: checked on the site settings it was made on when reviewed and again
//! when its job writes it, after its access record is sealed. The key goes to the secret store
//! only: never into a reply, a log line, an access record or a file but the store's own.
//! An upload's access record is sealed before it is kept.
use super::{Ports, Work};
use crate::ask_setup;
use async_trait::async_trait;
use kyubi_engine_api as api;
use sha2::{Digest as _, Sha256};

fn settings(ports: &Ports) -> Result<ask_setup::Settings, api::Error> {
    ask_setup::Settings::load(&ports.config).map_err(|e| {
        tracing::warn!("ask setup: {e:#}");
        api::Error::Unavailable
    })
}

impl Ports {
    pub(super) fn ask_setup_view(&self) -> Result<api::AskSetupView, api::Error> {
        ask_setup::view(&self.config, &settings(self)?)
    }

    fn ask_setup_review_now(
        &self,
        caller: &api::Caller,
        change: api::AskSetupChange,
    ) -> Result<api::ReviewResult, api::Error> {
        let person = caller.person.as_ref().ok_or(api::Error::Unauthorized)?;
        ask_setup::check(&self.config, &settings(self)?, &change)?;
        let view = *change.view.0.as_bytes();
        let now = (self.now)().get();
        // The digest binds who, which view, which provider and when; a key is bound by its own
        // digest only, so the review digest says nothing about it.
        let mut hasher = Sha256::new();
        hasher.update(view);
        hasher.update(person.as_str().as_bytes());
        hasher.update(format!("{:?}", change.provider).as_bytes());
        if let Some(key) = &change.key {
            hasher.update(Sha256::digest(key.0.as_bytes()));
        }
        hasher.update(now.to_be_bytes());
        self.pend(
            hasher.finalize().into(),
            caller,
            api::Group::SetUp,
            Work::AskSetup {
                view,
                provider: change.provider,
                key: change.key,
            },
        )
    }
}

#[async_trait]
impl api::AskSetup for Ports {
    async fn review(
        &self,
        caller: &api::Caller,
        change: api::AskSetupChange,
    ) -> Result<api::ReviewResult, api::Error> {
        let me = self.me.upgrade().ok_or(api::Error::Unavailable)?;
        let caller = caller.clone();
        tokio::task::spawn_blocking(move || me.ask_setup_review_now(&caller, change))
            .await
            .map_err(|_| api::Error::Unavailable)?
    }

    async fn apply(
        &self,
        caller: &api::Caller,
        reviewed: api::Apply,
    ) -> Result<api::JobHandle, api::Error> {
        let (pending, accepted) = self.take(caller, &reviewed, api::Group::SetUp)?;
        let Work::AskSetup {
            view,
            provider,
            key,
        } = pending.work
        else {
            return Err(api::Error::UnknownReview);
        };
        let by = caller
            .person
            .as_ref()
            .ok_or(api::Error::Unauthorized)?
            .as_str()
            .to_owned();
        self.submit(caller, api::Group::SetUp, accepted, move |me| {
            ask_setup::apply(&me.config, &settings(me)?, view, provider, key.as_ref())?;
            tracing::info!("Ask's provider set to {provider:?} by {by}");
            Ok(())
        })
        .await
    }
}

#[async_trait]
impl api::AskUploads for Ports {
    async fn upload(
        &self,
        caller: &api::Caller,
        upload: api::Upload,
    ) -> Result<api::UploadView, api::Error> {
        let by = caller
            .person
            .as_ref()
            .ok_or(api::Error::Unauthorized)?
            .as_str()
            .to_owned();
        let bounds = settings(self)?.uploads;
        ask_setup::check_upload(&upload, &bounds)?;
        self.seal(caller, api::Group::Context).await?;
        let me = self.me.upgrade().ok_or(api::Error::Unavailable)?;
        tokio::task::spawn_blocking(move || {
            let _one = me.uploads.lock().map_err(|_| api::Error::Unavailable)?;
            ask_setup::keep_upload(
                &me.config,
                &bounds,
                &upload,
                &by,
                (me.now)().get(),
                me.document_storage_budget(),
            )
        })
        .await
        .map_err(|_| api::Error::Unavailable)?
    }
}
