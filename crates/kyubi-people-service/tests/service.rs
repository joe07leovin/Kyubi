//! The people service against its ports: load, failure and hostile input (rules 14). Passwords
//! are hashed with few rounds so the tests are quick; the limits and the seal-then-save order
//! are the real ones.

#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_people_service::protocol::Reply;
use kyubi_people_service::{MemorySeal, PeopleService, Request, Seal as _, Setup};
use kyubi_security::first_run::FirstRun;
use kyubi_security::keys::StoreKeys;
use kyubi_security::people::port::PeoplePort;
use kyubi_security::people::store::{PeopleError, StoreFiles};
use kyubi_security::people::{Action, By, PeopleChange, Policy};
use std::num::NonZeroU32;
use std::sync::Arc;

const NOW: i64 = 1_800_000_000_000;
const OLD: &str = "correct horse battery";
const NEW: &str = "a brand new password";

fn rounds(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).expect("nonzero")
}

struct Rig {
    dir: tempfile::TempDir,
    seal: Arc<MemorySeal>,
    first: Arc<FirstRun>,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().expect("dir");
    let keys = Arc::new(StoreKeys::with_rounds(dir.path().join("store"), rounds(1)));
    let first = Arc::new(FirstRun::with_rounds(dir.path(), keys, rounds(2)));
    let code = first.new_code(NOW).expect("code");
    first
        .create_admin(&code, "Anna Silva", OLD, NOW)
        .expect("admin");
    Rig {
        dir,
        seal: Arc::new(MemorySeal::default()),
        first,
    }
}

fn start_with(rig: &Rig, policy: Policy, hash_rounds: u32) -> Result<PeopleService, PeopleError> {
    PeopleService::start(
        Setup {
            dir: rig.dir.path().to_path_buf(),
            policy,
            seal: rig.seal.clone(),
            first_run: Some(rig.first.clone()),
            admin_role: Some("operator".into()),
            rounds: rounds(hash_rounds),
        },
        NOW,
    )
}

fn start(rig: &Rig) -> PeopleService {
    start_with(rig, Policy::default(), 2).expect("started")
}

fn by() -> By {
    By::BoxLocal {
        os_account: "root".into(),
        os_id: "0".into(),
        how: "channel".into(),
    }
}

fn reset(service: &PeopleService, name: &str, at: i64) -> String {
    match service.admin(
        &Request::Reset {
            name: name.into(),
            drop_keys: false,
        },
        &by(),
        at,
    ) {
        Reply::Reset { code, .. } => code,
        other => panic!("not a reset: {other:?}"),
    }
}

fn everything_sealed(rig: &Rig) -> String {
    rig.seal
        .records()
        .iter()
        .map(|r| serde_json::to_string(r).expect("json"))
        .collect()
}

#[test]
fn the_first_admin_is_carried_over_once_and_signs_in_with_the_same_password() {
    let rig = rig();
    let service = start(&rig);
    let signed = service
        .sign_in("anna silva", OLD, "10.0.0.1", NOW)
        .expect("in");
    assert_eq!(signed.caller, "admin.Anna_Silva");
    assert_eq!(signed.role, "operator");
    assert!(rig.first.admin_credentials().expect("read").is_none());
    let state = std::fs::read_to_string(rig.dir.path().join("first-run.json")).expect("file");
    assert!(!state.contains("\"hash\": \"") || state.contains("\"hash\": \"\""));
    assert!(matches!(
        rig.seal.records().first().map(|r| &r.action),
        Some(Action::Migrated)
    ));
    assert_eq!(
        service.sign_in("Anna Silva", "wrong password!", "10.0.0.1", NOW),
        Err(PeopleError::WrongSignIn)
    );
    // A second start carries nothing over again.
    drop(service);
    let again = start(&rig);
    assert_eq!(rig.seal.records().len(), 1);
    assert!(again.sign_in("Anna Silva", OLD, "a", NOW).is_ok());
}

