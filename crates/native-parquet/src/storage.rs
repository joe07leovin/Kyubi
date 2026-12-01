//! The storage port: a folder or a bucket, behind one [`Store`] seam the archive writes
//! through. Tests put a fault-injecting bucket behind the same seam (`src/tests/fake.rs`).
use crate::{Invalid, Result};
use async_trait::async_trait;
use bytes::Bytes;
use futures_util::TryStreamExt;
use kyubi_credentials::CredentialValues;
use reqwest::{Client, Response, StatusCode, header::ETAG};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use std::{
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use url::Url;

/// One read object: its bytes and, from a bucket, the version tag a conditional write names.
#[derive(Debug, Clone)]
pub(crate) struct Snapshot {
    pub bytes: Bytes,
    pub etag: Option<String>,
}

/// How a write is made. Only the commit point (the manifest, and a closed chapter rewritten
/// under a hold) is conditional; the caller says so, never the object's name.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Put<'a> {
    /// A content-named part: a plain write; the same name always holds the same bytes.
    Plain,
    /// Create only: refused when the object exists (`If-None-Match: *`).
    Create,
    /// Replace exactly the version read (`If-Match`), or create when none was read.
    Swap(Option<&'a Snapshot>),
}

/// What a conditional write found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Written {
    /// Written; a bucket's new version tag.
    Done(Option<String>),
    /// Another writer changed the object first (`412`).
    Changed,
}

/// One listed object, by its name under the log folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub name: String,
    pub bytes: u64,
    /// Last modified, in milliseconds since the Unix epoch.
    pub modified_ms: i64,
}

/// One page of a listing and where the next one starts.
#[derive(Debug, Default)]
pub(crate) struct Page {
    pub entries: Vec<Listed>,
    pub next: Option<String>,
    /// What the listing examined to make this page (directory entries read, keys returned):
    /// the work the page cost, which a test holds flat as the archive grows.
    pub visited: u64,
    /// Folders (or entries) this page could not read, and why the first could not be: they are
    /// skipped and reported, never an error that stops the listing.
    pub unreadable: u64,
    pub unreadable_why: Option<String>,
    /// The listing was asked to carry on from `after` and could not, so it began again at the
    /// prefix (see [`Store::list`]).
    pub restarted: bool,
}

/// How much one listing page may hold: names, and bytes of the answer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PageBounds {
    pub keys: usize,
    pub bytes: usize,
    /// How many folder levels below the prefix a listing goes: deeper ones are not listed.
    pub depth: usize,
    /// How many directory entries a folder listing may read in this page, in all its folders
    /// together (the commit's `max_walk_entries`, less what earlier pages read).
    pub entries: u64,
}

/// Why a remove did not happen now (it is tried again later).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Removed {
    Gone,
    /// A reader holds the file open (a Windows sharing error): reported, retried later.
    Busy(String),
}

/// Folder or bucket: the one difference the archive keeps is whether a lease exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Folder,
    Bucket,
}

#[async_trait]
pub(crate) trait Store: Send + Sync {
    fn kind(&self) -> Kind;
    /// The folder lease (one writer at a time); none on a bucket.
    fn lease(&self) -> Result<Option<kyubi_fs::FileLease>>;
    /// Whether this archive can be written now, in words when it cannot.
    async fn reachable(&self, longest: &str) -> Result<()>;
    async fn read(&self, name: &str, limit: usize) -> Result<Option<Snapshot>>;
    async fn put(&self, name: &str, data: Vec<u8>, put: Put<'_>) -> Result<Written>;
    async fn remove(&self, name: &str) -> Result<Removed>;
    /// One page of the names under `prefix`, after `after` (a previous page's `next`).
    ///
    /// The contract both stores keep: `after` is only ever a `next` this store gave for the
    /// same `prefix`. A store carries on from it exactly (a bucket's continuation token); one
    /// that cannot (a folder whose listing was dropped, or another began since) begins again at
    /// the prefix and says so with [`Page::restarted`], so the caller discards what it counted
    /// from the earlier pages and no name is counted twice. A folder or an entry it cannot read
    /// (permission denied, a read error) is skipped and counted in [`Page::unreadable`]; the
    /// listing goes on and does not fail for it.
    async fn list(&self, prefix: &str, after: Option<&str>, page: PageBounds) -> Result<Page>;
}

/// The store a setup names: an absolute folder, or `s3://bucket/prefix`.
pub(crate) fn open(
    location: &str,
    region: &str,
    endpoint: &str,
    log: &str,
    keys: Option<&CredentialValues>,
    timeout: Duration,
) -> Result<Box<dyn Store>> {
    let directory = super::digest(log.as_bytes());
    if !location.starts_with("s3://") {
        let path = PathBuf::from(location);
        ensure!(path.is_absolute(), "Choose an absolute archive directory");
        return Ok(Box::new(Folder::new(path.join(directory))));
    }
    Ok(Box::new(BucketSession::new(
        location, region, endpoint, &directory, keys, timeout,
    )?))
}

/// A folder archive: `<dest>/<sha256(log)>`.
pub(crate) struct Folder {
    root: PathBuf,
    /// Where folders are read from: the filesystem, or a counting one in a test.
    dirs: Arc<dyn Dirs>,
    /// Where an unfinished listing stopped: the folders it has open, one per level.
    resume: Mutex<Option<Resume>>,
    /// The next listing's number (its cursor token).
    listings: AtomicU64,
}

impl Folder {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self::reading(root, Arc::new(StdDirs))
    }

    fn reading(root: PathBuf, dirs: Arc<dyn Dirs>) -> Self {
        Self {
            root,
            dirs,
            resume: Mutex::new(None),
            listings: AtomicU64::new(0),
        }
    }

    /// A folder archive whose directories are read through `dirs`.
    #[cfg(test)]
    pub(crate) fn with_dirs(root: PathBuf, dirs: Arc<dyn Dirs>) -> Self {
        Self::reading(root, dirs)
    }

