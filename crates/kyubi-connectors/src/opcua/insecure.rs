//! What a session with security mode `None` needs and nothing else does
//! (ADR 0008, "As built (M2 step 5)").
//!
//! The library always opens a certificate store and creates its folders,
//! and logs at ERROR, several times per connect, that the client has no
//! certificate. Without security nothing in the store is used and no
//! certificate is expected, so:
//!
//! - the store is a fresh temporary folder per session, removed when the
//!   session and its events are dropped. A killed process leaves its folder
//!   behind; [`remove_stale_insecure_folders`], run at startup, removes
//!   those older than a day. A live session holds an exclusive lock on a
//!   file in its folder, so its folder is never removed, however old;
//! - the library's code runs under a log filter that drops exactly those
//!   ERROR events and passes everything else to the subscriber that was
//!   current when the session was set up.
//!
//! Secured sessions use neither: there a missing certificate is a typed
//! error before connecting, and every library log line is kept.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tracing::field::{Field, Visit};
use tracing::instrument::WithSubscriber;
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::Interest;
use tracing::{Dispatch, Event, Level, Metadata, Subscriber};
use tracing_core::span::Current;

/// The temporary certificate folder and the log filter of one session
/// without security.
pub(super) struct Insecure {
    pki: tempfile::TempDir,
    /// Locked while the session lives: the folder is in use.
    _lock: Held,
    logs: Dispatch,
}

/// A locked file, unlocked when dropped before it is closed: a child another thread is starting
/// holds a copy of the open file until its program starts, and would otherwise keep the lock.
struct Held(File);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// The name every temporary certificate folder starts with.
const PREFIX: &str = "kyubi-opcua-insecure-";

/// The file in each folder that its session keeps locked.
const LOCK_FILE: &str = ".kyubi-in-use";

impl Insecure {
    /// Creates the folder, and the filter in front of the current subscriber.
    pub(super) fn new() -> std::io::Result<Self> {
        Self::new_in(temporary_root())
    }

    /// Use the host's explicit private directory without Win32 GetTempPath's
    /// legacy length fallback. This also keeps the fixture independent of env mutation.
    pub(super) fn new_in(root: PathBuf) -> std::io::Result<Self> {
        let root = root.canonicalize()?;
        let pki = tempfile::Builder::new().prefix(PREFIX).tempdir_in(root)?;
        let lock = File::create(pki.path().join(LOCK_FILE))?;
        lock.lock()?;
        let current = tracing::dispatcher::get_default(Dispatch::clone);
        Ok(Self {
            pki,
            _lock: Held(lock),
            logs: Dispatch::new(WithoutMissingClientCertificate { inner: current }),
        })
    }

    /// The certificate folder to give the library.
    pub(super) fn pki_dir(&self) -> &Path {
        self.pki.path()
    }

    /// The filter to run the library's code under.
    pub(super) fn logs(&self) -> &Dispatch {
        &self.logs
    }
}

// The process host supplies TMPDIR explicitly on every platform. Reading it
// directly avoids Windows GetTempPath falling back when that path is long.
fn temporary_root() -> PathBuf {
    std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

/// What [`remove_stale_insecure_folders`] did.
#[derive(Debug, Default)]
pub struct StaleFolders {
    /// The folders removed.
    pub removed: Vec<PathBuf>,
    /// The folders that should have been removed but could not be, and why.
    pub failed: Vec<(PathBuf, std::io::Error)>,
}

/// Removes temporary certificate folders of security mode `None` sessions
/// that a killed process left in the system temp directory: those last
/// modified more than `older_than` ago whose session is gone. A folder
/// whose lock file is held belongs to a live session and is kept, however
/// old. Symbolic links and other files are never touched.
pub fn remove_stale_insecure_folders(older_than: Duration) -> StaleFolders {
    remove_stale_in(&temporary_root(), older_than, SystemTime::now())
}

fn remove_stale_in(temp: &Path, older_than: Duration, now: SystemTime) -> StaleFolders {
    let mut done = StaleFolders::default();
    let Ok(entries) = std::fs::read_dir(temp) else {
        return done;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !entry.file_name().to_string_lossy().starts_with(PREFIX) {
            continue;
        }
        // `DirEntry::metadata` does not follow symbolic links.
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let old = meta
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > older_than);
        if !meta.is_dir() || !old {
            continue;
        }
        // Held for the removal, so no session can take the folder meanwhile.
        let lock = match File::open(path.join(LOCK_FILE)) {
            Ok(file) => match file.try_lock() {
                Ok(()) => Some(Held(file)),
                Err(std::fs::TryLockError::WouldBlock) => continue,
                Err(std::fs::TryLockError::Error(e)) => {
                    done.failed.push((path, e));
                    continue;
                }
            },
            // Older folders have no lock file; age alone decides.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                done.failed.push((path, e));
                continue;
            }
        };
        match std::fs::remove_dir_all(&path) {
            Ok(()) => done.removed.push(path),
            Err(e) => done.failed.push((path, e)),
        }
        drop(lock);
    }
    done
}

