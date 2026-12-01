//! The offline path and the local channel, as the current user (the tests are not root: the
//! account the files are given to is the current one, and "nobody" is the account the current
//! user cannot give files to, which stands in for any failed ownership restore).
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use kyubi_people_service::offline::{Offline, OfflineError, OfflineLog};
use kyubi_people_service::protocol::Reply;
use kyubi_people_service::seal::{Seal, SealError};
use kyubi_people_service::{MemorySeal, PeopleService, Request, Setup};
use kyubi_security::first_run::FirstRun;
use kyubi_security::keys::StoreKeys;
use kyubi_security::local::Peer;
use kyubi_security::local::unix::{Expect, Server, account_name, call, own_uid};
use kyubi_security::people::Policy;
use kyubi_security::people::port::PeoplePort as _;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// The access log as the offline path holds it, over the in-memory seal. Its folder is
/// `access-log` in the state folder (made when the log opens); `after_seal` runs on that folder
/// after each seal (a test plants a link there); a seal after close is refused, as the real
/// log's is.
struct MemLog<'a> {
    seal: &'a MemorySeal,
    dir: PathBuf,
    after_seal: &'a AfterSeal,
    closed: AtomicBool,
}

type AfterSeal = dyn Fn(&Path) + Sync;

impl Seal for MemLog<'_> {
    fn seal(&self, change: &kyubi_security::people::PeopleChange) -> Result<u64, SealError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(SealError("closed".into()));
        }
        let sealed = self.seal.seal(change)?;
        (self.after_seal)(&self.dir);
        Ok(sealed)
    }
    fn last(&self) -> Result<Option<kyubi_security::people::PeopleChange>, SealError> {
        self.seal.last()
    }
}

impl OfflineLog for MemLog<'_> {
    fn dir(&self) -> PathBuf {
        self.dir.clone()
    }
    fn close(&self) -> Result<(), SealError> {
        self.closed.store(true, Ordering::SeqCst);
        Ok(())
    }
}

type Identity = dyn Fn() -> Result<Peer, kyubi_security::local::ChannelError>;

/// One offline request; `opened` counts the opens of the log.
#[allow(clippy::too_many_arguments)]
fn run_offline(
    dir: &std::path::Path,
    seal: &MemorySeal,
    account: &str,
    identity: &Identity,
    after_seal: &AfterSeal,
    opened: &AtomicUsize,
    request: &Request,
    now: i64,
) -> Result<Reply, OfflineError> {
    fn boxed<'a>(log: MemLog<'a>) -> Result<Box<dyn OfflineLog + 'a>, SealError> {
        Ok(Box::new(log))
    }
    let open = |_: &kyubi_fs::Account| {
        opened.fetch_add(1, Ordering::SeqCst);
        let log = dir.join("access-log");
        std::fs::create_dir_all(&log).map_err(|e| SealError(e.to_string()))?;
        boxed(MemLog {
            seal,
            dir: log,
            after_seal,
            closed: AtomicBool::new(false),
        })
    };
    Offline {
        dir,
        policy: Policy::default(),
        account,
        identity,
        open_log: &open,
    }
    .run(request, now)
}

const NOW: i64 = 1_800_000_000_000;
const OLD: &str = "correct horse battery";

fn rounds(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).expect("nonzero")
}

fn first_run(dir: &std::path::Path) -> Arc<FirstRun> {
    let keys = Arc::new(StoreKeys::with_rounds(dir.join("store"), rounds(1)));
    let first = Arc::new(FirstRun::with_rounds(dir, keys, rounds(2)));
    let code = first.new_code(NOW).expect("code");
    first.create_admin(&code, "Anna", OLD, NOW).expect("admin");
    first
}

fn setup(dir: &std::path::Path, seal: Arc<MemorySeal>, first: Arc<FirstRun>) -> Setup {
    Setup {
        dir: dir.to_path_buf(),
        policy: Policy::default(),
        seal,
        first_run: Some(first),
        admin_role: Some("operator".into()),
        rounds: rounds(2),
    }
}

fn me() -> Result<Peer, kyubi_security::local::ChannelError> {
    Ok(Peer {
        os_id: own_uid().to_string(),
        os_account: account_name(own_uid()),
    })
}

fn tree(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .expect("dir")
        .map(|e| {
            let e = e.expect("entry");
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap_or_default(),
            )
        })
        .collect();
    all.sort();
    all
}

fn reset(name: &str) -> Request {
    Request::Reset {
        name: name.into(),
        drop_keys: false,
    }
}

/// A service started once so the first admin is carried over, then stopped.
fn prepared() -> (tempfile::TempDir, Arc<MemorySeal>) {
    let dir = tempfile::tempdir().expect("dir");
    let seal = Arc::new(MemorySeal::default());
    let first = first_run(dir.path());
    drop(PeopleService::start(setup(dir.path(), seal.clone(), first), NOW).expect("started"));
    (dir, seal)
}

