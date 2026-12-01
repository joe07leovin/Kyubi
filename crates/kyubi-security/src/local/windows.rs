//! The local channel on Windows: a named pipe made by the process the Service Control Manager
//! started (the service host), not by the server it starts, and passed to that server as an
//! inherited handle.
//!
//! - The host creates the pipe as the first instance (a name already taken makes the create
//!   fail, so the service is refused, never spoofed) with a DACL of Administrators and SYSTEM.
//! - The server takes only clients whose process token is elevated and in Administrators, and
//!   closes anyone else without reading. (The token is read from the client's process, found
//!   by the pipe's client process id; the pipe's DACL already keeps others from connecting.)
//! - The client checks the server before it sends a byte: the pipe's server process id must be
//!   the process the service manager reports for the Kyubi service, and that process's token
//!   user must be the service's account.
//! - The server marks its handle not inheritable at once, so no package it starts holds it.
//!
//! Every call into Win32 is here, with a safety comment.

use super::{ChannelError, Peer, read_frame, write_frame};
use std::io;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, RawHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING,
    GENERIC_READ, GENERIC_WRITE, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, LocalFree,
    SetHandleInformation,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    ConvertStringSidToSidW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, LookupAccountSidW, SECURITY_ATTRIBUTES, TOKEN_ELEVATION,
    TOKEN_GROUPS, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenGroups, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FlushFileBuffers, OPEN_EXISTING,
    PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows_sys::Win32::System::IO::CancelIoEx;
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    GetNamedPipeServerProcessId, PIPE_NOWAIT, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT, SetNamedPipeHandleState, WaitNamedPipeW,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, SC_MANAGER_CONNECT,
    SC_STATUS_PROCESS_INFO, SERVICE_QUERY_STATUS, SERVICE_STATUS_PROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

/// A group that is switched on in a token (Win32 `SE_GROUP_ENABLED`).
const SE_GROUP_ENABLED: u32 = 0x0000_0004;

/// The pipe of the Kyubi service: one per machine, made by the service host (the service
/// manager's process) and named like the service.
pub const SERVICE_PIPE: &str = r"\\.\pipe\kyubi-local";
/// The service's name in the service manager, and the account it runs as
/// (crates/kyubi-host/service.toml).
pub const SERVICE_NAME: &str = "kyubi";
pub const SERVICE_ACCOUNT: &str = r"NT SERVICE\kyubi";

/// The environment variable that carries the pipe's handle value from the service host to the
/// server it starts.
pub const HANDLE_ENV: &str = "KYUBI_LOCAL_PIPE";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// The pipe's name for a site: `\\.\pipe\kyubi-<edge>-local`.
pub fn pipe_name(edge: &str) -> String {
    format!(r"\\.\pipe\kyubi-{edge}-local")
}

/// An open handle, closed when dropped.
pub struct Owned(HANDLE);

// SAFETY: a kernel handle value may be used from any thread.
unsafe impl Send for Owned {}
// SAFETY: as above; every use is a call that the kernel serialises.
unsafe impl Sync for Owned {}

impl Owned {
    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this value and closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// The pipe the service host made.
pub struct Pipe {
    handle: Owned,
}

const SDDL_ADMIN_SYSTEM: &str = "D:P(A;;GA;;;BA)(A;;GA;;;SY)";

impl Pipe {
    /// Make the pipe as the first (and only) instance, for Administrators and SYSTEM. The handle
    /// can be inherited by the one child the host starts, when `inheritable`.
    ///
    /// # Errors
    /// The name is taken by another process (the service then does not start), or the system
    /// refuses.
    pub fn create(name: &str, inheritable: bool) -> io::Result<Self> {
        Self::create_with(name, SDDL_ADMIN_SYSTEM, inheritable)
    }