/// The start of each ERROR message the library logs because the client has
/// no certificate of its own (async-opcua 0.19.0, pinned).
const MISSING_CLIENT_CERTIFICATE: &[&str] = &[
    // opcua_client::session::client, once per client.
    "Client is missing its application instance certificate",
    // opcua_crypto::certificate_store, once per client.
    "Failed to get cert and private key:",
    "Failed to get cert or private key:",
    // opcua_core::comms::secure_channel, once per channel.
    "Failed to read own certificate:",
    "Failed to read own private key:",
];

/// Passes everything to `inner` except the library's ERROR events about a
/// missing client certificate.
struct WithoutMissingClientCertificate {
    inner: Dispatch,
}

fn is_missing_client_certificate(event: &Event<'_>) -> bool {
    let meta = event.metadata();
    if *meta.level() != Level::ERROR || !meta.target().starts_with("opcua_") {
        return false;
    }
    let mut message = Message(String::new());
    event.record(&mut message);
    MISSING_CLIENT_CERTIFICATE
        .iter()
        .any(|start| message.0.starts_with(start))
}

/// The `message` field of an event, as text.
struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

impl Subscriber for WithoutMissingClientCertificate {
    fn register_callsite(&self, metadata: &'static Metadata<'static>) -> Interest {
        self.inner.register_callsite(metadata)
    }

    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        self.inner.enabled(metadata)
    }

    fn new_span(&self, span: &Attributes<'_>) -> Id {
        self.inner.new_span(span)
    }

    fn record(&self, span: &Id, values: &Record<'_>) {
        self.inner.record(span, values);
    }

    fn record_follows_from(&self, span: &Id, follows: &Id) {
        self.inner.record_follows_from(span, follows);
    }

    fn event(&self, event: &Event<'_>) {
        if !is_missing_client_certificate(event) {
            self.inner.event(event);
        }
    }

    fn enter(&self, span: &Id) {
        self.inner.enter(span);
    }

    fn exit(&self, span: &Id) {
        self.inner.exit(span);
    }

    fn clone_span(&self, id: &Id) -> Id {
        self.inner.clone_span(id)
    }

    fn try_close(&self, id: Id) -> bool {
        self.inner.try_close(id)
    }

    fn current_span(&self) -> Current {
        self.inner.current_span()
    }
}

/// Runs `f`, under the filter if there is one.
pub(super) fn quietly<T>(insecure: Option<&Insecure>, f: impl FnOnce() -> T) -> T {
    match insecure {
        Some(insecure) => tracing::dispatcher::with_default(insecure.logs(), f),
        None => f(),
    }
}

/// Awaits `future`, under the filter if there is one.
pub(super) async fn quietly_async<F: Future>(insecure: Option<&Insecure>, future: F) -> F::Output {
    match insecure {
        Some(insecure) => future.with_subscriber(insecure.logs().clone()).await,
        None => future.await,
    }
}

#[cfg(test)]
mod tests {