#[test]
fn an_offline_reset_seals_gives_every_file_to_the_account_and_the_service_then_signs_the_person_in()
{
    let (dir, seal) = prepared();
    let account = account_name(own_uid());
    let log_files = |log: &Path| std::fs::write(log.join("segment"), b"x").expect("segment");
    let opened = AtomicUsize::new(0);
    let offline = |request: &Request, now: i64| {
        run_offline(
            dir.path(),
            &seal,
            &account,
            &me,
            &log_files,
            &opened,
            request,
            now,
        )
    };
    let Reply::Reset { code, .. } = offline(&reset("Anna"), NOW + 5).expect("reset") else {
        panic!("not a reset");
    };
    assert!(!dir.path().join("people.json.next").exists());
    let service = PeopleService::start(
        setup(dir.path(), seal.clone(), first_run_again(dir.path())),
        NOW + 6,
    )
    .expect("started");
    let signed = service
        .redeem(&code, "another good password", "a", NOW + 7)
        .expect("redeemed");
    assert_eq!(signed.name, "Anna");
    let last = seal.records().into_iter().rev().nth(1).expect("record");
    assert!(matches!(
        last.by,
        kyubi_security::people::By::BoxLocal { ref how, .. } if how == "offline"
    ));
}

/// The first run already finished its admin in `prepared`; a second handle on it reads that.
fn first_run_again(dir: &std::path::Path) -> Arc<FirstRun> {
    let keys = Arc::new(StoreKeys::with_rounds(dir.join("store"), rounds(1)));
    Arc::new(FirstRun::with_rounds(dir, keys, rounds(2)))
}

#[test]
fn a_running_service_holds_the_lease_so_the_offline_path_is_refused_and_nothing_is_written() {
    let (dir, seal) = prepared();
    let service = PeopleService::start(
        setup(dir.path(), seal.clone(), first_run_again(dir.path())),
        NOW + 1,
    )
    .expect("started");
    let account = account_name(own_uid());
    let before = tree(dir.path());
    let none = |_: &Path| {};
    let opened = AtomicUsize::new(0);
    let offline = |request: &Request, now: i64| {
        run_offline(
            dir.path(),
            &seal,
            &account,
            &me,
            &none,
            &opened,
            request,
            now,
        )
    };
    assert!(matches!(
        offline(&reset("Anna"), NOW + 2),
        Err(OfflineError::ServiceRunning)
    ));
    assert_eq!(tree(dir.path()), before);
    drop(service);
}

#[test]
fn an_account_that_cannot_be_resolved_changes_nothing_at_all() {
    let (dir, seal) = prepared();
    let before = tree(dir.path());
    let sealed_before = seal.records().len();
    let none = |_: &Path| {};
    let opened = AtomicUsize::new(0);
    let offline = |request: &Request, now: i64| {
        run_offline(
            dir.path(),
            &seal,
            "kyubi-no-such-account-xyz",
            &me,
            &none,
            &opened,
            request,
            now,
        )
    };
    assert!(matches!(
        offline(&reset("Anna"), NOW + 2),
        Err(OfflineError::NoAccount(..))
    ));
    assert_eq!(tree(dir.path()), before, "byte for byte");
    assert_eq!(seal.records().len(), sealed_before);
}

#[test]
fn a_failed_ownership_restore_leaves_no_file_at_a_live_name_and_the_store_unchanged() {
    if own_uid() == 0 {
        return; // root can give files to anyone: this failure cannot be made as root
    }
    let (dir, seal) = prepared();
    let before = std::fs::read(dir.path().join("people.json")).expect("store");
    let sealed_before = seal.records().len();
    let none = |_: &Path| {};
    let opened = AtomicUsize::new(0);
    let offline = |request: &Request, now: i64| {
        run_offline(
            dir.path(),
            &seal,
            "nobody",
            &me,
            &none,
            &opened,
            request,
            now,
        )
    };
    let result = offline(&reset("Anna"), NOW + 2);
    assert!(result.is_err() || matches!(result, Ok(Reply::Refused(_))));
    assert_eq!(
        std::fs::read(dir.path().join("people.json")).expect("store"),
        before
    );
    assert_eq!(seal.records().len(), sealed_before, "nothing sealed");
    assert!(!dir.path().join("people.json.next").exists());
    assert!(
        std::fs::read_dir(dir.path()).expect("dir").all(|e| !e
            .expect("e")
            .file_name()
            .to_string_lossy()
            .ends_with(".tmp")),
        "no temporary file is left behind"
    );
}

