//! Ask's setup and uploads through the real engine's door ports: Ask says why it is off; a
//! Claude key goes to the secret store and nowhere else; the provider change is reviewed, its
//! access record sealed, then applied on the site settings it was made on, keeping every other
//! table as written; a stale view or an [ask] written another way is refused; a question's
//! attachment is an uploaded text document read by its version within the bound.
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
fn an_attachment_is_an_uploaded_text_document_read_by_its_version_within_the_bound() {
    use api::Uploads as _;
    use base64::Engine as _;
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    let max = usize::try_from(setup(&ports).upload_bytes).unwrap();
    let upload = |name: &str, bytes: &[u8]| api::DocumentUpload {
        name: name.into(),
        kind: None,
        from: None,
        content: base64::engine::general_purpose::STANDARD.encode(bytes),
    };
    let text = "Pump 1 trips above 80 C.\n";
    let alice = person("alice");
    // Without the site's data keys nothing is kept, so nothing can be attached.
    assert_eq!(
        run(ports.upload(&alice, upload("pumps.txt", text.as_bytes()))).err(),
        Some(api::Error::Refused(api::Reason::NoDataKeys))
    );
    ask_setup::data_keys(&config);
    let sealed = ports.documents.seal_events().unwrap();
    let kept = run(ports.upload(&alice, upload("pumps.txt", text.as_bytes()))).unwrap();
    let big = run(ports.upload(&alice, upload("big.txt", "x".repeat(max + 1).as_bytes()))).unwrap();
    let attached = |version: &str| ports.documents.attached(version, max);
    // Waiting to be sealed (its receipt names it) and once kept: the same name and text.
    let first = attached(&kept.version).unwrap();
    assert_eq!(
        (first.name.as_str(), first.text.as_str()),
        ("pumps.txt", text)
    );
    // Sealed when the engine says so: no waiting on the clock.
    while sealed
        .recv()
        .expect("the engine ended before it sealed the attachment")
        != kept.version
    {}
    assert_eq!(attached(&kept.version).unwrap(), first);
    assert_eq!(attached(&"ab".repeat(32)).err(), Some(api::Error::NotFound));
    assert_eq!(attached(&big.version).err(), Some(api::Error::Budget));
    // Bytes changed on disk are never sent with a question.
    let stored = kyubi_collector::state::dir(&config)
        .join("documents")
        .join(format!("{}.kyd", kept.version));
    let mut bytes = std::fs::read(&stored).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(&stored, bytes).unwrap();
    assert_eq!(attached(&kept.version).err(), Some(api::Error::Unavailable));
}

#[test]
fn an_attached_csv_and_markdown_file_keep_their_type() {
    use api::Uploads as _;
    use base64::Engine as _;
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    ask_setup::data_keys(&config);
    let max = usize::try_from(setup(&ports).upload_bytes).unwrap();
    let alice = person("alice");
    let keep = |name: &str, text: &str| {
        let file = api::DocumentUpload {
            name: name.into(),
            kind: None,
            from: None,
            content: base64::engine::general_purpose::STANDARD.encode(text.as_bytes()),
        };
        run(ports.upload(&alice, file)).unwrap().version
    };
    let csv = keep("trips.csv", "pump,trip_c\nP-1,80\nP-2,85\n");
    let markdown = keep("notes.md", "# Pump notes\nPump 1 trips above 80 C.\n");
    let plain = keep("pumps.txt", "Pump 1 trips above 80 C.\n");
    let media = |version: &str| ports.documents.attached(version, max).unwrap().media_type;
    assert_eq!(media(&csv), "text/csv");
    assert_eq!(media(&markdown), "text/markdown");
    assert_eq!(media(&plain), "text/plain");
}

#[test]
fn an_attached_text_file_with_an_ending_the_table_does_not_list_is_refused() {
    use api::Uploads as _;
    use base64::Engine as _;
    let dir = TempDir::new().unwrap();
    let config = config_in(dir.path());
    let ports = ports(&config);
    ask_setup::data_keys(&config);
    let max = usize::try_from(setup(&ports).upload_bytes).unwrap();
    let alice = person("alice");
    let keep = |name: &str, text: &str| {
        let file = api::DocumentUpload {
            name: name.into(),
            // A kind is said, so the file is kept; only its ending is in question.
            kind: Some("logbook".into()),
            from: None,
            content: base64::engine::general_purpose::STANDARD.encode(text.as_bytes()),
        };
        run(ports.upload(&alice, file)).unwrap().version
    };
    for (name, text) in [
        ("plan.svg", "<svg/>"),
        ("plant.xml", "<plant/>"),
        ("noending", "x"),
    ] {
        let version = keep(name, text);
        assert_eq!(
            ports.documents.attached(&version, max).err(),
            Some(api::Error::Refused(api::Reason::UploadTypeNotAllowed)),
            "{name}"
        );
    }
    let listed = keep(
        "pumps.txt",
        "Pump 1 trips above 80 C.
",
    );
    assert_eq!(
        ports.documents.attached(&listed, max).unwrap().media_type,
        "text/plain"
    );
}
