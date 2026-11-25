//! Custom schemas behind the front door: the site's schemas, a schema's names, a signal in
//! every schema (all a read side of the definitions log, kyubi-base output_schemas), and a
//! schema change held from review to apply like set-up and mapping, then sealed as a record. A change is checked on the schemas view it was made
//! on when reviewed and again when its job writes it, after its access record is sealed.
use super::{Ports, Work};
use async_trait::async_trait;
use kyubi_collector::output_schemas::{self, ChangeRefused};
use kyubi_context::custom_schema::Signal;
use kyubi_engine_api as api;
use sha2::{Digest as _, Sha256};
use std::num::NonZeroUsize;

fn refused(error: ChangeRefused) -> api::Error {
    match error {
        ChangeRefused::Stale | ChangeRefused::InUse(_) => api::Error::Conflict,
        ChangeRefused::Unknown(_) => api::Error::NotFound,
        ChangeRefused::Invalid(_) => api::Error::InvalidRequest,
        ChangeRefused::Unavailable(reason) => {
            tracing::warn!("schemas: {reason}");
            api::Error::Unavailable
        }
    }
}

fn unavailable(error: anyhow::Error) -> api::Error {
    tracing::warn!("schemas: {error:#}");
    api::Error::Unavailable
}

impl Ports {
    fn site_schemas(&self) -> Result<output_schemas::SiteSchemas, api::Error> {
        output_schemas::site(&self.config).map_err(unavailable)
    }

    fn summary(
        site: &output_schemas::SiteSchemas,
        id: &str,
    ) -> Option<(api::SchemaSummary, String)> {
        let (schema, names, text) = site.schemas.get(id)?;
        Some((
            api::SchemaSummary {
                id: schema.id.clone(),
                title: schema.title.clone(),
                template: schema.template.clone(),
                signals: names.as_ref().ok().map(|n| n.len() as u64),
                outputs: site
                    .outputs
                    .iter()
                    .filter(|(_, s)| s.as_str() == id)
                    .map(|(o, _)| o.clone())
                    .collect(),
                problem: names.as_ref().err().cloned(),
            },
            text.clone(),
        ))
    }

    pub(super) fn schemas_view(&self) -> Result<api::SchemasView, api::Error> {
        let site = self.site_schemas()?;
        Ok(api::SchemasView {
            view: api::Digest(kyubi_core::Hash32::from_bytes(site.view)),
            items: site
                .schemas
                .keys()
                .filter_map(|id| Self::summary(&site, id).map(|(s, _)| s))
                .collect(),
        })
    }

    /// A page of a schema's names; `after` is the count of names already returned.
    pub(super) fn schema_names(
        &self,
        id: &str,
        after: Option<&str>,
        limit: NonZeroUsize,
    ) -> Result<api::SchemaNamesView, api::Error> {
        let site = self.site_schemas()?;
        let (schema, text) = Self::summary(&site, id).ok_or(api::Error::NotFound)?;
        let skip = match after {
            None => 0,
            Some(n) => n.parse::<usize>().map_err(|_| api::Error::InvalidRequest)?,
        };
        let items: Vec<api::SchemaName> = site.schemas[id]
            .1
            .as_ref()
            .map(|names| {
                names
                    .iter()
                    .skip(skip)
                    .take(limit.get())
                    .map(|(name, signal)| api::SchemaName {
                        name: name.to_owned(),
                        signal: api::SignalRef {
                            source: signal.device.clone(),
                            address: signal.address.clone(),
                        },
                    })
                    .collect()
            })
            .unwrap_or_default();
        let total = site.schemas[id].1.as_ref().map_or(0, |n| n.len());
        let shown = skip.saturating_add(items.len());
        Ok(api::SchemaNamesView {
            schema,
            text,
            page: api::Page {
                items,
                next: (shown < total)
                    .then(|| api::Name::new(shown.to_string()))
                    .transpose()?,
            },
        })
    }

    pub(super) fn signal_names(
        &self,
        signal: &api::SignalRef,
    ) -> Result<api::SignalNamesView, api::Error> {
        let site = self.site_schemas()?;
        let key = Signal {
            device: signal.source.clone(),
            address: signal.address.clone(),
        };
        Ok(api::SignalNamesView {
            signal: signal.clone(),
            names: site
                .schemas
                .iter()
                .map(|(id, (_, names, _))| api::SignalName {
                    schema: id.clone(),
                    name: names
                        .as_ref()
                        .ok()
                        .and_then(|n| n.name(&key))
                        .map(str::to_owned),
                })
                .collect(),
        })
    }

    fn schema_review_now(
        &self,
        caller: &api::Caller,
        change: api::SchemaChangeRequest,
    ) -> Result<api::ReviewResult, api::Error> {
        let person = caller.person.as_ref().ok_or(api::Error::Unauthorized)?;
        let id = change.candidate.id.as_str().to_owned();
        let view = *change.candidate.digest.0.as_bytes();
        let put = match change.change {
            api::SchemaChange::Put { text } => Some(text),
            api::SchemaChange::Remove {} => None,
        };
        let now = (self.now)().get();
        output_schemas::check(
            &self.config,
            &view,
            &id,
            put.as_deref(),
            person.as_str(),
            now,
        )
        .map_err(refused)?;
        let mut hasher = Sha256::new();
        hasher.update(view);
        hasher.update(person.as_str().as_bytes());
        hasher.update(id.as_bytes());
        hasher.update(put.as_deref().unwrap_or_default().as_bytes());
        hasher.update(now.to_be_bytes());
        self.pend(
            hasher.finalize().into(),
            caller,
            api::Group::Context,
            Work::Schema { view, id, put },
        )
    }
}

#[async_trait]
impl api::Schemas for Ports {
    async fn review(
        &self,
        caller: &api::Caller,
        change: api::SchemaChangeRequest,
    ) -> Result<api::ReviewResult, api::Error> {
        let me = self.me.upgrade().ok_or(api::Error::Unavailable)?;
        let caller = caller.clone();
        tokio::task::spawn_blocking(move || me.schema_review_now(&caller, change))
            .await
            .map_err(|_| api::Error::Unavailable)?
    }

    async fn apply(
        &self,
        caller: &api::Caller,
        reviewed: api::Apply,
    ) -> Result<api::JobHandle, api::Error> {
        let (pending, accepted) = self.take(caller, &reviewed, api::Group::Context)?;
        let Work::Schema { view, id, put } = pending.work else {
            return Err(api::Error::UnknownReview);
        };
        let by = caller
            .person
            .as_ref()
            .ok_or(api::Error::Unauthorized)?
            .as_str()
            .to_owned();
        self.submit(caller, api::Group::Context, accepted, move |me| {
            output_schemas::apply(
                &me.definitions,
                &view,
                &id,
                put.as_deref(),
                &by,
                (me.now)().get(),
            )
            .map_err(refused)
        })
        .await
    }
}