#[test]
fn a_reset_redeems_once_sets_a_password_ends_old_sessions_and_seals_no_secret() {
    let rig = rig();
    let service = start(&rig);
    let before = service.sign_in("Anna Silva", OLD, "a", NOW).expect("in");
    let code = reset(&service, "Anna Silva", NOW + 10);
    assert!(
        !service.live("Anna Silva", before.epoch),
        "the reset ended it"
    );
    let signed = service
        .redeem(&code.to_lowercase(), NEW, "10.0.0.2", NOW + 20)
        .expect("redeemed");
    assert!(service.live("Anna Silva", signed.epoch));
    assert_eq!(
        service.redeem(&code, NEW, "10.0.0.2", NOW + 30),
        Err(PeopleError::CodeUsed)
    );
    assert!(service.sign_in("Anna Silva", NEW, "a", NOW + 40).is_ok());
    assert_eq!(
        service.sign_in("Anna Silva", OLD, "a", NOW + 40),
        Err(PeopleError::WrongSignIn)
    );
    let sealed = everything_sealed(&rig);
    let store = std::fs::read_to_string(rig.dir.path().join("people.json")).expect("store");
    for secret in [code.as_str(), &code.replace('-', ""), NEW, OLD] {
        assert!(!sealed.contains(secret), "{secret:?} is in a sealed record");
        assert!(!store.contains(secret), "{secret:?} is in the store");
    }
    let actions: Vec<_> = rig.seal.records().into_iter().map(|r| r.action).collect();
    assert!(matches!(actions[1], Action::ResetIssued { .. }));
    assert_eq!(actions[2], Action::PasswordSet);
}

#[test]
fn each_refusal_of_a_code_has_its_own_word() {
    let rig = rig();
    let service = start(&rig);
    let first = reset(&service, "Anna Silva", NOW);
    assert_eq!(
        service.redeem(&first, NEW, "a", NOW + 3_600_000),
        Err(PeopleError::CodeExpired)
    );
    let second = reset(&service, "Anna Silva", NOW + 1);
    assert_eq!(
        service.redeem(&first, NEW, "a", NOW + 2),
        Err(PeopleError::CodeNotRight),
        "a new code replaces the old"
    );
    service.admin(
        &Request::Disable {
            name: "Anna Silva".into(),
        },
        &by(),
        NOW + 3,
    );
    assert_eq!(
        service.redeem(&second, NEW, "a", NOW + 4),
        Err(PeopleError::CodeEnded)
    );
    assert!(!service.live("Anna Silva", 0));
    assert_eq!(
        service.sign_in("Anna Silva", OLD, "a", NOW + 5),
        Err(PeopleError::WrongSignIn),
        "a disabled person signs in nowhere"
    );
    assert!(matches!(
        service.admin(
            &Request::Reset {
                name: "Anna Silva".into(),
                drop_keys: true
            },
            &by(),
            NOW + 6
        ),
        Reply::Refused(r) if r.word == "disabled"
    ));
    service.admin(
        &Request::Enable {
            name: "Anna Silva".into(),
        },
        &by(),
        NOW + 7,
    );
    assert!(service.sign_in("Anna Silva", OLD, "a", NOW + 8).is_ok());
}

#[test]
fn distributed_guessing_of_codes_is_capped_per_address_and_per_box_and_every_cap_is_sealed() {
    let rig = rig();
    let service = start(&rig);
    let real = reset(&service, "Anna Silva", NOW);
    let sealed_before = rig.seal.records().len();
    let policy = Policy::default();
    let mut served = 0_u32;
    let mut refused_by_limit = 0_u32;
    let mut per_address = std::collections::HashMap::<String, u32>::new();
    // 10,000 tries with random codes from 1,000 addresses, inside one window.
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    for i in 0..10_000_u32 {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let guess = format!("{:016X}", seed ^ u64::from(i)).replace(['0', '1', 'I', 'O'], "A");
        let address = format!("198.51.{}.{}", (i % 1000) / 250, i % 250);
        match service.redeem(&guess, NEW, &address, NOW + 100) {
            Err(PeopleError::CodeNotRight) => {
                served += 1;
                *per_address.entry(address).or_default() += 1;
            }
            Err(PeopleError::AddressLimit | PeopleError::BoxLimit) => refused_by_limit += 1,
            other => panic!("a guess got {other:?}"),
        }
    }
    assert!(
        served <= policy.redeem_per_box,
        "{served} guesses were served"
    );
    assert!(
        per_address
            .values()
            .all(|n| *n <= policy.redeem_per_address)
    );
    assert_eq!(served + refused_by_limit, 10_000);
    let sealed_refusals = rig.seal.records()[sealed_before..]
        .iter()
        .filter(|r| matches!(r.action, Action::RedeemRefused { .. }))
        .count();
    assert_eq!(
        sealed_refusals as u32, refused_by_limit,
        "every cap hit is sealed"
    );
    // The real person is held by the box's cap during the flood, and redeems after it.
    assert_eq!(
        service.redeem(&real, NEW, "203.0.113.9", NOW + 200),
        Err(PeopleError::BoxLimit)
    );
    let after = NOW + 100 + policy.redeem_window_ms + 1;
    assert!(service.redeem(&real, NEW, "203.0.113.9", after).is_ok());
}

