use super::*;
use crate::keys::StoreKeys;

const NOW: i64 = 1_800_000_000_000;

fn first_run() -> (tempfile::TempDir, FirstRun) {
    let dir = tempfile::tempdir().unwrap();
    let keys = Arc::new(StoreKeys::with_rounds(
        dir.path().join("store"),
        NonZeroU32::MIN,
    ));
    let run = FirstRun::with_rounds(dir.path(), keys, NonZeroU32::MIN);
    (dir, run)
}

const PASSWORD: &str = "correct horse battery";

#[test]
fn the_whole_first_run_once() {
    let (dir, run) = first_run();
    assert_eq!(run.step().unwrap(), Step::Admin);
    let code = run.new_code(NOW).unwrap();
    assert_eq!(code.len(), 9);
    assert_eq!(&code[4..5], "-");
    assert_eq!(run.issue_recovery().unwrap_err(), FirstRunError::NotYet);
    assert_eq!(
        run.create_admin(&code, " Anna Müller ", PASSWORD, NOW)
            .unwrap(),
        "Anna Müller"
    );
    assert_eq!(run.step().unwrap(), Step::Recovery);
    assert_eq!(run.finish(true).unwrap_err(), FirstRunError::NotYet);
    let key = run.issue_recovery().unwrap();
    assert_eq!(run.finish(false).unwrap_err(), FirstRunError::NotStored);
    run.finish(true).unwrap();
    assert_eq!(run.step().unwrap(), Step::Done);
    // Nothing of the first run can run again.
    assert_eq!(run.new_code(NOW).unwrap_err(), FirstRunError::Finished);
    assert_eq!(
        run.create_admin(&code, "Eve", PASSWORD, NOW).unwrap_err(),
        FirstRunError::Finished
    );
    assert_eq!(run.issue_recovery().unwrap_err(), FirstRunError::Finished);
    assert_eq!(run.finish(true).unwrap_err(), FirstRunError::Finished);
    // Sign-in works; the state file holds no code, password or key.
    assert_eq!(
        run.sign_in("Anna Müller", PASSWORD, NOW).unwrap(),
        "Anna Müller"
    );
    let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
    for secret in [
        code.as_str(),
        &code.replace('-', ""),
        PASSWORD,
        &key.grouped(),
    ] {
        assert!(!text.contains(secret), "{secret} is in the state file");
    }
}

#[test]
fn the_code_is_single_use() {
    let (_dir, run) = first_run();
    let code = run.new_code(NOW).unwrap();
    run.create_admin(&code, "Anna", PASSWORD, NOW).unwrap();
    assert_eq!(
        run.create_admin(&code, "Eve", PASSWORD, NOW).unwrap_err(),
        FirstRunError::AdminExists
    );
    assert_eq!(run.new_code(NOW).unwrap_err(), FirstRunError::AdminExists);
}

#[test]
fn no_code_an_expired_code_and_a_replaced_code_are_refused() {
    let (_dir, run) = first_run();
    assert_eq!(
        run.create_admin("1234-5678", "Anna", PASSWORD, NOW)
            .unwrap_err(),
        FirstRunError::NoCode
    );
    let old = run.new_code(NOW).unwrap();
    let new = run.new_code(NOW).unwrap();
    if old != new {
        assert_eq!(
            run.create_admin(&old, "Anna", PASSWORD, NOW).unwrap_err(),
            FirstRunError::WrongCode
        );
    }
    assert_eq!(
        run.create_admin(&new, "Anna", PASSWORD, NOW + Policy::default().code_life_ms)
            .unwrap_err(),
        FirstRunError::Expired
    );
    assert_eq!(
        run.create_admin(&new, "Anna", PASSWORD, NOW).unwrap_err(),
        FirstRunError::NoCode
    );
}