    fn path(&self, name: &str) -> Result<PathBuf> {
        ensure!(
            !name.is_empty()
                && name
                    .split('/')
                    .all(|p| !p.is_empty() && p != "." && p != ".." && !p.contains('\\')),
            "Invalid archive object name"
        );
        Ok(name
            .split('/')
            .fold(self.root.clone(), |p, part| p.join(part)))
    }

    /// How many folders a stopped listing holds open (a test holds it to the depth bound).
    #[cfg(test)]
    pub(crate) fn open_levels(&self) -> usize {
        self.resume
            .lock()
            .ok()
            .and_then(|r| r.as_ref().map(|r| r.levels.len()))
            .unwrap_or_default()
    }
}

/// One folder a listing is in: its entries are read a few at a time, from where the last page
/// stopped, never all at once and never sorted (a folder may hold any number).
struct Level {
    base: String,
    dir: Box<dyn Dir>,
}

/// An open plain folder: read entry by entry, and the source of its child folders, so a folder
/// is only ever entered through the one its parent has open.
pub(crate) trait Dir: Send {
    /// The next entry, as the filesystem hands it over.
    fn next_entry(&mut self) -> Option<std::io::Result<kyubi_fs::DirEntry>>;
    /// The plain folder `name` inside this one; none when it is gone, is not a folder, or is a
    /// link (see [`kyubi_fs::PlainDir::open_child`]).
    fn open_child(&self, name: &str) -> std::io::Result<Option<Box<dyn Dir>>>;
}

impl Dir for kyubi_fs::PlainDir {
    fn next_entry(&mut self) -> Option<std::io::Result<kyubi_fs::DirEntry>> {
        self.next()
    }
    fn open_child(&self, name: &str) -> std::io::Result<Option<Box<dyn Dir>>> {
        Ok(kyubi_fs::PlainDir::open_child(self, name)?.map(|d| Box::new(d) as Box<dyn Dir>))
    }
}

/// The one place a folder is opened: a seam, so a test counts the entries the filesystem really
/// handed over instead of trusting what the walk says it read, and can put a link or a refusal
/// in the way of a folder as it is opened.
pub(crate) trait Dirs: Send + Sync {
    fn open(&self, path: &Path) -> std::io::Result<Option<Box<dyn Dir>>>;
}

struct StdDirs;
impl Dirs for StdDirs {
    fn open(&self, path: &Path) -> std::io::Result<Option<Box<dyn Dir>>> {
        Ok(kyubi_fs::PlainDir::open(path)?.map(|d| Box::new(d) as Box<dyn Dir>))
    }
}

/// A listing carried from one page to the next: one open folder per level below the prefix, so a
/// page costs the entries it reads, not the folders it passes through.
struct Resume {
    id: u64,
    prefix: String,
    levels: Vec<Level>,
}

/// The token of a stopped listing.
fn token(id: u64) -> String {
    format!("walk-{id}")
}

/// One page of a folder listing. Entries are read in the order the folders give them, a bounded
/// number: at most `keys` files are returned and at most `budget` directory entries read, in
/// all the folders together, whatever one folder holds. Where the page stops, the folders it has
/// open are kept (one per level, at most `depth` + 1) and the next page carries on from them.
/// Symbolic links and reparse points are never followed (nor listed): a planted loop cannot
/// make a listing walk forever. Folders deeper than `depth` are not read.
struct Walk<'a> {
    resume: &'a mut Resume,
    /// Files wanted in this page.
    keys: usize,
    /// Directory entries this page may read.
    budget: u64,
    depth: usize,
    out: Vec<Listed>,
    visited: u64,
    /// Folders and entries skipped because they could not be read, and the first reason.
    unreadable: u64,
    why: Option<String>,
}

impl Walk<'_> {
    fn stopped(&self) -> bool {
        self.out.len() >= self.keys || self.visited >= self.budget
    }

    /// Something that cannot be read is skipped and reported, never a reason to stop the walk.
    fn skip(&mut self, name: &str, why: &std::io::Error) {
        self.unreadable += 1;
        self.why.get_or_insert_with(|| format!("{name}: {why}"));
    }

    /// Read on until the page is full, its budget is spent, or the folders are all read. True
    /// when every folder was read.
    fn read(&mut self) -> bool {
        while !self.stopped() {
            let open_levels = self.resume.levels.len();
            let Some(level) = self.resume.levels.last_mut() else {
                return true;
            };
            let Some(entry) = level.dir.next_entry() else {
                self.resume.levels.pop();
                continue;
            };
            self.visited += 1;
            let entry = match entry {
                Ok(entry) => entry,
                // Gone since it was listed.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    // The rest of this folder cannot be read: it is left, and reported.
                    let base = level.base.clone();
                    self.resume.levels.pop();
                    self.skip(&base, &e);
                    continue;
                }
            };
            let full = if level.base.is_empty() {
                entry.name.clone()
            } else {
                format!("{}/{}", level.base, entry.name)
            };
            match entry.kind {
                // Folders deeper than the bound are not read. A folder is opened through its
                // parent's handle, which refuses a link: one swapped in since the entry was
                // listed is not entered.
                kyubi_fs::EntryKind::Dir if open_levels <= self.depth => {
                    match level.dir.open_child(&entry.name) {
                        Ok(Some(dir)) => self.resume.levels.push(Level { base: full, dir }),
                        Ok(None) => {}
                        Err(e) => self.skip(&full, &e),
                    }
                }
                kyubi_fs::EntryKind::File => self.out.push(Listed {
                    name: full,
                    bytes: entry.len,
                    modified_ms: entry.modified_ms,
                }),
                // A link, or anything that is not a file or a folder, is neither entered nor
                // listed; a folder deeper than the bound is not read.
                kyubi_fs::EntryKind::Dir | kyubi_fs::EntryKind::Other => {}
            }
        }
        self.resume.levels.is_empty()
    }
}

