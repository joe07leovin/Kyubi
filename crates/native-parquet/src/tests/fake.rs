//! The storage seam for tests: an in-memory bucket with S3's conditional writes (`If-Match`,
//! `If-None-Match`, ETags), and a decorator over any store that counts what crosses the seam,
//! records each write's condition (the wire), fails a chosen operation (a kill), answers a
//! chosen remove as busy, and can pause a writer just before its manifest swap.
use crate::Result;
use crate::storage::{Kind, Listed, Page, PageBounds, Put, Removed, Snapshot, Store, Written};
use async_trait::async_trait;
use bytes::Bytes;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// One bucket's objects, shared by every writer's handle (two hosts, one bucket).
#[derive(Default)]
pub struct Objects {
    map: BTreeMap<String, (Vec<u8>, String, i64)>,
    version: u64,
    /// The bucket's clock (ms), for last-modified.
    pub now_ms: i64,
    /// A bucket that ignores conditional writes (refused at open).
    pub ignores_conditions: bool,
}

#[derive(Clone, Default)]
pub struct Memory(pub Arc<Mutex<Objects>>);

impl Memory {
    pub fn names(&self) -> Vec<String> {
        self.0.lock().unwrap().map.keys().cloned().collect()
    }
    pub fn bytes(&self, name: &str) -> Option<Vec<u8>> {
        self.0.lock().unwrap().map.get(name).map(|o| o.0.clone())
    }
    pub fn set(&self, name: &str, bytes: Vec<u8>) {
        let mut o = self.0.lock().unwrap();
        o.version += 1;
        let (etag, now) = (format!("\"v{}\"", o.version), o.now_ms);
        o.map.insert(name.into(), (bytes, etag, now));
    }
    pub fn etag(&self, name: &str) -> Option<String> {
        self.0.lock().unwrap().map.get(name).map(|o| o.1.clone())
    }
    pub fn delete(&self, name: &str) {
        self.0.lock().unwrap().map.remove(name);
    }
}

#[async_trait]
impl Store for Memory {
    fn kind(&self) -> Kind {
        Kind::Bucket
    }
    fn lease(&self) -> Result<Option<kyubi_fs::FileLease>> {
        Ok(None)
    }
    async fn reachable(&self, _: &str) -> Result<()> {
        let probe = "v2/.kyubi-probe";
        let first = self.put(probe, b"a".to_vec(), Put::Plain).await?;
        let again = self.put(probe, b"b".to_vec(), Put::Create).await?;
        let stale = Snapshot {
            bytes: Bytes::new(),
            etag: Some("\"stale\"".into()),
        };
        let swap = self
            .put(probe, b"c".to_vec(), Put::Swap(Some(&stale)))
            .await?;
        self.delete(probe);
        if !matches!(first, Written::Done(Some(_)))
            || again != Written::Changed
            || swap != Written::Changed
        {
            return Err(
                "bucket fake does not honour conditional writes (If-None-Match, If-Match), \
                        so two writers could both commit; this output does not write to it"
                    .into(),
            );
        }
        Ok(())
    }
    async fn read(&self, name: &str, limit: usize) -> Result<Option<Snapshot>> {
        let o = self.0.lock().unwrap();
        match o.map.get(name) {
            None => Ok(None),
            Some((bytes, etag, _)) => {
                ensure!(bytes.len() <= limit, "Archive object exceeds read limit");
                Ok(Some(Snapshot {
                    bytes: Bytes::from(bytes.clone()),
                    etag: Some(etag.clone()),
                }))
            }
        }
    }
    async fn put(&self, name: &str, data: Vec<u8>, put: Put<'_>) -> Result<Written> {
        let mut o = self.0.lock().unwrap();
        if !o.ignores_conditions {
            let current = o.map.get(name).map(|x| x.1.clone());
            let refused = match put {
                Put::Plain => false,
                Put::Create | Put::Swap(None) => current.is_some(),
                Put::Swap(Some(s)) => current.is_none() || current != s.etag,
            };
            if refused {
                return Ok(Written::Changed);
            }
        }
        o.version += 1;
        let (etag, now) = (format!("\"v{}\"", o.version), o.now_ms);
        o.map.insert(name.into(), (data, etag.clone(), now));
        Ok(Written::Done(Some(etag)))
    }
    async fn remove(&self, name: &str) -> Result<Removed> {
        self.0.lock().unwrap().map.remove(name);
        Ok(Removed::Gone)
    }
    async fn list(&self, prefix: &str, after: Option<&str>, bounds: PageBounds) -> Result<Page> {
        let o = self.0.lock().unwrap();
        let mut entries: Vec<Listed> = o
            .map
            .iter()
            .filter(|(k, _)| k.starts_with(prefix) && after.is_none_or(|a| k.as_str() > a))
            .take(bounds.keys + 1)
            .map(|(k, v)| Listed {
                name: k.clone(),
                bytes: v.0.len() as u64,
                modified_ms: v.2,
            })
            .collect();
        let next = (entries.len() > bounds.keys).then(|| {
            entries.truncate(bounds.keys);
            entries.last().map(|l| l.name.clone())
        });
        let visited = entries.len() as u64;
        Ok(Page {
            entries,
            next: next.flatten(),
            visited,
            ..Page::default()
        })
    }
}