    /// The review's repro on the folder lock: taken and dropped for 5 s while four threads
    /// start `true`; nobody else holds it, so no take may be refused.
    #[cfg(unix)]
    #[test]
    fn the_folder_lock_taken_again_and_again_while_children_start_is_never_found_taken() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LOCK_FILE);
        std::fs::File::create(&path).unwrap();
        let (taken, refused) =
            kyubi_fs::lease_stress(&path, std::time::Duration::from_secs(5), |path| {
                let file = File::open(path).unwrap();
                match file.try_lock() {
                    Ok(()) => {
                        drop(Held(file));
                        true
                    }
                    Err(std::fs::TryLockError::WouldBlock) => false,
                    Err(std::fs::TryLockError::Error(e)) => panic!("{e}"),
                }
            });
        eprintln!("OPC UA folder lock: {taken} takes, {refused} refused");
        assert!(taken > 0);
        assert_eq!(
            refused, 0,
            "{refused} of {taken} takes refused with nobody holding it"
        );
    }
    use std::sync::{Arc, Mutex};

    use super::*;

    /// Records every event: level, target and message.
    #[derive(Clone, Default)]
    struct Recorder(Arc<Mutex<Vec<(Level, String, String)>>>);

    impl Recorder {
        fn events(&self) -> Vec<(Level, String, String)> {
            self.0.lock().unwrap().clone()
        }
    }

    impl Subscriber for Recorder {
        fn enabled(&self, _: &Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &Attributes<'_>) -> Id {
            Id::from_u64(1)
        }
        fn record(&self, _: &Id, _: &Record<'_>) {}
        fn record_follows_from(&self, _: &Id, _: &Id) {}
        fn event(&self, event: &Event<'_>) {
            let mut message = Message(String::new());
            event.record(&mut message);
            let meta = event.metadata();
            self.0
                .lock()
                .unwrap()
                .push((*meta.level(), meta.target().to_owned(), message.0));
        }
        fn enter(&self, _: &Id) {}
        fn exit(&self, _: &Id) {}
    }

    /// The library's messages, as it logs them, and lines that must pass.
    fn log_like_the_library() {
        tracing::error!(
            target: "opcua_client::session::client",
            "Client is missing its application instance certificate and/or its private key. Encrypted endpoints will not function correctly."
        );
        tracing::error!(
            target: "opcua_crypto::certificate_store",
            "Failed to get cert and private key: {}, {}",
            "no cert",
            "no key"
        );
        tracing::error!(
            target: "opcua_core::comms::secure_channel",
            "Failed to read own certificate: {}. Check paths, crypto won't work",
            "no cert"
        );
        tracing::error!(
            target: "opcua_core::comms::secure_channel",
            "Failed to read own private key: {}. Check paths, crypto won't work",
            "no key"
        );
        // Kept: another library error, the same text at another level, and
        // the same text from another crate.
        tracing::error!(target: "opcua_client::transport", "Connection refused");
        tracing::warn!(target: "opcua_core::comms::secure_channel", "Failed to read own certificate: x");
        tracing::error!(target: "kyubi_connectors", "Failed to read own certificate: x");
    }

    #[test]
    fn only_the_missing_certificate_errors_are_dropped() {
        let recorder = Recorder::default();
        tracing::subscriber::with_default(recorder.clone(), || {
            let insecure = Insecure::new().unwrap();
            quietly(Some(&insecure), log_like_the_library);
        });
        let kept: Vec<String> = recorder.events().into_iter().map(|e| e.2).collect();
        assert_eq!(
            kept,
            [
                "Connection refused",
                "Failed to read own certificate: x",
                "Failed to read own certificate: x",
            ]
        );
    }

    #[test]
    fn without_the_filter_everything_is_kept() {
        let recorder = Recorder::default();
        tracing::subscriber::with_default(recorder.clone(), || {
            quietly(None, log_like_the_library);
        });
        assert_eq!(recorder.events().len(), 7);
    }

    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    /// A folder like a session's, with or without its lock file.
    fn left_behind(temp: &Path, name: &str, lock_file: bool) -> PathBuf {
        let dir = temp.join(name);
        std::fs::create_dir_all(dir.join("own")).unwrap();
        if lock_file {
            File::create(dir.join(LOCK_FILE)).unwrap();
        }
        dir
    }

    #[test]
    fn stale_folders_are_removed_and_everything_else_is_kept() {
        let temp = tempfile::tempdir().unwrap();
        let t = temp.path();
        let stale = left_behind(t, "kyubi-opcua-insecure-aaaa", true);
        let stale_unlocked = left_behind(t, "kyubi-opcua-insecure-bbbb", false);
        let other = left_behind(t, "someone-else-aaaa", false);
        let file = t.join("kyubi-opcua-insecure-file");
        std::fs::write(&file, "not a folder").unwrap();
        let link = t.join("kyubi-opcua-insecure-link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&other, &link).unwrap();
        #[cfg(not(unix))]
        std::fs::write(
            &link,
            "ordinary file (symlink creation may require privileges)",
        )
        .unwrap();
        // A live session's folder: its lock file is held.
        let live = left_behind(t, "kyubi-opcua-insecure-live", true);
        let held = File::open(live.join(LOCK_FILE)).unwrap();
        held.lock().unwrap();

        let done = remove_stale_in(t, DAY, SystemTime::now() + DAY * 2);

        assert!(done.failed.is_empty(), "{:?}", done.failed);
        let mut removed = done.removed.clone();
        removed.sort();
        assert_eq!(removed, [stale.clone(), stale_unlocked.clone()]);
        assert!(!stale.exists() && !stale_unlocked.exists());
        assert!(other.is_dir() && file.is_file() && live.is_dir());
        #[cfg(unix)]
        assert!(link.symlink_metadata().unwrap().is_symlink());
        #[cfg(not(unix))]
        assert!(link.is_file());
        drop(held);
    }

    #[test]
    fn young_folders_are_kept() {
        let temp = tempfile::tempdir().unwrap();
        let young = left_behind(temp.path(), "kyubi-opcua-insecure-cccc", true);
        let done = remove_stale_in(temp.path(), DAY, SystemTime::now());
        assert!(done.removed.is_empty());
        assert!(young.is_dir());
    }

    #[test]
    fn a_live_session_locks_its_folder() {
        let insecure = Insecure::new().unwrap();
        let other = File::open(insecure.pki_dir().join(LOCK_FILE)).unwrap();
        assert!(matches!(
            other.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        drop(insecure);
    }

    #[test]
    fn each_session_gets_its_own_folder_removed_on_drop() {
        let first = Insecure::new().unwrap();
        let second = Insecure::new().unwrap();
        let (a, b) = (first.pki_dir().to_owned(), second.pki_dir().to_owned());
        assert_ne!(a, b);
        assert!(a.is_dir() && b.is_dir());
        drop(first);
        assert!(!a.exists());
        assert!(b.is_dir());
    }
}
