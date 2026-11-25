//! One immutable package-host factory; every capability opens its own process.
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter::ReadCapability,
    adapter_capabilities::*,
    adapter_source::{SourceFailure, SourceOperation, SourcePurpose, SourceResult},
    connection_setup::{SetupAdapter, SetupDraft, SetupReport, SetupReview},
};
use kyubi_core::{DeviceId, Source, SourceError};

use crate::{Error, Host, Phase, Polling, ProcessSource, Session, source::failure};

/// Process purpose controls credential capture; setup never resolves values just
/// to expose a declaration or review local material.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvocationPurpose {
    /// Collect live readings through an owned source session.
    Collect,
    /// Discover addresses and their display metadata in a separate session.
    Browse,
    /// Retrieve historical readings without blocking live collection.
    History,
    /// Inspect or prepare declared settings without resolving collection secrets.
    Setup,
}

type Resolve = dyn Fn(&PackageInstance, Option<&SetupDraft>, InvocationPurpose) -> Result<Host, SourceError>
    + Send
    + Sync;

/// Composition supplies verified launch resolution, never a protocol dispatch table.
#[derive(Clone)]
pub struct Factory {
    controls: Option<kyubi_adapter_contract::fault_control::FaultControls>,
    budgets: std::sync::Arc<crate::pacing::Budgets>,
    resolve: std::sync::Arc<Resolve>,
}
impl Factory {
    /// Capture the composition root's package/runtime resolver without launching anything.
    pub fn new(
        resolve: impl Fn(
            &PackageInstance,
            Option<&SetupDraft>,
            InvocationPurpose,
        ) -> Result<Host, SourceError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            controls: None,
            budgets: Default::default(),
            resolve: std::sync::Arc::new(resolve),
        }
    }

    /// Install one host policy and shared device-address budget for every capability.
    pub fn with_fault_controls(
        mut self,
        controls: kyubi_adapter_contract::fault_control::FaultControls,
    ) -> Self {
        self.controls = Some(controls);
        self
    }

    /// Resolve a reviewed process host for the given package invocation.
    pub fn host(
        &self,
        instance: &PackageInstance,
        settings: Option<&SetupDraft>,
        purpose: InvocationPurpose,
    ) -> Result<Host, SourceError> {
        let mut host = (self.resolve)(instance, settings, purpose)?;
        if host.package.manifest.id != instance.adapter
            || host.package.manifest.version != instance.version
            || host.package.digest != instance.digest
        {
            return Err(failure(Error::Configuration));
        }
        if let Some(controls) = self.controls {
            host.controls = Some(controls);
            if matches!(
                purpose,
                InvocationPurpose::Collect | InvocationPurpose::History
            ) {
                controls
                    .validate_source(&instance.id, &instance.policy)
                    .map_err(|e| SourceError::Configuration(e.into()))?;
                let address = kyubi_adapter_contract::device_identity::address(
                    &host.package.manifest.setup,
                    settings.ok_or_else(|| {
                        SourceError::Configuration(
                            "Device identity requires captured connection settings".into(),
                        )
                    })?,
                    instance.policy.device_address.as_deref(),
                )
                .map_err(|e| SourceError::Configuration(e.into()))?;
                host.read_gate = Some(
                    self.budgets
                        .register(
                            address,
                            // The normal rate; a collecting source sets its onboarding rate.
                            instance
                                .policy
                                .read_interval(controls.min_read_interval_ms, u64::MAX),
                        )
                        .map_err(failure)?,
                );
            }
        }
        Ok(host)
    }

    /// Resolve a host admitted for this capability invocation.
    pub async fn capability_host(
        &self,
        instance: &PackageInstance,
        settings: Option<&SetupDraft>,
        purpose: InvocationPurpose,
    ) -> Result<Host, SourceError> {
        let factory = self.clone();
        let instance = instance.clone();
        let settings = settings.cloned();
        // Pin verification and credential capture may touch disk. Independent
        // capability sessions must not block the live executor while preparing.
        // Cancellation leaves only bounded preparation, never a detached child.
        tokio::task::spawn_blocking(move || factory.host(&instance, settings.as_ref(), purpose))
            .await
            .map_err(|_| SourceError::Configuration("Package preparation task failed".into()))?
    }

    async fn open(
        &self,
        definition: &SourceDefinition,
        capability: ReadCapability,
        purpose: SourcePurpose,
    ) -> Result<Session, SourceError> {
        let connection = &definition.connection;
        let host = self
            .capability_host(
                &definition.instance(),
                Some(&connection.settings),
                match purpose {
                    SourcePurpose::Collect => InvocationPurpose::Collect,
                    SourcePurpose::Browse => InvocationPurpose::Browse,
                    SourcePurpose::History => InvocationPurpose::History,
                },
            )
            .await?;
        if !host.package.manifest.capabilities.contains(&capability) {
            return Err(failure(Error::Rejected(SourceFailure::Unsupported)));
        }
        let mut session = host.start().await.map_err(failure)?;
        session
            .open_for(
                DeviceId::new(&connection.id).map_err(|_| failure(Error::Configuration))?,
                connection.settings.clone(),
                if purpose == SourcePurpose::History {
                    connection.channels.clone()
                } else {
                    Vec::new()
                },
                purpose,
            )
            .await
            .map_err(failure)?;
        Ok(session)
    }
}