/// The account a hostile test gives to: as root, "nobody", so a target outside the folder that
/// changed owner is seen (it is root's); otherwise the current account, and the refusal itself
/// is what is checked.
fn hostile_account() -> String {
    if own_uid() == 0 {
        "nobody".to_owned()
    } else {
        account_name(own_uid())
    }
}

/// A folder outside the state folder with a file in it, both root's when the test runs as root.
fn outside() -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().expect("outside");
    let secret = temp.path().join("secret");
    std::fs::write(&secret, b"not the account's").expect("secret");
    (temp, secret)
}

fn untouched(path: &Path) {
    use std::os::unix::fs::MetadataExt as _;
    let m = std::fs::metadata(path).expect("examined");
    if own_uid() == 0 {
        assert_eq!(m.uid(), 0, "{} changed owner", path.display());
    }
}

/// A link planted before the command runs: refused before anything is sealed, the store as it
/// was, and the link's target never given to the account.
fn refused_before_the_seal(plant: impl Fn(&Path, &Path)) {
    let (dir, seal) = prepared();
    let (_outside, secret) = outside();
    let before = std::fs::read(dir.path().join("people.json")).expect("store");
    let sealed_before = seal.records().len();
    let account = hostile_account();
    plant(&dir.path().join("access-log"), &secret);
    let none = |_: &Path| {};
    let opened = AtomicUsize::new(0);
    let result = run_offline(
        dir.path(),
        &seal,
        &account,
        &me,
        &none,
        &opened,
        &reset("Anna"),
        NOW + 2,
    );
    let Err(OfflineError::Refused(refused)) = result else {
        panic!("not refused: {result:?}");
    };
    assert!(matches!(refused.why, kyubi_fs::Why::Link), "{refused}");
    assert_eq!(seal.records().len(), sealed_before, "nothing sealed");
    assert_eq!(
        std::fs::read(dir.path().join("people.json")).expect("store"),
        before,
        "nothing committed"
    );
    untouched(&secret);
    untouched(secret.parent().expect("outside"));
}

#[test]
fn a_planted_link_to_a_folder_in_the_log_is_refused_and_its_target_keeps_its_owner() {
    refused_before_the_seal(|log, secret| {
        std::fs::create_dir_all(log).expect("log");
        std::os::unix::fs::symlink(secret.parent().expect("outside"), log.join("planted"))
            .expect("link");
    });
}

#[test]
fn a_planted_link_to_a_file_deeper_in_the_log_is_refused_and_its_target_keeps_its_owner() {
    refused_before_the_seal(|log, secret| {
        std::fs::create_dir_all(log.join("sub")).expect("log");
        std::os::unix::fs::symlink(secret, log.join("sub").join("segment")).expect("link");
    });
}

#[test]
fn a_log_folder_that_is_itself_a_link_is_refused_and_its_target_keeps_its_owner() {
    refused_before_the_seal(|log, secret| {
        std::os::unix::fs::symlink(secret.parent().expect("outside"), log).expect("link");
    });
}

#[test]
fn a_store_file_that_is_a_link_is_refused_and_its_target_keeps_its_owner() {
    refused_before_the_seal(|log, secret| {
        let next = log.parent().expect("state").join("people.json.next");
        std::os::unix::fs::symlink(secret, next).expect("link");
    });
}

#[test]
fn a_link_planted_after_the_seal_leaves_the_store_as_it_was_and_says_sign_in_will_be_held() {
    let (dir, seal) = prepared();
    let (_outside, secret) = outside();
    let before = std::fs::read(dir.path().join("people.json")).expect("store");
    let sealed_before = seal.records().len();
    let account = hostile_account();
    // The log's folder is plain until the record is sealed; then a link is planted in it.
    let target = secret.clone();
    let plant = move |log: &Path| {
        std::os::unix::fs::symlink(&target, log.join("planted")).expect("link");
    };
    let opened = AtomicUsize::new(0);
    let result = run_offline(
        dir.path(),
        &seal,
        &account,
        &me,
        &plant,
        &opened,
        &reset("Anna"),
        NOW + 2,
    );
    let Err(error @ OfflineError::NotOwned(_)) = result else {
        panic!("not refused after the seal: {result:?}");
    };
    let said = error.to_string();
    assert!(said.contains("planted"), "{said}");
    assert!(
        said.contains("password sign-in will be held when Kyubi next starts"),
        "{said}"
    );
    assert!(said.contains("run the same command again"), "{said}");
    assert_eq!(
        seal.records().len(),
        sealed_before + 1,
        "the check ran after the seal"
    );
    assert_eq!(
        std::fs::read(dir.path().join("people.json")).expect("store"),
        before,
        "a change whose files are not the account's was committed"
    );
    assert!(!dir.path().join("people.json.next").exists());
    untouched(&secret);
}

