//! The folder command intake: the Writes screen and rules leave one file per request, approval
//! or refusal ([`InboxCommand`]) in a folder only Kyubi may read and write; this package hands
//! them to the gateway in the order they were left.
//!
//! A file is removed only after the gateway has taken it (when it asks for the next one), so a
//! crash in between hands it over again; the gateway knows each command by its id, so a second
//! delivery is the same command, never a second write. A file that cannot be read as a command
//! is set aside in `refused/`, never delivered and never deleted.
use kyubi_adapter_contract::adapter::{AdapterManifest, PackageFile, ResourceKind};
use kyubi_adapter_contract::adapter_write::{
    Declaration, Delivery, INTAKE_CONTRACT, InboxCommand, IntakeOpen, IntakeReply,
};
use kyubi_adapter_contract::connection_setup::SetupAdapter;
use kyubi_core::BoxFuture;
use kyubi_write_process::package::{IntakeTransport, ResultPublisher};
use std::num::{NonZeroU64, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const POLICY: &str = include_str!("../../../connectors/kyubi-command-inbox/policy.toml");
const SETUP: &str = include_str!("../../../connectors/kyubi-command-inbox/setup.toml");
/// Where unreadable command files are set aside, inside the inbox folder.
pub const REFUSED: &str = "refused";

/// Package-owned bounds.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Worker threads.
    pub runtime_threads: NonZeroUsize,
    /// Pipe frame bound.
    pub frame_bytes: NonZeroUsize,
    /// Open wait.
    pub open_ms: NonZeroU64,
    /// Wait before looking at an empty folder again, ms.
    pub poll_ms: NonZeroU64,
    /// Largest command file read.
    pub file_bytes: NonZeroU64,
}

/// The package policy.
///
/// # Errors
/// The shipped policy file is invalid.
pub fn policy() -> Result<Policy, String> {
    toml::from_str(POLICY).map_err(|error| error.to_string())
}

/// The installation manifest for exact artifact bytes.
///
/// # Errors
/// The shipped declarations are invalid.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let policy = policy()?;
    let setup: SetupAdapter = toml::from_str(SETUP).map_err(|error| error.to_string())?;
    let mut manifest = AdapterManifest::native(
        setup,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        INTAKE_CONTRACT,
        ResourceKind::Intake,
    )
    .map_err(|error| error.to_string())?;
    manifest.protocols = vec!["folder".into()];
    manifest.command = Some(Declaration {
        adapter: None,
        frame_bytes: policy.frame_bytes,
        open_ms: policy.open_ms,
        fencing: false,
    });
    Ok(manifest)
}

/// The gateway's `[intake.settings]` table, as this package reads it.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    folder: PathBuf,
    #[serde(default)]
    poll_ms: Option<NonZeroU64>,
}

/// The folder behind the pipe.
pub struct Transport {
    folder: PathBuf,
    poll: Duration,
    file_bytes: u64,
    /// The file handed over last; removed when the gateway asks for the next one.
    taken: Option<PathBuf>,
}

/// Open the folder named in the settings.
///
/// # Errors
/// Invalid settings, a folder that is missing, not absolute, or open to other users.
pub async fn open(open: IntakeOpen) -> Result<Transport, String> {
    let policy = policy()?;
    let settings: Settings =
        toml::from_str(&open.settings).map_err(|_| "intake settings are invalid")?;
    let folder = settings.folder;
    if !folder.is_absolute() || !folder.is_dir() {
        return Err("the inbox folder must be an existing absolute folder".into());
    }
    private(&folder)?;
    let refused = folder.join(REFUSED);
    std::fs::create_dir_all(&refused).map_err(|_| "the inbox folder cannot be written")?;
    Ok(Transport {
        folder,
        poll: Duration::from_millis(settings.poll_ms.unwrap_or(policy.poll_ms).get()),
        file_bytes: policy.file_bytes.get(),
        taken: None,
    })
}

/// The folder must be Kyubi's own: anyone else who could write there could ask as anyone.
fn private(folder: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(folder)
            .map_err(|_| "the inbox folder cannot be read")?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            return Err("the inbox folder must be readable and writable by Kyubi only".into());
        }
    }
    #[cfg(not(unix))]
    let _ = folder;
    Ok(())
}

/// What one look at the folder found.
enum Found {
    Command(PathBuf, Delivery),
    Nothing,
    Down,
}

impl Transport {
    fn look(&self) -> Found {
        let Ok(entries) = std::fs::read_dir(&self.folder) else {
            return Found::Down;
        };
        let mut names: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| !n.starts_with('.') && n.ends_with(".json"))
            })
            .collect();
        names.sort();
        for path in names {
            match self.read(&path) {
                Some(command) => {
                    return Found::Command(
                        path,
                        Delivery {
                            actor: command.actor,
                            action: command.action,
                            retained: false,
                            payload: command.body.to_string().into_bytes(),
                            assertion: command.assertion,
                        },
                    );
                }
                None => self.set_aside(&path),
            }
        }
        Found::Nothing
    }
    fn read(&self, path: &Path) -> Option<InboxCommand> {
        if std::fs::metadata(path).ok()?.len() > self.file_bytes {
            return None;
        }
        let command: InboxCommand = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        let plain = |s: &str| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control);
        (plain(&command.actor) && plain(&command.action) && command.body.is_object())
            .then_some(command)
    }
    fn set_aside(&self, path: &Path) {
        if let Some(name) = path.file_name() {
            let _ = std::fs::rename(path, self.folder.join(REFUSED).join(name));
        }
        eprintln!(
            "an inbox file that is not a command was set aside in {}",
            self.folder.join(REFUSED).display()
        );
    }
}