impl SourceFactory for Factory {
    fn source(
        &self,
        definition: &SourceDefinition,
        context: SourceContext,
    ) -> Result<Box<dyn Source>, SourceError> {
        let connection = &definition.connection;
        Ok(Box::new(
            ProcessSource::new(
                self.host(
                    &definition.instance(),
                    Some(&connection.settings),
                    InvocationPurpose::Collect,
                )?,
                DeviceId::new(&connection.id).map_err(|_| failure(Error::Configuration))?,
                connection.settings.clone(),
                connection.channels.clone(),
                context.run,
                Polling {
                    interval_ms: connection.policy.interval_ms,
                    reconnect_ms: connection.policy.reconnect_ms,
                    outage_heartbeat_ms: connection.policy.outage_heartbeat_ms,
                },
            )?
            .with_read_policy(connection.policy.clone())?
            .with_lifecycle(context.lifecycle)
            .with_last_seen(context.last_seen)?
            .with_position(context.position)?
            .with_link_observer(context.observer)
            .with_alarms(context.log, context.alarms),
        ))
    }
}

#[async_trait]
impl BrowseFactory for Factory {
    async fn browse(&self, definition: &SourceDefinition) -> Result<Box<dyn Browse>, SourceError> {
        Ok(Box::new(
            self.open(definition, ReadCapability::Browse, SourcePurpose::Browse)
                .await?,
        ))
    }
}

#[async_trait]
impl Browse for Session {
    async fn page(&mut self, cursor: Option<String>) -> Result<BrowsePage, SourceError> {
        let (channels, issues, next, complete) = self.discover(cursor).await.map_err(failure)?;
        let device = self.device.as_ref().ok_or_else(|| failure(Error::Phase))?;
        let channels = channels
            .into_iter()
            .map(|named| {
                Ok((
                    self.channel(&named.channel, device).map_err(failure)?,
                    named,
                ))
            })
            .collect::<Result<Vec<_>, SourceError>>()?;
        Ok(BrowsePage {
            channels,
            issues,
            next,
            complete,
        })
    }
    async fn close(&mut self) -> Result<(), SourceError> {
        Session::close(self).await.map_err(failure)
    }
}

#[async_trait]
impl HistoryFactory for Factory {
    async fn history(
        &self,
        definition: &SourceDefinition,
    ) -> Result<Box<dyn History>, SourceError> {
        Ok(Box::new(
            self.open(definition, ReadCapability::History, SourcePurpose::History)
                .await?,
        ))
    }
}

#[async_trait]
impl History for Session {
    async fn read(&mut self, query: HistoryQuery) -> Result<HistoryPage, SourceError> {
        if self.phase != Phase::Open || query.start_ms >= query.end_ms {
            return Err(failure(Error::Configuration));
        }
        if !self
            .package
            .manifest
            .capabilities
            .contains(&ReadCapability::History)
        {
            return Err(failure(Error::Rejected(SourceFailure::Unsupported)));
        }
        let device = self.device.clone().ok_or_else(|| failure(Error::Phase))?;
        let channel = self.channel(&query.channel, &device).map_err(failure)?;
        if self.selected.get(&channel.id()) != Some(&channel)
            || self.selection.get(&channel.id()) != Some(&query.channel)
            || query
                .cursor
                .as_ref()
                .is_some_and(|s| s.len() > self.limits.cursor_bytes.get())
        {
            return Err(failure(Error::Configuration));
        }
        let bounds = (query.start_ms, query.end_ms);
        let result = self
            .exchange(SourceOperation::History {
                query: query.clone(),
                limit: self.limits.values.get(),
            })
            .await
            .map_err(failure)?;
        let SourceResult::History { page } = result else {
            return Err(self.rejected(result));
        };
        let invalid = page.samples.len() > self.limits.values.get()
            || page
                .next
                .as_ref()
                .is_some_and(|s| s.len() > self.limits.cursor_bytes.get())
            || (page.complete && page.next.is_some())
            || (page.eligibility != HistoryEligibility::Supported
                && (!page.samples.is_empty() || page.next.is_some() || page.complete))
            || page.samples.iter().any(|s| {
                s.channel.protocol != query.channel.protocol
                    || s.channel.address != query.channel.address
                    || s.channel.settings != query.channel.settings
                    || s.payload.len() > self.limits.payload_bytes.get()
                    || !s
                        .channel
                        .source_channel(&device)
                        .is_ok_and(|observed| crate::payload_shape(observed.encoding, &s.payload))
                    || s.source_time_ms
                        .is_some_and(|t| t < bounds.0 || t >= bounds.1)
                    || (page.complete && s.source_time_ms.is_none())
                    || s.quality
                        .is_some_and(|q| kyubi_core::QualityClass::from_code(q).is_none())
                    || (s.status.is_some() && s.quality.is_none())
            });
        if invalid {
            self.io = None;
            self.phase = Phase::Failed;
            return Err(failure(Error::Protocol));
        }
        Ok(page)
    }
    async fn close(&mut self) -> Result<(), SourceError> {
        Session::close(self).await.map_err(failure)
    }
}