    /// The same with the access given as SDDL (tests give the current user access).
    ///
    /// # Errors
    /// As [`Pipe::create`].
    pub fn create_with(name: &str, sddl: &str, inheritable: bool) -> io::Result<Self> {
        let name = wide(name);
        let sddl = wide(sddl);
        let mut descriptor = std::ptr::null_mut();
        // SAFETY: the SDDL is terminated; the API allocates the descriptor, freed below.
        let converted = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        };
        if converted == 0 {
            return Err(io::Error::last_os_error());
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: u32::try_from(std::mem::size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(0),
            lpSecurityDescriptor: descriptor,
            bInheritHandle: i32::from(inheritable),
        };
        // SAFETY: the name is terminated; the attributes and the descriptor are alive; the first
        // instance flag makes the call fail when another process holds the name.
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                64 * 1024,
                64 * 1024,
                0,
                &attributes,
            )
        };
        let error = io::Error::last_os_error();
        // SAFETY: the descriptor was allocated by the conversion above and is no longer used.
        unsafe { LocalFree(descriptor) };
        if handle == INVALID_HANDLE_VALUE {
            return Err(error);
        }
        Ok(Self {
            handle: Owned(handle),
        })
    }

    /// The handle's value as text, for the child's environment.
    pub fn handle_text(&self) -> String {
        (self.handle.raw() as usize).to_string()
    }

    /// Take the pipe the host passed in [`HANDLE_ENV`], and make it not inheritable at once. None
    /// when the host passed none.
    ///
    /// # Errors
    /// The value is not a handle to a pipe.
    pub fn from_host() -> io::Result<Option<Self>> {
        let Some(text) = std::env::var_os(HANDLE_ENV) else {
            return Ok(None);
        };
        let value: usize = text
            .to_str()
            .and_then(|t| t.parse().ok())
            .ok_or_else(|| io::Error::other("the pipe handle is not a number"))?;
        Self::adopt(value).map(Some)
    }

    /// [`Pipe::from_host`], and the variable that named the handle is removed, so no child reads
    /// it. Only from [`super::adopt_at_start`], while the process has one thread.
    ///
    /// # Errors
    /// As [`Pipe::from_host`].
    pub(super) fn take_from_host() -> io::Result<Option<Self>> {
        let found = Self::from_host();
        // SAFETY: called at process start, before any other thread exists (adopt_at_start).
        unsafe { std::env::remove_var(HANDLE_ENV) };
        found
    }

    /// Own `handle` and switch inheritance off.
    ///
    /// # Errors
    /// The handle is not one this process holds.
    pub fn adopt(value: usize) -> io::Result<Self> {
        let handle = value as HANDLE;
        // SAFETY: only the inherit flag of a handle value is changed; a bad value is an error.
        if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            handle: Owned(handle),
        })
    }

    /// The host has started its one child: no later child inherits the pipe.
    ///
    /// # Errors
    /// The system refuses.
    pub fn not_inheritable(&self) -> io::Result<()> {
        // SAFETY: only the inherit flag of an owned handle is changed.
        if unsafe { SetHandleInformation(self.handle.raw(), HANDLE_FLAG_INHERIT, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Whether the handle can be inherited by a child process.
    pub fn inheritable(&self) -> bool {
        use windows_sys::Win32::Foundation::GetHandleInformation;
        let mut flags = 0_u32;
        // SAFETY: flags is a valid out pointer; the handle is owned.
        let ok = unsafe { GetHandleInformation(self.handle.raw(), &mut flags) };
        ok != 0 && flags & HANDLE_FLAG_INHERIT != 0
    }

    /// The process id the system says made this pipe.
    ///
    /// # Errors
    /// The handle is not a pipe.
    pub fn server_process(&self) -> io::Result<u32> {
        let mut pid = 0_u32;
        // SAFETY: pid is a valid out pointer; the handle is owned.
        if unsafe { GetNamedPipeServerProcessId(self.handle.raw(), &mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(pid)
    }
}

/// The text of a SID.
fn sid_text(sid: *mut core::ffi::c_void) -> String {
    let mut text = std::ptr::null_mut();
    // SAFETY: sid is a valid SID; the API allocates the string, freed below.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return String::new();
    }
    let mut length = 0;
    // SAFETY: the API returned a terminated string.
    while unsafe { *text.add(length) } != 0 {
        length += 1;
    }
    // SAFETY: `length` units were just read from the allocation.
    let slice = unsafe { std::slice::from_raw_parts(text, length) };
    let out = String::from_utf16_lossy(slice);
    // SAFETY: the string was allocated by the call above.
    unsafe { LocalFree(text.cast()) };
    out
}

/// The account name of a SID (`DOMAIN\name`), or its text when it has none.
fn sid_account(sid: *mut core::ffi::c_void) -> String {
    let (mut name_len, mut domain_len, mut kind) = (256_u32, 256_u32, 0);
    let mut name = vec![0_u16; name_len as usize];
    let mut domain = vec![0_u16; domain_len as usize];
    // SAFETY: both buffers are writable for the lengths given.
    let ok = unsafe {
        LookupAccountSidW(
            std::ptr::null(),
            sid,
            name.as_mut_ptr(),
            &mut name_len,
            domain.as_mut_ptr(),
            &mut domain_len,
            &mut kind,
        )
    };
    if ok == 0 {
        return sid_text(sid);
    }
    let name = String::from_utf16_lossy(&name[..name_len as usize]);
    let domain = String::from_utf16_lossy(&domain[..domain_len as usize]);
    if domain.is_empty() {
        name
    } else {
        format!("{domain}\\{name}")
    }
}

/// What a process token says: who, whether elevated, and whether it is an Administrator now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub sid: String,
    pub account: String,
    pub elevated: bool,
    pub administrator: bool,
    sid_bytes: Vec<u8>,
}

impl Token {
    /// The token of process `pid` (`None`: this one).
    ///
    /// # Errors
    /// The process cannot be examined.
    pub fn of(pid: Option<u32>) -> io::Result<Self> {
        let process = match pid {
            None => None,
            Some(pid) => {
                // SAFETY: a plain open of a process by id with the least right that reads a token.
                let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
                if handle.is_null() {
                    return Err(io::Error::last_os_error());
                }
                Some(Owned(handle))
            }
        };
        let mut token = std::ptr::null_mut();
        let source = process
            .as_ref()
            .map_or_else(|| unsafe { GetCurrentProcess() }, Owned::raw);
        // SAFETY: token is a valid out pointer; source is a process handle (borrowed or owned).
        if unsafe { OpenProcessToken(source, TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = Owned(token);
        let info = |class| -> io::Result<Vec<u64>> {
            let mut size = 0_u32;
            // SAFETY: the sizing probe writes only `size`.
            unsafe { GetTokenInformation(token.raw(), class, std::ptr::null_mut(), 0, &mut size) };
            if size == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut storage = vec![0_u64; (size as usize).div_ceil(8)];
            // SAFETY: storage is aligned and has at least `size` bytes.
            if unsafe {
                GetTokenInformation(
                    token.raw(),
                    class,
                    storage.as_mut_ptr().cast(),
                    size,
                    &mut size,
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(storage)
        };
        let user = info(TokenUser)?;
        // SAFETY: a successful TokenUser call fills a TOKEN_USER; its SID points into `user`.
        let sid = unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid };
        let sid_len = sid_length(sid);
        // SAFETY: the SID is `sid_len` bytes inside `user`.
        let sid_bytes = unsafe { std::slice::from_raw_parts(sid.cast::<u8>(), sid_len) }.to_vec();
        let elevation = info(TokenElevation)?;
        // SAFETY: a successful call fills a TOKEN_ELEVATION.
        let elevated =
            unsafe { (*elevation.as_ptr().cast::<TOKEN_ELEVATION>()).TokenIsElevated } != 0;
        let groups = info(TokenGroups)?;
        let mut admins = std::ptr::null_mut();
        let administrators = wide("BA");
        // SAFETY: the string is terminated; the API allocates the SID, freed below.
        let converted = unsafe { ConvertStringSidToSidW(administrators.as_ptr(), &mut admins) };
        let mut administrator = false;
        if converted != 0 {
            // SAFETY: a successful TokenGroups call fills a TOKEN_GROUPS followed by its entries.
            let header = unsafe { &*groups.as_ptr().cast::<TOKEN_GROUPS>() };
            for i in 0..header.GroupCount as usize {
                // SAFETY: GroupCount entries follow the header in the same allocation.
                let entry = unsafe { &*header.Groups.as_ptr().add(i) };
                // SAFETY: both are valid SIDs.
                if unsafe { EqualSid(entry.Sid, admins) } != 0
                    && entry.Attributes & SE_GROUP_ENABLED != 0
                {
                    administrator = true;
                }
            }
            // SAFETY: allocated by ConvertStringSidToSidW.
            unsafe { LocalFree(admins.cast()) };
        }
        Ok(Self {
            sid: sid_text(sid),
            account: sid_account(sid),
            elevated,
            administrator,
            sid_bytes,
        })
    }

    /// Whether this token is the user of `sid` (bytes, as `kyubi_fs::Account::sid` gives them).
    pub fn is_user(&self, sid: &[u8]) -> bool {
        // SAFETY: both are complete SIDs.
        unsafe {
            EqualSid(
                self.sid_bytes.as_ptr().cast_mut().cast(),
                sid.as_ptr().cast_mut().cast(),
            ) != 0
        }
    }

    /// The channel's rule for a client: an elevated Administrator.
    pub fn elevated_administrator(&self) -> bool {
        self.elevated && self.administrator
    }

    fn peer(&self) -> Peer {
        Peer {
            os_id: self.sid.clone(),
            os_account: self.account.clone(),
        }
    }
}

fn sid_length(sid: *mut core::ffi::c_void) -> usize {
    use windows_sys::Win32::Security::GetLengthSid;
    // SAFETY: sid is a valid SID.
    unsafe { GetLengthSid(sid) as usize }
}

/// Proof that this process is an elevated Administrator, and who it is.
///
/// # Errors
/// Not elevated, or the token cannot be read.
pub fn require_elevated() -> Result<Peer, ChannelError> {
    let token = Token::of(None)?;
    if token.elevated_administrator() {
        Ok(token.peer())
    } else {
        Err(ChannelError::NotAllowed)
    }
}

/// The server: whom it takes, the biggest frame, how long one request may take.
pub struct Server {
    pub pipe: Pipe,
    pub frame_bytes: usize,
    pub deadline: Duration,
    /// Whom the server takes. The channel uses [`Token::elevated_administrator`].
    pub admit: fn(&Token) -> bool,
}

/// Cancel a blocked read or write when the deadline passes.
struct Watchdog {
    done: std::sync::Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watchdog {
    fn start(handle: HANDLE, deadline: Duration) -> Self {
        let done = std::sync::Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        let raw = handle as usize;
        let thread = std::thread::spawn(move || {
            let until = Instant::now() + deadline;
            while Instant::now() < until {
                if flag.load(Ordering::Acquire) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            // SAFETY: the handle outlives the watchdog (it is joined before the handle closes);
            // CancelIoEx only cancels pending operations.
            unsafe { CancelIoEx(raw as HANDLE, std::ptr::null()) };
        });
        Self {
            done,
            thread: Some(thread),
        }
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Server {
    /// Answer requests until `stop` is set.
    ///
    /// # Errors
    /// The pipe fails.
    pub fn run(
        &self,
        stop: &AtomicBool,
        handle: &dyn Fn(&Peer, &[u8]) -> Vec<u8>,
    ) -> io::Result<()> {
        let raw = self.pipe.handle.raw();
        // Polling: a client is looked for without blocking, so a stop is seen within a tick.
        let nowait = PIPE_NOWAIT;
        // SAFETY: the handle is a pipe owned by this server; the mode pointer is valid.
        unsafe { SetNamedPipeHandleState(raw, &nowait, std::ptr::null(), std::ptr::null()) };
        while !stop.load(Ordering::Acquire) {
            // SAFETY: a non-overlapped connect on an owned pipe handle.
            let connected = unsafe { ConnectNamedPipe(raw, std::ptr::null_mut()) } != 0
                || matches!(
                    io::Error::last_os_error().raw_os_error(),
                    Some(code) if code == ERROR_PIPE_CONNECTED as i32
                );
            if !connected {
                let code = io::Error::last_os_error().raw_os_error();
                if code != Some(ERROR_PIPE_LISTENING as i32) {
                    // A broken client; start over.
                    // SAFETY: disconnecting an owned pipe handle.
                    unsafe { DisconnectNamedPipe(raw) };
                }
                std::thread::sleep(Duration::from_millis(25));
                continue;
            }
            self.one(handle);
            // SAFETY: flush and disconnect an owned pipe handle.
            unsafe {
                FlushFileBuffers(raw);
                DisconnectNamedPipe(raw);
            }
        }
        Ok(())
    }

    fn one(&self, handle: &dyn Fn(&Peer, &[u8]) -> Vec<u8>) {
        let raw = self.pipe.handle.raw();
        let mut client = 0_u32;
        // SAFETY: client is a valid out pointer.
        if unsafe { GetNamedPipeClientProcessId(raw, &mut client) } == 0 {
            return;
        }
        // Checked before a byte is read: the client's own token, never what it sends.
        let Ok(token) = Token::of(Some(client)) else {
            return;
        };
        if !(self.admit)(&token) {
            return;
        }
        let peer = token.peer();
        let wait = PIPE_WAIT;
        // SAFETY: owned pipe handle; valid mode pointer.
        unsafe { SetNamedPipeHandleState(raw, &wait, std::ptr::null(), std::ptr::null()) };
        let watchdog = Watchdog::start(raw, self.deadline);
        // SAFETY: the pipe handle stays open and owned by the server; the File below never
        // closes it (it is forgotten) and is the only reader and writer.
        let mut file = std::mem::ManuallyDrop::new(unsafe {
            std::fs::File::from_raw_handle(raw as RawHandle)
        });
        let Ok(request) = read_frame(&mut *file, self.frame_bytes) else {
            return;
        };
        let reply = handle(&peer, &request);
        let _ = write_frame(&mut *file, &reply, self.frame_bytes);
        drop(watchdog);
        // Back to polling for the next client.
        let nowait = PIPE_NOWAIT;
        // SAFETY: as above.
        unsafe { SetNamedPipeHandleState(raw, &nowait, std::ptr::null(), std::ptr::null()) };
    }
}

/// What the client requires of the server it is about to talk to.
#[derive(Debug, Clone)]
pub struct Expect {
    /// The process the pipe's server must be: the one the service manager reports for the
    /// Kyubi service (`Service`), or a given process (tests).
    pub server: ServerProcess,
    /// The account that process's token must be the user of (the service's SID), when known.
    pub user: Option<Vec<u8>>,
}

#[derive(Debug, Clone)]
pub enum ServerProcess {
    /// The process the Service Control Manager reports for this service name.
    Service(String),
    Process(u32),
}

fn service_process(name: &str) -> Result<u32, ChannelError> {
    let service = wide(name);
    // SAFETY: a connect-only open of the service manager.
    let manager = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
    if manager.is_null() {
        return Err(io::Error::last_os_error().into());
    }
    // SAFETY: the manager handle is open; the name is terminated.
    let opened = unsafe { OpenServiceW(manager, service.as_ptr(), SERVICE_QUERY_STATUS) };
    let result = if opened.is_null() {
        Err(ChannelError::NotRunning)
    } else {
        let mut status: SERVICE_STATUS_PROCESS = unsafe { std::mem::zeroed() };
        let mut needed = 0_u32;
        // SAFETY: status is a writable SERVICE_STATUS_PROCESS of the stated size.
        let ok = unsafe {
            QueryServiceStatusEx(
                opened,
                SC_STATUS_PROCESS_INFO,
                (&raw mut status).cast(),
                u32::try_from(std::mem::size_of::<SERVICE_STATUS_PROCESS>()).unwrap_or(0),
                &mut needed,
            )
        };
        // SAFETY: the service handle is open.
        unsafe { CloseServiceHandle(opened) };
        if ok == 0 || status.dwProcessId == 0 {
            Err(ChannelError::NotRunning)
        } else {
            Ok(status.dwProcessId)
        }
    };
    // SAFETY: the manager handle is open.
    unsafe { CloseServiceHandle(manager) };
    result
}

/// Check the server and connect, before any byte is sent.
///
/// # Errors
/// The pipe is not the service's, nothing is listening, or the caller may not use the pipe.
pub fn connect(name: &str, expect: &Expect) -> Result<std::fs::File, ChannelError> {
    let wide_name = wide(name);
    let deadline = Instant::now() + Duration::from_secs(2);
    let handle = loop {
        // SAFETY: the name is terminated. The identification level lets the server learn who
        // calls and nothing more.
        let handle = unsafe {
            CreateFileW(
                wide_name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                std::ptr::null_mut(),
            )
        };
        if handle != INVALID_HANDLE_VALUE {
            break handle;
        }
        match io::Error::last_os_error().raw_os_error() {
            Some(code) if code == ERROR_FILE_NOT_FOUND as i32 => {
                return Err(ChannelError::NotRunning);
            }
            Some(5) => return Err(ChannelError::NotAllowed),
            Some(code) if code == ERROR_PIPE_BUSY as i32 && Instant::now() < deadline => {
                // SAFETY: waits for a free instance of a pipe by name.
                unsafe { WaitNamedPipeW(wide_name.as_ptr(), 200) };
            }
            _ => return Err(io::Error::last_os_error().into()),
        }
    };
    // From here the handle is closed on any refusal.
    // SAFETY: the handle was just opened and nobody else holds it.
    let file = unsafe { std::fs::File::from_raw_handle(handle as RawHandle) };
    let mut server = 0_u32;
    // SAFETY: server is a valid out pointer; the handle is a pipe.
    if unsafe { GetNamedPipeServerProcessId(file.as_raw_handle() as HANDLE, &mut server) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    let wanted = match &expect.server {
        ServerProcess::Service(name) => service_process(name)?,
        ServerProcess::Process(pid) => *pid,
    };
    if server != wanted {
        return Err(ChannelError::NotTheService(
            "the pipe was made by another process than the service's".into(),
        ));
    }
    if let Some(sid) = &expect.user {
        let token = Token::of(Some(server)).map_err(|_| {
            ChannelError::NotTheService("the pipe's process cannot be examined".into())
        })?;
        if !token.is_user(sid) {
            return Err(ChannelError::NotTheService(
                "the pipe's process is not the service's account".into(),
            ));
        }
    }
    Ok(file)
}

/// One request and its reply, to a checked server.
///
/// # Errors
/// As [`connect`]; or a frame is too large, or the deadline passes.
pub fn call(
    name: &str,
    expect: &Expect,
    request: &[u8],
    frame_bytes: usize,
    deadline: Duration,
) -> Result<Vec<u8>, ChannelError> {
    let mut file = connect(name, expect)?;
    let watchdog = Watchdog::start(file.as_raw_handle() as HANDLE, deadline);
    write_frame(&mut file, request, frame_bytes)?;
    let reply = read_frame(&mut file, frame_bytes);
    drop(watchdog);
    reply
}

/// Mark this process's own object so that a process of the same account (a package) cannot
/// open it for memory writes, threads or handle duplication: SYSTEM and Administrators keep
/// full access, the account (owner rights) only waiting and a limited query.
///
/// # Errors
/// The system refuses.
pub fn harden_process() -> io::Result<()> {
    use windows_sys::Win32::Security::Authorization::{SE_KERNEL_OBJECT, SetSecurityInfo};
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl,
        PROTECTED_DACL_SECURITY_INFORMATION,
    };
    // PROCESS_ALL_ACCESS for SYSTEM and Administrators; SYNCHRONIZE | PROCESS_QUERY_LIMITED_
    // INFORMATION (0x100000 | 0x1000) for OWNER RIGHTS.
    let sddl = wide("D:P(A;;0x1fffff;;;SY)(A;;0x1fffff;;;BA)(A;;0x101000;;;OW)");
    let mut descriptor = std::ptr::null_mut();
    // SAFETY: terminated string; the API allocates the descriptor, freed below.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let (mut present, mut defaulted) = (0, 0);
    let mut dacl: *mut ACL = std::ptr::null_mut();
    // SAFETY: the descriptor is valid; the out pointers are valid.
    let got =
        unsafe { GetSecurityDescriptorDacl(descriptor, &mut present, &mut dacl, &mut defaulted) };
    let result = if got == 0 || present == 0 {
        Err(io::Error::last_os_error())
    } else {
        // SAFETY: the pseudo-handle of this process has the right to change its DACL.
        let status = unsafe {
            SetSecurityInfo(
                GetCurrentProcess(),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                dacl,
                std::ptr::null(),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(status as i32))
        }
    };
    // SAFETY: allocated by the conversion above.
    unsafe { LocalFree(descriptor) };
    result
}

/// This process's id.
pub fn own_process() -> u32 {
    // SAFETY: no arguments, cannot fail.
    unsafe { GetCurrentProcessId() }
}

/// Whether `pid` can be opened for `rights` by this process (tests of the process DACL).
pub fn can_open(pid: u32, rights: u32) -> bool {
    // SAFETY: a plain open by id.
    let handle = unsafe { OpenProcess(rights, 0, pid) };
    if handle.is_null() {
        false
    } else {
        // SAFETY: the handle was just opened.
        unsafe { CloseHandle(handle) };
        true
    }
}

#[cfg(test)]
mod tests;
