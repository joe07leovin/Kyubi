//! The local channel on Linux and macOS: a unix socket the service manager made (systemd's
//! `kyubi-local.socket`, launchd's `Sockets` entry), in a root-owned folder.
//!
//! - The server takes only peers the operating system says are allowed (root; in container mode
//!   also the service's own account), and closes anyone else without reading.
//! - The client checks the server before it sends a byte: the folder and the socket are not
//!   links, belong to root, the folder is not writable by others, the socket is a socket, and
//!   the peer of the connected socket is root. A package under the service's account can make
//!   none of these true.
//!
//! Every call into the operating system is here, with a safety comment.

use super::{ChannelError, Peer, read_frame, write_frame};
use std::io::{self, Read};
use std::os::fd::{AsRawFd as _, FromRawFd as _, RawFd};
use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Where the service manager makes the channel's socket: systemd's `kyubi-local.socket` on Linux,
/// launchd's `Sockets` entry on macOS (packaging/linux, packaging/macos).
#[cfg(target_os = "linux")]
pub const ENDPOINT: &str = "/run/kyubi-local/people.sock";
#[cfg(target_os = "macos")]
pub const ENDPOINT: &str = "/Library/Application Support/Kyubi/local/people.sock";

/// The uid of the process on the other end of a connected socket, as the kernel says.
pub fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    peer_uid_of(stream.as_raw_fd())
}

#[cfg(target_os = "linux")]
fn peer_uid_of(fd: RawFd) -> io::Result<u32> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut size = libc::socklen_t::try_from(std::mem::size_of::<libc::ucred>())
        .map_err(|_| io::Error::other("size"))?;
    // SAFETY: cred is a writable ucred of the stated size; fd is an open socket.
    let status = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &mut size,
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(cred.uid)
}

#[cfg(target_os = "macos")]
fn peer_uid_of(fd: RawFd) -> io::Result<u32> {
    let (mut uid, mut gid) = (u32::MAX, u32::MAX);
    // SAFETY: both out pointers are valid; fd is an open socket.
    let status = unsafe { libc::getpeereid(fd, &mut uid, &mut gid) };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(uid)
}

/// The name of the account with this uid, or the uid as text when it has none.
pub fn account_name(uid: u32) -> String {
    let mut buffer = vec![0_u8; 16 * 1024];
    // SAFETY: a zeroed passwd is a valid out value for getpwuid_r, which fills it.
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: every pointer is valid for the stated lengths and outlives the call.
    let status = unsafe {
        libc::getpwuid_r(
            uid,
            &mut entry,
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            &mut found,
        )
    };
    if status != 0 || found.is_null() {
        return uid.to_string();
    }
    // SAFETY: on success pw_name points at a NUL-terminated string inside `buffer`.
    let name = unsafe { std::ffi::CStr::from_ptr(entry.pw_name) };
    name.to_string_lossy().into_owned()
}

/// Who is on the other end, from the kernel.
///
/// # Errors
/// The kernel cannot say.
pub fn peer(stream: &UnixStream) -> io::Result<Peer> {
    let uid = peer_uid(stream)?;
    Ok(Peer {
        os_id: uid.to_string(),
        os_account: account_name(uid),
    })
}

/// The uid of this process.
pub fn own_uid() -> u32 {
    // SAFETY: getuid has no arguments and cannot fail.
    unsafe { libc::getuid() }
}

/// Whether the descriptor has close-on-exec set: a package child the service starts does not
/// inherit it.
pub fn is_cloexec(fd: RawFd) -> bool {
    // SAFETY: F_GETFD only reads the descriptor's flags.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    flags >= 0 && flags & libc::FD_CLOEXEC != 0
}

