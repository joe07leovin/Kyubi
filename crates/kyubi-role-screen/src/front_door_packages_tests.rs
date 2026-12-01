//! The packages that came with the program through the real engine's door ports: listed as their
//! cards with which are installed; the installers install them, never the screens.
use super::*;
use kyubi_front_door::{PluginCard, Plugins};
use std::sync::Mutex;

/// Two packages; `broken` fails with its reason, the other installs.
struct Two {
    installed: Mutex<Vec<String>>,
}

impl Plugins for Two {
    fn offer(&self) -> Result<Vec<PluginCard>, String> {
        let installed = self.installed.lock().unwrap();
        Ok(["reader", "broken"]
            .iter()
            .map(|id| PluginCard {
                id: (*id).to_owned(),
                title: String::new(),
                version: "1.0.0".into(),
                group: "plant".into(),
                description: "A fixture.".into(),
                icon: vec![],
                tags: vec![],
                section: String::new(),
                ticked: false,
                installed: installed.iter().any(|i| i == id),
            })
            .collect())
    }
}

fn view(ports: &Ports) -> api::PackagesView {
    match ports
        .look_now(api::LookQuery::Packages {}, budget())
        .unwrap()
    {
        api::LookReply::Packages(view) => view,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_packages_that_came_with_the_program_are_listed_never_installed_here() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    // Nothing beside the program: none listed.
    assert!(view(&ports).bundled.is_empty());
    ports.offer_packages(Arc::new(Two {
        installed: Mutex::new(vec!["reader".into()]),
    }));
    let listed = view(&ports);
    assert_eq!(listed.bundled.len(), 2);
    // The installers installed "reader"; the screens only say so.
    assert!(
        listed
            .bundled
            .iter()
            .any(|p| p.id == "reader" && p.installed)
    );
    assert!(
        listed
            .bundled
            .iter()
            .any(|p| p.id == "broken" && !p.installed)
    );
    assert!(!listed.installing && listed.last.is_empty());
}
