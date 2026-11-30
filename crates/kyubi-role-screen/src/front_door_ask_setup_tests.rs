//! Ask's setup and uploads through the real engine's door ports: Ask says why it is off; a
//! Claude key goes to the secret store and nowhere else; the provider change is reviewed, its
//! access record sealed, then applied on the site settings it was made on, keeping every other
//! table as written; a stale view or an [ask] written another way is refused; uploads are bounded
//! and kept by their SHA-256 with an entry each.
use super::*;
use crate::ask_setup;
use sha2::Sha256;

const KEY: &str = "sk-ant-test-0123456789-SECRET";
const SITE: &str = "# This site's own notes stay as written.\n[notes]\nowner = \"plant-a\"\n";

fn setup(ports: &Ports) -> api::AskSetupView {
    match ports
        .look_now(api::LookQuery::AskSetup {}, budget())
        .unwrap()
    {
        api::LookReply::AskSetup(view) => view,
        other => panic!("{other:?}"),
    }
}

fn choose(
    view: &api::AskSetupView,
    provider: api::AskProvider,
    key: Option<&str>,
) -> api::AskSetupChange {
    api::AskSetupChange {
        view: view.view,
        provider,
        key: key.map(|k| api::SecretText(k.into())),
    }
}

async fn apply(
    ports: &Ports,
    who: &api::Caller,
    change: api::AskSetupChange,
) -> Result<api::Progress, api::Error> {
    let api::ReviewResult::Ready(review) = api::AskSetup::review(ports, who, change).await? else {
        panic!("reviews are immediate");
    };
    let job = api::AskSetup::apply(
        ports,
        who,
        api::Apply {
            digest: review.digest,
            approvals: vec![],
            signature: None,
        },
    )
    .await?;
    loop {
        match api::Jobs::progress(ports, who, &job).await {
            Ok(api::Progress::Queued) => tokio::time::sleep(Duration::from_millis(10)).await,
            other => return other,
        }
    }
}

/// Every file under `dir`, with its bytes. While the engine runs, Windows refuses reads of the
/// files it holds open (its logs); `open` skips those, and the test reads every file again,
/// none skipped, once the engine has closed.
fn files_while(dir: &Path, open: bool) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap().map(Result::unwrap) {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                match std::fs::read(&path) {
                    Ok(bytes) => found.push((path, bytes)),
                    Err(_) if open => {}
                    Err(e) => panic!("{}: {e}", path.display()),
                }
            }
        }
    }
    found
}

/// Every file under `dir`, each read (the engine has closed).
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    files_while(dir, false)
}

fn site_table(config: &Path) -> toml::Table {
    toml::from_str(&std::fs::read_to_string(config.with_file_name("site.toml")).unwrap()).unwrap()
}

