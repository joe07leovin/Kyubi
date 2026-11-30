//! Site computations have a service lifetime; HTTP only borrows their API ports.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use anyhow::anyhow;
use kyubi_base::role::{BoxFuture, Context, Service, Start};
use tokio_util::sync::CancellationToken;

use crate::front_door::{Clock, Ports};

struct Active {
    config: PathBuf,
    ports: Weak<Ports>,
    retired: bool,
}

/// One process-local owner, passed to the backend service and HTTP at composition.
#[derive(Clone)]
pub(super) struct Backend {
    current: Arc<Mutex<Option<Active>>>,
    now: Clock,
}
impl Backend {
    pub(super) fn new(now: Clock) -> Self {
        Self {
            current: Arc::default(),
            now,
        }
    }

    /// Attach to an already running site, never create a writer from a request/server path.
    pub(super) fn ports(&self, config: &Path) -> anyhow::Result<Arc<Ports>> {
        self.current
            .lock()
            .map_err(|_| anyhow!("site backend ownership is unavailable"))?
            .as_ref()
            .filter(|active| !active.retired && active.config == config)
            .and_then(|active| active.ports.upgrade())
            .ok_or_else(|| anyhow!("site backend is not running for this configuration"))
    }

    fn open(&self, context: &Context) -> anyhow::Result<Running> {
        let mut current = self
            .current
            .lock()
            .map_err(|_| anyhow!("site backend ownership is unavailable"))?;
        anyhow::ensure!(
            current
                .as_ref()
                .and_then(|active| active.ports.upgrade())
                .is_none(),
            "site backend is already running"
        );
        let ports = Ports::start(context, self.now)?;
        *current = Some(Active {
            config: context.config.clone(),
            ports: Arc::downgrade(&ports),
            retired: false,
        });
        Ok(Running {
            backend: self.clone(),
            ports,
        })
    }
}

/// Removing HTTP cannot drop this service's strong reference to the computations.
struct Running {
    backend: Backend,
    ports: Arc<Ports>,
}
impl Drop for Running {
    fn drop(&mut self) {
        // The service stops its writers now, whoever still borrows the ports: their logs are
        // closed when the service's stop returns, never when the last borrower lets go.
        self.ports.stop();
        if let Ok(mut current) = self.backend.current.lock()
            && let Some(active) = current.as_mut()
            && active.ports.ptr_eq(&Arc::downgrade(&self.ports))
        {
            // Refuse new borrowers, but retain ownership while previous borrowers live.
            // open checks this weak reference before it can start replacement workers.
            active.retired = true;
        }
    }
}

impl Service for Backend {
    fn name(&self) -> &str {
        "site read sides and documents"
    }

    fn prepare(&self, context: &Context) -> anyhow::Result<Option<Box<dyn Start>>> {
        // Validate the existing backend policy before collection starts, without opening workers.
        crate::front_door::Screens::load(&context.config)?;
        // Deliberately independent of front-door.toml and enabled/bind/login state.
        Ok(Some(Box::new(Prepared {
            backend: self.clone(),
            context: context.clone(),
        })))
    }
}

struct Prepared {
    backend: Backend,
    context: Context,
}
impl Start for Prepared {
    fn start(self: Box<Self>, stop: CancellationToken) -> BoxFuture<BoxFuture<()>> {
        Box::pin(async move {
            let running = self.backend.open(&self.context)?;
            Ok(Box::pin(async move {
                stop.cancelled_owned().await;
                drop(running);
                Ok(())
            }) as BoxFuture<()>)
        })
    }
}
