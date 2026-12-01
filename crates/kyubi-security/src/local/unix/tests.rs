use super::*;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

const FRAME: usize = 4096;

/// A server in a folder of its own, as the current user (the tests cannot be root: the checks
/// take the uid to expect as a value, and `root` is that value in production).
struct Rig {
    _dir: tempfile::TempDir,
    folder: std::path::PathBuf,
    socket: std::path::PathBuf,
    stop: Arc<AtomicBool>,
    seen: Arc<AtomicUsize>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn rig(allowed: Vec<u32>, deadline: Duration) -> Rig {
    let dir = tempfile::tempdir().expect("dir");
    let folder = dir.path().join("local");
    std::fs::create_dir(&folder).expect("folder");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let socket = folder.join("people.sock");
    let listener = UnixListener::bind(&socket).expect("bind");
    let stop = Arc::new(AtomicBool::new(false));
    let seen = Arc::new(AtomicUsize::new(0));
    let server = Server {
        listener,
        allowed,
        frame_bytes: FRAME,
        deadline,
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
        _dir: dir,
        folder,
        socket,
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

fn me() -> Expect {
    Expect {
        uid: own_uid(),
        owner_checks: true,
    }
}

fn ask(rig: &Rig, expect: Expect) -> Result<Vec<u8>, ChannelError> {
    call(&rig.socket, expect, b"ping", FRAME, Duration::from_secs(2))
}

/// A duplicate of the listener with close-on-exec clear, as a descriptor handed down by the
/// service manager arrives.
fn inherited(listener: &UnixListener) -> RawFd {
    use std::os::fd::IntoRawFd as _;
    let raw = listener.try_clone().expect("dup").into_raw_fd();
    // SAFETY: F_SETFD on a descriptor this test owns.
    assert_eq!(unsafe { libc::fcntl(raw, libc::F_SETFD, 0) }, 0);
    raw
}

#[test]
fn a_request_gets_its_reply_with_the_peer_the_kernel_named() {
    let rig = rig(vec![own_uid()], Duration::from_secs(2));
    let reply = ask(&rig, me()).expect("answered");
    assert_eq!(reply, format!("{}ping", own_uid()).into_bytes());
}

#[test]
fn a_peer_that_is_not_allowed_is_closed_without_being_read() {
    let rig = rig(vec![own_uid().wrapping_add(1)], Duration::from_secs(2));
    assert!(ask(&rig, me()).is_err());
    assert_eq!(rig.seen.load(Ordering::SeqCst), 0, "the handler never ran");
}

#[test]
fn a_server_not_made_by_the_expected_account_is_refused_before_sending() {
    let rig = rig(vec![own_uid()], Duration::from_secs(2));
    // The folder and socket belong to this user, as a package's would: with root expected, no.
    let root = Expect {
        uid: own_uid().wrapping_add(1),
        owner_checks: true,
    };
    assert!(matches!(
        ask(&rig, root),
        Err(ChannelError::NotTheService(_))
    ));
    assert_eq!(rig.seen.load(Ordering::SeqCst), 0);
}

#[test]
fn a_link_for_the_folder_or_for_the_socket_is_refused() {
    let rig = rig(vec![own_uid()], Duration::from_secs(2));
    let scratch = tempfile::tempdir().expect("scratch");
    let folder_link = scratch.path().join("link");
    std::os::unix::fs::symlink(&rig.folder, &folder_link).expect("link");
    let through_folder = call(
        &folder_link.join("people.sock"),
        me(),
        b"x",
        FRAME,
        Duration::from_secs(1),
    );
    assert!(matches!(
        through_folder,
        Err(ChannelError::NotTheService(_))
    ));
    let socket_link = rig.folder.join("other.sock");
    std::os::unix::fs::symlink(&rig.socket, &socket_link).expect("link");
    let through_socket = call(&socket_link, me(), b"x", FRAME, Duration::from_secs(1));
    assert!(matches!(
        through_socket,
        Err(ChannelError::NotTheService(_))
    ));
    assert_eq!(rig.seen.load(Ordering::SeqCst), 0);
}

#[test]
fn a_folder_others_can_write_is_refused() {
    let rig = rig(vec![own_uid()], Duration::from_secs(2));
    for mode in [0o775, 0o757] {
        std::fs::set_permissions(&rig.folder, std::fs::Permissions::from_mode(mode)).expect("mode");
        assert!(
            matches!(ask(&rig, me()), Err(ChannelError::NotTheService(_))),
            "{mode:o}"
        );
    }
    std::fs::set_permissions(&rig.folder, std::fs::Permissions::from_mode(0o755)).expect("mode");
    ask(&rig, me()).expect("the server goes on");
}

#[test]
fn a_file_that_is_not_a_socket_is_refused() {
    let rig = rig(vec![own_uid()], Duration::from_secs(2));
    let plain = rig.folder.join("plain");
    std::fs::write(&plain, b"x").expect("file");
    let result = call(&plain, me(), b"x", FRAME, Duration::from_secs(1));
    assert!(matches!(result, Err(ChannelError::NotTheService(_))));
}

#[test]
fn nothing_listening_says_the_service_is_not_running() {
    let dir = tempfile::tempdir().expect("dir");
    let result = call(
        &dir.path().join("no/people.sock"),
        me(),
        b"x",
        FRAME,
        Duration::from_secs(1),
    );
    assert!(matches!(result, Err(ChannelError::NotRunning)));
}

#[test]
fn an_oversized_frame_is_closed_unread_and_the_server_goes_on() {
    let rig = rig(vec![own_uid()], Duration::from_secs(2));
    let mut raw = UnixStream::connect(&rig.socket).expect("connect");
    raw.write_all(&u32::MAX.to_be_bytes()).expect("header");
    let mut sink = Vec::new();
    // The server closes: reading ends (empty or reset), it does not hang or answer.
    let _ = raw.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = raw.read_to_end(&mut sink);
    assert!(sink.is_empty());
    assert_eq!(rig.seen.load(Ordering::SeqCst), 0);
    ask(&rig, me()).expect("the server goes on");
}

#[test]
fn a_slow_writer_is_cut_at_the_deadline_and_does_not_hold_the_channel() {
    let rig = rig(vec![own_uid()], Duration::from_millis(300));
    let mut slow = UnixStream::connect(&rig.socket).expect("connect");
    slow.write_all(&[0, 0]).expect("two bytes");
    let began = Instant::now();
    // The request would need 4 + n bytes; the server gives up near the deadline.
    let _ = slow.set_read_timeout(Some(Duration::from_secs(3)));
    let mut sink = Vec::new();
    let _ = slow.read_to_end(&mut sink);
    assert!(
        began.elapsed() < Duration::from_secs(2),
        "cut at the deadline"
    );
    assert_eq!(rig.seen.load(Ordering::SeqCst), 0);
    ask(&rig, me()).expect("the server goes on");
}

#[test]
fn a_dripping_writer_that_resets_a_per_read_timer_is_still_cut() {
    let rig = rig(vec![own_uid()], Duration::from_millis(400));
    let mut drip = UnixStream::connect(&rig.socket).expect("connect");
    let began = Instant::now();
    let mut cut = false;
    // The length says 100 bytes; one byte every 150 ms would take 15 s.
    drip.write_all(&100_u32.to_be_bytes()).expect("header");
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(150));
        if drip.write_all(b"a").is_err() {
            cut = true;
            break;
        }
    }
    assert!(cut || began.elapsed() < Duration::from_secs(3));
    assert!(began.elapsed() < Duration::from_secs(3));
    assert_eq!(rig.seen.load(Ordering::SeqCst), 0);
}

#[test]
fn a_descriptor_the_service_manager_passes_is_taken_close_on_exec() {
    let dir = tempfile::tempdir().expect("dir");
    let listener = UnixListener::bind(dir.path().join("l.sock")).expect("bind");
    // A duplicate has close-on-exec clear, as an inherited descriptor does.
    let raw = inherited(&listener);
    assert!(!is_cloexec(raw));
    let adopted = adopt(raw).expect("adopted");
    assert!(is_cloexec(adopted.as_raw_fd()));
}

#[test]
fn a_descriptor_that_is_not_a_socket_is_refused() {
    let file = std::fs::File::open("/dev/null").expect("open");
    let raw = {
        use std::os::fd::IntoRawFd as _;
        file.into_raw_fd()
    };
    assert!(adopt(raw).is_err());
}

#[test]
fn a_package_child_holds_no_descriptor_of_the_listening_socket() {
    let holds = |fd: RawFd| {
        std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("test -e /dev/fd/{fd}"))
            .status()
            .expect("child")
            .success()
    };
    let dir = tempfile::tempdir().expect("dir");
    let listener = UnixListener::bind(dir.path().join("l.sock")).expect("bind");
    let raw = inherited(&listener);
    // The check can fail: a descriptor that arrives with close-on-exec clear is inherited.
    assert!(holds(raw), "the control descriptor was not inherited");
    let adopted = adopt(raw).expect("adopted");
    assert!(
        !holds(adopted.as_raw_fd()),
        "the child inherited the listener"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_hardened_process_is_not_dumpable_and_a_child_cannot_open_its_memory() {
    assert!(dumpable(), "the test process starts dumpable");
    harden_process().expect("hardened");
    assert!(!dumpable());
    let pid = std::process::id();
    let status = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!("exec 3</proc/{pid}/mem"))
        .status()
        .expect("child");
    assert!(
        !status.success(),
        "a child opened the hardened process's memory"
    );
}

#[test]
fn a_container_socket_is_private_replaces_its_own_stale_one_and_never_a_stranger() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("local").join("people.sock");
    let first = bind_private(&path).expect("bound");
    let mode =
        |p: &std::path::Path| std::fs::metadata(p).expect("meta").permissions().mode() & 0o777;
    assert_eq!(mode(path.parent().expect("folder")), 0o700);
    assert_eq!(mode(&path), 0o600);
    drop(first);
    // The socket file of the earlier run is still there: replaced, not an error.
    assert!(bind_private(&path).is_ok());
    std::fs::remove_file(&path).expect("gone");
    std::fs::write(&path, b"not a socket").expect("file");
    assert!(
        bind_private(&path).is_err(),
        "a stranger's file is never replaced"
    );
    assert_eq!(std::fs::read(&path).expect("kept"), b"not a socket");
}

#[test]
fn the_container_client_skips_the_owner_checks_but_not_the_link_or_the_peer_checks() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("local").join("people.sock");
    let listener = bind_private(&path).expect("bound");
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let uid = own_uid();
    let thread = std::thread::spawn(move || {
        let _ = Server {
            listener,
            allowed: vec![uid],
            frame_bytes: FRAME,
            deadline: Duration::from_secs(2),
        }
        .run(&flag, &|_, request| request.to_vec());
    });
    let container = Expect {
        uid: own_uid(),
        owner_checks: false,
    };
    let asked = call(&path, container, b"hi", FRAME, Duration::from_secs(2));
    assert_eq!(asked.expect("answered"), b"hi");
    // The server's account must still be the one expected, owner checks off or not.
    let wrong = Expect {
        uid: own_uid().wrapping_add(1),
        owner_checks: false,
    };
    assert!(matches!(
        call(&path, wrong, b"hi", FRAME, Duration::from_secs(2)),
        Err(ChannelError::NotTheService(_))
    ));
    stop.store(true, Ordering::SeqCst);
    thread.join().expect("thread");
}