#[test]
fn ask_says_why_it_is_off_then_claude_keeps_its_key_in_the_store_only() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    std::fs::write(config.with_file_name("site.toml"), SITE).unwrap();
    let ports = ports(&config);
    let off = setup(&ports);
    assert_eq!(off.provider, api::AskProvider::Off);
    assert!(!off.ready);
    assert_eq!(off.reason.as_deref(), Some(ask_setup::NO_PROVIDER));
    assert!(!off.key_stored);
    let alice = person("alice");
    run(async {
        // Claude needs a key: none stored and none given, a blank or two-word key: refused.
        for key in [None, Some(""), Some("two words")] {
            assert_eq!(
                api::AskSetup::review(&*ports, &alice, choose(&off, api::AskProvider::Claude, key))
                    .await
                    .err(),
                Some(api::Error::InvalidRequest),
                "{key:?}"
            );
        }
        // A key is for Claude only; "other" is never a choice.
        for (provider, key) in [
            (api::AskProvider::Local, Some(KEY)),
            (api::AskProvider::Other, None),
        ] {
            assert_eq!(
                api::AskSetup::review(&*ports, &alice, choose(&off, provider, key))
                    .await
                    .err(),
                Some(api::Error::InvalidRequest)
            );
        }
        assert_eq!(
            apply(
                &ports,
                &alice,
                choose(&off, api::AskProvider::Claude, Some(KEY))
            )
            .await,
            Ok(api::Progress::Complete { result: None })
        );
    });
    let claude = setup(&ports);
    assert_eq!(claude.provider, api::AskProvider::Claude);
    assert!(claude.ready && claude.key_stored && claude.reason.is_none());
    // The key is in the store, resolved by the reference the provider files name...
    let reference = format!("{}:ask__claude", api::SECRET_SCHEME);
    let resolved = kyubi_base::secrets::resolver(&config)
        .resolve(&reference, NonZeroUsize::new(4096).unwrap())
        .unwrap();
    assert_eq!(resolved.expose(), KEY);
    // ...and in no file as text: not the site settings, not a provider file, not a log.
    for (path, bytes) in files_while(dir.path(), true) {
        assert!(
            !bytes.windows(KEY.len()).any(|w| w == KEY.as_bytes()),
            "{} holds the key",
            path.display()
        );
    }
    // The other tables and comments are as written; each provider file is pinned by its digest.
    let text = std::fs::read_to_string(config.with_file_name("site.toml")).unwrap();
    assert!(text.starts_with(SITE), "{text}");
    let site = site_table(&config);
    let ask = site["ask"].as_table().unwrap();
    assert_eq!(ask["provider"].as_str(), Some("claude-sonnet"));
    assert_eq!(ask["fallback"].as_str(), Some("claude"));
    for (name, reviewed) in ask["providers"].as_table().unwrap() {
        let file = config.with_file_name(reviewed["file"].as_str().unwrap());
        let bytes = std::fs::read(&file).unwrap();
        assert_eq!(
            reviewed["sha256"].as_str().unwrap(),
            kyubi_core::Hash32::from_bytes(Sha256::digest(&bytes).into()).to_string(),
            "{name}"
        );
        assert_eq!(reviewed["network"].as_str(), Some("external_https"));
        let provider = String::from_utf8(bytes).unwrap();
        assert!(provider.contains(&format!("credential = \"{reference}\"")));
        assert!(!provider.contains("env:ANTHROPIC_API_KEY"));
    }
    assert!(
        config
            .with_file_name(ask["rules_pack"].as_str().unwrap())
            .is_file()
    );
    run(async {
        // The first view is stale now: refused, nothing written.
        assert_eq!(
            api::AskSetup::review(&*ports, &alice, choose(&off, api::AskProvider::Off, None))
                .await
                .err(),
            Some(api::Error::Conflict)
        );
        // A review is applied by its own caller only.
        let api::ReviewResult::Ready(review) = api::AskSetup::review(
            &*ports,
            &alice,
            choose(&claude, api::AskProvider::Local, None),
        )
        .await
        .unwrap() else {
            panic!("reviews are immediate");
        };
        assert_eq!(
            api::AskSetup::apply(
                &*ports,
                &person("bob"),
                api::Apply {
                    digest: review.digest,
                    approvals: vec![],
                    signature: None,
                },
            )
            .await
            .err(),
            Some(api::Error::UnknownReview)
        );
        // The local model: its provider file, the owner's step, and the Claude key removed.
        assert_eq!(
            apply(
                &ports,
                &alice,
                choose(&claude, api::AskProvider::Local, None)
            )
            .await,
            Ok(api::Progress::Complete { result: None })
        );
    });
    let local = setup(&ports);
    assert_eq!(local.provider, api::AskProvider::Local);
    assert!(local.ready && !local.key_stored);
    assert!(local.owner_steps[0].contains("llama-server"));
    assert_eq!(
        site_table(&config)["ask"]["providers"]["local"]["network"].as_str(),
        Some("loopback")
    );
    run(async {
        assert_eq!(
            apply(&ports, &alice, choose(&local, api::AskProvider::Off, None)).await,
            Ok(api::Progress::Complete { result: None })
        );
    });
    assert_eq!(setup(&ports).provider, api::AskProvider::Off);
    assert_eq!(
        std::fs::read_to_string(config.with_file_name("site.toml")).unwrap(),
        SITE
    );
    // Each change's own access record (set-up, apply) was sealed; it names who, never the key.
    let sealed = closed_access(&config, ports);
    assert_eq!(
        sealed
            .iter()
            .filter(|a| a.phase == "apply"
                && a.outcome == "change_requested"
                && a.group.as_deref() == Some("set_up")
                && a.person.as_deref() == Some("alice"))
            .count(),
        3,
        "{sealed:?}"
    );
    // The engine has closed: every file read, the key in none.
    for (path, bytes) in files(dir.path()) {
        assert!(
            !bytes.windows(KEY.len()).any(|w| w == KEY.as_bytes()),
            "{} holds the key",
            path.display()
        );
    }
}

#[test]
fn an_ask_table_written_another_way_is_shown_but_not_changed() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let hand = "ask.provider = \"my-own\"\n";
    std::fs::write(config.with_file_name("site.toml"), hand).unwrap();
    let ports = ports(&config);
    let view = setup(&ports);
    assert_eq!(view.provider, api::AskProvider::Other);
    run(async {
        assert_eq!(
            api::AskSetup::review(
                &*ports,
                &person("alice"),
                choose(&view, api::AskProvider::Off, None)
            )
            .await
            .err(),
            Some(api::Error::Conflict)
        );
    });
    assert_eq!(
        std::fs::read_to_string(config.with_file_name("site.toml")).unwrap(),
        hand
    );
}

