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
    let open = |_: &kyubi_fs::Account, held: kyubi_fs::HeldDir| {
        opened.fetch_add(1, Ordering::SeqCst);
        boxed(MemLog {
            seal,
            dir: held.path().to_path_buf(),
            after_seal,
            closed: AtomicBool::new(false),
        })
    };
    Offline {
        dir,
        policy: Policy::default(),
        account,
        identity,
        log: Path::new("access-log"),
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
fn refused_before_the_seal(plant_in_log: bool, plant: impl Fn(&Path, &Path)) {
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
    if plant_in_log {
        assert_eq!(
            opened.load(Ordering::SeqCst),
            0,
            "the log was opened as root before its folder was checked"
        );
    }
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
    refused_before_the_seal(true, |log, secret| {
        std::fs::create_dir_all(log).expect("log");
        std::os::unix::fs::symlink(secret.parent().expect("outside"), log.join("planted"))
            .expect("link");
    });
}

#[test]
fn a_planted_link_to_a_file_deeper_in_the_log_is_refused_and_its_target_keeps_its_owner() {
    refused_before_the_seal(true, |log, secret| {
        std::fs::create_dir_all(log.join("sub")).expect("log");
        std::os::unix::fs::symlink(secret, log.join("sub").join("segment")).expect("link");
    });
}

#[test]
fn a_log_folder_that_is_itself_a_link_is_refused_and_its_target_keeps_its_owner() {
    refused_before_the_seal(true, |log, secret| {
        std::os::unix::fs::symlink(secret.parent().expect("outside"), log).expect("link");
    });
}

#[test]
fn a_store_file_that_is_a_link_is_refused_and_its_target_keeps_its_owner() {
    refused_before_the_seal(false, |log, secret| {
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

// The real access log, opened as the command opens it: on its held folder, every file through
// that handle. `between` runs after the folder was held and checked and before the log is opened
// on it: the seam a test swaps a link in through.

/// The access log's configuration on `storage`. The durability check of the file system is not
/// what these tests prove (a temporary folder may be on tmpfs), so it is allowed.
fn wal_config(log: &Path, storage: Arc<dyn kyubi_wal::Storage>) -> kyubi_wal::WalConfig {
    kyubi_wal::WalConfig::builder(
        log,
        kyubi_core::LogId::access(kyubi_core::EdgeId::new("edge-1").expect("edge")),
        kyubi_wal::LogMode::Sealing,
        Arc::new(kyubi_core::testing::RecordingAlarms::new()),
    )
    .owners(Arc::new(kyubi_security::owners()))
    .plaintext("test: the bytes are compared")
    .allow_unsafe_storage(true)
    .storage(storage)
    .build()
    .expect("config")
}

/// One offline reset of Anna on the real access log; `opened` counts the opens of the log.
fn reset_on_the_log(
    dir: &Path,
    account: &str,
    between: &dyn Fn(&Path),
    opened: &AtomicUsize,
) -> Result<Reply, OfflineError> {
    let open = |account: &kyubi_fs::Account,
                held: kyubi_fs::HeldDir|
     -> Result<Box<dyn OfflineLog>, SealError> {
        opened.fetch_add(1, Ordering::SeqCst);
        let path = held.path().to_path_buf();
        between(&path);
        let storage = Arc::new(kyubi_wal::HeldStorage::new(held, account.clone()));
        Ok(Box::new(kyubi_people_service::wal_seal::WalSeal::open(
            wal_config(&path, storage),
        )?))
    };
    Offline {
        dir,
        policy: Policy::default(),
        account,
        identity: &me,
        log: Path::new("access-log"),
        open_log: &open,
    }
    .run(&reset("Anna"), NOW + 2)
}

fn nothing(_: &Path) {}

/// A state folder whose access log holds a sealed reset (made by the offline path itself).
fn with_a_log(account: &str) -> tempfile::TempDir {
    let (dir, _) = prepared();
    let opened = AtomicUsize::new(0);
    let reply = reset_on_the_log(dir.path(), account, &nothing, &opened).expect("reset");
    assert!(matches!(reply, Reply::Reset { .. }), "{reply:?}");
    dir
}

/// The newest segment of the access log.
fn newest_segment(log: &Path) -> PathBuf {
    let mut segments: Vec<PathBuf> = std::fs::read_dir(log)
        .expect("log")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "seg"))
        .collect();
    segments.sort();
    segments.pop().expect("a segment")
}

/// The newest segment replaced by a link to a copy of itself outside (a valid segment: the old
/// path-following open would have appended to it). Returns the copy.
fn swap_segment_for_a_link(log: &Path, outside: &Path) -> PathBuf {
    let segment = newest_segment(log);
    let copy = outside.join("copy.seg");
    std::fs::copy(&segment, &copy).expect("copy");
    std::fs::remove_file(&segment).expect("remove");
    std::os::unix::fs::symlink(&copy, &segment).expect("link");
    copy
}

/// Every name and byte in `dir`, and as root that each is still root's.
fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let all = tree(dir);
    for (name, _) in &all {
        untouched(&dir.join(name));
    }
    untouched(dir);
    all
}

#[test]
fn a_segment_planted_as_a_link_is_refused_before_the_log_is_opened_and_its_target_is_untouched() {
    let account = hostile_account();
    let dir = with_a_log(&account);
    let outside = tempfile::tempdir().expect("outside");
    swap_segment_for_a_link(&dir.path().join("access-log"), outside.path());
    let before = snapshot(outside.path());
    let store = std::fs::read(dir.path().join("people.json")).expect("store");
    let opened = AtomicUsize::new(0);
    let result = reset_on_the_log(dir.path(), &account, &nothing, &opened);
    let Err(OfflineError::Refused(refused)) = result else {
        panic!("not refused: {result:?}");
    };
    assert!(matches!(refused.why, kyubi_fs::Why::Link), "{refused}");
    assert_eq!(opened.load(Ordering::SeqCst), 0, "the log was opened");
    assert_eq!(snapshot(outside.path()), before, "a byte outside changed");
    assert_eq!(
        std::fs::read(dir.path().join("people.json")).expect("store"),
        store
    );
}

#[test]
fn a_log_folder_planted_as_a_link_is_refused_before_the_log_is_opened_and_nothing_behind_it_changes()
 {
    let account = hostile_account();
    let (dir, _) = prepared();
    let outside = tempfile::tempdir().expect("outside");
    std::os::unix::fs::symlink(outside.path(), dir.path().join("access-log")).expect("link");
    let before = snapshot(outside.path());
    let opened = AtomicUsize::new(0);
    let result = reset_on_the_log(dir.path(), &account, &nothing, &opened);
    let Err(OfflineError::Refused(refused)) = result else {
        panic!("not refused: {result:?}");
    };
    assert!(matches!(refused.why, kyubi_fs::Why::Link), "{refused}");
    assert_eq!(opened.load(Ordering::SeqCst), 0, "the log was opened");
    assert_eq!(snapshot(outside.path()), before, "a byte outside changed");
}

/// The seam: the folder was held and checked, then a segment is swapped for a link before the
/// log opens. The log's own recovery opens it only through the held handle: the link is
/// refused, and nothing outside changes.
#[test]
fn a_segment_swapped_for_a_link_between_the_check_and_the_open_is_refused_and_its_target_is_untouched()
 {
    let account = hostile_account();
    let dir = with_a_log(&account);
    let outside = tempfile::tempdir().expect("outside");
    let target = outside.path().to_path_buf();
    let swap = move |log: &Path| {
        swap_segment_for_a_link(log, &target);
    };
    let store = std::fs::read(dir.path().join("people.json")).expect("store");
    let segment = std::fs::read(newest_segment(&dir.path().join("access-log"))).expect("segment");
    let opened = AtomicUsize::new(0);
    let result = reset_on_the_log(dir.path(), &account, &swap, &opened);
    assert_eq!(opened.load(Ordering::SeqCst), 1);
    // The copy is what the segment was: not one byte appended or repaired through the link.
    let copy = std::fs::read(outside.path().join("copy.seg")).expect("copy");
    assert_eq!(copy, segment, "a byte was written through the link");
    snapshot(outside.path());
    assert!(
        matches!(result, Err(OfflineError::Log(_))),
        "the log opened through a link: {result:?}"
    );
    assert_eq!(
        std::fs::read(dir.path().join("people.json")).expect("store"),
        store,
        "nothing committed"
    );
}

/// The seam: the folder was held and checked, then it is swapped for a link to a folder outside
/// before the log opens. The log is read in the folder that was held; nothing behind the link
/// changes, and nothing is sealed or committed (the access log's folder is no longer a plain
/// folder when it is checked again, before the seal).
#[test]
fn a_log_folder_swapped_for_a_link_between_the_check_and_the_open_changes_nothing_behind_it() {
    let account = hostile_account();
    let dir = with_a_log(&account);
    let outside = tempfile::tempdir().expect("outside");
    let before = snapshot(outside.path());
    let (state, target) = (dir.path().to_path_buf(), outside.path().to_path_buf());
    let swap = move |log: &Path| {
        std::fs::rename(log, state.join("moved")).expect("move");
        std::os::unix::fs::symlink(&target, log).expect("link");
    };
    let store = std::fs::read(dir.path().join("people.json")).expect("store");
    let opened = AtomicUsize::new(0);
    let result = reset_on_the_log(dir.path(), &account, &swap, &opened);
    assert_eq!(opened.load(Ordering::SeqCst), 1);
    assert_eq!(snapshot(outside.path()), before, "a byte outside changed");
    let Err(OfflineError::Refused(refused)) = result else {
        panic!("not refused: {result:?}");
    };
    assert!(matches!(refused.why, kyubi_fs::Why::Link), "{refused}");
    assert_eq!(
        std::fs::read(dir.path().join("people.json")).expect("store"),
        store,
        "committed with the log folder a link"
    );
}

/// The store's lock planted as a link to a file that does not exist: refused, and the file is
/// never made (as root, it would be root's, anywhere).
#[test]
fn a_lock_planted_as_a_link_is_refused_and_nothing_is_made_behind_it() {
    let account = hostile_account();
    let (dir, _) = prepared();
    let outside = tempfile::tempdir().expect("outside");
    let lock = dir.path().join("people.json.lock");
    let _ = std::fs::remove_file(&lock);
    std::os::unix::fs::symlink(outside.path().join("made-by-root"), &lock).expect("link");
    let before = snapshot(outside.path());
    let opened = AtomicUsize::new(0);
    let result = reset_on_the_log(dir.path(), &account, &nothing, &opened);
    let Err(OfflineError::Refused(refused)) = result else {
        panic!("not refused: {result:?}");
    };
    assert!(matches!(refused.why, kyubi_fs::Why::Link), "{refused}");
    assert_eq!(opened.load(Ordering::SeqCst), 0, "the log was opened");
    assert_eq!(
        snapshot(outside.path()),
        before,
        "a file was made behind the link"
    );
    assert!(!kyubi_people_service::offline::service_holds_store(
        dir.path()
    ));
}

/// Root only: every file the offline change makes, repairs or keeps in the access log, the lock
/// and the store, is the service account's ("nobody" here) and checked by owner; and the hostile
/// cases above leave everything outside root's. Run with
/// `sudo -E env "PATH=$PATH" CARGO_TARGET_DIR=/tmp/kyubi-root-target cargo test -p kyubi-people-service --test offline -- --include-ignored`.
#[test]
#[ignore = "needs root: see the doc comment for the command"]
fn as_root_every_file_of_the_offline_change_is_the_service_accounts() {
    use std::os::unix::fs::MetadataExt as _;
    assert_eq!(
        own_uid(),
        0,
        "this test proves the root path: run it as root"
    );
    let nobody = kyubi_fs::Account::resolve("nobody").expect("nobody resolves");
    let dir = with_a_log("nobody");
    // A second change on the log the first made: recovery and append, as root.
    let opened = AtomicUsize::new(0);
    reset_on_the_log(dir.path(), "nobody", &nothing, &opened).expect("second reset");
    let log = dir.path().join("access-log");
    let mut checked = vec![log.clone(), dir.path().join("people.json.lock")];
    checked.extend(
        std::fs::read_dir(&log)
            .expect("log")
            .map(|e| e.expect("entry").path()),
    );
    for path in &checked {
        let m = std::fs::symlink_metadata(path).expect("examined");
        assert_eq!(
            (m.uid(), m.gid()),
            (nobody.uid(), nobody.gid()),
            "{} is not the service account's",
            path.display()
        );
        assert!(!m.file_type().is_symlink());
    }
    assert!(checked.len() > 3, "the log made no file: {checked:?}");
}