/// One write as it went over the wire: object, condition, and whether it was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wire {
    pub name: String,
    /// `None`: plain; `Some("*")`: If-None-Match; `Some(etag)`: If-Match.
    pub condition: Option<String>,
    pub refused: bool,
}

#[derive(Default)]
pub struct Seen {
    pub reads: Vec<(String, u64)>,
    pub writes: Vec<(String, u64)>,
    pub wire: Vec<Wire>,
    pub removes: Vec<String>,
    pub lists: u64,
    /// What those listings examined (see `Page::visited`).
    pub visited: u64,
    /// Fail the n-th write or remove from now (0: the next), once.
    pub fail_at: Option<usize>,
    /// Fail after the write was made (a lost answer), rather than before.
    pub fail_after_write: bool,
    /// Removes of these names answer busy (a reader holds them open).
    pub busy: Vec<String>,
    /// The next carried-on listing loses its place (a writer restarted, or another listing
    /// began): the store is handed a token it does not hold, once.
    pub drop_listing: bool,
    /// Every listing fails (the store cannot be listed now).
    pub fail_lists: bool,
}

/// A writer's view of a store: everything it does is seen, and can be made to fail or wait.
#[derive(Clone)]
pub struct Faulty<S> {
    pub inner: S,
    pub seen: Arc<Mutex<Seen>>,
    /// When set, a manifest swap waits here (after `reached` is told) until released.
    pub gate: Option<Arc<Gate>>,
}

pub struct Gate {
    pub reached: tokio::sync::Notify,
    pub release: tokio::sync::Semaphore,
}

impl Gate {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            reached: tokio::sync::Notify::new(),
            release: tokio::sync::Semaphore::new(0),
        })
    }
}

impl<S> Faulty<S> {
    pub fn new(inner: S) -> Self {
        Self {
            inner,
            seen: Arc::default(),
            gate: None,
        }
    }
    fn fault(&self) -> Result<()> {
        let mut s = self.seen.lock().unwrap();
        match s.fail_at {
            Some(0) => {
                s.fail_at = None;
                Err("injected fault: the writer is killed here".into())
            }
            Some(n) => {
                s.fail_at = Some(n - 1);
                Ok(())
            }
            None => Ok(()),
        }
    }
}

#[async_trait]
impl<S: Store> Store for Faulty<S> {
    fn kind(&self) -> Kind {
        self.inner.kind()
    }
    fn lease(&self) -> Result<Option<kyubi_fs::FileLease>> {
        self.inner.lease()
    }
    async fn reachable(&self, longest: &str) -> Result<()> {
        self.inner.reachable(longest).await
    }
    async fn read(&self, name: &str, limit: usize) -> Result<Option<Snapshot>> {
        let got = self.inner.read(name, limit).await?;
        let n = got.as_ref().map_or(0, |s| s.bytes.len() as u64);
        self.seen.lock().unwrap().reads.push((name.into(), n));
        Ok(got)
    }
    async fn put(&self, name: &str, data: Vec<u8>, put: Put<'_>) -> Result<Written> {
        if name == crate::manifest::MANIFEST
            && matches!(put, Put::Swap(_))
            && let Some(gate) = &self.gate
        {
            gate.reached.notify_one();
            gate.release.acquire().await?.forget();
        }
        let after = self.seen.lock().unwrap().fail_after_write;
        if !after {
            self.fault()?;
        }
        let condition = match put {
            Put::Plain => None,
            Put::Create | Put::Swap(None) => Some("*".to_owned()),
            Put::Swap(Some(s)) => s.etag.clone().or(Some(String::new())),
        };
        let bytes = data.len() as u64;
        let written = self.inner.put(name, data, put).await?;
        {
            let mut s = self.seen.lock().unwrap();
            s.writes.push((name.into(), bytes));
            s.wire.push(Wire {
                name: name.into(),
                condition,
                refused: written == Written::Changed,
            });
        }
        if after {
            self.fault()?;
        }
        Ok(written)
    }
    async fn remove(&self, name: &str) -> Result<Removed> {
        if self.seen.lock().unwrap().busy.iter().any(|b| b == name) {
            return Ok(Removed::Busy("a reader holds it open".into()));
        }
        self.fault()?;
        self.seen.lock().unwrap().removes.push(name.into());
        self.inner.remove(name).await
    }
    async fn list(&self, prefix: &str, after: Option<&str>, bounds: PageBounds) -> Result<Page> {
        if self.seen.lock().unwrap().fail_lists {
            return Err("injected fault: the listing fails".into());
        }
        let lost = after.is_some() && std::mem::take(&mut self.seen.lock().unwrap().drop_listing);
        let page = self
            .inner
            .list(prefix, if lost { Some("walk-lost") } else { after }, bounds)
            .await?;
        let mut seen = self.seen.lock().unwrap();
        seen.lists += 1;
        seen.visited += page.visited;
        drop(seen);
        Ok(page)
    }
}

