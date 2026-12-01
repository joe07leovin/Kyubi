//! The packages that came with the program, in the simulator: EXAMPLE cards, listed only (the
//! installers install packages). No file, catalogue or install.
use kyubi_engine_api::*;
use sha2::{Digest as _, Sha256};
use std::sync::Mutex;

/// One EXAMPLE package, from `fake_packages.toml`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Example {
    id: String,
    group: String,
    line: String,
    /// The catalogue group its card files it under.
    section: String,
    tags: Vec<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Examples {
    package: Vec<Example>,
}

/// The EXAMPLE packages; none when the file cannot be read (a test checks it can).
fn examples() -> Vec<Example> {
    toml::from_str::<Examples>(include_str!("fake_packages.toml"))
        .map(|e| e.package)
        .unwrap_or_default()
}
const ICON: &str = "M3 8h10";

pub(crate) struct PackagesSim {
    state: Mutex<State>,
}

struct State {
    installed: Vec<String>,
}

impl PackagesSim {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(State {
                installed: Vec::new(),
            }),
        }
    }

    /// Back to the state it started in: nothing installed.
    pub(crate) fn reset(&self) -> Result<(), Error> {
        let fresh = Self::new()
            .state
            .into_inner()
            .map_err(|_| Error::Unavailable)?;
        *self.state.lock().map_err(|_| Error::Unavailable)? = fresh;
        Ok(())
    }

    fn view_of(state: &State) -> PackagesView {
        let bundled: Vec<BundledPackageView> = examples()
            .into_iter()
            .map(|e| BundledPackageView {
                title: e.tags.first().cloned().unwrap_or_default(),
                version: "1.0.0".into(),
                installed: state.installed.contains(&e.id),
                id: e.id,
                group: e.group,
                description: e.line,
                icon: vec![ICON.to_owned()],
                tags: e.tags,
                section: e.section,
                suggested: false,
            })
            .collect();
        let mut hasher = Sha256::new();
        for b in &bundled {
            hasher.update(b.id.as_bytes());
            hasher.update([u8::from(b.installed)]);
        }
        PackagesView {
            view: Digest(kyubi_core::Hash32::from_bytes(hasher.finalize().into())),
            bundled,
            installing: false,
            last: Vec::new(),
        }
    }

    pub(crate) fn view(&self) -> Result<PackagesView, Error> {
        Ok(Self::view_of(
            &*self.state.lock().map_err(|_| Error::Unavailable)?,
        ))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_example_packages_file_reads() {
        assert_eq!(super::examples().len(), 3);
    }
}
