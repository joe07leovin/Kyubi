//! The packages that came with the program behind the front door: listed as their cards, which
//! are installed and which are not. The installers install them (release 0.3); the screens never.
use super::Ports;
use kyubi_engine_api as api;
use kyubi_front_door::Plugins;
use sha2::{Digest as _, Sha256};
use std::sync::{Arc, Mutex};

/// The packages beside the program, when it has them.
#[derive(Default)]
pub(crate) struct Packages {
    bundled: Mutex<Option<Arc<dyn Plugins>>>,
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
                    section: c.section,
                    suggested: c.ticked,
                    installed: c.installed,
                })
                .collect(),
            installing: false,
            last: Vec::new(),
        })
    }
}