/// Results are the sealed write log, which the screens read; nothing is written back here.
struct Quiet;
impl ResultPublisher for Quiet {
    fn publish(&self, _actor: String, _body: String) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }
}

impl IntakeTransport for Transport {
    fn next(&mut self) -> BoxFuture<'_, IntakeReply> {
        Box::pin(async move {
            if let Some(done) = self.taken.take() {
                // The gateway asked for the next command: it has taken this one.
                let _ = std::fs::remove_file(done);
            }
            loop {
                match self.look() {
                    Found::Command(path, delivery) => {
                        self.taken = Some(path);
                        return IntakeReply::Delivery(delivery);
                    }
                    Found::Nothing => tokio::time::sleep(self.poll).await,
                    Found::Down => {
                        tokio::time::sleep(self.poll).await;
                        return IntakeReply::Down;
                    }
                }
            }
        })
    }
    fn publisher(&self) -> Arc<dyn ResultPublisher> {
        Arc::new(Quiet)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn opened(folder: &Path) -> IntakeOpen {
        IntakeOpen {
            edge: "e".into(),
            client: "c".into(),
            username: String::new(),
            password: String::new(),
            settings: format!(
                "folder = {:?}\npoll_ms = 10\n",
                folder.display().to_string()
            ),
        }
    }
    fn private_folder() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        dir
    }
    fn leave(folder: &Path, at: u64, actor: &str, action: &str, id: &str) {
        let command = InboxCommand {
            actor: actor.into(),
            action: action.into(),
            body: serde_json::json!({"id": id}),
            assertion: None,
        };
        std::fs::write(
            folder.join(InboxCommand::file_name(at, id)),
            serde_json::to_vec(&command).unwrap(),
        )
        .unwrap();
    }
    async fn delivery(t: &mut Transport) -> Delivery {
        match tokio::time::timeout(Duration::from_secs(2), t.next())
            .await
            .unwrap()
        {
            IntakeReply::Delivery(d) => d,
            _ => panic!("not a delivery"),
        }
    }

    #[tokio::test]
    async fn commands_are_handed_over_in_the_order_left_and_removed_once_taken() {
        let dir = private_folder();
        leave(dir.path(), 2, "bea", "approve", "a");
        leave(dir.path(), 1, "ann", "request", "a");
        let mut t = open(opened(dir.path())).await.unwrap();
        let first = delivery(&mut t).await;
        assert_eq!(
            (first.actor.as_str(), first.action.as_str()),
            ("ann", "request")
        );
        assert_eq!(first.payload, br#"{"id":"a"}"#);
        // Not removed until the gateway asks for the next one.
        assert!(dir.path().join(InboxCommand::file_name(1, "a")).exists());
        let second = delivery(&mut t).await;
        assert_eq!(second.action, "approve");
        assert!(!dir.path().join(InboxCommand::file_name(1, "a")).exists());
        // A crash now: the second file is still there and is handed over again.
        drop(t);
        let mut t = open(opened(dir.path())).await.unwrap();
        assert_eq!(delivery(&mut t).await.action, "approve");
    }

    #[tokio::test]
    async fn a_file_that_is_not_a_command_is_set_aside_never_delivered() {
        let dir = private_folder();
        std::fs::write(
            dir.path().join(InboxCommand::file_name(1, "x")),
            b"not json",
        )
        .unwrap();
        std::fs::write(
            dir.path().join(InboxCommand::file_name(2, "y")),
            br#"{"actor":"","action":"request","body":{}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join(InboxCommand::file_name(3, "z")),
            vec![b' '; 5000],
        )
        .unwrap();
        std::fs::write(dir.path().join(".half-written.json.tmp"), b"{").unwrap();
        leave(dir.path(), 4, "ann", "request", "ok");
        let mut t = open(opened(dir.path())).await.unwrap();
        assert_eq!(delivery(&mut t).await.actor, "ann");
        let refused = std::fs::read_dir(dir.path().join(REFUSED)).unwrap().count();
        assert_eq!(refused, 3);
        assert!(dir.path().join(".half-written.json.tmp").exists());
    }

    #[tokio::test]
    async fn a_folder_others_can_open_or_a_relative_one_is_refused() {
        let refused = open(IntakeOpen {
            settings: "folder = \"relative/inbox\"\n".into(),
            ..opened(Path::new("/"))
        })
        .await;
        assert!(refused.is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = tempfile::tempdir().unwrap();
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o777)).unwrap();
            assert!(open(opened(dir.path())).await.is_err());
        }
        assert!(
            open(IntakeOpen {
                settings: "folder = 1\n".into(),
                ..opened(Path::new("/"))
            })
            .await
            .is_err()
        );
    }

    #[test]
    fn names_are_ordered_and_hostile_parts_are_dropped() {
        assert!(InboxCommand::file_name(9, "a") < InboxCommand::file_name(10, "a"));
        assert_eq!(
            InboxCommand::file_name(1, "../x;rm -rf"),
            "000000000000001-xrmrf.json"
        );
        manifest("p".into(), "0".repeat(64), 1).unwrap();
    }
}
