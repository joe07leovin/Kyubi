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
}

/// How much one listing page may hold: names, and bytes of the answer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PageBounds {
    pub keys: usize,
    pub bytes: usize,
    /// How many folder levels below the prefix a listing goes: deeper ones are not listed.
    pub depth: usize,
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
        return Ok(Box::new(Folder(path.join(directory))));
    }
    Ok(Box::new(BucketSession::new(
        location, region, endpoint, &directory, keys, timeout,
    )?))
}

/// A folder archive: `<dest>/<sha256(log)>`.
pub(crate) struct Folder(pub PathBuf);

impl Folder {
    fn path(&self, name: &str) -> Result<PathBuf> {
        ensure!(
            !name.is_empty()
                && name
                    .split('/')
                    .all(|p| !p.is_empty() && p != "." && p != ".." && !p.contains('\\')),
            "Invalid archive object name"
        );
        Ok(name.split('/').fold(self.0.clone(), |p, part| p.join(part)))
    }
}

/// One page of a folder listing in name order, read from `after` on: directories are read in
/// name order and one wholly before `after` is not entered, so the work is the page and the
/// folders along the way, never the archive. Symbolic links are never followed (nor listed): a
/// planted loop cannot make a listing walk forever. Folders deeper than `depth` are not read.
struct Walk<'a> {
    after: Option<&'a str>,
    /// Entries wanted: one more than a page, to know whether another page follows.
    want: usize,
    depth: usize,
    out: Vec<Listed>,
    visited: u64,
}

