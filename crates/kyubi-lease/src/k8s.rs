//! A Kubernetes Lease (`coordination.k8s.io/v1`) as the witness, when the boxes run in a
//! cluster. The compare-and-swap is the API server's `resourceVersion`: a write naming an older
//! one is refused (409). The generation is the lease's `leaseTransitions`.
//!
//! The API server does not judge expiry: a Lease only says when it was renewed, by the
//! renewer's clock. This client never compares clocks: it gives a lease away only once it has
//! itself seen the same `resourceVersion` for `ttl + drift` on its own monotonic clock (as a
//! Kubernetes leader election does). A lease released by its holder (no holder) is free.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use kyubi_lease_contract::{Answer, Lease, Pending, Witness, WitnessError};

/// Where the Lease is and how to reach the API server.
#[derive(Debug, Clone)]
pub struct Settings {
    /// The API server, `https://host:port` (plain `http://` only with `plaintext_fixture`).
    pub server: String,
    /// The namespace of the Lease object.
    pub namespace: String,
    /// The Lease object's name.
    pub name: String,
    /// The bearer token (the service account's), resolved by the caller, never logged.
    pub token: String,
    /// The API server's CA, PEM.
    pub ca_pem: Option<Vec<u8>>,
    /// The witness's clock drift allowance, added to a lease's length before it is given away.
    pub drift: Duration,
    /// How long one call may take.
    pub call: Duration,
    /// The largest answer read.
    pub answer_bytes: usize,
    /// Allow `http://` (a test's fake API server only).
    pub plaintext_fixture: bool,
}

/// The Kubernetes Lease witness.
pub struct K8sLease {
    settings: Settings,
    client: reqwest::Client,
    /// The `resourceVersion` last seen and since when (this box's monotonic clock).
    observed: Mutex<Option<(String, Instant)>>,
}

impl std::fmt::Debug for K8sLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("K8sLease")
            .field("server", &self.settings.server)
            .field(
                "lease",
                &format!("{}/{}", self.settings.namespace, self.settings.name),
            )
            .finish_non_exhaustive()
    }
}

/// The parts of a Lease object this client reads and writes.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Object {
    #[serde(default)]
    api_version: String,
    #[serde(default)]
    kind: String,
    metadata: Metadata,
    #[serde(default)]
    spec: Spec,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    name: String,
    namespace: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resource_version: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Spec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    holder_identity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lease_duration_seconds: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lease_transitions: Option<i64>,
    /// Written for the cluster's own tools (and so every renewal changes the object); never
    /// read to decide anything: no clock is compared with another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    renew_time: Option<String>,
}

/// Now as a Kubernetes MicroTime (`2026-11-25T10:00:00.000000Z`).
fn micro_time() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = i64::try_from(now.as_secs()).unwrap_or(0);
    let (y, m, d) = kyubi_fs::calendar::civil_from_days(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:06}Z",
        t / 3600,
        t / 60 % 60,
        t % 60,
        now.subsec_micros()
    )
}

impl K8sLease {
    /// The witness for these settings.
    ///
    /// # Errors
    /// A plain `http://` server without the fixture flag, a bad name, or a bad CA.
    pub fn new(settings: Settings) -> Result<Self, WitnessError> {
        let plain = settings.server.starts_with("http://");
        if !(settings.server.starts_with("https://") || (plain && settings.plaintext_fixture)) {
            return Err(WitnessError::Refused(
                "the API server must be reached over https".into(),
            ));
        }
        let dns = |s: &str| {
            !s.is_empty()
                && s.len() <= 253
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
        };
        if !dns(&settings.namespace) || !dns(&settings.name) {
            return Err(WitnessError::Refused(
                "the Lease's namespace and name must be DNS names".into(),
            ));
        }
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .timeout(settings.call)
            .redirect(reqwest::redirect::Policy::none());
        if let Some(ca) = &settings.ca_pem {
            let certificates = reqwest::Certificate::from_pem_bundle(ca)
                .map_err(|e| WitnessError::Refused(format!("the API server's CA: {e}")))?;
            builder = builder.tls_certs_only(certificates);
        }
        let client = builder
            .build()
            .map_err(|e| WitnessError::Refused(e.to_string()))?;
        Ok(Self {
            settings,
            client,
            observed: Mutex::new(None),
        })
    }

