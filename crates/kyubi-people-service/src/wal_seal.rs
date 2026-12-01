//! The access log opened by this process: the offline path's seal (the service is stopped, so the
//! command is the log's one writer). Opening it runs the log's own crash recovery, and the newest
//! people record is read through the writer's reader, whose head is the verified tail recovery
//! found, not the `ACKED` head another process would stop at (`ACKED` is written lazily: after a
//! crash the last sealed record can lie past it).

use crate::offline::OfflineLog;
use crate::seal::{Seal, SealError, last_in};
use kyubi_core::{LogStore as _, Record};
use kyubi_security::people::PeopleChange;
use kyubi_wal::{Sealing, WalConfig, WalWriter};
use std::path::PathBuf;
use std::sync::Mutex;

pub struct WalSeal {
    dir: PathBuf,
    runtime: tokio::runtime::Runtime,
    writer: Mutex<Option<WalWriter<Sealing>>>,
}

fn fail(e: &dyn std::fmt::Display) -> SealError {
    SealError(e.to_string())
}

impl WalSeal {
    /// Open (and recover) the log `config` names. Give `config` the storage that hands every
    /// file the log makes to the service account.
    ///
    /// # Errors
    /// The log cannot be opened or recovered.
    pub fn open(config: WalConfig) -> Result<Self, SealError> {
        let writer = WalWriter::<Sealing>::open_blocking(config).map_err(|e| fail(&e))?;
        let dir = writer.reader().directory().to_path_buf();
        Ok(Self {
            dir,
            runtime: tokio::runtime::Builder::new_current_thread()
                .build()
                .map_err(|e| fail(&e))?,
            writer: Mutex::new(Some(writer)),
        })
    }
}

impl Seal for WalSeal {
    fn seal(&self, change: &PeopleChange) -> Result<u64, SealError> {
        let record = Record::of(change).map_err(|e| fail(&e))?;
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| SealError("poisoned".into()))?;
        let writer = writer
            .as_mut()
            .ok_or_else(|| SealError("the access log is closed".into()))?;
        let rows = self
            .runtime
            .block_on(writer.append(vec![record]))
            .map_err(|e| fail(&e))?;
        rows.last()
            .map(|r| r.id().get())
            .ok_or_else(|| SealError("nothing was sealed".into()))
    }

    fn last(&self) -> Result<Option<PeopleChange>, SealError> {
        let reader = self
            .writer
            .lock()
            .map_err(|_| SealError("poisoned".into()))?
            .as_ref()
            .ok_or_else(|| SealError("the access log is closed".into()))?
            .reader();
        last_in(&reader)
    }
}

impl OfflineLog for WalSeal {
    fn files(&self) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut pending = vec![self.dir.clone()];
        while let Some(dir) = pending.pop() {
            found.push(dir.clone());
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    found.push(path);
                }
            }
        }
        found
    }

    fn close(&self) -> Result<(), SealError> {
        let writer = self
            .writer
            .lock()
            .map_err(|_| SealError("poisoned".into()))?
            .take();
        match writer {
            Some(writer) => self.runtime.block_on(writer.close()).map_err(|e| fail(&e)),
            None => Ok(()),
        }
    }
}