impl Walk<'_> {
    fn full(&self) -> bool {
        self.out.len() >= self.want
    }

    fn dir(&mut self, dir: &Path, base: &str, level: usize) -> Result<()> {
        if level > self.depth {
            return Ok(());
        }
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        // A folder sorts as `name/`, so this order is the order of the full names.
        let mut named: Vec<(String, std::fs::DirEntry)> = Vec::new();
        for entry in entries {
            let entry = entry?;
            self.visited += 1;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            named.push((name, entry));
        }
        let mut keyed: Vec<(String, String, std::fs::DirEntry)> = Vec::with_capacity(named.len());
        for (name, entry) in named {
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                continue;
            }
            let key = if kind.is_dir() {
                format!("{name}/")
            } else {
                name.clone()
            };
            keyed.push((key, name, entry));
        }
        keyed.sort_by(|a, b| a.0.cmp(&b.0));
        for (_, name, entry) in keyed {
            if self.full() {
                return Ok(());
            }
            let full = if base.is_empty() {
                name
            } else {
                format!("{base}/{name}")
            };
            let kind = entry.file_type()?;
            if kind.is_dir() {
                let inside = format!("{full}/");
                let behind = self
                    .after
                    .is_some_and(|a| inside.as_str() < a && !a.starts_with(&inside));
                if !behind {
                    self.dir(&entry.path(), &full, level + 1)?;
                }
            } else if self.after.is_none_or(|a| full.as_str() > a) {
                // Not followed past what `file_type` said: a link swapped in since is not read.
                let meta = std::fs::symlink_metadata(entry.path())?;
                if !meta.is_file() {
                    continue;
                }
                let modified_ms = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .and_then(|d| i64::try_from(d.as_millis()).ok())
                    .unwrap_or_default();
                self.out.push(Listed {
                    name: full,
                    bytes: meta.len(),
                    modified_ms,
                });
            }
        }
        Ok(())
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
        let dir = &self.0;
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
    async fn list(&self, prefix: &str, after: Option<&str>, bounds: PageBounds) -> Result<Page> {
        let page = bounds.keys;
        let mut walk = Walk {
            after,
            want: page.saturating_add(1),
            depth: bounds.depth,
            out: Vec::new(),
            visited: 0,
        };
        walk.dir(&self.path(prefix)?, prefix, 0)?;
        let visited = walk.visited;
        let mut entries = walk.out;
        let next = if entries.len() > page {
            entries.truncate(page);
            entries.last().map(|l| l.name.clone())
        } else {
            None
        };
        Ok(Page {
            entries,
            next,
            visited,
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
    async fn list(&self, prefix: &str, after: Option<&str>, bounds: PageBounds) -> Result<Page> {
        let mut action = self.bucket.get_object(Some(self.credentials()?), "");
        let root = format!("{}/", self.prefix);
        let query = action.query_mut();
        query.insert("list-type", "2");
        query.insert("prefix", format!("{root}{prefix}"));
        query.insert("max-keys", bounds.keys.to_string());
        if let Some(token) = after {
            query.insert("continuation-token", token.to_owned());
        }
        let res = self
            .send(self.client.get(action.sign(self.timeout)))
            .await?;
        ensure!(res.status().is_success(), "Bucket listing failed");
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
        })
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
        }
    }

    /// Every name of a tree, a few a page: the pages hold each file once, in the order of the
    /// full names (a folder `a` and a file `a-b` or `a.b` sort by their full names), and a page
    /// examines the page and the folders on the way to it, not the tree.
    #[tokio::test]
    async fn a_folder_listing_pages_in_name_order_and_reads_only_what_the_page_needs() {
        use super::{Folder, Store};
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut want = Vec::new();
        for name in ["a/x", "a/y", "a-b", "a.b", "b/c/d", "b/c/e", "b/f", "c"] {
            let path = root.join("v2").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, name).unwrap();
            want.push(format!("v2/{name}"));
        }
        want.sort();
        let folder = Folder(root.to_path_buf());
        let mut token: Option<String> = None;
        let mut got = Vec::new();
        loop {
            let page = folder
                .list("v2", token.as_deref(), bounds(3, 4))
                .await
                .unwrap();
            assert!(page.entries.len() <= 3);
            got.extend(page.entries.iter().map(|l| l.name.clone()));
            token = page.next;
            if token.is_none() {
                break;
            }
        }
        assert_eq!(got, want);
        // A folder wholly before the cursor is not read: the page after `b/f` examines the
        // five entries of `v2` and the two of `b` (the folder the cursor is in), nothing below
        // `a` or `b/c`.
        let page = folder
            .list("v2", Some("v2/b/f"), bounds(10, 4))
            .await
            .unwrap();
        assert_eq!(
            page.entries
                .iter()
                .map(|l| l.name.as_str())
                .collect::<Vec<_>>(),
            ["v2/c"]
        );
        assert_eq!(page.visited, 7);
    }

    /// A planted link loop (a folder that links back to its parent) neither lists forever nor
    /// lists what it points at: a link is never followed, so what is listed is the real files.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_link_loop_in_the_archive_is_not_followed() {
        use super::{Folder, Store};
        let temp = tempfile::tempdir().unwrap();
        let v2 = temp.path().join("v2");
        std::fs::create_dir_all(v2.join("t=readings/w=0")).unwrap();
        std::fs::write(v2.join("t=readings/w=0/real"), b"x").unwrap();
        std::os::unix::fs::symlink(&v2, v2.join("t=readings/loop")).unwrap();
        std::os::unix::fs::symlink(temp.path(), v2.join("up")).unwrap();
        std::os::unix::fs::symlink(v2.join("t=readings/w=0/real"), v2.join("t=readings/file"))
            .unwrap();
        let page = Folder(temp.path().to_path_buf())
            .list("v2", None, bounds(1000, 64))
            .await
            .unwrap();
        let names: Vec<&str> = page.entries.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["v2/t=readings/w=0/real"]);
        assert!(page.visited <= 10, "{}", page.visited);
    }

    /// Folders deeper than the bound are not listed (a hostile deep tree costs the bound).
    #[tokio::test]
    async fn a_folder_deeper_than_the_bound_is_not_listed() {
        use super::{Folder, Store};
        let temp = tempfile::tempdir().unwrap();
        let mut deep = temp.path().join("v2");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("level0"), b"x").unwrap();
        for level in 1..=30 {
            deep = deep.join(format!("d{level}"));
            std::fs::create_dir_all(&deep).unwrap();
            std::fs::write(deep.join(format!("level{level}")), b"x").unwrap();
        }
        let page = Folder(temp.path().to_path_buf())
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