    fn url(&self, named: bool) -> String {
        let base = format!(
            "{}/apis/coordination.k8s.io/v1/namespaces/{}/leases",
            self.settings.server.trim_end_matches('/'),
            self.settings.namespace
        );
        if named {
            format!("{base}/{}", self.settings.name)
        } else {
            base
        }
    }

    /// One call: the status and the answer's bytes, bounded.
    async fn call(
        &self,
        method: reqwest::Method,
        url: String,
        body: Option<Vec<u8>>,
    ) -> Result<(u16, Vec<u8>), WitnessError> {
        let mut request = self
            .client
            .request(method, url)
            .bearer_auth(&self.settings.token)
            .header("accept", "application/json");
        if let Some(body) = body {
            request = request
                .header("content-type", "application/json")
                .body(body);
        }
        let response = request
            .send()
            .await
            .map_err(|e| WitnessError::Unreachable(e.without_url().to_string()))?;
        let status = response.status().as_u16();
        if response
            .content_length()
            .is_some_and(|n| n > self.settings.answer_bytes as u64)
        {
            return Err(WitnessError::Contract("the answer is too large".into()));
        }
        let mut response = response;
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| WitnessError::Unreachable(e.without_url().to_string()))?
        {
            if bytes.len() + chunk.len() > self.settings.answer_bytes {
                return Err(WitnessError::Contract("the answer is too large".into()));
            }
            bytes.extend_from_slice(&chunk);
        }
        if status == 401 || status == 403 {
            return Err(WitnessError::Refused(format!(
                "the API server said {status}"
            )));
        }
        Ok((status, bytes))
    }

    async fn read(&self) -> Result<Option<Object>, WitnessError> {
        let (status, bytes) = self
            .call(reqwest::Method::GET, self.url(true), None)
            .await?;
        match status {
            404 => Ok(None),
            200 => {
                let object: Object = serde_json::from_slice(&bytes)
                    .map_err(|_| WitnessError::Contract("a Lease that is not one".into()))?;
                if object
                    .metadata
                    .resource_version
                    .as_deref()
                    .is_none_or(str::is_empty)
                {
                    return Err(WitnessError::Contract(
                        "a Lease without a resourceVersion".into(),
                    ));
                }
                if object.spec.lease_transitions.is_some_and(|t| t < 0) {
                    return Err(WitnessError::Contract("a negative leaseTransitions".into()));
                }
                Ok(Some(object))
            }
            other => Err(WitnessError::Unreachable(format!(
                "the API server said {other}"
            ))),
        }
    }

    /// Write `object` over the version read; `None` when another wrote first (409).
    async fn swap(&self, object: &Object, create: bool) -> Result<Option<Object>, WitnessError> {
        let body = serde_json::to_vec(object).map_err(|e| WitnessError::Contract(e.to_string()))?;
        let (method, url) = if create {
            (reqwest::Method::POST, self.url(false))
        } else {
            (reqwest::Method::PUT, self.url(true))
        };
        let (status, bytes) = self.call(method, url, Some(body)).await?;
        match status {
            200 | 201 => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|_| WitnessError::Contract("a Lease that is not one".into())),
            409 => Ok(None),
            other => Err(WitnessError::Unreachable(format!(
                "the API server said {other}"
            ))),
        }
    }

    fn lease_of(object: &Object) -> Lease {
        Lease {
            holder: object.spec.holder_identity.clone().unwrap_or_default(),
            generation: u64::try_from(object.spec.lease_transitions.unwrap_or(0)).unwrap_or(0),
        }
    }

    /// How long this client has seen `object` unchanged.
    fn unchanged_for(&self, object: &Object) -> Duration {
        let version = object.metadata.resource_version.clone().unwrap_or_default();
        let Ok(mut observed) = self.observed.lock() else {
            return Duration::ZERO;
        };
        match &*observed {
            Some((seen, since)) if *seen == version => since.elapsed(),
            _ => {
                *observed = Some((version, Instant::now()));
                Duration::ZERO
            }
        }
    }

    fn written(&self, mine: &Object, holder: &str) -> Result<Answer, WitnessError> {
        let lease = Self::lease_of(mine);
        if lease.holder != holder {
            return Err(WitnessError::Contract(
                "the written Lease names another holder".into(),
            ));
        }
        if let (Ok(mut observed), Some(version)) =
            (self.observed.lock(), mine.metadata.resource_version.clone())
        {
            *observed = Some((version, Instant::now()));
        }
        Ok(Answer::Granted(lease))
    }

    fn seconds(ttl: Duration) -> i64 {
        i64::try_from(ttl.as_millis().div_ceil(1000)).unwrap_or(i64::MAX)
    }

    async fn acquire_now(
        &self,
        holder: &str,
        ttl: Duration,
        floor: u64,
    ) -> Result<Answer, WitnessError> {
        let Some(current) = self.read().await? else {
            let object = Object {
                api_version: "coordination.k8s.io/v1".into(),
                kind: "Lease".into(),
                metadata: Metadata {
                    name: self.settings.name.clone(),
                    namespace: self.settings.namespace.clone(),
                    resource_version: None,
                },
                spec: Spec {
                    holder_identity: Some(holder.to_owned()),
                    lease_duration_seconds: Some(Self::seconds(ttl)),
                    lease_transitions: Some(
                        i64::try_from(floor.saturating_add(1)).unwrap_or(i64::MAX),
                    ),
                    renew_time: Some(micro_time()),
                },
            };
            return match self.swap(&object, true).await? {
                Some(mine) => self.written(&mine, holder),
                None => Ok(Answer::Held(Lease {
                    holder: String::new(),
                    generation: 0,
                })),
            };
        };
        let lease = Self::lease_of(&current);
        // Its own tenure, given up (not above `floor`): a new one, below.
        let given_up = lease.holder == holder && lease.generation <= floor;
        if lease.holder == holder && !given_up {
            return self.renew_now(holder, lease.generation, ttl).await;
        }
        let length = Duration::from_secs(
            u64::try_from(current.spec.lease_duration_seconds.unwrap_or(0)).unwrap_or(0),
        )
        .max(ttl);
        let free = given_up
            || lease.holder.is_empty()
            || self.unchanged_for(&current) >= length.saturating_add(self.settings.drift);
        if !free {
            return Ok(Answer::Held(lease));
        }
        let mut next = current.clone();
        next.spec.holder_identity = Some(holder.to_owned());
        next.spec.lease_duration_seconds = Some(Self::seconds(ttl));
        next.spec.renew_time = Some(micro_time());
        next.spec.lease_transitions =
            Some(i64::try_from(lease.generation.max(floor).saturating_add(1)).unwrap_or(i64::MAX));
        match self.swap(&next, false).await? {
            Some(mine) => self.written(&mine, holder),
            None => Ok(Answer::Held(lease)),
        }
    }

    async fn renew_now(
        &self,
        holder: &str,
        generation: u64,
        ttl: Duration,
    ) -> Result<Answer, WitnessError> {
        let Some(current) = self.read().await? else {
            return Ok(Answer::Held(Lease {
                holder: String::new(),
                generation: 0,
            }));
        };
        let lease = Self::lease_of(&current);
        if lease.holder != holder || lease.generation != generation {
            return Ok(Answer::Held(lease));
        }
        let mut next = current;
        next.spec.lease_duration_seconds = Some(Self::seconds(ttl));
        next.spec.renew_time = Some(micro_time());
        match self.swap(&next, false).await? {
            Some(mine) => self.written(&mine, holder),
            None => {
                let now = self
                    .read()
                    .await?
                    .map(|o| Self::lease_of(&o))
                    .unwrap_or(lease);
                Ok(Answer::Held(now))
            }
        }
    }
}

impl Witness for K8sLease {
    fn place(&self) -> String {
        self.settings.server.clone()
    }
    fn read(&self) -> Pending<'_, Option<Lease>> {
        Box::pin(async move { Ok(self.read().await?.as_ref().map(Self::lease_of)) })
    }
    fn acquire<'a>(&'a self, holder: &'a str, ttl: Duration, floor: u64) -> Pending<'a, Answer> {
        Box::pin(self.acquire_now(holder, ttl, floor))
    }
    fn renew<'a>(&'a self, holder: &'a str, generation: u64, ttl: Duration) -> Pending<'a, Answer> {
        Box::pin(self.renew_now(holder, generation, ttl))
    }
}
