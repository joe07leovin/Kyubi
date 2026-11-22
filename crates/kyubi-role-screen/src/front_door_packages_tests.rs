//! Installing packages that came with the program through the real engine's door ports, after
//! the first run: offered as their cards, a reviewed change on the view they were chosen on, a
//! job with one result per package (a failure with its reason, the others still installed), a
//! stale view or an id not offered refused before anything is installed.
use super::*;
use kyubi_front_door::{Outcome, PluginCard, PluginResult, Plugins};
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
                ticked: false,
                installed: installed.iter().any(|i| i == id),
            })
            .collect())
    }

    fn install(&self, ids: &[String], each: &mut dyn FnMut(PluginResult)) {
        for id in ids {
            if id == "broken" {
                each(PluginResult {
                    id: id.clone(),
                    result: Outcome::Failed,
                    reason: Some("does not match its pin".into()),
                });
            } else {
                self.installed.lock().unwrap().push(id.clone());
                each(PluginResult {
                    id: id.clone(),
                    result: Outcome::Installed,
                    reason: None,
                });
            }
        }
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
fn packages_that_came_with_the_program_install_after_the_first_run_with_a_result_each() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    // Nothing beside the program: none offered, nothing to install.
    assert!(view(&ports).bundled.is_empty());
    ports.offer_packages(Arc::new(Two {
        installed: Mutex::new(vec![]),
    }));
    let before = view(&ports);
    assert_eq!(before.bundled.len(), 2);
    assert!(!before.installing && before.last.is_empty());
    let anna = person("anna");
    let change = |view: &api::PackagesView, ids: &[&str]| api::PackagesChange {
        view: view.view,
        install: ids.iter().map(|id| (*id).to_owned()).collect(),
    };
    run(async {
        // Not offered, twice, or none: refused before any review.
        for ids in [&["other"][..], &["reader", "reader"], &[]] {
            assert_eq!(
                api::Packages::review(&*ports, &anna, change(&before, ids))
                    .await
                    .err(),
                Some(api::Error::InvalidRequest),
                "{ids:?}"
            );
        }
        let api::ReviewResult::Ready(review) =
            api::Packages::review(&*ports, &anna, change(&before, &["reader", "broken"]))
                .await
                .unwrap()
        else {
            panic!("reviews are immediate");
        };
        // Applied by its own caller only.
        assert_eq!(
            api::Packages::apply(
                &*ports,
                &person("bob"),
                api::Apply {
                    digest: review.digest,
                    approvals: vec![],
                },
            )
            .await
            .err(),
            Some(api::Error::UnknownReview)
        );
        // Someone else's apply used the review up: reviewed again.
        let api::ReviewResult::Ready(review) =
            api::Packages::review(&*ports, &anna, change(&before, &["reader", "broken"]))
                .await
                .unwrap()
        else {
            panic!("reviews are immediate");
        };
        let job = api::Packages::apply(
            &*ports,
            &anna,
            api::Apply {
                digest: review.digest,
                approvals: vec![],
            },
        )
        .await
        .unwrap();
        loop {
            match api::Jobs::progress(&*ports, &anna, &job).await {
                Ok(api::Progress::Queued) => tokio::time::sleep(Duration::from_millis(10)).await,
                other => {
                    assert_eq!(other, Ok(api::Progress::Complete { result: None }));
                    break;
                }
            }
        }
        // The view it was chosen on is stale now: refused, nothing installed.
        assert_eq!(
            api::Packages::review(&*ports, &anna, change(&before, &["broken"]))
                .await
                .err(),
            Some(api::Error::Conflict)
        );
    });
    let after = view(&ports);
    assert!(!after.installing);
    assert_eq!(
        after
            .last
            .iter()
            .map(|r| (r.id.as_str(), r.result, r.reason.as_deref()))
            .collect::<Vec<_>>(),
        [
            ("reader", api::InstallOutcome::Installed, None),
            (
                "broken",
                api::InstallOutcome::Failed,
                Some("does not match its pin")
            )
        ]
    );
    assert!(
        after
            .bundled
            .iter()
            .any(|b| b.id == "reader" && b.installed)
    );
}
