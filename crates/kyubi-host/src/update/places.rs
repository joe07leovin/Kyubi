//! Where versions live and which one runs: `versions/<version>/` under the program folder and
//! one small state file, replaced in one step. Every update step leaves a state from which the
//! next start runs a version that was runnable before, or the new one once it was proven
//! healthy. Nothing here touches the data folder: it only ever writes under the program folder.

use std::path::{Path, PathBuf};

use anyhow::Context as _;
use kyubi_security::release::{Checked, Version, hash_capped};
use serde::{Deserialize, Serialize};

/// The folder of the update state, in the program folder: the one place under it the service
/// itself may write (the systemd unit lists it), so a start can record a trial.
pub const STATE_DIR: &str = "update";
const STATE: &str = "state.json";
/// The folder of staged versions, in the program folder.
pub const VERSIONS: &str = "versions";
const STAGING: &str = ".staging";

/// A program Kyubi can run: the one the installer put in place, or a staged version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    Installed,
    Version(Version),
}

/// A new version on trial: switched to, not yet proven healthy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trial {
    pub version: Version,
    /// When it must have answered healthy, by the system clock in milliseconds.
    pub deadline_ms: i64,
    /// Set by the first start of it: a second start while still on trial means the first one
    /// did not live to be confirmed, so the previous version runs instead.
    pub started: bool,
}

/// An alarm the update raised, kept until it is reported once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alarm {
    pub version: Version,
    pub reason: String,
    pub at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub active: Slot,
    pub previous: Option<Slot>,
    pub trial: Option<Trial>,
    pub alarm: Option<Alarm>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            active: Slot::Installed,
            previous: None,
            trial: None,
            alarm: None,
        }
    }
}

/// The program folder and the program's own file name in it.
#[derive(Debug, Clone)]
pub struct Places {
    pub root: PathBuf,
    pub program: String,
}

impl Places {
    /// The folder the running program is in, with its file name.
    pub fn of_running_program() -> anyhow::Result<Self> {
        let exe = std::env::current_exe().context("cannot find the running program")?;
        // A staged version runs from versions/<version>/: its program folder is two above.
        let folder = exe.parent().context("the program has no folder")?;
        let root = match folder.parent() {
            Some(up) if up.file_name().is_some_and(|n| n == VERSIONS) => {
                up.parent().context("no program folder")?.to_path_buf()
            }
            _ => folder.to_path_buf(),
        };
        let program = exe
            .file_name()
            .context("the program has no name")?
            .to_string_lossy()
            .into_owned();
        Ok(Self { root, program })
    }

    pub fn state_file(&self) -> PathBuf {
        self.root.join(STATE_DIR).join(STATE)
    }

    /// The program file of a slot.
    pub fn program_of(&self, slot: Slot) -> PathBuf {
        match slot {
            Slot::Installed => self.root.join(&self.program),
            Slot::Version(v) => self
                .root
                .join(VERSIONS)
                .join(v.to_string())
                .join(&self.program),
        }
    }

