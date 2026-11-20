//! The screen role: the web front door and its pages, a service `kyubi run` starts beside
//! collection when the settings ask for one. Built on the base's role port, the shared front
//! door and engine API libraries, and the base's own views of the log, mapping and model.

mod front_door;

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::anyhow;
use kyubi_base::role::{BoxFuture, Context, Role, Service, Start};
use kyubi_core::credentials::CredentialProvider;
use tokio_util::sync::CancellationToken;

/// The screen role.
#[derive(Debug, Default)]
pub struct Screen;

impl Role for Screen {
    fn name(&self) -> &str {
        "screen"
    }
    fn services(&self) -> Vec<Arc<dyn Service>> {
        vec![Arc::new(Door)]
    }
}

/// The web front door, as a service of `run`.
struct Door;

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
                owners: context.owners.clone(),
            }) as Box<dyn Start>
        }))
    }
}

struct Prepared {
    settings: kyubi_front_door::settings::Settings,
    config: PathBuf,
    credentials: Arc<dyn CredentialProvider>,
    owners: kyubi_core::KindOwners,
}

impl Start for Prepared {
    fn start(self: Box<Self>, stop: CancellationToken) -> BoxFuture<BoxFuture<()>> {
        Box::pin(async move {
            let ports =
                front_door::Ports::start(&self.config, kyubi_base::log_view::now, &self.owners)?;
            let server =
                kyubi_front_door::Server::bind(self.settings, ports.engine(), self.credentials)
                    .await
                    .map_err(|e| anyhow!("cannot start: {e}"))?;
            let address = server
                .local_addr()
                .map_err(|e| anyhow!("cannot start: {e}"))?;
            println!("Web front door: http://{address}/ (log in with your front door token)");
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