fn set_cloexec(fd: RawFd) -> io::Result<()> {
    // SAFETY: F_SETFD with FD_CLOEXEC only changes the descriptor's flags.
    if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The uid that owns `path` (the state folder is the service account's), if it can be read.
pub fn owner_of(path: &Path) -> Option<u32> {
    std::fs::metadata(path).ok().map(|m| m.uid())
}

/// The uid the `kyubi people` client requires of the channel's server: root, or in container
/// mode the account that owns the state folder (the service's).
pub fn server_uid(local_admin: crate::people::LocalAdmin, state: &Path) -> u32 {
    if local_admin == crate::people::LocalAdmin::ServiceAccount {
        owner_of(state).unwrap_or(u32::MAX)
    } else {
        0
    }
}

/// The listening socket the service manager passed, if any; the variables that named it are
/// removed, so no child reads them. Only from [`super::adopt_at_start`], while the process has
/// one thread.
///
/// # Errors
/// The passed descriptor is not a socket.
pub(super) fn take_from_service_manager() -> io::Result<Option<UnixListener>> {
    let found = listener_from_service_manager();
    #[cfg(target_os = "linux")]
    for name in ["LISTEN_PID", "LISTEN_FDS", "LISTEN_FDNAMES"] {
        // SAFETY: called at process start, before any other thread exists (adopt_at_start).
        unsafe { std::env::remove_var(name) };
    }
    found
}

/// The listening socket the service manager made and passed in, if there is one. The
/// descriptor is marked close-on-exec at once, so no package the service starts can inherit it.
///
/// # Errors
/// The passed descriptor is not a socket.
#[cfg(target_os = "linux")]
pub fn listener_from_service_manager() -> io::Result<Option<UnixListener>> {
    const FIRST_FD: RawFd = 3;
    let for_us = std::env::var("LISTEN_PID")
        .ok()
        .and_then(|p| p.parse::<u32>().ok())
        == Some(std::process::id());
    let count = std::env::var("LISTEN_FDS")
        .ok()
        .and_then(|n| n.parse::<u32>().ok())
        .unwrap_or(0);
    if !for_us || count == 0 {
        return Ok(None);
    }
    adopt(FIRST_FD).map(Some)
}

/// The listening socket launchd made for the `Listeners` entry of the service's plist.
///
/// # Errors
/// launchd gave a descriptor that is not a socket.
#[cfg(target_os = "macos")]
pub fn listener_from_service_manager() -> io::Result<Option<UnixListener>> {
    unsafe extern "C" {
        fn launch_activate_socket(
            name: *const libc::c_char,
            fds: *mut *mut libc::c_int,
            count: *mut libc::size_t,
        ) -> libc::c_int;
    }
    let mut fds: *mut libc::c_int = std::ptr::null_mut();
    let mut count: libc::size_t = 0;
    // SAFETY: both out pointers are valid; on success launchd allocates `count` descriptors
    // at `fds`, which this function frees.
    let status = unsafe { launch_activate_socket(c"Listeners".as_ptr(), &mut fds, &mut count) };
    if status != 0 || fds.is_null() || count == 0 {
        return Ok(None);
    }
    // SAFETY: the array has `count` entries, allocated with malloc by launchd.
    let first = unsafe { *fds };
    unsafe { libc::free(fds.cast()) };
    adopt(first).map(Some)
}

fn adopt(fd: RawFd) -> io::Result<UnixListener> {
    // Close-on-exec first: whatever the descriptor turns out to be, no child inherits it.
    set_cloexec(fd)?;
    // SAFETY: fd was passed to this process by the service manager as a socket it owns; it is
    // checked to be a socket below, and from here this process alone owns it.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: stat is a writable struct of the right type.
    if unsafe { libc::fstat(fd, &mut stat) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if stat.st_mode & libc::S_IFMT != libc::S_IFSOCK {
        return Err(io::Error::other("the passed descriptor is not a socket"));
    }
    // SAFETY: see above; ownership moves into the listener, which closes it on drop.
    Ok(unsafe { UnixListener::from_raw_fd(fd) })
}

/// Make this process refuse the memory and debug access a process of the same account has by
/// default (a package running as the service's account): no same-uid ptrace, no
/// `/proc/<pid>/mem` on Linux; no debugger attach on macOS (with the hardened runtime, no task
/// port either).
///
/// # Errors
/// The system refuses.
pub fn harden_process() -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: PR_SET_DUMPABLE takes plain integers.
        if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    #[cfg(target_os = "macos")]
    {
        const PT_DENY_ATTACH: libc::c_int = 31;
        // SAFETY: PT_DENY_ATTACH takes no pointers.
        if unsafe { libc::ptrace(PT_DENY_ATTACH, 0, std::ptr::null_mut(), 0) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Whether this process may be debugged by its own account (false after [`harden_process`]).
#[cfg(target_os = "linux")]
pub fn dumpable() -> bool {
    // SAFETY: PR_GET_DUMPABLE takes plain integers.
    unsafe { libc::prctl(libc::PR_GET_DUMPABLE, 0, 0, 0, 0) == 1 }
}

/// A socket timeout set, where macOS refuses to set one on a socket whose peer has already closed
/// (`EINVAL`): then no read or write can block either, so the refusal is no loss.
fn timed(set: io::Result<()>) -> io::Result<()> {
    match set {
        Err(e) if e.kind() == io::ErrorKind::InvalidInput => Ok(()),
        other => other,
    }
}

/// A reader that gives up at a deadline for the whole request: a slow writer cannot hold the
/// channel by sending a byte at a time.
struct Deadlined<'a> {
    stream: &'a UnixStream,
    until: Instant,
}

impl Read for Deadlined<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        timed(self.stream.set_read_timeout(Some(left)))?;
        let mut stream = self.stream;
        stream.read(buf)
    }
}

/// The server: peers it allows, the biggest frame, how long one request may take.
pub struct Server {
    pub listener: UnixListener,
    /// The uids allowed to ask: root, and in container mode the service's own.
    pub allowed: Vec<u32>,
    pub frame_bytes: usize,
    pub deadline: Duration,
}

impl Server {
    /// Answer requests until `stop` is set. `handle` gets who the kernel says is asking and the
    /// request bytes, and returns the reply bytes. A peer that is not allowed is closed
    /// without a byte read; an oversized, slow or unreadable frame closes the connection.
    ///
    /// # Errors
    /// The listener fails.
    pub fn run(
        &self,
        stop: &AtomicBool,
        handle: &dyn Fn(&Peer, &[u8]) -> Vec<u8>,
    ) -> io::Result<()> {
        self.listener.set_nonblocking(true)?;
        while !stop.load(Ordering::Acquire) {
            match self.listener.accept() {
                Ok((stream, _)) => self.one(stream, handle),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn one(&self, stream: UnixStream, handle: &dyn Fn(&Peer, &[u8]) -> Vec<u8>) {
        if stream.set_nonblocking(false).is_err() {
            return;
        }
        let Ok(uid) = peer_uid(&stream) else { return };
        if !self.allowed.contains(&uid) {
            // Closed unread: the stream drops here.
            return;
        }
        let peer = Peer {
            os_id: uid.to_string(),
            os_account: account_name(uid),
        };
        let until = Instant::now() + self.deadline;
        let mut input = Deadlined {
            stream: &stream,
            until,
        };
        let Ok(request) = read_frame(&mut input, self.frame_bytes) else {
            return;
        };
        let reply = handle(&peer, &request);
        let left = until.saturating_duration_since(Instant::now());
        if timed(stream.set_write_timeout(Some(left.max(Duration::from_millis(1))))).is_err() {
            return;
        }
        let mut out = &stream;
        let _ = write_frame(&mut out, &reply, self.frame_bytes);
    }
}

/// What the client requires of the server it is about to talk to.
#[derive(Debug, Clone, Copy)]
pub struct Expect {
    /// The uid the folder, the socket and the listener's creator must have (root).
    pub uid: u32,
    /// Container mode skips the owner checks (the service's own account made the socket) and
    /// keeps the others.
    pub owner_checks: bool,
}

fn not_service(why: &str) -> ChannelError {
    ChannelError::NotTheService(why.to_owned())
}

/// Check the server and connect, before any byte is sent.
///
/// # Errors
/// The path is not the service's (said why), or nothing is listening.
pub fn connect(path: &Path, expect: Expect) -> Result<UnixStream, ChannelError> {
    let folder = path
        .parent()
        .ok_or_else(|| not_service("the socket has no folder"))?;
    // lstat, never stat: a link is refused, not followed.
    let dir = std::fs::symlink_metadata(folder).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => ChannelError::NotRunning,
        _ => ChannelError::Io(e),
    })?;
    if dir.file_type().is_symlink() || !dir.is_dir() {
        return Err(not_service("the socket's folder is a link or not a folder"));
    }
    if dir.mode() & 0o022 != 0 {
        return Err(not_service("the socket's folder can be written by others"));
    }
    if expect.owner_checks && dir.uid() != expect.uid {
        return Err(not_service("the socket's folder is not root's"));
    }
    let file = std::fs::symlink_metadata(path).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => ChannelError::NotRunning,
        _ => ChannelError::Io(e),
    })?;
    if file.file_type().is_symlink() || !file.file_type().is_socket() {
        return Err(not_service("the path is a link or not a socket"));
    }
    if expect.owner_checks && file.uid() != expect.uid {
        return Err(not_service("the socket is not root's"));
    }
    let stream = UnixStream::connect(path).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => ChannelError::NotRunning,
        _ => ChannelError::Io(e),
    })?;
    // The listener's creator is the service manager (root): ask the kernel, on this connection.
    let server = peer_uid(&stream)?;
    if server != expect.uid {
        return Err(not_service(
            "the server is not the service manager's socket",
        ));
    }
    Ok(stream)
}