    pub fn load(&self) -> anyhow::Result<State> {
        match std::fs::read(self.state_file()) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .with_context(|| format!("{} is damaged", self.state_file().display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(e) => {
                Err(e).with_context(|| format!("cannot read {}", self.state_file().display()))
            }
        }
    }

    /// Replace the state in one step: a kill leaves the old state or the new one, never half.
    pub fn save(&self, state: &State) -> anyhow::Result<()> {
        kyubi_fs::create_dir_durable(&self.root.join(STATE_DIR))?;
        kyubi_fs::write_atomically(&self.state_file(), &serde_json::to_vec_pretty(state)?)
            .with_context(|| format!("cannot write {}", self.state_file().display()))
    }

    /// Copy a checked release's program to versions/<version>/, through a staging folder that a
    /// kill leaves behind and the next update clears; the copy is checked against the manifest
    /// again before it is published by one rename.
    pub fn stage(&self, checked: &Checked, cap: u64) -> anyhow::Result<PathBuf> {
        let versions = self.root.join(VERSIONS);
        kyubi_fs::create_dir_durable(&versions)?;
        let version = checked.manifest.version.to_string();
        let target = versions.join(&version);
        let verify = |file: &Path| -> anyhow::Result<()> {
            let (size, sha) = hash_capped(file, cap).map_err(anyhow::Error::new)?;
            anyhow::ensure!(
                size == checked.manifest.size && sha == checked.manifest.sha256,
                "the staged copy of {version} does not match its release"
            );
            Ok(())
        };
        if target.join(&self.program).is_file() {
            verify(&target.join(&self.program))?;
            return Ok(target);
        }
        let staging = versions.join(format!("{version}{STAGING}"));
        let _ = std::fs::remove_dir_all(&staging);
        kyubi_fs::create_dir_durable(&staging)?;
        let copy = staging.join(&self.program);
        std::fs::copy(&checked.program, &copy).with_context(|| format!("cannot copy {version}"))?;
        // Opened for writing: Windows refuses to flush a read-only handle (Access is denied).
        std::fs::OpenOptions::new()
            .write(true)
            .open(&copy)?
            .sync_all()?;
        verify(&copy)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o755))?;
        }
        kyubi_fs::sync_dir(&staging)?;
        kyubi_fs::rename(&staging, &target)?;
        kyubi_fs::sync_dir(&versions)?;
        Ok(target)
    }

    /// Clear what a killed update left half done: staging folders.
    pub fn clear_leftovers(&self) -> anyhow::Result<()> {
        let versions = self.root.join(VERSIONS);
        let Ok(entries) = std::fs::read_dir(&versions) else {
            return Ok(());
        };
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().ends_with(STAGING) {
                std::fs::remove_dir_all(entry.path())?;
            }
        }
        Ok(())
    }

    /// Remove every staged version that is neither active, previous nor on trial: what stays is
    /// the running version and the one to go back to, never more than `keep`.
    pub fn prune(&self, state: &State, keep: usize) -> anyhow::Result<Vec<Version>> {
        let versions = self.root.join(VERSIONS);
        let Ok(entries) = std::fs::read_dir(&versions) else {
            return Ok(Vec::new());
        };
        let held = |v: Version| {
            [Some(state.active), state.previous].contains(&Some(Slot::Version(v)))
                || state.trial.is_some_and(|t| t.version == v)
        };
        let mut found: Vec<Version> = entries
            .flatten()
            .filter_map(|e| Version::parse(&e.file_name().to_string_lossy()).ok())
            .collect();
        found.sort();
        let mut removed = Vec::new();
        for v in found.iter().copied().filter(|v| !held(*v)) {
            std::fs::remove_dir_all(versions.join(v.to_string()))?;
            removed.push(v);
        }
        anyhow::ensure!(
            found.len() - removed.len() <= keep,
            "more versions are held than keep_versions allows"
        );
        Ok(removed)
    }
}

/// Switch to a staged version on trial; the previous active version stays for the way back.
pub fn switched(state: &State, version: Version, deadline_ms: i64) -> State {
    State {
        active: Slot::Version(version),
        previous: Some(state.active),
        trial: Some(Trial {
            version,
            deadline_ms,
            started: false,
        }),
        alarm: state.alarm.clone(),
    }
}

/// Back to the previous version, with one alarm saying why.
pub fn rolled_back(state: &State, reason: &str, now_ms: i64) -> State {
    let from = match state.active {
        Slot::Version(v) => Some(v),
        Slot::Installed => None,
    };
    State {
        active: state.previous.unwrap_or(state.active),
        previous: None,
        trial: None,
        alarm: from
            .map(|version| Alarm {
                version,
                reason: reason.to_owned(),
                at_ms: now_ms,
            })
            .or_else(|| state.alarm.clone()),
    }
}

/// The trial version proved healthy: it stays; the previous one is kept for a manual way back.
pub fn confirmed(state: &State) -> State {
    State {
        trial: None,
        ..state.clone()
    }
}

/// What a start runs, and the state to save first. A version on trial runs once; started again
/// before it was confirmed, or after its deadline, the previous version runs and one alarm says
/// why. A slot whose program file is missing is never chosen while another is runnable.
pub fn at_start(places: &Places, state: &State, now_ms: i64) -> (Slot, State) {
    let mut next = state.clone();
    if let Some(trial) = state.trial {
        let reason = if trial.started {
            Some("it stopped before it was proven healthy")
        } else if now_ms > trial.deadline_ms {
            Some("it was not proven healthy in time")
        } else {
            None
        };
        match reason {
            Some(reason) => next = rolled_back(state, reason, now_ms),
            None => {
                next.trial = Some(Trial {
                    started: true,
                    ..trial
                })
            }
        }
    }
    if !places.program_of(next.active).is_file() {
        if let Some(previous) = next.previous.filter(|p| places.program_of(*p).is_file()) {
            next = rolled_back(&next, "its program file is missing", now_ms);
            next.active = previous;
        } else if places.program_of(Slot::Installed).is_file() {
            next.active = Slot::Installed;
            next.trial = None;
        }
    }
    (next.active, next)
}
