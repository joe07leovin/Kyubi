//! The packages that came with the program, in the simulator: EXAMPLE cards, listed only (the
//! installers install packages). No file, catalogue or install.
use kyubi_engine_api::*;
use sha2::{Digest as _, Sha256};
use std::sync::Mutex;

/// EXAMPLE packages: id, group, one line, tags.
const EXAMPLE: [(&str, &str, &str, &[&str]); 3] = [
    (
        "simulated-mqtt-in",
        "plant",
        "Reads JSON readings from an MQTT broker.",
        &["Plant", "MQTT"],
    ),
    (
        "simulated-opcua-in",
        "plant",
        "Reads an OPC UA server's variables.",
        &["Plant", "OPC UA"],
    ),
    (
        "simulated-sql-out",
        "out",
        "Sends sealed readings to a SQL table.",
        &["Out", "SQL"],
    ),
];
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

    fn view_of(state: &State) -> PackagesView {
        let bundled: Vec<BundledPackageView> = EXAMPLE
            .iter()
            .map(|(id, group, line, tags)| BundledPackageView {
                id: (*id).to_owned(),
                title: (*tags).first().map(|t| (*t).to_owned()).unwrap_or_default(),
                version: "1.0.0".into(),
                group: (*group).to_owned(),
                description: (*line).to_owned(),
                icon: vec![ICON.to_owned()],
                tags: tags.iter().map(|t| (*t).to_owned()).collect(),
                suggested: false,
                installed: state.installed.iter().any(|i| i == id),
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
