//! Site read/command ports and the optional HTTP front door. `run` registers independent
//! backend and HTTP services: document/read/learning progress never depends on HTTP's bind,
//! enabled flag or restart. Built on the base's role lifecycle and the existing engines.

mod ask_drafts;
mod ask_setup;
mod backend;
mod first_run;
mod front_door;
mod front_door_ask;
mod front_door_data;
mod front_door_documents;
mod language_table;
mod people;
#[cfg(windows)]
mod people_windows;
mod site_name;
/// The confined child that reads untrusted documents (workbooks, PLC programs) for the
/// document engine, started by the program before anything else.
pub use front_door_documents::confined_child;
mod front_door_field_ask;
mod front_door_guard;
mod front_door_learning;
mod front_door_reads;
mod front_door_resume;
mod front_door_schema_ask;
mod front_door_trend;
mod plugins;
mod presentation;
mod site_setup_ask;

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::anyhow;
use kyubi_base::role::{Behaviour, BoxFuture, Commands, Context, Group, Role, Service, Start};
use kyubi_credentials::CredentialProvider;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Default)]
pub struct Screen {
    /// The local channel's endpoint the program took at start, for the people service.
    endpoint: Arc<kyubi_security::local::PassedEndpoint>,
}

impl Screen {
    /// The role, serving the local channel on the endpoint the program took at start.
    pub fn serving(endpoint: kyubi_security::local::PassedEndpoint) -> Self {
        Self {
            endpoint: Arc::new(endpoint),
        }
    }
}

impl Role for Screen {
    fn name(&self) -> &str {
        "screen"
    }
    fn services(&self) -> Vec<Arc<dyn Service>> {
        let backend = backend::Backend::new(kyubi_collector::log_view::now);
        vec![
            Arc::new(backend.clone()),
            Arc::new(Door {
                backend,
                endpoint: self.endpoint.clone(),
            }),
        ]
    }
    fn commands(&self) -> Vec<Box<dyn Commands>> {
        let no_workspace = |_: &str| Behaviour {
            workspace: false,
            ..Behaviour::default()
        };
        vec![
            Box::new(Group::new(first_run::run).behaviour(no_workspace)),
            Box::new(Group::new(people::run).behaviour(no_workspace)),
        ]
    }
}

/// The web front door, as a service of `run`.
struct Door {
    backend: backend::Backend,
    endpoint: Arc<kyubi_security::local::PassedEndpoint>,
}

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
                backend: self.backend.clone(),
                endpoint: self.endpoint.clone(),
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
    /// Only attaches to the independently owned site service; never starts computation.
    backend: backend::Backend,
    endpoint: Arc<kyubi_security::local::PassedEndpoint>,
}

impl Start for Prepared {
    fn start(self: Box<Self>, stop: CancellationToken) -> BoxFuture<BoxFuture<()>> {
        Box::pin(async move {
            let ports = self.backend.ports(&self.config)?;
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
            let mut ask = front_door_ask::AskJobs::new(
                self.config.clone(),
                self.credentials.clone(),
                &self.context.ports,
                self.context.definitions.clone(),
            );
            ask.vocabulary = ports.vocabulary.clone();
            engine.ask = Some(Arc::new(ask.with_names(Arc::new(move |sentence: &str| {
                checking
                    .upgrade()
                    .ok_or(kyubi_engine_api::Error::Unavailable)?
                    .rule_names(sentence)
            }))));
            // Ask for a schema: a draft, checked against the model, saved only by a person.
            engine.ask_schemas = Some(Arc::new(front_door_schema_ask::SchemaAskJobs::new(
                self.config.clone(),
                self.credentials.clone(),
                front_door::Screens::load(&self.config)?.jobs.get(),
            )));
            // Ask for a set-up value (a field its package declares draftable): only shown.
            engine.ask_field = Some(Arc::new(front_door_field_ask::FieldAskJobs::new(
                self.config.clone(),
                self.credentials.clone(),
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
                        front_door::Screens::load(&self.config)?.jobs.get(),
                    ));
                    engine.data = Some(data.clone());
                    engine.ask_data = Some(data);
                }
                Ok(None) => {}
                Err(why) => tracing::warn!("asking the data is off: {why}"),
            }
            // Who can sign in: the people store, owned by the people service, with the first
            // admin carried over from the first run.
            let channel_stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let first_run_ports: Option<kyubi_front_door::FirstRunPorts> =
                match (&wizard, &self.settings.admin_role) {
                    (Some(wizard), Some(role)) => {
                        let people = people::start_service(
                            &self.config,
                            ports.clone(),
                            wizard.clone(),
                            role.as_str(),
                            &self.endpoint,
                            channel_stop.clone(),
                        )?;
                        Some((
                            wizard.clone(),
                            people as Arc<dyn kyubi_security::people::port::PeoplePort>,
                        ))
                    }
                    _ => None,
                };
            let server = kyubi_front_door::Server::bind_with(
                self.settings,
                engine,
                self.credentials,
                first_run_ports,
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
                let served = server
                    .serve(stop.cancelled_owned())
                    .await
                    .map_err(|e| anyhow!("{e}"));
                channel_stop.store(true, std::sync::atomic::Ordering::Release);
                served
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
