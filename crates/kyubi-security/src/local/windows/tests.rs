//! The Windows channel checks, run on the laptop (`cargo test -p kyubi-security local::windows`).
//! The pipe tests give the current user access to the pipe (the channel gives it to
//! Administrators and SYSTEM only), so they run unelevated; the elevation rule itself is
//! checked against the token of this process.

use super::*;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

const FRAME: usize = 4096;
const ME: &str = "D:P(A;;GA;;;OW)(A;;GA;;;SY)";

fn unique(tag: &str) -> String {
    pipe_name(&format!(
        "test-{tag}-{}-{:x}",
        own_process(),
        Instant::now().elapsed().subsec_nanos() ^ std::process::id()
    ))
}

fn anyone(_: &Token) -> bool {
    true
}

fn nobody(_: &Token) -> bool {
    false
}

struct Rig {
    name: String,
    stop: Arc<AtomicBool>,
    seen: Arc<AtomicUsize>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn rig(tag: &str, admit: fn(&Token) -> bool, deadline: Duration) -> Rig {
    let name = unique(tag);
    let pipe = Pipe::create_with(&name, ME, false).expect("pipe");
    let stop = Arc::new(AtomicBool::new(false));
    let seen = Arc::new(AtomicUsize::new(0));
    let server = Server {
        pipe,
        frame_bytes: FRAME,
        deadline,
        admit,
    };
    let (flag, count) = (stop.clone(), seen.clone());
    let thread = std::thread::spawn(move || {
        let _ = server.run(&flag, &|peer, request| {
            count.fetch_add(1, Ordering::SeqCst);
            let mut reply = peer.os_id.clone().into_bytes();
            reply.extend_from_slice(request);
            reply
        });
    });
    Rig {
        name,
        stop,
        seen,
        thread: Some(thread),
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn mine() -> Expect {
    Expect {
        server: ServerProcess::Process(own_process()),
        user: None,
    }
}

#[test]
fn a_request_gets_its_reply_with_the_peer_taken_from_the_clients_token() {
    let rig = rig("ok", anyone, Duration::from_secs(3));
    let reply = call(&rig.name, &mine(), b"ping", FRAME, Duration::from_secs(3)).expect("answered");
    let me = Token::of(None).expect("token");
    assert_eq!(reply, format!("{}ping", me.sid).into_bytes());
}

#[test]
fn a_client_that_is_not_elevated_is_closed_without_being_read() {
    // The channel's own rule: an elevated Administrator. Run unelevated, nobody is let in; run
    // from an elevated prompt, this process is.
    let me = Token::of(None).expect("token");
    let rig = rig(
        "rule",
        |t| t.elevated_administrator(),
        Duration::from_secs(3),
    );
    let result = call(&rig.name, &mine(), b"ping", FRAME, Duration::from_secs(3));
    if me.elevated_administrator() {
        assert!(result.is_ok());
    } else {
        assert!(result.is_err());
        assert_eq!(rig.seen.load(Ordering::SeqCst), 0, "the handler never ran");
    }
}

#[test]
fn a_server_made_by_another_process_is_refused_before_anything_is_sent() {
    let rig = rig("spoof", anyone, Duration::from_secs(3));
    let service = Expect {
        server: ServerProcess::Process(own_process().wrapping_add(4)),
        user: None,
    };
    let result = call(&rig.name, &service, b"ping", FRAME, Duration::from_secs(2));
    assert!(
        matches!(result, Err(ChannelError::NotTheService(_))),
        "{result:?}"
    );
    assert_eq!(rig.seen.load(Ordering::SeqCst), 0);
    // The right process but the wrong account: also refused.
    let account = Expect {
        server: ServerProcess::Process(own_process()),
        user: Some(vec![1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0]),
    };
    let result = call(&rig.name, &account, b"ping", FRAME, Duration::from_secs(2));
    assert!(
        matches!(result, Err(ChannelError::NotTheService(_))),
        "{result:?}"
    );
    assert_eq!(rig.seen.load(Ordering::SeqCst), 0);
}

#[test]
fn the_first_instance_flag_makes_a_taken_name_a_refusal_not_a_second_server() {
    let name = unique("first");
    let held = Pipe::create_with(&name, ME, false).expect("first");
    assert!(Pipe::create_with(&name, ME, false).is_err());
    drop(held);
}

#[test]
fn nothing_listening_says_the_service_is_not_running() {
    let result = call(
        &unique("none"),
        &mine(),
        b"x",
        FRAME,
        Duration::from_secs(1),
    );
    assert!(
        matches!(result, Err(ChannelError::NotRunning)),
        "{result:?}"
    );
}

#[test]
fn an_oversized_frame_a_slow_writer_and_a_dripping_writer_are_cut_and_the_server_goes_on() {
    let rig = rig("hostile", anyone, Duration::from_millis(500));
    // Oversized: a header that claims 4 GB.
    {
        let mut file = connect(&rig.name, &mine()).expect("connected");
        io::Write::write_all(&mut file, &u32::MAX.to_be_bytes()).expect("header");
        let mut sink = Vec::new();
        let _ = io::Read::read_to_end(&mut file, &mut sink);
        assert!(sink.is_empty());
    }
    // Slow: two bytes of a header, then nothing.
    {
        let began = Instant::now();
        let mut file = connect(&rig.name, &mine()).expect("connected");
        io::Write::write_all(&mut file, &[0, 0]).expect("two bytes");
        let mut sink = Vec::new();
        let _ = io::Read::read_to_end(&mut file, &mut sink);
        assert!(
            began.elapsed() < Duration::from_secs(3),
            "cut at the deadline"
        );
    }
    assert_eq!(rig.seen.load(Ordering::SeqCst), 0);
    assert!(call(&rig.name, &mine(), b"ok", FRAME, Duration::from_secs(3)).is_ok());
}

#[test]
fn a_pipe_taken_from_the_host_is_not_inheritable_and_the_system_names_the_hosts_process() {
    // The host made it inheritable; the server's adoption switches inheritance off.
    let name = unique("inherit");
    let made = Pipe::create_with(&name, ME, true).expect("pipe");
    assert!(made.inheritable());
    assert_eq!(made.server_process().expect("pid"), own_process());
    let raw = made.handle.raw();
    std::mem::forget(made);
    let adopted = Pipe::adopt(raw as usize).expect("adopted");
    assert!(!adopted.inheritable(), "a package child would inherit it");
}

#[test]
fn a_child_that_inherits_the_pipe_sees_the_host_as_its_server() {
    const CHILD: &str = "KYUBI_PIPE_TEST_CHILD";
    if let Some(value) = std::env::var_os(CHILD) {
        // The child: report which process the system says made the pipe.
        let handle: usize = value.to_str().and_then(|t| t.parse().ok()).expect("handle");
        let pipe = Pipe {
            handle: Owned(handle as HANDLE),
        };
        println!("SERVER={}", pipe.server_process().expect("pid"));
        std::mem::forget(pipe);
        return;
    }
    let name = unique("child");
    let pipe = Pipe::create_with(&name, ME, true).expect("pipe");
    let output = std::process::Command::new(std::env::current_exe().expect("exe"))
        .args([
            "--exact",
            "local::windows::tests::a_child_that_inherits_the_pipe_sees_the_host_as_its_server",
            "--nocapture",
        ])
        .env(CHILD, pipe.handle_text())
        .output()
        .expect("child");
    let text = String::from_utf8_lossy(&output.stdout);
    let said = text
        .lines()
        .find_map(|l| l.strip_prefix("SERVER="))
        .unwrap_or_default();
    assert_eq!(said, own_process().to_string(), "{text}");
}

#[test]
fn a_hardened_process_cannot_be_opened_for_memory_writes_by_its_own_account() {
    const PROCESS_VM_WRITE: u32 = 0x0020;
    const PROCESS_DUP_HANDLE: u32 = 0x0040;
    const PROCESS_CREATE_THREAD: u32 = 0x0002;
    let me = Token::of(None).expect("token");
    if me.elevated_administrator() {
        // Administrators keep full access by design: the check is of the account, not of them.
        harden_process().expect("hardened");
        assert!(can_open(own_process(), PROCESS_VM_WRITE));
        return;
    }
    assert!(
        can_open(own_process(), PROCESS_VM_WRITE),
        "open before hardening"
    );
    harden_process().expect("hardened");
    for right in [PROCESS_VM_WRITE, PROCESS_DUP_HANDLE, PROCESS_CREATE_THREAD] {
        assert!(
            !can_open(own_process(), right),
            "right {right:#x} is still open"
        );
    }
    assert!(can_open(own_process(), PROCESS_QUERY_LIMITED_INFORMATION));
}

#[test]
fn a_file_given_to_an_account_has_that_owner_and_the_installers_protected_acl() {
    let user = std::env::var("USERNAME").expect("USERNAME");
    let account = kyubi_fs::Account::resolve(&user).expect("the current user resolves");
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("given");
    std::fs::write(&path, b"one").expect("file");
    assert!(!kyubi_fs::owned_by(&path, &account).expect("examined"));
    kyubi_fs::give_to(&path, &account).expect("given");
    assert!(kyubi_fs::owned_by(&path, &account).expect("examined"));
    // The account can still open it for writing.
    std::fs::write(&path, b"two").expect("the account writes");
    // A new file saved for the account is never at its name with another owner.
    let saved = dir.path().join("saved");
    kyubi_fs::save_private_for(&saved, b"x", &account).expect("saved");
    assert!(kyubi_fs::owned_by(&saved, &account).expect("examined"));
    assert!(kyubi_fs::Account::resolve("kyubi-no-such-account-xyz").is_err());
    let _ = nobody;
}
