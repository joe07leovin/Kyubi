use super::*;

fn search(words: Option<&str>) -> api::LookQuery {
    api::LookQuery::Documents {
        search: words.map(str::to_owned),
        limit: NonZeroUsize::new(1).unwrap(),
    }
}
fn configured(dir: &Path) -> PathBuf {
    let config = config_in(dir);
    std::fs::write(
        dir.join("documents.toml"),
        include_str!("../../../config/documents.toml")
            .replace("searches = 2", "searches = 1")
            .replace("search_bytes = 4096", "search_bytes = 12"),
    )
    .unwrap();
    config
}
#[test]
fn document_search_admits_before_cpu_work_and_refuses_hostile_size() {
    let dir = TempDir::new().unwrap();
    let config = configured(dir.path());
    run(async {
        let ports = ports(&config);
        let owner = ports.documents.reserve_search("first").unwrap();
        let who = person("reader");
        assert_eq!(
            api::Look::look(ports.as_ref(), &who, search(Some("second")), budget())
                .await
                .unwrap_err(),
            api::Error::TryLater
        );
        assert_eq!(
            api::Look::look(
                ports.as_ref(),
                &who,
                search(Some(&"x".repeat(13))),
                budget()
            )
            .await
            .unwrap_err(),
            api::Error::Budget
        );
        assert_eq!(
            api::Look::look(
                ports.as_ref(),
                &who,
                search(Some(&" ".repeat(13))),
                budget()
            )
            .await
            .unwrap_err(),
            api::Error::Budget
        );
        assert!(
            api::Look::look(ports.as_ref(), &who, search(None), budget())
                .await
                .is_ok(),
            "listing does not consume search capacity"
        );
        for words in ["", "   "] {
            assert!(
                api::Look::look(ports.as_ref(), &who, search(Some(words)), budget())
                    .await
                    .is_ok(),
                "a cleared search is listing and needs no CPU reservation"
            );
        }
        drop(owner);
        assert!(
            api::Look::look(ports.as_ref(), &who, search(Some("next")), budget())
                .await
                .is_ok()
        );
        assert!(
            ports.documents.reserve_search("after").is_ok(),
            "worker completion returns the permit"
        );
    });
}
#[test]
fn cancelling_a_queued_search_keeps_its_cpu_permit_until_the_worker_finishes() {
    let dir = TempDir::new().unwrap();
    let config = configured(dir.path());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    runtime.block_on(async {
        let ports = ports(&config);
        let initial = ports.documents.reserve_search("initial").unwrap().unwrap();
        let slots = initial.semaphore().clone();
        drop(initial);
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let blocker = tokio::task::spawn_blocking(move || wait.recv().unwrap());
        let who = person("reader");
        let mut pending = Box::pin(api::Look::look(
            ports.as_ref(),
            &who,
            search(Some("queued")),
            budget(),
        ));
        std::future::poll_fn(|cx| {
            assert!(pending.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        drop(pending);
        assert!(
            matches!(
                ports.documents.reserve_search("still busy"),
                Err(api::Error::TryLater)
            ),
            "request cancellation must not release queued/running CPU ownership"
        );
        release.send(()).unwrap();
        blocker.await.unwrap();
        let returned = tokio::time::timeout(Duration::from_secs(30), slots.acquire_owned())
            .await
            .unwrap()
            .unwrap();
        drop(returned);
        assert!(ports.documents.reserve_search("recovered").is_ok());
    });
}