/// One request and its reply, to a checked server.
///
/// # Errors
/// As [`connect`]; or a frame is too large, or the deadline passes.
pub fn call(
    path: &Path,
    expect: Expect,
    request: &[u8],
    frame_bytes: usize,
    deadline: Duration,
) -> Result<Vec<u8>, ChannelError> {
    let stream = connect(path, expect)?;
    let until = Instant::now() + deadline;
    timed(stream.set_write_timeout(Some(deadline)))?;
    let mut out = &stream;
    write_frame(&mut out, request, frame_bytes)?;
    let mut input = Deadlined {
        stream: &stream,
        until,
    };
    read_frame(&mut input, frame_bytes)
}

/// A socket of the service's own, for a container (`local_admin = "service-account"`) where no
/// service manager makes one: in a folder only the service's account can enter, mode 0600. A
/// stale socket of an earlier run is replaced; anything else at the path is refused.
///
/// # Errors
/// The folder or the socket cannot be made, or something that is not a socket is in the way.
pub fn bind_private(path: &Path) -> io::Result<UnixListener> {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::other("the socket has no folder"))?;
    std::fs::create_dir_all(folder)?;
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    match std::fs::symlink_metadata(path) {
        Ok(found) if found.file_type().is_socket() && found.uid() == own_uid() => {
            std::fs::remove_file(path)?;
        }
        Ok(_) => {
            return Err(io::Error::other(
                "something that is not this service's socket is in the way",
            ));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

#[cfg(test)]
mod tests;