#[test]
fn not_root_is_refused_before_the_log_is_opened_or_anything_is_touched() {
    let (dir, seal) = prepared();
    let before = tree(dir.path());
    let no: &dyn Fn() -> Result<Peer, kyubi_security::local::ChannelError> =
        &|| Err(kyubi_security::local::ChannelError::NotAllowed);
    let none = |_: &Path| {};
    let opened = AtomicUsize::new(0);
    let offline = |request: &Request, now: i64| {
        run_offline(
            dir.path(),
            &seal,
            "nobody",
            no,
            &none,
            &opened,
            request,
            now,
        )
    };
    assert!(matches!(
        offline(&reset("Anna"), NOW),
        Err(OfflineError::NotAllowed(_))
    ));
    assert_eq!(
        opened.load(Ordering::SeqCst),
        0,
        "the log was opened (and repaired)"
    );
    assert_eq!(tree(dir.path()), before);
}

#[test]
fn a_list_opens_no_log() {
    let (dir, seal) = prepared();
    let account = account_name(own_uid());
    let none = |_: &Path| {};
    let opened = AtomicUsize::new(0);
    let reply = run_offline(
        dir.path(),
        &seal,
        &account,
        &me,
        &none,
        &opened,
        &Request::List {},
        NOW,
    )
    .expect("listed");
    assert!(matches!(reply, Reply::List { ref rows, .. } if rows.len() == 1));
    assert_eq!(opened.load(Ordering::SeqCst), 0);
}

#[test]
fn the_channel_carries_a_list_and_a_reset_to_the_service_and_a_forged_server_gets_nothing() {
    let (dir, seal) = prepared();
    let service = Arc::new(
        PeopleService::start(
            setup(dir.path(), seal.clone(), first_run_again(dir.path())),
            NOW + 1,
        )
        .expect("started"),
    );
    let sock_dir = tempfile::tempdir().expect("sock dir");
    let folder = sock_dir.path().join("local");
    std::fs::create_dir(&folder).expect("folder");
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).expect("mode");
    }
    let socket = folder.join("people.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).expect("bind");
    let stop = Arc::new(AtomicBool::new(false));
    let thread = {
        let (service, stop) = (service.clone(), stop.clone());
        std::thread::spawn(move || {
            // Allowed: the current user stands in for root.
            let policy = service.policy();
            let server = Server {
                listener,
                allowed: vec![own_uid()],
                frame_bytes: policy.frame_bytes,
                deadline: std::time::Duration::from_secs(2),
            };
            let _ = server.run(&stop, &|peer, bytes| {
                kyubi_people_service::serve::handle(&service, peer, bytes)
            });
        })
    };
    let expect = Expect {
        uid: own_uid(),
        owner_checks: true,
    };
    let ask = |request: &str| {
        call(
            &socket,
            expect,
            request.as_bytes(),
            4096,
            std::time::Duration::from_secs(2),
        )
        .expect("answered")
    };
    let list: Reply = serde_json::from_slice(&ask(r#"{"request":"list"}"#)).expect("reply");
    assert!(matches!(list, Reply::List { ref rows, .. } if rows.len() == 1));
    let reset: Reply =
        serde_json::from_slice(&ask(r#"{"request":"reset","name":"Anna"}"#)).expect("reply");
    let Reply::Reset { code, .. } = reset else {
        panic!("not a reset");
    };
    let last = seal.records().pop().expect("sealed");
    assert!(matches!(
        last.by,
        kyubi_security::people::By::BoxLocal { ref how, ref os_id, .. }
            if how == "channel" && *os_id == own_uid().to_string()
    ));
    // The request cannot name its own origin: an extra field is refused, nothing is done.
    let forged: Reply = serde_json::from_slice(&ask(
        r#"{"request":"reset","name":"Anna","by":{"by":"person","caller":"admin.x","how":"key"}}"#,
    ))
    .expect("reply");
    assert!(matches!(forged, Reply::Refused(_)));
    let garbage: Reply = serde_json::from_slice(&ask("not json")).expect("reply");
    assert!(matches!(garbage, Reply::Refused(_)));
    let wall = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_millis(),
    )
    .expect("ms");
    assert!(
        service
            .redeem(&code, "yet another password", "a", wall)
            .is_ok()
    );
    // A server that is not the expected account's is refused before any request is sent.
    let wrong = Expect {
        uid: own_uid().wrapping_add(1),
        owner_checks: true,
    };
    assert!(
        call(
            &socket,
            wrong,
            b"{}",
            4096,
            std::time::Duration::from_secs(1)
        )
        .is_err()
    );
    stop.store(true, Ordering::SeqCst);
    thread.join().expect("thread");
}