#[async_trait]
impl Store for Folder {
    fn kind(&self) -> Kind {
        Kind::Folder
    }
    fn lease(&self) -> Result<Option<kyubi_fs::FileLease>> {
        let dir = self.path("v2")?;
        kyubi_fs::create_dir_durable(&dir)?;
        Ok(Some(kyubi_fs::FileLease::acquire(
            &dir.join("manifest.json"),
        )?))
    }
    /// Proved by doing what a delivery does at its longest path: make the folders and write
    /// and remove a probe file there. A permission bit says little on Windows or under an ACL,
    /// and a path too long for the filesystem is found here, before any delivery.
    async fn reachable(&self, longest: &str) -> Result<()> {
        let dir = &self.root;
        kyubi_fs::create_dir_durable(dir)
            .map_err(|e| format!("the archive folder {} cannot be made: {e}", dir.display()))?;
        let probe = dir.join(format!(".kyubi-probe-{}", std::process::id()));
        kyubi_fs::save(&probe, b"").map_err(|e| {
            format!(
                "the archive folder {} cannot be written: {e}",
                dir.display()
            )
        })?;
        std::fs::remove_file(&probe).map_err(|e| {
            format!(
                "the archive folder {} keeps a probe file it cannot remove: {e}",
                dir.display()
            )
        })?;
        let path = self.path(longest)?;
        let parent = path.parent().ok_or("Invalid archive object name")?;
        let made = kyubi_fs::create_dir_durable(parent)
            .and_then(|()| kyubi_fs::save(&path, b""))
            .and_then(|()| std::fs::remove_file(&path));
        // The probe folders are removed again, deepest first; a folder a delivery made stays.
        let mut level = parent;
        while level != dir.as_path() && std::fs::remove_dir(level).is_ok() {
            level = level.parent().unwrap_or(dir);
        }
        made.map_err(|e| {
            format!(
                "the archive folder {} cannot hold this output's longest file path ({} \
                 characters): {e}",
                dir.display(),
                path.as_os_str().len()
            )
            .into()
        })
    }
    async fn read(&self, name: &str, limit: usize) -> Result<Option<Snapshot>> {
        match kyubi_fs::read_bounded(
            &self.path(name)?,
            NonZeroUsize::new(limit).ok_or("Zero read limit")?,
        ) {
            Ok(value) => Ok(Some(Snapshot {
                bytes: Bytes::from(value),
                etag: None,
            })),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    /// The folder lease makes every write the only one: a condition has nothing to guard.
    async fn put(&self, name: &str, data: Vec<u8>, _: Put<'_>) -> Result<Written> {
        let path = self.path(name)?;
        kyubi_fs::create_dir_durable(path.parent().ok_or("Invalid archive object name")?)?;
        kyubi_fs::save(&path, &data)?;
        Ok(Written::Done(None))
    }
    async fn remove(&self, name: &str) -> Result<Removed> {
        let path = self.path(name)?;
        match std::fs::remove_file(&path) {
            Ok(()) => {
                kyubi_fs::sync_dir(path.parent().ok_or("Invalid archive object name")?)?;
                Ok(Removed::Gone)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Removed::Gone),
            // A reader holding the file open (Windows sharing violation, or a permission
            // the file has while open) leaves it for a later commit.
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                Ok(Removed::Busy(e.to_string()))
            }
            Err(e) => Err(e.into()),
        }
    }
    /// A listing is carried on by the folders it left open, so the token is only a handle on
    /// them: one that is not the stopped listing's (another listing began since, or the writer
    /// restarted) begins again from the prefix and says so (`Page::restarted`). The order is
    /// the folders' own. A folder that cannot be read is skipped and counted.
    async fn list(&self, prefix: &str, after: Option<&str>, bounds: PageBounds) -> Result<Page> {
        let kept = {
            let mut saved = self
                .resume
                .lock()
                .map_err(|_| "Archive listing is poisoned")?;
            match saved.take() {
                Some(r) if after == Some(token(r.id).as_str()) && r.prefix == prefix => Some(r),
                // A listing that is not asked for again is dropped with its open folders.
                _ => None,
            }
        };
        let restarted = kept.is_none() && after.is_some();
        let (mut resume, mut unreadable, mut why) = match kept {
            Some(resume) => (resume, 0, None),
            None => {
                let root = self.path(prefix)?;
                let (levels, unreadable, why) = match self.dirs.open(&root) {
                    Ok(Some(dir)) => (
                        vec![Level {
                            base: prefix.to_owned(),
                            dir,
                        }],
                        0,
                        None,
                    ),
                    Ok(None) => (Vec::new(), 0, None),
                    Err(e) => (Vec::new(), 1, Some(format!("{prefix}: {e}"))),
                };
                let resume = Resume {
                    id: self.listings.fetch_add(1, Ordering::Relaxed),
                    prefix: prefix.to_owned(),
                    levels,
                };
                (resume, unreadable, why)
            }
        };
        let mut walk = Walk {
            resume: &mut resume,
            keys: bounds.keys,
            budget: bounds.entries,
            depth: bounds.depth,
            out: Vec::new(),
            visited: 0,
            unreadable: 0,
            why: None,
        };
        let finished = walk.read();
        unreadable += walk.unreadable;
        why = why.or(walk.why.take());
        let (entries, visited) = (walk.out, walk.visited);
        let next = if finished {
            None
        } else {
            let next = token(resume.id);
            *self
                .resume
                .lock()
                .map_err(|_| "Archive listing is poisoned")? = Some(resume);
            Some(next)
        };
        Ok(Page {
            entries,
            next,
            visited,
            unreadable,
            unreadable_why: why,
            restarted,
        })
    }
}

pub(crate) struct BucketSession {
    bucket: Bucket,
    client: Client,
    credentials: Option<Credentials>,
    prefix: String,
    timeout: Duration,
}

/// `2026-11-30T12:34:56.789Z` as milliseconds since the Unix epoch.
fn iso_ms(text: &str) -> Option<i64> {
    let (date, time) = text.trim_end_matches('Z').split_once('T')?;
    let mut d = date.splitn(3, '-').map(str::parse::<i64>);
    let (y, m, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let (clock, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let mut c = clock.splitn(3, ':').map(str::parse::<i64>);
    let (h, min, s) = (c.next()?.ok()?, c.next()?.ok()?, c.next()?.ok()?);
    let ms: i64 = format!("{fraction:0<3}").get(..3)?.parse().ok()?;
    let days = kyubi_fs::calendar::days_from_civil(y, m, day);
    Some((((days * 24 + h) * 60 + min) * 60 + s) * 1000 + ms)
}

impl BucketSession {
    fn new(
        location: &str,
        region: &str,
        endpoint: &str,
        directory: &str,
        keys: Option<&CredentialValues>,
        timeout: Duration,
    ) -> Result<Self> {
        let url = Url::parse(location)?;
        ensure!(
            url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
                && url.port().is_none(),
            "Invalid bucket address"
        );
        ensure!(
            region
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-'),
            "Invalid bucket region"
        );
        let service = if endpoint == "regional" {
            Url::parse(&format!("https://s3.{region}.amazonaws.com"))?
        } else {
            Url::parse(endpoint)?
        };
        let loopback = service.scheme() == "http"
            && matches!(service.host(),Some(url::Host::Ipv4(ip)) if ip.is_loopback());
        ensure!(
            (service.scheme() == "https" || loopback)
                && service.username().is_empty()
                && service.password().is_none()
                && service.query().is_none()
                && service.fragment().is_none(),
            "Use an HTTPS S3 endpoint"
        );
        let bucket = Bucket::new(
            service,
            UrlStyle::Path,
            url.host_str().ok_or("Missing bucket")?.to_owned(),
            region.to_owned(),
        )?;
        let path =
            percent_encoding::percent_decode_str(url.path().trim_matches('/')).decode_utf8()?;
        ensure!(
            !path.chars().any(char::is_control)
                && !path.split('/').any(|p| matches!(p, "." | "..")),
            "Invalid bucket prefix"
        );
        let prefix = if path.is_empty() {
            directory.to_owned()
        } else {
            format!("{path}/{directory}")
        };
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(timeout)
            .build()?;
        let credentials = keys.and_then(|k| {
            Some(Credentials::new(
                k.get("access_key")?.expose(),
                k.get("secret_key")?.expose(),
            ))
        });
        Ok(Self {
            bucket,
            client,
            credentials,
            prefix,
            timeout,
        })
    }
    fn key(&self, name: &str) -> String {
        format!("{}/{name}", self.prefix)
    }
    fn credentials(&self) -> Result<&Credentials> {
        self.credentials
            .as_ref()
            .ok_or_else(|| Invalid("Missing S3 credentials").into())
    }
    async fn send(&self, request: reqwest::RequestBuilder) -> Result<Response> {
        Ok(request.send().await.map_err(reqwest::Error::without_url)?)
    }
    async fn bounded(res: Response, limit: usize) -> Result<Vec<u8>> {
        ensure!(
            res.content_length().is_none_or(|n| n <= limit as u64),
            "Archive object exceeds read limit"
        );
        let mut body = res.bytes_stream();
        let mut buf = Vec::new();
        while let Some(chunk) = body.try_next().await.map_err(reqwest::Error::without_url)? {
            ensure!(
                chunk.len() <= limit - buf.len(),
                "Archive object exceeds read limit"
            );
            buf.extend_from_slice(&chunk);
        }
        Ok(buf)
    }
    async fn put_raw(&self, key: &str, data: Vec<u8>, put: Put<'_>) -> Result<Written> {
        let mut action = self.bucket.put_object(Some(self.credentials()?), key);
        let condition = match put {
            Put::Plain => None,
            Put::Create | Put::Swap(None) => Some(("if-none-match", "*")),
            Put::Swap(Some(s)) => Some((
                "if-match",
                s.etag.as_deref().ok_or("Missing manifest ETag")?,
            )),
        };
        if let Some((k, v)) = condition {
            action.headers_mut().insert(k, v);
        }
        let mut request = self.client.put(action.sign(self.timeout));
        if let Some((k, v)) = condition {
            request = request.header(k, v);
        }
        let response = self.send(request.body(data)).await?;
        if condition.is_some() && response.status() == StatusCode::PRECONDITION_FAILED {
            return Ok(Written::Changed);
        }
        ensure!(
            response.status().is_success(),
            "Bucket refused file publication or its manifest condition"
        );
        Ok(Written::Done(
            response
                .headers()
                .get(ETAG)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned),
        ))
    }
    async fn delete_raw(&self, key: &str) -> Result<()> {
        let action = self.bucket.delete_object(Some(self.credentials()?), key);
        let res = self
            .send(self.client.delete(action.sign(self.timeout)))
            .await?;
        ensure!(
            res.status().is_success() || res.status() == StatusCode::NOT_FOUND,
            "Bucket refused part removal"
        );
        Ok(())
    }
}

#[async_trait]
impl Store for BucketSession {
    fn kind(&self) -> Kind {
        Kind::Bucket
    }
    fn lease(&self) -> Result<Option<kyubi_fs::FileLease>> {
        Ok(None)
    }
    /// The bucket answers HEAD for these keys, then honours conditional writes: a create of
    /// an existing probe and a swap naming a stale version are both refused (`412`). A bucket
    /// that ignores either would let two writers both win a swap, so it is refused here.
    async fn reachable(&self, _: &str) -> Result<()> {
        let action = self.bucket.head_bucket(Some(self.credentials()?));
        let res = self
            .send(self.client.head(action.sign(self.timeout)))
            .await?;
        match res.status() {
            s if s.is_success() => {}
            StatusCode::NOT_FOUND => {
                return Err(format!("bucket {} does not exist", self.bucket.name()).into());
            }
            StatusCode::FORBIDDEN => {
                return Err(format!("these keys may not use bucket {}", self.bucket.name()).into());
            }
            other => return Err(format!("bucket {} answered {other}", self.bucket.name()).into()),
        }
        let probe = self.key(&format!("v2/.kyubi-probe-{}", std::process::id()));
        let first = self.put_raw(&probe, b"a".to_vec(), Put::Plain).await?;
        let stale = Snapshot {
            bytes: Bytes::new(),
            etag: Some("\"kyubi-stale-probe\"".into()),
        };
        let again = self.put_raw(&probe, b"b".to_vec(), Put::Create).await?;
        let swap = self
            .put_raw(&probe, b"c".to_vec(), Put::Swap(Some(&stale)))
            .await?;
        self.delete_raw(&probe).await?;
        if !matches!(first, Written::Done(Some(_)))
            || again != Written::Changed
            || swap != Written::Changed
        {
            return Err(format!(
                "bucket {} does not honour conditional writes (If-None-Match, If-Match), so \
                 two writers could both commit; this output does not write to it",
                self.bucket.name()
            )
            .into());
        }
        Ok(())
    }
    async fn read(&self, name: &str, limit: usize) -> Result<Option<Snapshot>> {
        let key = self.key(name);
        let action = self.bucket.get_object(Some(self.credentials()?), &key);
        let res = self
            .send(self.client.get(action.sign(self.timeout)))
            .await?;
        if res.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        ensure!(res.status().is_success(), "Bucket read failed");
        let etag = res
            .headers()
            .get(ETAG)
            .ok_or("Missing bucket object ETag")?
            .to_str()?
            .to_owned();
        Ok(Some(Snapshot {
            bytes: Bytes::from(Self::bounded(res, limit).await?),
            etag: Some(etag),
        }))
    }
    async fn put(&self, name: &str, data: Vec<u8>, put: Put<'_>) -> Result<Written> {
        self.put_raw(&self.key(name), data, put).await
    }
    async fn remove(&self, name: &str) -> Result<Removed> {
        self.delete_raw(&self.key(name)).await?;
        Ok(Removed::Gone)
    }
    /// `ListObjectsV2` (path style), signed as a GET on the bucket with its query.
    ///
    /// A continuation token the bucket refuses (`400`: it is not one it gave, or it has expired)
    /// is not an error that repeats for ever: the listing begins again at the prefix, once, and
    /// says so with [`Page::restarted`] (see [`Store::list`]). A refusal of the first request
    /// is a failure as any other.
    async fn list(&self, prefix: &str, after: Option<&str>, bounds: PageBounds) -> Result<Page> {
        let mut restarted = false;
        let mut res = self.list_request(prefix, after, bounds).await?;
        if after.is_some() && res.status() == StatusCode::BAD_REQUEST {
            restarted = true;
            res = self.list_request(prefix, None, bounds).await?;
        }
        ensure!(res.status().is_success(), "Bucket listing failed");
        let root = format!("{}/", self.prefix);
        let text = String::from_utf8(Self::bounded(res, bounds.bytes).await?)?;
        let (entries, next) = listing(&text, &root)?;
        ensure!(
            entries.len() <= bounds.keys,
            "Bucket listing is longer than asked"
        );
        let visited = entries.len() as u64;
        Ok(Page {
            entries,
            next,
            visited,
            restarted,
            ..Page::default()
        })
    }
}

impl BucketSession {
    /// One signed `ListObjectsV2` request (path style) under `prefix`, from `after` when given.
    async fn list_request(
        &self,
        prefix: &str,
        after: Option<&str>,
        bounds: PageBounds,
    ) -> Result<Response> {
        let mut action = self.bucket.get_object(Some(self.credentials()?), "");
        let query = action.query_mut();
        query.insert("list-type", "2");
        query.insert("prefix", format!("{}/{prefix}", self.prefix));
        query.insert("max-keys", bounds.keys.to_string());
        if let Some(token) = after {
            query.insert("continuation-token", token.to_owned());
        }
        self.send(self.client.get(action.sign(self.timeout))).await
    }
}

/// A `ListObjectsV2` answer: each object's key (under `root`), size and last-modified time,
/// and the continuation token when there is more.
fn listing(text: &str, root: &str) -> Result<(Vec<Listed>, Option<String>)> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(text);
    let mut path: Vec<String> = Vec::new();
    let mut entries = Vec::new();
    let mut next = None;
    let mut fields: std::collections::BTreeMap<String, String> = Default::default();
    fn text_of(
        path: &[String],
        fields: &mut std::collections::BTreeMap<String, String>,
        next: &mut Option<String>,
        value: &str,
    ) {
        match path {
            [_, c, field] if c == "Contents" => {
                fields.entry(field.clone()).or_default().push_str(value);
            }
            [_, t] if t == "NextContinuationToken" => {
                next.get_or_insert_with(String::new).push_str(value);
            }
            _ => {}
        }
    }
    loop {
        match reader
            .read_event()
            .map_err(|_| Invalid("Bucket listing does not read"))?
        {
            Event::Start(e) => {
                ensure!(path.len() < 8, "Bucket listing is nested too deep");
                path.push(e.name().0.to_owned());
            }
            Event::End(_) => {
                if path.len() == 2 && path[1] == "Contents" {
                    let fields = std::mem::take(&mut fields);
                    let key = fields
                        .get("Key")
                        .ok_or("Bucket listing entry without a key")?;
                    if let Some(name) = key.strip_prefix(root) {
                        entries.push(Listed {
                            name: name.to_owned(),
                            bytes: fields
                                .get("Size")
                                .and_then(|s| s.parse().ok())
                                .unwrap_or_default(),
                            modified_ms: fields
                                .get("LastModified")
                                .and_then(|t| iso_ms(t))
                                .unwrap_or_default(),
                        });
                    }
                }
                path.pop();
            }
            Event::Text(t) => {
                let raw: &str = t.as_ref();
                let value = quick_xml::escape::unescape(raw)
                    .map_err(|_| Invalid("Bucket listing does not read"))?;
                text_of(&path, &mut fields, &mut next, &value);
            }
            Event::GeneralRef(r) => {
                let entity = format!("&{};", <_ as AsRef<str>>::as_ref(&r));
                let value = quick_xml::escape::unescape(&entity)
                    .map_err(|_| Invalid("Bucket listing does not read"))?;
                text_of(&path, &mut fields, &mut next, &value);
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok((entries, next.filter(|t| !t.is_empty())))
}

#[cfg(test)]
mod tests {
    use super::Dirs as _;
    #[test]
    fn bucket_times_read_as_milliseconds() {
        assert_eq!(super::iso_ms("1970-01-01T00:00:01.5Z"), Some(1500));
        assert_eq!(
            super::iso_ms("2026-11-30T00:00:00.000Z"),
            Some(1_795_996_800_000)
        );
        assert_eq!(super::iso_ms("garbage"), None);
    }

    #[test]
    fn a_bucket_listing_reads_its_keys_sizes_times_and_token() {
        let text = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult><Name>plant</Name><Contents><Key>line/abc/v2/t=readings/w=0/a&amp;b.parquet</Key>
<LastModified>1970-01-01T00:00:02.000Z</LastModified><Size>7</Size></Contents>
<Contents><Key>elsewhere/x</Key><Size>1</Size></Contents>
<NextContinuationToken>tok&lt;1</NextContinuationToken></ListBucketResult>"#;
        let (entries, next) = super::listing(text, "line/abc/").unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "v2/t=readings/w=0/a&b.parquet");
        assert_eq!((entries[0].bytes, entries[0].modified_ms), (7, 2000));
        assert_eq!(next.as_deref(), Some("tok<1"));
        assert!(super::listing("<a><b><c><d><e><f><g><h><i>", "").is_err());
    }

    fn bounds(keys: usize, depth: usize) -> super::PageBounds {
        super::PageBounds {
            keys,
            bytes: 1 << 20,
            depth,
            entries: 100_000,
        }
    }

    fn touch(path: &std::path::Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, path.to_string_lossy().as_bytes()).unwrap();
    }

    /// Every page of a listing: the names, and what each page examined.
    struct Pages {
        names: Vec<String>,
        visited: Vec<u64>,
    }

    /// List `prefix` to its end, `between` run after each page (a writer that keeps writing),
    /// the bounds checked on every page: files within `keys`, entries read within `entries`, and
    /// the folders held open between pages within one per level.
    async fn list_all(
        folder: &super::Folder,
        prefix: &str,
        b: super::PageBounds,
        mut between: impl FnMut(usize),
    ) -> Pages {
        use super::Store;
        let mut pages = Pages {
            names: Vec::new(),
            visited: Vec::new(),
        };
        let mut token: Option<String> = None;
        for n in 0..1_000_000 {
            let page = folder.list(prefix, token.as_deref(), b).await.unwrap();
            assert!(page.entries.len() <= b.keys, "{} files", page.entries.len());
            assert!(page.visited <= b.entries, "{} entries read", page.visited);
            assert!(folder.open_levels() <= b.depth + 1);
            pages.names.extend(page.entries.into_iter().map(|l| l.name));
            pages.visited.push(page.visited);
            token = page.next;
            if token.is_none() {
                assert_eq!(folder.open_levels(), 0, "a finished listing holds nothing");
                return pages;
            }
            between(n);
        }
        panic!("the listing never ended");
    }

    /// Every name of a tree, a few a page: the pages hold each file once, and a page reads the
    /// entries it returns and the three folders on the way (three files and three folders at most), never a folder whole.
    #[tokio::test]
    async fn a_folder_listing_pages_through_every_file_once() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut want = Vec::new();
        for name in ["a/x", "a/y", "a-b", "a.b", "b/c/d", "b/c/e", "b/f", "c"] {
            touch(&root.join("v2").join(name));
            want.push(format!("v2/{name}"));
        }
        want.sort();
        let folder = super::Folder::new(root.to_path_buf());
        let pages = list_all(&folder, "v2", bounds(3, 4), |_| {}).await;
        let mut got = pages.names.clone();
        got.sort();
        assert_eq!(got, want);
        assert!(pages.visited.iter().all(|v| *v <= 6), "{:?}", pages.visited);
    }

    /// One very wide folder (files and empty folders by the thousand): a page reads at most the
    /// entries the configuration allows, in all, whatever one folder holds, and keeps only a
    /// page of names and one open folder per level: the cost and the memory of a page do not
    /// grow with the folder.
    #[tokio::test]
    async fn one_very_wide_folder_costs_each_page_the_bound_and_no_more() {
        let temp = tempfile::tempdir().unwrap();
        let wide = temp.path().join("v2/t=readings/w=0");
        std::fs::create_dir_all(&wide).unwrap();
        for n in 0..1_500 {
            std::fs::write(wide.join(format!("{n:05}.parquet")), b"x").unwrap();
            std::fs::create_dir(wide.join(format!("d{n:05}"))).unwrap();
        }
        let folder = super::Folder::new(temp.path().to_path_buf());
        let b = super::PageBounds {
            keys: 1_000,
            bytes: 1 << 20,
            depth: 4,
            entries: 200,
        };
        let pages = list_all(&folder, "v2", b, |_| {}).await;
        assert_eq!(pages.names.len(), 1_500);
        let unique: std::collections::BTreeSet<_> = pages.names.iter().collect();
        assert_eq!(unique.len(), 1_500, "a file was listed twice");
        // The folder is 3,000 entries: read a few at a time, so there are many pages and the
        // largest costs the bound (it is the bound that stops them, not the folder's size).
        assert!(
            pages.visited.len() >= 3_000 / 200,
            "{:?}",
            pages.visited.len()
        );
        assert_eq!(pages.visited.iter().max(), Some(&200));
    }

    /// A table folder that gains a window folder as it is listed (a writer rolling to the next
    /// window between pages): each page still reads within the bound, every file there when the
    /// listing began is listed once, and the folders held open stay one per level.
    #[tokio::test]
    async fn a_table_folder_that_gains_window_folders_keeps_each_page_within_the_bound() {
        let temp = tempfile::tempdir().unwrap();
        let table = temp.path().join("v2/t=readings");
        let mut began = Vec::new();
        for window in 0..60 {
            for part in 0..5 {
                let name = format!("w={window}/{window:02}{part}.parquet");
                touch(&table.join(&name));
                began.push(format!("v2/t=readings/{name}"));
            }
        }
        let folder = super::Folder::new(temp.path().to_path_buf());
        let b = super::PageBounds {
            keys: 7,
            bytes: 1 << 20,
            depth: 4,
            entries: 30,
        };
        let pages = list_all(&folder, "v2", b, |n| {
            touch(&table.join(format!("w=new{n}/{n}.parquet")));
        })
        .await;
        let unique: std::collections::BTreeSet<_> = pages.names.iter().collect();
        assert_eq!(unique.len(), pages.names.len(), "a file was listed twice");
        for name in &began {
            assert!(unique.contains(name), "{name} was not listed");
        }
        assert!(
            pages.visited.iter().all(|v| *v <= 30),
            "{:?}",
            pages.visited
        );
    }

    /// The token is only a handle on the folders a stopped listing left open: one that is not
    /// that listing's (another listing began since) starts again from the prefix, and a listing
    /// nobody asks for again is dropped with its folders.
    #[tokio::test]
    async fn a_token_that_is_not_the_stopped_listings_begins_again() {
        use super::Store;
        let temp = tempfile::tempdir().unwrap();
        for n in 0..6 {
            touch(&temp.path().join(format!("v2/t=a/f{n}")));
        }
        let folder = super::Folder::new(temp.path().to_path_buf());
        let first = folder.list("v2", None, bounds(2, 4)).await.unwrap();
        let stale = first.next.clone().unwrap();
        // Another listing begins and stops: the first one's folders are gone.
        folder.list("v2", None, bounds(1, 4)).await.unwrap();
        let again = folder.list("v2", Some(&stale), bounds(2, 4)).await.unwrap();
        assert_eq!(again.entries.len(), 2);
        assert_eq!(folder.open_levels(), 2);
        let done = list_all(&folder, "v2", bounds(100, 4), |_| {}).await;
        assert_eq!(done.names.len(), 6);
        assert_eq!(folder.open_levels(), 0);
    }

    /// A planted link loop (a folder that links back to its parent) neither lists forever nor
    /// lists what it points at: a link is never followed, so what is listed is the real files.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_link_loop_in_the_archive_is_not_followed() {
        use super::Store;
        let temp = tempfile::tempdir().unwrap();
        let v2 = temp.path().join("v2");
        std::fs::create_dir_all(v2.join("t=readings/w=0")).unwrap();
        std::fs::write(v2.join("t=readings/w=0/real"), b"x").unwrap();
        std::os::unix::fs::symlink(&v2, v2.join("t=readings/loop")).unwrap();
        std::os::unix::fs::symlink(temp.path(), v2.join("up")).unwrap();
        std::os::unix::fs::symlink(v2.join("t=readings/w=0/real"), v2.join("t=readings/file"))
            .unwrap();
        let page = super::Folder::new(temp.path().to_path_buf())
            .list("v2", None, bounds(1000, 64))
            .await
            .unwrap();
        let names: Vec<&str> = page.entries.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["v2/t=readings/w=0/real"]);
        assert!(page.visited <= 10, "{}", page.visited);
    }

    /// A link to a folder: a symbolic link on unix, a junction (which needs no privilege) on
    /// Windows.
    fn link(at: &std::path::Path, to: &std::path::Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap();
        #[cfg(windows)]
        {
            // Quoted, as cmd reads a bare `=` (in `t=readings`) as a separator.
            use std::os::windows::process::CommandExt as _;
            let made = std::process::Command::new("cmd")
                .raw_arg(format!(
                    "/C mklink /J \"{}\" \"{}\"",
                    at.display(),
                    to.display()
                ))
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        }
    }

    /// A link put where a folder was is not entered, and neither is a link as the prefix itself
    /// (a symbolic link on unix, a junction on Windows).
    #[tokio::test]
    async fn a_link_where_a_folder_was_is_not_listed() {
        use super::Store;
        let temp = tempfile::tempdir().unwrap();
        let outside = temp.path().join("outside");
        touch(&outside.join("secret"));
        let archive = temp.path().join("archive");
        let v2 = archive.join("v2");
        touch(&v2.join("t=readings/real"));
        link(&v2.join("t=readings/swapped"), &outside);
        assert!(
            super::StdDirs
                .open(&v2.join("t=readings/swapped"))
                .unwrap()
                .is_none()
        );
        assert!(
            super::StdDirs
                .open(&v2.join("t=readings"))
                .unwrap()
                .is_some()
        );
        let page = super::Folder::new(archive.clone())
            .list("v2", None, bounds(100, 4))
            .await
            .unwrap();
        let names: Vec<&str> = page.entries.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["v2/t=readings/real"]);
        // A link that loops back to the archive is not walked either.
        link(&v2.join("t=readings/loop"), &archive);
        let page = super::Folder::new(archive.clone())
            .list("v2", None, bounds(100, 64))
            .await
            .unwrap();
        assert_eq!(page.entries.len(), 1);
        // The prefix itself a link: nothing is listed.
        let linked = temp.path().join("linked");
        std::fs::create_dir_all(&linked).unwrap();
        link(&linked.join("v2"), &archive.join("v2"));
        let page = super::Folder::new(linked)
            .list("v2", None, bounds(100, 4))
            .await
            .unwrap();
        assert!(page.entries.is_empty() && page.next.is_none());
        // Whatever the links pointed at is untouched.
        assert!(outside.join("secret").exists());
    }

    /// A folder is a folder when its entry is read and a link by the time it is opened: the walk
    /// does not enter it. The swap is made by the seam as the folder is opened, after the entry
    /// said it was a folder, so no check made before the open could have seen it.
    #[tokio::test]
    async fn a_folder_swapped_for_a_link_after_it_was_listed_is_not_entered() {
        use super::Store;
        let temp = tempfile::tempdir().unwrap();
        let outside = temp.path().join("outside");
        touch(&outside.join("secret"));
        let v2 = temp.path().join("v2");
        touch(&v2.join("t=readings/real"));
        touch(&v2.join("t=swapped/was-a-folder"));
        let target = v2.join("t=swapped");
        let swapped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seam = crate::tests::fake::CountingDirs::before_open({
            let (target, outside, swapped) = (target.clone(), outside.clone(), swapped.clone());
            move |name| {
                if name == "t=swapped" {
                    std::fs::remove_dir_all(&target).unwrap();
                    link(&target, &outside);
                    swapped.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                None
            }
        });
        let page = super::Folder::with_dirs(temp.path().to_path_buf(), std::sync::Arc::new(seam))
            .list("v2", None, bounds(100, 4))
            .await
            .unwrap();
        assert!(
            swapped.load(std::sync::atomic::Ordering::SeqCst),
            "never swapped"
        );
        let names: Vec<&str> = page.entries.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["v2/t=readings/real"]);
        assert_eq!(page.unreadable, 0);
        assert!(outside.join("secret").exists());
    }

    /// A page that was asked to carry on from a token it no longer holds says it began again,
    /// and one that carries on says nothing.
    #[tokio::test]
    async fn a_listing_that_begins_again_says_so() {
        use super::Store;
        let temp = tempfile::tempdir().unwrap();
        for n in 0..6 {
            touch(&temp.path().join(format!("v2/t=a/f{n}")));
        }
        let folder = super::Folder::new(temp.path().to_path_buf());
        let first = folder.list("v2", None, bounds(2, 4)).await.unwrap();
        assert!(!first.restarted);
        let second = folder
            .list("v2", first.next.as_deref(), bounds(2, 4))
            .await
            .unwrap();
        assert!(!second.restarted, "a carried-on listing is not a restart");
        let lost = folder
            .list("v2", Some("walk-lost"), bounds(2, 4))
            .await
            .unwrap();
        assert!(lost.restarted);
    }

    /// A folder that cannot be read is skipped and counted with its reason; the files around it
    /// are listed and the listing ends, instead of failing. The refusal is the seam's, so it is
    /// made on every platform and for any user (root and administrators included).
    #[tokio::test]
    async fn a_folder_that_cannot_be_read_is_skipped_and_reported() {
        use super::Store;
        let temp = tempfile::tempdir().unwrap();
        touch(&temp.path().join("v2/t=a/real"));
        touch(&temp.path().join("v2/t=b/hidden"));
        touch(&temp.path().join("v2/t=c/real"));
        let seam = crate::tests::fake::CountingDirs::before_open(|name| {
            (name == "t=b").then_some(std::io::ErrorKind::PermissionDenied)
        });
        let page = super::Folder::with_dirs(temp.path().to_path_buf(), std::sync::Arc::new(seam))
            .list("v2", None, bounds(100, 4))
            .await
            .unwrap();
        let mut names: Vec<&str> = page.entries.iter().map(|l| l.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["v2/t=a/real", "v2/t=c/real"]);
        assert!(page.next.is_none());
        assert_eq!(page.unreadable, 1);
        let why = page.unreadable_why.unwrap();
        assert!(why.starts_with("v2/t=b: "), "{why}");
    }

    /// The same on the real filesystem, with a folder the permission bits lock. The bits do not
    /// bind root, so run as root this fails and says so, rather than passing without proving
    /// anything (the injected refusal above is what runs for every user).
    #[cfg(unix)]
    #[tokio::test]
    async fn a_folder_the_filesystem_refuses_is_skipped_and_reported() {
        use super::Store;
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        touch(&temp.path().join("v2/t=a/real"));
        touch(&temp.path().join("v2/t=b/hidden"));
        touch(&temp.path().join("v2/t=c/real"));
        let locked = temp.path().join("v2/t=b");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let bound = std::fs::read_dir(&locked).is_err();
        let page = super::Folder::new(temp.path().to_path_buf())
            .list("v2", None, bounds(100, 4))
            .await;
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            bound,
            "this test needs a user the permission bits bind; it is running as one they do not \
             (root): run it as an ordinary user"
        );
        let page = page.unwrap();
        let mut names: Vec<&str> = page.entries.iter().map(|l| l.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["v2/t=a/real", "v2/t=c/real"]);
        assert_eq!(page.unreadable, 1);
        assert!(page.unreadable_why.unwrap().starts_with("v2/t=b: "));
    }

    /// Folders deeper than the bound are not listed (a hostile deep tree costs the bound).
    #[tokio::test]
    async fn a_folder_deeper_than_the_bound_is_not_listed() {
        use super::Store;
        let temp = tempfile::tempdir().unwrap();
        let mut deep = temp.path().join("v2");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("level0"), b"x").unwrap();
        for level in 1..=30 {
            deep = deep.join(format!("d{level}"));
            std::fs::create_dir_all(&deep).unwrap();
            std::fs::write(deep.join(format!("level{level}")), b"x").unwrap();
        }
        let page = super::Folder::new(temp.path().to_path_buf())
            .list("v2", None, bounds(1000, 3))
            .await
            .unwrap();
        let names: Vec<String> = page.entries.into_iter().map(|l| l.name).collect();
        assert_eq!(names.len(), 4, "{names:?}");
        assert!(
            names.iter().all(|n| n.matches('/').count() <= 4),
            "{names:?}"
        );
    }
}
