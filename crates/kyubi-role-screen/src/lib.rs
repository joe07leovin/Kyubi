//! The screen role: the web front door and its pages, a service `kyubi run` starts beside
//! collection when the settings ask for one. Built on the base's role port, the shared front
//! door and engine API libraries, and the base's own views of the log, mapping and model.

mod ask_drafts;
mod ask_setup;
mod first_run;
mod front_door;
mod front_door_ask;
mod front_door_data;
mod front_door_documents;
/// The confined child that reads untrusted documents (workbooks, PLC programs) for the
/// document engine, started by the program before anything else.
pub use front_door_documents::confined_child;
mod front_door_field_ask;
mod front_door_guard;
mod front_door_learning;
mod front_door_reads;
mod front_door_schema_ask;
mod front_door_trend;
mod plugins;
mod presentation;

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::anyhow;
use kyubi_base::role::{Behaviour, BoxFuture, Commands, Context, Group, Role, Service, Start};
use kyubi_credentials::CredentialProvider;
use tokio_util::sync::CancellationToken;

/// The screen role.
#[derive(Debug, Default)]
pub struct Screen;

impl Role for Screen {
    fn name(&self) -> &str {
        "screen"
    }
    fn services(&self) -> Vec<Arc<dyn Service>> {
        vec![Arc::new(Door(Arc::new(
            kyubi_ask_contract::factory::NoProvider,
        )))]
    }
    fn commands(&self) -> Vec<Box<dyn Commands>> {
        vec![Box::new(Group::new(first_run::run).behaviour(|_| {
            Behaviour {
                workspace: false,
                ..Behaviour::default()
            }
        }))]
    }
}

impl Screen {
    /// Supply the provider implementation at the executable's composition root.
    pub fn with_drafter(factory: Arc<dyn kyubi_ask_contract::factory::Factory>) -> impl Role {
        DraftingScreen(factory)
    }
}

struct DraftingScreen(Arc<dyn kyubi_ask_contract::factory::Factory>);
impl Role for DraftingScreen {
    fn name(&self) -> &str {
        Screen.name()
    }
    fn commands(&self) -> Vec<Box<dyn Commands>> {
        Screen.commands()
    }
    fn services(&self) -> Vec<Arc<dyn Service>> {
        vec![Arc::new(Door(self.0.clone()))]
    }
}

/// The web front door, as a service of `run`.
struct Door(Arc<dyn kyubi_ask_contract::factory::Factory>);

impl Service for Door {
    fn name(&self) -> &str {
        "the web front door"
    }
    fn prepare(&self, context: &Context) -> anyhow::Result<Option<Box<dyn Start>>> {
        Ok(front_door::door_settings(&context.config)?.map(|settings| {
            Box::new(Prepared {
                settings,
                config: context.config.clone(),
                credentials: context.credentials.clone(),
                context: context.clone(),
                factory: self.0.clone(),
            }) as Box<dyn Start>
        }))
    }
}

struct Prepared {
    settings: kyubi_front_door::settings::Settings,
    config: PathBuf,
    credentials: Arc<dyn CredentialProvider>,
    /// The role context: the roles' ports and the site's log handles.
    context: Context,
    factory: Arc<dyn kyubi_ask_contract::factory::Factory>,
}

impl Start for Prepared {
    fn start(self: Box<Self>, stop: CancellationToken) -> BoxFuture<BoxFuture<()>> {
        Box::pin(async move {
            let ports = front_door::Ports::start(&self.context, kyubi_collector::log_view::now)?;
            // The first-run wizard and password sign-in, when the settings name an admin role.
            let wizard = self
                .settings
                .admin_role
                .is_some()
                .then(|| Arc::new(first_run::first_run(&self.config)));
            // The service makes the one-time code itself, under its own account, so the state
            // it serves is always its own; the installers read it from the code file.
            if let Some(wizard) = &wizard
                && let Err(e) = first_run::offer_code(&self.config, wizard, self.settings.bind)
            {
                tracing::error!("the browser set-up has no one-time code: {e:#}");
            }
            // Ask: rule drafts through the rules role's port, when this build carries it.
            let mut engine = ports.engine();
            let checking = Arc::downgrade(&ports);
            engine.ask = Some(Arc::new(
                front_door_ask::AskJobs::new(
                    self.config.clone(),
                    self.credentials.clone(),
                    &self.context.ports,
                    self.context.definitions.clone(),
                    ports.document_storage_budget(),
                )
                .with_names(Arc::new(move |sentence: &str| {
                    checking
                        .upgrade()
                        .ok_or(kyubi_engine_api::Error::Unavailable)?
                        .rule_names(sentence)
                })),
            ));
            // Ask for a schema: a draft, checked against the model, saved only by a person.
            engine.ask_schemas = Some(Arc::new(front_door_schema_ask::SchemaAskJobs::new(
                self.config.clone(),
                self.credentials.clone(),
                self.factory.clone(),
                front_door::Screens::load(&self.config)?.jobs.get(),
            )));
            // Ask for a set-up value (a field its package declares draftable): only shown.
            engine.ask_field = Some(Arc::new(front_door_field_ask::FieldAskJobs::new(
                self.config.clone(),
                self.credentials.clone(),
                self.factory.clone(),
                ports.clone(),
                front_door::Screens::load(&self.config)?.jobs.get(),
            )));
            // Ask the data: one read-only query over the read sides, on record before it runs.
            match front_door_data::load(&self.config) {
                Ok(Some((views, limits))) => {
                    let data = Arc::new(front_door_data::DataJobs::new(
                        ports.clone(),
                        views,
                        limits,
                        self.credentials.clone(),
                        self.factory.clone(),
                        front_door::Screens::load(&self.config)?.jobs.get(),
                    ));
                    engine.data = Some(data.clone());
                    engine.ask_data = Some(data);
                }
                Ok(None) => {}
                Err(why) => tracing::warn!("asking the data is off: {why}"),
            }
            let server = kyubi_front_door::Server::bind_with(
                self.settings,
                engine,
                self.credentials,
                wizard,
            )
            .await
            .map_err(|e| anyhow!("cannot start: {e}"))?;
            // The packages beside the program: offered in the first run's "Choose what to
            // connect" and, after it, through the reviewed packages change; one install at a time.
            {
                let screens = front_door::Screens::load(&self.config)?;
                if let Some(bundled) = plugins::Bundled::beside_program(
                    &self.config,
                    presentation::Limits {
                        bytes: screens.card_bytes,
                        paths: screens.icon_paths,
                        path_bytes: screens.icon_path_bytes,
                        tags: screens.tags,
                        tag_chars: screens.tag_chars,
                    },
                    screens.description_chars,
                ) {
                    let bundled: Arc<dyn kyubi_front_door::Plugins> = Arc::new(bundled);
                    ports.offer_packages(bundled);
                } else {
                    tracing::warn!(
                        "no packages are offered to install: no {} beside the program",
                        kyubi_config::packages::DISTRIBUTION_CATALOG
                    );
                }
            }
            let address = server
                .local_addr()
                .map_err(|e| anyhow!("cannot start: {e}"))?;
            println!("Web front door: http://{address}/");
            Ok(Box::pin(async move {
                server
                    .serve(stop.cancelled_owned())
                    .await
                    .map_err(|e| anyhow!("{e}"))
            }) as BoxFuture<()>)
        })
    }
}

#[cfg(test)]
#[path = "../../../testdata/credential_provider.rs"]
mod credential_tests;

#[cfg(test)]
#[path = "../../kyubi-base/tests/support/context_fixture.rs"]
mod context_fixture;
