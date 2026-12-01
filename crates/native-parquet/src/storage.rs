use crate::{Invalid, Result};
use bytes::Bytes;
use futures_util::TryStreamExt;
use kyubi_credentials::CredentialValues;
use reqwest::{Client, Response, StatusCode, header::ETAG};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use std::{num::NonZeroUsize, path::PathBuf, time::Duration};
use url::Url;

pub(crate) enum Destination {
    Folder(PathBuf),
    Bucket(Box<BucketSession>),
}

pub(crate) struct Snapshot {
    pub bytes: Bytes,
    etag: Option<String>,
}

pub(crate) struct BucketSession {
    bucket: Bucket,
    client: Client,
    credentials: Option<Credentials>,
    prefix: String,
    timeout: Duration,
}

impl BucketSession {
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
        ensure!(
            res.content_length().is_none_or(|n| n <= limit as u64),
            "Archive object exceeds read limit"
        );
        let etag = res
            .headers()
            .get(ETAG)
            .ok_or("Missing bucket object ETag")?
            .to_str()?
            .to_owned();
        let mut body = res.bytes_stream();
        let mut buf = Vec::new();
        while let Some(chunk) = body.try_next().await.map_err(reqwest::Error::without_url)? {
            ensure!(
                chunk.len() <= limit - buf.len(),
                "Archive object exceeds read limit"
            );
            buf.extend_from_slice(&chunk);
        }
        Ok(Some(Snapshot {
            bytes: Bytes::from(buf),
            etag: Some(etag),
        }))
    }
    async fn publish(&self, name: &str, data: Vec<u8>, previous: Option<&Snapshot>) -> Result<()> {
        let key = self.key(name);
        let mut action = self.bucket.put_object(Some(self.credentials()?), &key);
        let condition = if name == "manifest.json" {
            Some(match previous {
                Some(s) => (
                    "if-match",
                    s.etag.as_deref().ok_or("Missing manifest ETag")?,
                ),
                None => ("if-none-match", "*"),
            })
        } else {
            None
        };
        if let Some((k, v)) = condition {
            action.headers_mut().insert(k, v);
        }
        let mut request = self.client.put(action.sign(self.timeout));
        if let Some((k, v)) = condition {
            request = request.header(k, v);
        }
        let response = self.send(request.body(data)).await?;
        ensure!(
            response.status().is_success(),
            "Bucket refused file publication or its manifest condition"
        );
        Ok(())
    }
}

impl Destination {
    pub fn new(
        location: &str,
        region: &str,
        endpoint: &str,
        log: &str,
        keys: Option<&CredentialValues>,
        timeout: Duration,
    ) -> Result<Self> {
        let directory = super::digest(log.as_bytes());
        if !location.starts_with("s3://") {
            let path = PathBuf::from(location);
            ensure!(path.is_absolute(), "Choose an absolute archive directory");
            return Ok(Self::Folder(path.join(directory)));
        }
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
            directory
        } else {
            format!("{path}/{directory}")
        };
        let client = Client::builder()
            .tls_backend_preconfigured(kyubi_protocol::http_client_config(
                kyubi_protocol::HttpTrust::Platform,
                None,
            )?)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(timeout)
            .build()?;
        let credentials = keys.and_then(|k| {
            Some(Credentials::new(
                k.get("access_key")?.expose(),
                k.get("secret_key")?.expose(),
            ))
        });
        Ok(Self::Bucket(Box::new(BucketSession {
            bucket,
            client,
            credentials,
            prefix,
            timeout,
        })))
    }

    /// Whether this archive can be written now, said in plain words when it cannot: a folder
    /// archive is made (as a delivery makes it), and an empty probe file `.kyubi-probe-<process
    /// id>` is written in it and removed again, so each describe leaves a brief file a folder
    /// watcher sees come and go; a bucket answers HEAD for these keys. No archive file is
    /// written.
    pub async fn reachable(&self) -> Result<()> {
        match self {
            Self::Folder(dir) => {
                // Proved by doing what a delivery does, in the archive folder itself: make it
                // (as a delivery would) and write and remove a probe file. A permission bit
                // says little on Windows or under an ACL; a write says it on every platform.
                kyubi_fs::create_dir_durable(dir).map_err(|e| {
                    format!("the archive folder {} cannot be made: {e}", dir.display())
                })?;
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
                Ok(())
            }
            Self::Bucket(b) => {
                let action = b.bucket.head_bucket(Some(b.credentials()?));
                let res = b.send(b.client.head(action.sign(b.timeout))).await?;
                match res.status() {
                    s if s.is_success() => Ok(()),
                    StatusCode::NOT_FOUND => {
                        Err(format!("bucket {} does not exist", b.bucket.name()).into())
                    }
                    StatusCode::FORBIDDEN => {
                        Err(format!("these keys may not use bucket {}", b.bucket.name()).into())
                    }
                    other => Err(format!("bucket {} answered {other}", b.bucket.name()).into()),
                }
            }
        }
    }

    pub fn lock(&self) -> Result<Option<kyubi_fs::FileLease>> {
        match self {
            Self::Folder(dir) => {
                kyubi_fs::create_dir_durable(dir)?;
                Ok(Some(kyubi_fs::FileLease::acquire(
                    &dir.join("manifest.json"),
                )?))
            }
            Self::Bucket(_) => Ok(None),
        }
    }
    pub async fn read(&self, name: &str, limit: usize) -> Result<Option<Snapshot>> {
        match self {
            Self::Folder(dir) => match kyubi_fs::read_bounded(
                &dir.join(name),
                NonZeroUsize::new(limit).ok_or("Zero read limit")?,
            ) {
                Ok(value) => Ok(Some(Snapshot {
                    bytes: Bytes::from(value),
                    etag: None,
                })),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e.into()),
            },
            Self::Bucket(s) => s.read(name, limit).await,
        }
    }
    pub async fn publish(
        &self,
        name: &str,
        data: Vec<u8>,
        previous: Option<&Snapshot>,
    ) -> Result<()> {
        match self {
            Self::Folder(dir) => Ok(kyubi_fs::save(&dir.join(name), &data)?),
            Self::Bucket(s) => s.publish(name, data, previous).await,
        }
    }
    pub async fn remove(&self, name: &str) -> Result<()> {
        match self {
            Self::Folder(dir) => match std::fs::remove_file(dir.join(name)) {
                Ok(()) => kyubi_fs::sync_dir(dir)?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            },
            Self::Bucket(s) => {
                let key = s.key(name);
                let action = s.bucket.delete_object(Some(s.credentials()?), &key);
                let res = s.send(s.client.delete(action.sign(s.timeout))).await?;
                ensure!(
                    res.status().is_success() || res.status() == StatusCode::NOT_FOUND,
                    "Bucket refused retired part cleanup"
                );
            }
        }
        Ok(())
    }
}