#[test]
fn wrong_codes_lock_after_five_tries_until_a_new_code_or_ten_minutes() {
    let (_dir, run) = first_run();
    let code = run.new_code(NOW).unwrap();
    let wrong = if code == "0000-0000" {
        "1111-1111"
    } else {
        "0000-0000"
    };
    for _ in 0..Policy::default().tries {
        assert_eq!(
            run.create_admin(wrong, "Anna", PASSWORD, NOW).unwrap_err(),
            FirstRunError::WrongCode
        );
    }
    // Locked: even the right code is refused now.
    assert_eq!(
        run.create_admin(&code, "Anna", PASSWORD, NOW + 1)
            .unwrap_err(),
        FirstRunError::Locked
    );
    // Ten minutes later it may be tried again.
    run.create_admin(
        &code,
        "Anna",
        PASSWORD,
        NOW + Policy::default().try_window_ms,
    )
    .unwrap();
}

#[test]
fn a_new_code_lifts_the_lock() {
    let (_dir, run) = first_run();
    run.new_code(NOW).unwrap();
    for _ in 0..Policy::default().tries {
        let _ = run.create_admin("9999-9998", "Anna", PASSWORD, NOW);
    }
    let code = run.new_code(NOW).unwrap();
    run.create_admin(&code, "Anna", PASSWORD, NOW).unwrap();
}

#[test]
fn hostile_names_codes_and_passwords_are_refused() {
    let (_dir, run) = first_run();
    let code = run.new_code(NOW).unwrap();
    for name in [
        "",
        "   ",
        "a/b",
        "<script>",
        "Anna\u{0}",
        "x\ny",
        &"a".repeat(65),
    ] {
        assert_eq!(
            run.create_admin(&code, name, PASSWORD, NOW).unwrap_err(),
            FirstRunError::BadName,
            "{name:?}"
        );
    }
    for password in [
        "short",
        "eleven char",
        "tab\there-and-long",
        &"p".repeat(257),
    ] {
        assert_eq!(
            run.create_admin(&code, "Anna", password, NOW).unwrap_err(),
            FirstRunError::BadPassword,
            "{password:?}"
        );
    }
    for typed in [
        "",
        "12345678901234567890123456789012345",
        "four-two",
        "4821 7736 1",
    ] {
        assert_eq!(
            run.create_admin(typed, "Anna", PASSWORD, NOW).unwrap_err(),
            FirstRunError::WrongCode,
            "{typed:?}"
        );
    }
    // The right code still works (four wrong tries so far, under the lock).
    run.create_admin(&code, "Anna", PASSWORD, NOW).unwrap();
}

#[test]
fn sign_in_counts_wrong_tries_and_locks() {
    let (_dir, run) = first_run();
    assert_eq!(
        run.sign_in("Anna", PASSWORD, NOW).unwrap_err(),
        FirstRunError::NotYet
    );
    let code = run.new_code(NOW).unwrap();
    run.create_admin(&code, "Anna", PASSWORD, NOW).unwrap();
    assert_eq!(
        run.sign_in("anna", PASSWORD, NOW).unwrap_err(),
        FirstRunError::WrongSignIn
    );
    for _ in 1..Policy::default().tries {
        assert_eq!(
            run.sign_in("Anna", "wrong password!", NOW).unwrap_err(),
            FirstRunError::WrongSignIn
        );
    }
    assert_eq!(
        run.sign_in("Anna", PASSWORD, NOW).unwrap_err(),
        FirstRunError::Locked
    );
    assert_eq!(
        run.sign_in("Anna", PASSWORD, NOW + Policy::default().try_window_ms)
            .unwrap(),
        "Anna"
    );
}