/// A store handle shared with the test while an archive owns its own box of it.
pub struct Shared<S: ?Sized>(pub Arc<S>);

impl<S: ?Sized> Clone for Shared<S> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

#[async_trait]
impl<S: Store + ?Sized> Store for Shared<S> {
    fn kind(&self) -> Kind {
        self.0.kind()
    }
    fn lease(&self) -> Result<Option<kyubi_fs::FileLease>> {
        self.0.lease()
    }
    async fn reachable(&self, longest: &str) -> Result<()> {
        self.0.reachable(longest).await
    }
    async fn read(&self, name: &str, limit: usize) -> Result<Option<Snapshot>> {
        self.0.read(name, limit).await
    }
    async fn put(&self, name: &str, data: Vec<u8>, put: Put<'_>) -> Result<Written> {
        self.0.put(name, data, put).await
    }
    async fn remove(&self, name: &str) -> Result<Removed> {
        self.0.remove(name).await
    }
    async fn list(&self, prefix: &str, after: Option<&str>, bounds: PageBounds) -> Result<Page> {
        self.0.list(prefix, after, bounds).await
    }
}

/// What the seam does as a folder is opened, before the filesystem is asked: a side effect (a
/// folder swapped for a link), or a refusal it makes up (permission denied) for that folder.
pub type BeforeOpen = Arc<dyn Fn(&str) -> Option<std::io::ErrorKind> + Send + Sync>;

/// Directories as the real filesystem gives them, with every entry the filesystem hands over
/// counted here, by the seam itself: what a listing cost is read from this, not from what the
/// listing says it read. A test may also act as a folder is opened (`before_open`, given its
/// name): put a link in its place, or refuse it, on any platform and as any user.
#[derive(Clone, Default)]
pub struct CountingDirs {
    counted: Arc<std::sync::atomic::AtomicU64>,
    before_open: Option<BeforeOpen>,
}

impl CountingDirs {
    pub fn entries(&self) -> u64 {
        self.counted.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The same, acting as each child folder is opened.
    pub fn before_open(
        f: impl Fn(&str) -> Option<std::io::ErrorKind> + Send + Sync + 'static,
    ) -> Self {
        Self {
            before_open: Some(Arc::new(f)),
            ..Self::default()
        }
    }

    fn wrap(&self, dir: Box<dyn crate::storage::Dir>) -> Box<dyn crate::storage::Dir> {
        Box::new(Counted {
            inner: dir,
            seam: self.clone(),
        })
    }
}

struct Counted {
    inner: Box<dyn crate::storage::Dir>,
    seam: CountingDirs,
}

impl crate::storage::Dir for Counted {
    fn next_entry(&mut self) -> Option<std::io::Result<kyubi_fs::DirEntry>> {
        let entry = self.inner.next_entry();
        if entry.is_some() {
            self.seam
                .counted
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        entry
    }
    fn open_child(&self, name: &str) -> std::io::Result<Option<Box<dyn crate::storage::Dir>>> {
        if let Some(kind) = self.seam.before_open.as_ref().and_then(|f| f(name)) {
            return Err(kind.into());
        }
        Ok(self.inner.open_child(name)?.map(|d| self.seam.wrap(d)))
    }
}

impl crate::storage::Dirs for CountingDirs {
    fn open(
        &self,
        path: &std::path::Path,
    ) -> std::io::Result<Option<Box<dyn crate::storage::Dir>>> {
        if let Some(kind) = self.before_open.as_ref().and_then(|f| {
            f(path
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .unwrap_or_default())
        }) {
            return Err(kind.into());
        }
        Ok(kyubi_fs::PlainDir::open(path)?
            .map(|d| self.wrap(Box::new(d) as Box<dyn crate::storage::Dir>)))
    }
}

/// A clock the test moves.
#[derive(Clone, Default)]
pub struct Clock(pub Arc<Mutex<i64>>);
impl crate::archive::Clock for Clock {
    fn now_ms(&self) -> i64 {
        *self.0.lock().unwrap()
    }
}