#[test]
fn many_wrong_passwords_are_bounded_by_hash_slots_and_the_right_person_still_signs_in() {
    let rig = rig();
    // Slow enough hashing that two slots are visibly the limit.
    let service = Arc::new(start_with(&rig, Policy::default(), 40_000).expect("started"));
    let busy = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let wrong = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let mut threads = Vec::new();
    for t in 0..50_u32 {
        let (service, busy, wrong) = (service.clone(), busy.clone(), wrong.clone());
        threads.push(std::thread::spawn(move || {
            for k in 0..4_u32 {
                let name = format!("person {t}");
                match service.sign_in(&name, "not the password!", &format!("10.1.{t}.{k}"), NOW) {
                    Err(PeopleError::Busy) => {
                        busy.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    }
                    Err(PeopleError::WrongSignIn) => {
                        wrong.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    }
                    Err(PeopleError::Wait(_) | PeopleError::AddressLimit) => {}
                    other => panic!("{other:?}"),
                }
            }
        }));
    }
    let began = std::time::Instant::now();
    let mut signed_in = false;
    while began.elapsed() < std::time::Duration::from_secs(5) && !signed_in {
        signed_in = service.sign_in("Anna Silva", OLD, "192.0.2.1", NOW).is_ok();
    }
    for t in threads {
        t.join().expect("thread");
    }
    assert!(signed_in, "the right person signed in within the deadline");
    assert!(
        busy.load(std::sync::atomic::Ordering::SeqCst) > 0,
        "slots were the limit"
    );
}

#[test]
fn a_thousand_people_list_and_sign_in_quickly() {
    let rig = rig();
    drop(start(&rig));
    let policy = Policy::default();
    let files = StoreFiles::new(rig.dir.path(), &policy);
    let (mut store, _) = files.load().expect("load").expect("store");
    let password = kyubi_security::people::store::hash_password(NEW, rounds(2)).expect("hash");
    for i in 0..999 {
        let person = kyubi_security::people::store::Person {
            name: format!("Person {i}"),
            caller: format!("person.{i}"),
            role: "viewer".into(),
            enabled: true,
            password: Some(password.clone()),
            code: None,
            epoch: 0,
        };
        store = store.with_person(person, &policy).expect("added");
    }
    let digest = files.stage(&store, None).expect("staged");
    rig.seal
        .seal(&PeopleChange {
            at_ms: NOW,
            account: String::new(),
            action: Action::Resealed,
            by: by(),
            store_version: store.version,
            store_digest: kyubi_fs::hex::encode(&digest),
        })
        .expect("sealed");
    files.commit().expect("committed");
    let service = start(&rig);
    assert!(!service.held());
    let began = std::time::Instant::now();
    let Reply::List { rows, .. } = service.admin(&Request::List {}, &by(), NOW) else {
        panic!("not a list");
    };
    assert_eq!(rows.len(), 1000);
    assert!(service.sign_in("Person 998", NEW, "a", NOW).is_ok());
    assert!(began.elapsed() < std::time::Duration::from_secs(2));
}

#[test]
fn a_store_edited_alone_holds_password_sign_in_until_a_box_local_change_seals_it_again() {
    let rig = rig();
    let service = start(&rig);
    drop(service);
    // A hand edit of the store alone.
    let path = rig.dir.path().join("people.json");
    let text = std::fs::read_to_string(&path).expect("store");
    std::fs::write(&path, text.replace("operator", "admin")).expect("edit");
    let service = start(&rig);
    assert!(service.held());
    assert_eq!(
        service.sign_in("Anna Silva", OLD, "a", NOW),
        Err(PeopleError::StoreChanged)
    );
    assert_eq!(
        service.redeem("K7QF-2M9X-TR4C-8HJW", NEW, "a", NOW),
        Err(PeopleError::StoreChanged)
    );
    let Reply::List { held, .. } = service.admin(&Request::List {}, &by(), NOW) else {
        panic!("list");
    };
    assert!(held);
    reset(&service, "Anna Silva", NOW);
    assert!(!service.held());
    assert!(
        rig.seal
            .records()
            .iter()
            .any(|r| r.action == Action::Resealed)
    );
    assert!(service.sign_in("Anna Silva", OLD, "a", NOW).is_ok());
}

