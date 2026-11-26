//! One bounded, owned blocking-storage boundary for a download. The worker holds
//! the existing file lease through in-flight I/O and cleanup, even after cancellation.
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use kyubi_security::release::{self, Manifest, Trust};
use tokio::sync::{mpsc, oneshot};

pub(super) enum Action {
    Prepare,
    Open(String),
    Write(Vec<u8>),
    Sync,
    Verify(Trust),
}
pub(super) enum Answer {
    Done,
    Manifest(Manifest),
}
/// Private updater port; protocol/network code never performs blocking file I/O.
pub(super) trait Storage: Send + 'static {
    fn perform(&mut self, action: Action) -> anyhow::Result<Answer>;
}
struct Request {
    action: Action,
    reply: oneshot::Sender<anyhow::Result<Answer>>,
}
pub(super) struct Client {
    sender: Option<mpsc::Sender<Request>>,
    cancelled: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
}
impl Client {
    pub(super) fn disk(folder: PathBuf, queue: std::num::NonZeroUsize) -> anyhow::Result<Self> {
        Self::start(Disk::new(folder), queue)
    }
    pub(super) fn start(
        storage: impl Storage,
        queue: std::num::NonZeroUsize,
    ) -> anyhow::Result<Self> {
        let (sender, mut receiver) = mpsc::channel::<Request>(queue.get());
        let cancelled = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let abort = cancelled.clone();
        let complete = finished.clone();
        std::thread::Builder::new()
            .name("kyubi-update-storage".into())
            .spawn(move || {
                struct Completion(Arc<AtomicBool>);
                impl Drop for Completion {
                    fn drop(&mut self) {
                        self.0.store(true, Ordering::Release);
                    }
                }
                let _completion = Completion(complete);
                let mut storage = storage;
                while let Some(request) = receiver.blocking_recv() {
                    if abort.load(Ordering::Acquire) {
                        break;
                    }
                    let result = storage.perform(request.action);
                    let failed = result.is_err();
                    let _ = request.reply.send(result);
                    if failed || abort.load(Ordering::Acquire) {
                        break;
                    }
                }
                // Drop closes files, cleans the owned folder and only then releases its lease.
                drop(storage);
            })?;
        Ok(Self {
            sender: Some(sender),
            cancelled,
            finished,
        })
    }
    pub(super) async fn call(&self, action: Action) -> anyhow::Result<Answer> {
        let (reply, answer) = oneshot::channel();
        self.sender
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("download storage cancelled"))?
            .send(Request { action, reply })
            .await
            .map_err(|_| anyhow::anyhow!("download storage worker stopped"))?;
        answer
            .await
            .map_err(|_| anyhow::anyhow!("download storage worker stopped"))?
    }
    pub(super) fn cancel(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        drop(self.sender.take());
    }
    pub(super) fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }
    #[cfg(test)]
    pub(super) fn completion(&self) -> Arc<AtomicBool> {
        self.finished.clone()
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub(super) struct Disk {
    folder: PathBuf,
    file: Option<std::fs::File>,
    lease: Option<kyubi_fs::FileLease>,
    owned: bool,
}
impl Disk {
    pub(super) fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            file: None,
            lease: None,
            owned: false,
        }
    }
}
impl Storage for Disk {
    fn perform(&mut self, action: Action) -> anyhow::Result<Answer> {
        match action {
            Action::Prepare => {
                let parent = self
                    .folder
                    .parent()
                    .ok_or_else(|| anyhow::anyhow!("download has no parent"))?;
                kyubi_fs::create_dir_durable(parent)?;
                self.lease = Some(kyubi_fs::FileLease::acquire(&self.folder)?);
                match std::fs::remove_dir_all(&self.folder) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
                kyubi_fs::create_dir_durable(&self.folder)?;
                self.owned = true;
                kyubi_fs::private_directory(&self.folder)?;
            }
            Action::Open(name) => {
                anyhow::ensure!(
                    self.owned && self.file.is_none(),
                    "download storage is not ready"
                );
                anyhow::ensure!(release::plain_name(&name), "invalid download file name");
                self.file = Some(
                    std::fs::OpenOptions::new()
                        .create_new(true)
                        .write(true)
                        .open(self.folder.join(name))?,
                );
            }
            Action::Write(bytes) => {
                self.file
                    .as_mut()
                    .ok_or_else(|| anyhow::anyhow!("no download file is open"))?
                    .write_all(&bytes)?;
            }
            Action::Sync => {
                let file = self
                    .file
                    .take()
                    .ok_or_else(|| anyhow::anyhow!("no download file is open"))?;
                file.sync_all()?;
                drop(file);
                kyubi_fs::sync_dir(&self.folder)?;
            }
            Action::Verify(trust) => {
                anyhow::ensure!(
                    self.owned && self.file.is_none(),
                    "download files are not complete"
                );
                return Ok(Answer::Manifest(release::signed_manifest(
                    &self.folder,
                    &trust,
                )?));
            }
        }
        Ok(Answer::Done)
    }
}
impl Drop for Disk {
    fn drop(&mut self) {
        drop(self.file.take());
        if self.owned
            && let Err(error) = std::fs::remove_dir_all(&self.folder)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            // Once per failed cleanup, with no response body, URL or credential data.
            eprintln!("kyubi update: temporary download cleanup failed: {error}");
        }
        // The lease is a field: it drops only after the cleanup above returns.
    }
}