#[async_trait]
impl SetupFactory for Factory {
    async fn setup(&self, instance: &PackageInstance) -> Result<Box<dyn Setup>, SourceError> {
        let host = self
            .capability_host(instance, None, InvocationPurpose::Setup)
            .await?;
        if !host
            .package
            .manifest
            .capabilities
            .contains(&ReadCapability::Setup)
        {
            return Err(failure(Error::Rejected(SourceFailure::Unsupported)));
        }
        let mut session = host.start().await.map_err(failure)?;
        session.device =
            Some(DeviceId::new(&instance.id).map_err(|_| failure(Error::Configuration))?);
        Ok(Box::new(session))
    }
}

impl Session {
    fn protocol_failure(&mut self) -> SourceError {
        self.io = None;
        self.phase = Phase::Failed;
        failure(Error::Protocol)
    }
    fn rejected(&mut self, result: SourceResult) -> SourceError {
        match result {
            SourceResult::Failed { reason } => failure(Error::Rejected(reason)),
            _ => self.protocol_failure(),
        }
    }

    fn setup_settings(&self, settings: &SetupDraft) -> Result<(), SourceError> {
        if self.phase != Phase::Ready {
            return Err(failure(Error::Phase));
        }
        let schema = std::iter::once(&self.package.manifest.setup)
            .chain(self.package.manifest.channel_setup.iter())
            .find(|schema| schema.id == settings.adapter)
            .ok_or_else(|| failure(Error::Configuration))?;
        schema
            .validate_draft(settings)
            .map_err(|_| failure(Error::Configuration))
    }
    fn setup_action(&self, action: &str, context: &SetupContext) -> Result<(), SourceError> {
        if !self
            .package
            .manifest
            .setup
            .actions
            .iter()
            .any(|a| a.id == action)
            || self
                .device
                .as_ref()
                .is_none_or(|d| d.as_str() != context.connection)
            || kyubi_core::ActorId::new(&context.actor).is_err()
            || context.configuration.parse::<kyubi_core::Hash32>().is_err()
        {
            return Err(failure(Error::Configuration));
        }
        Ok(())
    }
}

#[async_trait]
impl Setup for Session {
    fn declaration(&self) -> &SetupAdapter {
        &self.package.manifest.setup
    }
    fn channel_declaration(&self) -> Option<&SetupAdapter> {
        self.package.manifest.channel_setup.as_ref()
    }
    async fn validate(&mut self, settings: SetupDraft) -> Result<SetupReport, SourceError> {
        self.setup_settings(&settings)?;
        match self
            .exchange(SourceOperation::Validate { settings })
            .await
            .map_err(failure)?
        {
            SourceResult::Validated { report } => Ok(report),
            other => Err(self.rejected(other)),
        }
    }
    async fn review(
        &mut self,
        settings: SetupDraft,
        action: String,
        context: SetupContext,
    ) -> Result<SetupReview, SourceError> {
        self.setup_settings(&settings)?;
        self.setup_action(&action, &context)?;
        match self
            .exchange(SourceOperation::ReviewSetup {
                settings,
                action,
                context,
            })
            .await
            .map_err(failure)?
        {
            SourceResult::SetupReviewed { review } => {
                if review.digest.parse::<kyubi_core::Hash32>().is_err() {
                    return Err(self.protocol_failure());
                }
                Ok(review)
            }
            other => Err(self.rejected(other)),
        }
    }
    async fn confirm(
        &mut self,
        settings: SetupDraft,
        action: String,
        context: SetupContext,
        digest: String,
    ) -> Result<SetupReport, SourceError> {
        self.setup_settings(&settings)?;
        self.setup_action(&action, &context)?;
        if digest.parse::<kyubi_core::Hash32>().is_err() {
            return Err(failure(Error::Configuration));
        }
        match self
            .exchange(SourceOperation::ConfirmSetup {
                settings,
                action,
                context,
                digest,
            })
            .await
            .map_err(failure)?
        {
            SourceResult::SetupConfirmed { report } => Ok(report),
            other => Err(self.rejected(other)),
        }
    }
    async fn close(&mut self) -> Result<(), SourceError> {
        Session::close(self).await.map_err(failure)
    }
}