#[test]
fn a_change_that_cannot_be_sealed_is_not_made() {
    let rig = rig();
    let service = start(&rig);
    let path = rig.dir.path().join("people.json");
    let before = std::fs::read(&path).expect("store");
    rig.seal
        .failing
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let reply = service.admin(
        &Request::Reset {
            name: "Anna Silva".into(),
            drop_keys: false,
        },
        &by(),
        NOW,
    );
    assert!(matches!(reply, Reply::Refused(_)));
    assert_eq!(std::fs::read(&path).expect("store"), before);
    assert!(!rig.dir.path().join("people.json.next").exists());
    assert!(service.sign_in("Anna Silva", OLD, "a", NOW).is_ok());
}

#[test]
fn a_crash_between_seal_and_save_is_finished_at_the_next_start_and_an_unsealed_stage_is_dropped() {
    let rig = rig();
    let service = start(&rig);
    drop(service);
    let policy = Policy::default();
    let files = StoreFiles::new(rig.dir.path(), &policy);
    let (store, _) = files.load().expect("load").expect("store");
    // Sealed, not saved.
    let next = store.disable("Anna Silva").expect("disabled");
    let digest = files.stage(&next, None).expect("staged");
    rig.seal
        .seal(&PeopleChange {
            at_ms: NOW,
            account: "Anna Silva".into(),
            action: Action::Disabled,
            by: by(),
            store_version: next.version,
            store_digest: kyubi_fs::hex::encode(&digest),
        })
        .expect("sealed");
    let service = start(&rig);
    assert!(!service.held());
    assert_eq!(
        service.sign_in("Anna Silva", OLD, "a", NOW),
        Err(PeopleError::WrongSignIn),
        "the sealed disable was applied"
    );
    drop(service);
    // Staged, never sealed.
    let (store, _) = files.load().expect("load").expect("store");
    files
        .stage(&store.enable("Anna Silva").expect("e"), None)
        .expect("staged");
    let service = start(&rig);
    assert!(!rig.dir.path().join("people.json.next").exists());
    assert_eq!(
        service.sign_in("Anna Silva", OLD, "a", NOW),
        Err(PeopleError::WrongSignIn),
        "the unsealed enable was dropped"
    );
}

#[test]
fn hostile_input_is_refused_before_any_hash_and_nothing_secret_is_in_an_error() {
    let rig = rig();
    let service = start_with(&rig, Policy::default(), 600_000).expect("started");
    let code = reset(&service, "Anna Silva", NOW);
    let began = std::time::Instant::now();
    let big = "x".repeat(1_000_000);
    for bad in [big.as_str(), "short", "twelve chars\u{7}"] {
        assert!(matches!(
            service.redeem(&code, bad, "h", NOW),
            Err(PeopleError::BadPassword(_))
        ));
    }
    assert_eq!(
        service.sign_in("Anna Silva", &big, "h", NOW),
        Err(PeopleError::WrongSignIn)
    );
    assert_eq!(
        service.sign_in(&"n".repeat(100_000), OLD, "h", NOW),
        Err(PeopleError::WrongSignIn)
    );
    for bad in [
        "\u{664}\u{665}\u{666}\u{667}\u{668}\u{669}\u{66a}\u{66b}",
        "K7QF-2M9X-TR4C-8HJW-EXTRA-EXTRA-EXTRA",
        "K7QF 2M9X TR4C 8HJ\u{ff37}",
        "",
    ] {
        assert_eq!(
            service.redeem(bad, NEW, "h2", NOW),
            Err(PeopleError::CodeNotRight)
        );
    }
    // Six real hashes would take seconds at 600,000 rounds: none of these made one.
    assert!(began.elapsed() < std::time::Duration::from_secs(2));
    for name in ["Ana\u{202e}", "a\nb", "", &"y".repeat(500)] {
        assert!(matches!(
            service.admin(
                &Request::Reset {
                    name: name.into(),
                    drop_keys: false
                },
                &by(),
                NOW
            ),
            Reply::Refused(_)
        ));
    }
    let errors = format!(
        "{:?}{:?}",
        service.redeem(&code, "short", "h", NOW),
        service.sign_in("Anna Silva", "wrong password!", "h", NOW)
    );
    assert!(!errors.contains(&code) && !errors.contains("wrong password!"));
}