#[test]
fn a_recovery_key_asked_again_is_the_same_until_finish_and_a_restart_replaces_it() {
    let dir = tempfile::tempdir().unwrap();
    let keys = Arc::new(StoreKeys::with_rounds(
        dir.path().join("store"),
        NonZeroU32::MIN,
    ));
    let run = FirstRun::with_rounds(dir.path(), keys.clone(), NonZeroU32::MIN);
    let code = run.new_code(NOW).unwrap();
    run.create_admin(&code, "Anna", PASSWORD, NOW).unwrap();
    let first = run.issue_recovery().unwrap();
    // Asked again (another session, a reloaded page): the same key, still the one that opens.
    let again = run.issue_recovery().unwrap();
    assert_eq!(first.grouped(), again.grouped());
    assert!(keys.check_recovery(&first.grouped()).unwrap());
    // The key is only in memory: no file under the box's folder holds it.
    for path in walk(dir.path()) {
        let bytes = std::fs::read(&path).unwrap();
        for form in [first.grouped(), first.grouped().replace('-', "")] {
            assert!(
                !bytes.windows(form.len()).any(|w| w == form.as_bytes()),
                "{} holds the recovery key",
                path.display()
            );
        }
    }
    // A restart forgets it: a new key is issued and the earlier one opens nothing.
    drop(run);
    let restarted = FirstRun::with_rounds(dir.path(), keys.clone(), NonZeroU32::MIN);
    let second = restarted.issue_recovery().unwrap();
    assert_ne!(first.grouped(), second.grouped());
    assert!(!keys.check_recovery(&first.grouped()).unwrap());
    assert!(keys.check_recovery(&second.grouped()).unwrap());
    // Finished: none is handed out again.
    restarted.finish(true).unwrap();
    assert_eq!(
        restarted.issue_recovery().unwrap_err(),
        FirstRunError::Finished
    );
}

/// Every file under `dir`.
fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap().map(Result::unwrap) {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found
}

#[test]
fn a_damaged_state_file_is_refused_not_read_as_new() {
    let (dir, run) = first_run();
    std::fs::write(dir.path().join(FILE), "{ not json").unwrap();
    assert_eq!(run.step().unwrap_err(), FirstRunError::Unavailable);
    assert_eq!(run.new_code(NOW).unwrap_err(), FirstRunError::Unavailable);
}

#[test]
fn the_code_is_taken_with_or_without_its_dash_and_spaces() {
    for typed in [
        |c: &str| c.to_owned(),
        |c: &str| c.replace('-', ""),
        |c: &str| format!("  {} ", c.replace('-', " - ")),
        |c: &str| c.replace('-', " "),
    ] {
        let (_dir, run) = first_run();
        let code = run.new_code(NOW).unwrap();
        run.create_admin(&typed(&code), "Anna", PASSWORD, NOW)
            .unwrap();
    }
}

#[test]
fn a_wrongly_typed_code_counts_as_a_try_and_the_lock_is_unchanged() {
    let (_dir, run) = first_run();
    let code = run.new_code(NOW).unwrap();
    let digits = code.replace('-', "");
    let mut letters = digits.clone();
    letters.replace_range(0..1, "a");
    let wrong = [
        format!("{digits}1"),
        letters,
        format!("{digits}.").replace('.', "/"),
        "x".repeat(Policy::default().code_typed_bytes + 1),
        if digits == "00000000" {
            "11111111".into()
        } else {
            "00000000".into()
        },
    ];
    for typed in &wrong {
        assert_eq!(
            run.create_admin(typed, "Anna", PASSWORD, NOW).unwrap_err(),
            FirstRunError::WrongCode,
            "{typed}"
        );
    }
    // Five wrong tries: locked, as before.
    assert_eq!(wrong.len() as u32, Policy::default().tries);
    assert_eq!(
        run.create_admin(&code, "Anna", PASSWORD, NOW + 1)
            .unwrap_err(),
        FirstRunError::Locked
    );
}

#[test]
fn a_code_waits_until_it_expires_or_the_admin_is_made() {
    let (_dir, run) = first_run();
    assert!(!run.code_waiting(NOW).unwrap());
    let code = run.new_code(NOW).unwrap();
    assert!(run.code_waiting(NOW).unwrap());
    assert!(
        !run.code_waiting(NOW + Policy::default().code_life_ms)
            .unwrap()
    );
    run.create_admin(&code, "Anna", PASSWORD, NOW).unwrap();
    assert!(!run.code_waiting(NOW).unwrap());
}