#[test]
fn uploads_are_bounded_and_kept_by_their_digest_with_an_entry_each() {
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let limits = setup(&ports);
    let upload = |name: &str, media_type: &str, text: String| api::Upload {
        name: name.into(),
        media_type: media_type.into(),
        text,
    };
    let alice = person("alice");
    let max = usize::try_from(limits.upload_bytes).unwrap();
    run(async {
        for (bad, refused) in [
            (
                upload("big.txt", "text/plain", "x".repeat(max + 1)),
                api::Error::Budget,
            ),
            (
                upload("empty.txt", "text/plain", String::new()),
                api::Error::Budget,
            ),
            (
                upload("drawing.pdf", "application/pdf", "%PDF".into()),
                api::Error::InvalidRequest,
            ),
            (
                upload("../escape.txt", "text/plain", "x".into()),
                api::Error::InvalidRequest,
            ),
        ] {
            assert_eq!(
                api::AskUploads::upload(&*ports, &alice, bad).await.err(),
                Some(refused)
            );
        }
        assert!(!ask_setup::uploads_dir(&config).exists());
        let text = "Pump 1 trips above 80 C.\n".to_owned();
        // Audit N03: without the site's data keys nothing is kept, not even in staging.
        assert_eq!(
            api::AskUploads::upload(
                &*ports,
                &alice,
                upload("pumps.md", "text/markdown", text.clone())
            )
            .await
            .err(),
            Some(api::Error::Refused(api::Reason::NoDataKeys))
        );
        assert!(!ask_setup::uploads_dir(&config).exists());
        ask_setup::data_keys(&config);
        let kept = api::AskUploads::upload(
            &*ports,
            &alice,
            upload("pumps.md", "text/markdown", text.clone()),
        )
        .await
        .unwrap();
        let digest: [u8; 32] = Sha256::digest(text.as_bytes()).into();
        assert_eq!(*kept.digest.0.as_bytes(), digest);
        assert_eq!((kept.bytes, kept.by.as_str()), (text.len() as u64, "alice"));
        // The same bytes again: one file, two entries.
        api::AskUploads::upload(
            &*ports,
            &person("bob"),
            upload("copy.md", "text/markdown", text.clone()),
        )
        .await
        .unwrap();
        let folder = ask_setup::uploads_dir(&config);
        let name = kept.digest.0.to_string();
        // Kept encrypted in the document store; no plaintext copy anywhere the engine writes.
        assert!(!folder.join(&name).exists());
        let settings = ask_setup::Settings::load(&config).unwrap();
        assert_eq!(
            ask_setup::read_upload(&config, &settings.uploads, &kept.digest)
                .unwrap()
                .text,
            text
        );
        let entries: Vec<api::UploadView> =
            serde_json::from_slice(&std::fs::read(folder.join(format!("{name}.json"))).unwrap())
                .unwrap();
        assert_eq!(
            entries.iter().map(|e| e.by.as_str()).collect::<Vec<_>>(),
            ["alice", "bob"]
        );
        // Bytes changed on disk are never sent as the upload.
        let stored = kyubi_collector::state::dir(&config)
            .join("documents")
            .join(format!("{name}.kyd"));
        let mut bytes = std::fs::read(&stored).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        std::fs::write(&stored, bytes).unwrap();
        assert_eq!(
            ask_setup::read_upload(&config, &settings.uploads, &kept.digest).err(),
            Some(api::Error::Unavailable)
        );
    });
    // Every upload's access record was sealed before it was kept: the one refused for want of
    // data keys and the two kept.
    // The scan below reads every file the engine wrote, so it waits for the documents engine's
    // log to close too: while open, its writer holds the log's lock, and Windows refuses a read
    // of a locked range (os error 33) where Unix locks are advisory.
    let documents_closed = ports
        .documents
        .closed()
        .unwrap_or_else(|| panic!("the documents log's close is watched once"));
    let sealed = closed_access(&config, ports);
    let _ = documents_closed.recv();
    let mut files = vec![dir.path().to_path_buf()];
    while let Some(at) = files.pop() {
        for entry in std::fs::read_dir(&at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.push(path);
            } else {
                let bytes =
                    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                assert!(
                    !bytes.windows(17).any(|w| w == b"trips above 80 C."),
                    "{} holds the upload in plaintext",
                    path.display()
                );
            }
        }
    }
    assert_eq!(
        sealed
            .iter()
            .filter(|a| a.phase == "apply" && a.group.as_deref() == Some("context"))
            .count(),
        3,
        "{sealed:?}"
    );
    let mut files = vec![dir.path().to_path_buf()];
    while let Some(at) = files.pop() {
        for entry in std::fs::read_dir(&at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.push(path);
            } else {
                let bytes =
                    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                assert!(
                    !bytes.windows(17).any(|w| w == b"trips above 80 C."),
                    "{} holds the upload in plaintext",
                    path.display()
                );
            }
        }
    }
}
