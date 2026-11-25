//! The normal review/apply/progress ports, with a disposable blocked store and real access WAL.
use super::*;

// This fixture also starts background mapping preparation. Close only after every owner
// releases the ports, then read the access WAL after its destructor has joined the writer.
fn close_after_workers(config: &Path, mut ports: Arc<Ports>) -> Vec<AccessAudit> {
    run(async {
        tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                match Arc::try_unwrap(ports) {
                    Ok(owned) => {
                        drop(owned);
                        return;
                    }
                    Err(held) => ports = held,
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("owned workers did not release the fixture");
    });
    access(config)
}

fn policy(config: &Path, workers: i64, retained: i64) {
    let mut table: toml::Table =
        toml::from_str(include_str!("../../../config/screens.toml")).unwrap();
    table.insert("change_workers".into(), workers.into());
    table.insert("jobs".into(), retained.into());
    std::fs::write(
        config.parent().unwrap().join("screens.toml"),
        toml::to_string(&table).unwrap(),
    )
    .unwrap();
}

#[test]
fn a_disconnected_caller_keeps_its_slot_and_a_capacity_refusal_preserves_the_review() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    policy(&config, 1, 1);
    let me = ports(&config);
    me.prepared().unwrap();
    let before = mapping_bytes(&config);
    let witness = dir.path().join("blocked-store-effect");
    run(async {
        let caller = person("alice");
        let view = unsure(&me);
        let tag = confirmable(&view)[0].clone();
        let digest = review(&me, &caller, change(view.view, confirm(tag)))
            .await
            .unwrap();
        let (release, resume) = std::sync::mpsc::channel();
        let (entered, started) = tokio::sync::oneshot::channel();
        let (accepted, handle) = tokio::sync::oneshot::channel();
        let requester = me.clone();
        let owner = caller.clone();
        let effect = witness.clone();
        let request = tokio::spawn(async move {
            let admitted = requester.jobs.admit().unwrap();
            let job = requester
                .submit(&owner, api::Group::Context, admitted, move |_| {
                    let _ = entered.send(());
                    resume.recv().map_err(|_| api::Error::Unavailable)?;
                    std::fs::write(effect, b"once").map_err(|_| api::Error::Unavailable)
                })
                .await
                .unwrap();
            let _ = accepted.send(job);
            std::future::pending::<()>().await;
        });
        let job = handle.await.unwrap();
        started.await.unwrap();
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        let refused = api::Context::apply(
            &*me,
            &caller,
            api::Apply {
                digest,
                approvals: vec![],
            },
        )
        .await;
        assert_eq!(refused, Err(api::Error::TryLater));
        assert!(me.reviews.lock().unwrap().contains_key(digest.0.as_bytes()));
        assert_eq!(
            api::Jobs::progress(&*me, &caller, &job).await,
            Ok(api::Progress::Queued)
        );
        assert_eq!(
            api::Jobs::progress(&*me, &person("bob"), &job).await,
            Err(api::Error::NotFound)
        );
        assert!(!witness.exists());
        release.send(()).unwrap();
        wait_job(&me, &caller, &job).await;
        assert_eq!(std::fs::read(&witness).unwrap(), b"once");
        // Terminal progress can be observed just before the worker drops its cleanup lease.
        tokio::time::timeout(Duration::from_secs(60), async {
            loop {
                match me.jobs.admit() {
                    Ok(available) => {
                        drop(available);
                        break;
                    }
                    Err(api::Error::TryLater) => tokio::task::yield_now().await,
                    Err(error) => panic!("unexpected admission failure: {error:?}"),
                }
            }
        })
        .await
        .unwrap();
        // The very same review remains usable after actual ownership is released.
        assert_eq!(
            apply(&me, &caller, digest).await.unwrap(),
            api::Progress::Complete { result: None }
        );
    });
    assert_ne!(mapping_bytes(&config), before);
    let records = closed_access(&config, me);
    assert_eq!(records.iter().filter(|r| r.phase == "apply").count(), 2);
}

#[test]
fn restart_keeps_effects_and_sealed_identities_without_claiming_missing_progress_means_no_effect() {
    let dir = TempDir::new().unwrap();
    let config = stored_prefill(dir.path());
    policy(&config, 1, 1);
    let witness = dir.path().join("effects");
    let first = ports(&config);
    let caller = person("alice");
    let old = run(async {
        let admitted = first.jobs.admit().unwrap();
        let effect = witness.clone();
        let job = first
            .submit(&caller, api::Group::Context, admitted, move |_| {
                std::fs::write(effect, b"first").map_err(|_| api::Error::Unavailable)
            })
            .await
            .unwrap();
        wait_job(&first, &caller, &job).await;
        job
    });
    assert_eq!(close_after_workers(&config, first).len(), 1);
    assert_eq!(std::fs::read(&witness).unwrap(), b"first");
    let restarted = ports(&config);
    run(async {
        assert_eq!(
            api::Jobs::progress(&*restarted, &caller, &old).await,
            Err(api::Error::NotFound)
        );
        assert_eq!(std::fs::read(&witness).unwrap(), b"first");
        let admitted = restarted.jobs.admit().unwrap();
        let effect = witness.clone();
        let new = restarted
            .submit(&caller, api::Group::Context, admitted, move |_| {
                let mut file = std::fs::OpenOptions::new()
                    .append(true)
                    .open(effect)
                    .map_err(|_| api::Error::Unavailable)?;
                std::io::Write::write_all(&mut file, b"second").map_err(|_| api::Error::Unavailable)
            })
            .await
            .unwrap();
        assert_ne!(
            new, old,
            "a reboot must not attach an old handle to a new job"
        );
        wait_job(&restarted, &caller, &new).await;
        assert_eq!(
            api::Jobs::progress(&*restarted, &caller, &old).await,
            Err(api::Error::NotFound)
        );
    });
    assert_eq!(close_after_workers(&config, restarted).len(), 2);
    assert_eq!(std::fs::read(witness).unwrap(), b"firstsecond");
}

#[test]
fn active_capacity_is_captured_from_data_and_old_settings_inherit_only_the_new_field() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let mut table: toml::Table =
        toml::from_str(include_str!("../../../config/screens.toml")).unwrap();
    let shipped = table.remove("change_workers").unwrap();
    let path = dir.path().join("screens.toml");
    std::fs::write(&path, toml::to_string(&table).unwrap()).unwrap();
    assert_eq!(
        i64::try_from(Screens::load(&config).unwrap().change_workers.get()).unwrap(),
        shipped.as_integer().unwrap()
    );
    policy(&config, 2, 1);
    let captured = Screens::load(&config).unwrap();
    policy(&config, 3, 1);
    assert_eq!(captured.change_workers.get(), 2);
    assert_eq!(Screens::load(&config).unwrap().change_workers.get(), 3);
    for invalid in [0, -1] {
        policy(&config, invalid, 1);
        assert!(Screens::load(&config).is_err());
    }
}
