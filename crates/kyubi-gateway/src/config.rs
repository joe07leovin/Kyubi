//! Gateway configuration: approved write packages, approved targets and the
//! layout data. Nothing here names a protocol; packages declare their own.
use crate::layout::Layout;
use crate::package::{Approval, Writer};
use anyhow::{Result, anyhow, ensure};
use kyubi_core::adapter_write::Target;
use kyubi_core::command::{CommandLimits, CommandPolicy};
use kyubi_core::{
    ActorId, ChannelAddress, DeviceId, EdgeId, Hash32, PayloadEncoding, SourceChannel,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

/// Operator configuration; derived state is resolved by [`Config::load`].
#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Edge identity shared with the collector.
    pub edge: String,
    /// Write audit log directory.
    pub write_dir: PathBuf,
    /// Normal-source raw log directory, read for readback only.
    pub raw_dir: PathBuf,
    /// Per-target package data directories live below this one.
    pub data_dir: PathBuf,
    /// State directory holding installed packages.
    pub packages_dir: PathBuf,
    /// Kill-switch file; unreadable means stopped.
    pub kill_switch: PathBuf,
    /// Explicit consent to the local, unauthenticated simulator profile.
    pub acknowledge_insecure_simulator: bool,
    /// Intake host.
    pub broker_host: String,
    /// Intake port.
    pub broker_port: u16,
    /// Gateway's own intake principal.
    pub gateway_user: String,
    /// Intake user name reference.
    #[serde(deserialize_with = "kyubi_core::credentials::deserialize_reference")]
    pub username: String,
    /// Intake password reference.
    #[serde(deserialize_with = "kyubi_core::credentials::deserialize_reference")]
    pub password: String,
    /// Principals allowed to request.
    pub requesters: Vec<String>,
    /// Principals allowed to approve.
    pub approvers: Vec<String>,
    /// Installed packages a person approved for writing.
    pub writers: Vec<Approval>,
    /// Approved targets.
    pub points: Vec<Point>,
    /// Replacement layout file; the shipped layout applies when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<PathBuf>,
    /// The intake transport's own address layout, read by the composition root
    /// that owns the transport; opaque here and bound into the policy digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topics: Option<toml::Table>,
    #[serde(skip)]
    resolved: Option<Resolved>,
}
#[derive(Clone)]
struct Resolved {
    layout: Layout,
    writers: BTreeMap<String, Arc<Writer>>,
    operating: Option<Operating>,
}
/// Reviewed workspace operating data captured at startup.
#[derive(Serialize, Clone)]
pub struct Operating {
    /// Package-resolved operating data, by package.
    pub packages: BTreeMap<String, serde_json::Value>,
    /// Reviewed mapping bundle.
    pub bundle: String,
    /// Reviewed workspace revision.
    pub revision: String,
}
/// One approved target.
#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Point {
    /// Name used by requesters.
    pub alias: String,
    /// Approved write package that serves this target.
    pub package: String,
    /// Device shared with the normal source.
    pub device: String,
    /// Package-interpreted endpoint.
    pub endpoint: String,
    /// Package-interpreted address.
    pub address: String,
    /// Declared encoding name; the package's first declared encoding when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
    /// Smallest allowed value.
    pub minimum: i16,
    /// Largest allowed value.
    pub maximum: i16,
    /// Largest change from the current reading.
    pub max_step: u16,
    /// Longest request lifetime (ms).
    pub ttl_ms: u32,
    /// Oldest usable reading (ms).
    pub observation_age_ms: u32,
    /// Single attempt deadline (ms), within the package's declared range.
    pub write_timeout_ms: u32,
    /// Readback deadline after the attempt window (ms).
    pub confirmation_timeout_ms: u32,
}
impl Config {
    fn resolved(&self) -> Result<&Resolved> {
        self.resolved
            .as_ref()
            .ok_or_else(|| anyhow!("gateway configuration was not resolved"))
    }
    /// Effective layout.
    pub fn layout(&self) -> Result<&Layout> {
        Ok(&self.resolved()?.layout)
    }
    /// The approved writer serving a point.
    pub fn writer(&self, point: &Point) -> Result<Arc<Writer>> {
        self.resolved()?
            .writers
            .get(&point.package)
            .cloned()
            .ok_or_else(|| {
                anyhow!(
                    "target {} names a package not approved for writing",
                    point.alias
                )
            })
    }
    /// Package-resolved operating data for one writer, if any was reviewed.
    pub fn operating(&self, package: &str) -> Result<Option<String>> {
        Ok(self
            .resolved()?
            .operating
            .as_ref()
            .and_then(|o| o.packages.get(package))
            .map(ToString::to_string))
    }
    /// Captured workspace operating data.
    pub fn operating_policy(&self) -> Option<&Operating> {
        self.resolved.as_ref().and_then(|r| r.operating.as_ref())
    }
    /// Canonical channel written and read back, from the package declaration.
    pub fn target(&self, point: &Point) -> Result<SourceChannel> {
        let writer = self.writer(point)?;
        let declaration = &writer.declaration;
        let name = point
            .encoding
            .clone()
            .or_else(|| declaration.encodings.first().cloned())
            .ok_or_else(|| anyhow!("package declares no encoding"))?;
        ensure!(
            declaration.encodings.contains(&name),
            "target {} uses an encoding its package does not declare",
            point.alias
        );
        Ok(SourceChannel {
            device: DeviceId::new(&point.device)?,
            adapter: declaration.namespace.clone(),
            address: ChannelAddress::new(&point.address)?,
            encoding: PayloadEncoding::from_name(&name)
                .ok_or_else(|| anyhow!("unknown encoding"))?,
        })
    }
    /// Package-facing target.
    pub fn package_target(&self, point: &Point) -> Result<Target> {
        let channel = self.target(point)?;
        Ok(Target {
            device: point.device.clone(),
            endpoint: point.endpoint.clone(),
            address: point.address.clone(),
            encoding: channel.encoding.name().into(),
        })
    }
    /// Shared core policy for one point.
    pub fn policy(&self, point: &Point, digest: Hash32) -> Result<CommandPolicy> {
        Ok(CommandPolicy::new(
            self.target(point)?,
            CommandLimits {
                minimum: point.minimum,
                maximum: point.maximum,
                max_step: point.max_step,
                max_ttl_ms: point.ttl_ms,
                max_observation_age_ms: point.observation_age_ms,
            },
            digest,
            self.requesters
                .iter()
                .map(ActorId::new)
                .collect::<Result<Vec<_>, _>>()?,
            self.approvers
                .iter()
                .map(ActorId::new)
                .collect::<Result<Vec<_>, _>>()?,
        )?)
    }
    /// Identity segment syntax shared with transport access control.
    pub fn name(&self, s: &str) -> bool {
        let limit = self
            .resolved
            .as_ref()
            .map_or(0, |r| r.layout.limits.max_name_bytes);
        (1..=limit).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    }
    /// Resolve transient intake credentials.
    pub fn credentials(
        &self,
        provider: &dyn kyubi_core::credentials::CredentialProvider,
        limit: std::num::NonZeroUsize,
    ) -> Result<(
        kyubi_core::credentials::SecretValue,
        kyubi_core::credentials::SecretValue,
    )> {
        provider.validate(&self.username)?;
        provider.validate(&self.password)?;
        Ok((
            provider.resolve(&self.username, limit)?,
            provider.resolve(&self.password, limit)?,
        ))
    }
    /// Load, validate and resolve the approved writers. Packages declare and
    /// check their targets without device I/O; no log or state is created.
    pub async fn load(
        path: &std::path::Path,
        policy: &kyubi_core::configuration::ConfigurationPolicy,
    ) -> Result<Self> {
        let bytes =
            kyubi_config::input::read_bounded(path, policy.runtime.runtime_input_max_bytes)?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| anyhow!("Gateway configuration must be UTF-8"))?;
        let mut c: Self = kyubi_config::input::parse_toml(text)?;
        let layout = match &c.layout {
            Some(path) => {
                let bytes = kyubi_config::input::read_bounded(
                    path,
                    policy.runtime.runtime_input_max_bytes,
                )?;
                Layout::parse(
                    std::str::from_utf8(&bytes)
                        .map_err(|_| anyhow!("Gateway layout must be UTF-8"))?,
                )
                .map_err(anyhow::Error::msg)?
            }
            None => Layout::shipped().map_err(anyhow::Error::msg)?,
        };
        c.resolved = Some(Resolved {
            layout: layout.clone(),
            writers: BTreeMap::new(),
            operating: None,
        });
        let limits = &layout.limits;
        EdgeId::new(&c.edge)?;
        ensure!(
            c.name(&c.edge) && c.name(&c.gateway_user),
            "invalid broker identity"
        );
        ensure!(
            c.acknowledge_insecure_simulator,
            "explicit simulator consent required"
        );
        ensure!(
            limits.intake_hosts.contains(&c.broker_host) && c.broker_port != 0,
            "local demo broker required"
        );
        ensure!(
            (1..=limits.max_targets).contains(&c.points.len()),
            "expected 1..{} targets",
            limits.max_targets
        );
        ensure!(
            !c.requesters.is_empty()
                && !c.approvers.is_empty()
                && c.requesters.len() <= limits.max_requesters
                && c.approvers.len() <= limits.max_approvers,
            "invalid identity lists"
        );
        for ids in [&mut c.requesters, &mut c.approvers] {
            ids.sort();
            ids.dedup();
        }
        ensure!(
            c.requesters
                .iter()
                .chain(&c.approvers)
                .all(|s| c.name(s) && s != &c.gateway_user),
            "invalid actor"
        );
        ensure!(
            c.requesters.iter().all(|s| !c.approvers.contains(s)),
            "separate requester and approver roles required"
        );
        ensure!(
            [
                &c.write_dir,
                &c.raw_dir,
                &c.data_dir,
                &c.packages_dir,
                &c.kill_switch
            ]
            .iter()
            .all(|p| p.is_absolute()),
            "absolute state paths required"
        );
        ensure!(
            c.write_dir != c.raw_dir,
            "write audit must have its own directory"
        );
        let installed =
            kyubi_config::packages::DirectoryPackages::in_state(&c.packages_dir, policy.packages)
                .and_then(|packages| packages.artifacts())
                .map_err(anyhow::Error::msg)?;
        let admission = c.admission()?;
        let mut writers = BTreeMap::new();
        for approval in &c.writers {
            let writer = Writer::resolve(&installed, approval, layout.package_bounds(), &admission)
                .await
                .map_err(anyhow::Error::msg)?;
            ensure!(
                writers
                    .insert(approval.package.clone(), Arc::new(writer))
                    .is_none(),
                "a package is approved for writing twice"
            );
        }
        if let Some(resolved) = c.resolved.as_mut() {
            resolved.writers = writers;
        }
        c.check_points().await?;
        Ok(c)
    }
    async fn check_points(&self) -> Result<()> {
        let layout = self.layout()?;
        let limits = &layout.limits;
        let mut aliases = std::collections::HashSet::new();
        let mut targets = std::collections::HashSet::new();
        let mut origins = std::collections::HashMap::new();
        let admission = self.admission()?;
        let digest = self.digest()?;
        for p in &self.points {
            if let Some(endpoint) = origins.insert(&p.device, &p.endpoint) {
                ensure!(
                    endpoint == &p.endpoint,
                    "one source device cannot name different endpoints"
                );
            }
            let writer = self.writer(p)?;
            let declaration = &writer.declaration;
            ensure!(
                self.name(&p.alias)
                    && aliases.insert(p.alias.clone())
                    && targets.insert(self.target(p)?.id()),
                "duplicate or invalid target"
            );
            ensure!(
                (1..=limits.max_ttl_ms).contains(&p.ttl_ms)
                    && (declaration.deadline_min_ms..=declaration.deadline_max_ms)
                        .contains(&p.write_timeout_ms)
                    && (1..=limits.max_confirmation_ms).contains(&p.confirmation_timeout_ms)
                    && (1..=limits.max_observation_age_ms).contains(&p.observation_age_ms),
                "invalid deadline"
            );
            ensure!(
                declaration.accepts(i64::from(p.minimum))
                    && declaration.accepts(i64::from(p.maximum)),
                "target {} allows values outside its package's declared range",
                p.alias
            );
            self.policy(p, digest)?;
            writer
                .check(
                    &self.package_target(p)?,
                    self.operating(&p.package)?.as_deref(),
                    layout.package_bounds(),
                    &admission,
                )
                .await
                .map_err(|cause| anyhow!("target {} refused by its package: {cause}", p.alias))?;
        }
        Ok(())
    }
    /// One child slot per target plus one for checks.
    pub fn admission(&self) -> Result<kyubi_process::Admission> {
        let slots = std::num::NonZeroUsize::new(self.points.len().saturating_add(1))
            .ok_or_else(|| anyhow!("invalid capacity"))?;
        Ok(kyubi_process::Admission::new(slots)?)
    }
    /// Capture reviewed workspace settings for every writer that declares an
    /// owner. Each package resolves its own document; the gateway binds it.
    pub async fn select_workspace(
        &mut self,
        configuration: &std::path::Path,
        store: &std::path::Path,
        policy: &kyubi_core::configuration::ConfigurationPolicy,
    ) -> Result<()> {
        let bytes = kyubi_config::input::read_bounded(
            configuration,
            policy.runtime.runtime_input_max_bytes,
        )?;
        let snapshot = kyubi_config::workspace_snapshot::read_verified(
            store,
            &bytes,
            &EdgeId::new(&self.edge)?,
            policy,
            || {
                kyubi_wal::mapping_audit::last_audit(
                    &store.with_file_name("mapping-history"),
                    policy.storage,
                )
                .map(|value| {
                    value.map(
                        |(log, change)| kyubi_config::workspace_snapshot::MappingAudit {
                            log,
                            change,
                        },
                    )
                })
            },
        )?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| anyhow!("Workspace configuration must be UTF-8"))?;
        let bounds = self.layout()?.package_bounds();
        let admission = self.admission()?;
        let mut packages = BTreeMap::new();
        for (id, writer) in &self.resolved()?.writers {
            let Some(owner) = &writer.declaration.settings_owner else {
                continue;
            };
            let saved = snapshot
                .component_settings
                .iter()
                .find(|draft| &draft.adapter == owner)
                .cloned();
            let operating = writer
                .resolve_settings(text.to_owned(), saved, bounds, &admission)
                .await
                .map_err(|cause| anyhow!("package {id} refused its reviewed settings: {cause}"))?;
            packages.insert(id.clone(), serde_json::from_str(&operating)?);
        }
        if let Some(resolved) = self.resolved.as_mut() {
            resolved.operating = Some(Operating {
                packages,
                bundle: snapshot.bundle,
                revision: snapshot.revision,
            });
        }
        self.check_points().await
    }
    fn policy_bytes(&self) -> Result<Vec<u8>> {
        #[derive(Serialize)]
        struct Bound<'a> {
            configuration: &'a Config,
            layout: &'a Layout,
            writers: Vec<&'a Writer>,
            #[serde(skip_serializing_if = "Option::is_none")]
            operating_policy: Option<&'a Operating>,
        }
        let resolved = self.resolved()?;
        Ok(serde_json::to_vec(&Bound {
            configuration: self,
            layout: &resolved.layout,
            writers: resolved.writers.values().map(AsRef::as_ref).collect(),
            operating_policy: resolved.operating.as_ref(),
        })?)
    }
    /// Digest of the configured authority, its layout and the declarations.
    pub fn digest(&self) -> Result<Hash32> {
        // Paths and credential environment references are part of the configured authority.
        Ok(Hash32::from_bytes(
            Sha256::digest(self.policy_bytes()?).into(),
        ))
    }
    /// Read-only description: no write log, data directory or device is opened.
    pub fn describe(&self) -> Result<serde_json::Value> {
        let resolved = self.resolved()?;
        let mut description = serde_json::json!({
            "policyDigest": self.digest()?.to_string(),
            "targets": self.points.iter().map(|p| &p.alias).collect::<Vec<_>>(),
            "writers": resolved.writers.values().map(|w| serde_json::to_value(w.as_ref())).collect::<Result<Vec<_>, _>>()?,
        });
        if let Some(operating) = &resolved.operating {
            description["operatingPolicy"] = serde_json::to_value(operating)?;
        }
        Ok(description)
    }
    /// Archive the exact bound policy beside the write log.
    pub fn persist(&self) -> Result<()> {
        use std::io::Write;
        let directory = self.write_dir.with_extension("policies");
        std::fs::create_dir_all(&directory)?;
        if let Some(parent) = directory.parent() {
            kyubi_fs::sync_dir(parent)?;
        }
        let path = directory.join(format!("{}.json", self.digest()?));
        let bytes = self.policy_bytes()?;
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                file.write_all(&bytes)?;
                file.sync_all()?;
                kyubi_fs::sync_dir(&directory)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                ensure!(std::fs::read(path)? == bytes, "policy archive mismatch")
            }
            Err(e) => return Err(e.into()),
        }
        Ok(())
    }
    /// Kill-switch state; anything unreadable or unknown is `None` (stopped).
    pub fn kill(&self) -> Option<bool> {
        let words = &self.resolved.as_ref()?.layout.words;
        let text = std::fs::read_to_string(&self.kill_switch).ok()?;
        let state = text.trim();
        if state == words.kill_off {
            Some(false)
        } else if state == words.kill_on {
            Some(true)
        } else {
            None
        }
    }
}

#[cfg(test)]
impl Config {
    /// Resolved configuration without launching a package, for unit tests.
    pub(crate) fn fixture(root: &std::path::Path, endpoint: &str, namespace: &str) -> Self {
        #![allow(clippy::unwrap_used)]
        let document = serde_json::json!({
            "edge": "test-edge", "write_dir": root.join("write"), "raw_dir": root.join("raw"),
            "data_dir": root.join("data"), "packages_dir": root.join("packages"),
            "kill_switch": root.join("kill"), "acknowledge_insecure_simulator": true,
            "broker_host": "127.0.0.1", "broker_port": 1883, "gateway_user": "gateway",
            "username": "env:TEST_USERNAME", "password": "env:TEST_PASSWORD",
            "requesters": ["consumer-a"], "approvers": ["operator-b"],
            "writers": [{"package": "fixture-writer", "digest": "0".repeat(64)}],
            "points": [{"alias": "point", "package": "fixture-writer", "device": "fixture-device",
                "endpoint": endpoint, "address": "register-1", "minimum": -100, "maximum": 100,
                "max_step": 10, "ttl_ms": 1000, "observation_age_ms": 1000,
                "write_timeout_ms": 1000, "confirmation_timeout_ms": 1000}]
        });
        let mut config: Self = serde_json::from_value(document).unwrap();
        let declaration = kyubi_core::adapter_write::Declaration {
            namespace: namespace.into(),
            encodings: vec![PayloadEncoding::I16Be.name().into()],
            minimum: i16::MIN.into(),
            maximum: i16::MAX.into(),
            deadline_min_ms: 1,
            deadline_max_ms: 30_000,
            readback: kyubi_core::adapter_write::Readback::NormalSource,
            frame_bytes: std::num::NonZeroUsize::new(65_536).unwrap(),
            settings_owner: None,
        };
        config.resolved = Some(Resolved {
            layout: Layout::shipped().unwrap(),
            writers: BTreeMap::from([(
                "fixture-writer".into(),
                Arc::new(Writer::fixture("fixture-writer", declaration)),
            )]),
            operating: None,
        });
        config
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn credentials_stay_references_and_reviewed_operating_data_is_bound_and_archived() {
        let root = tempfile::tempdir().unwrap();
        let mut config = Config::fixture(root.path(), "127.0.0.1:1", "fixture-space");
        let mut fixture = config.clone();
        fixture.username = "test:username".into();
        fixture.password = "test:password".into();
        let (user, password) = fixture
            .credentials(
                &crate::credential_tests::provider(),
                std::num::NonZeroUsize::new(128).unwrap(),
            )
            .unwrap();
        assert_eq!(user.expose(), crate::credential_tests::CANARY);
        assert_eq!(password.expose(), crate::credential_tests::CANARY);
        assert!(
            !String::from_utf8(fixture.policy_bytes().unwrap())
                .unwrap()
                .contains(crate::credential_tests::CANARY)
        );
        let error = fixture
            .credentials(
                &kyubi_security::credentials::Resolver::environment(),
                std::num::NonZeroUsize::new(128).unwrap(),
            )
            .unwrap_err()
            .to_string();
        assert!(error.contains("test:username"));
        assert!(!error.contains(crate::credential_tests::CANARY));
        let mut inline = serde_json::to_value(&fixture).unwrap();
        inline["password"] = serde_json::json!("private-plaintext-value");
        assert!(serde_json::from_value::<Config>(inline).is_err());
        // The digest binds layout, declarations and reviewed operating data.
        let old = config.digest().unwrap();
        let mut renamed = config.clone();
        if let Some(resolved) = renamed.resolved.as_mut() {
            resolved.layout.words.kill_on = "stop".into();
        }
        assert_ne!(renamed.digest().unwrap(), old);
        if let Some(resolved) = config.resolved.as_mut() {
            resolved.operating = Some(Operating {
                packages: BTreeMap::from([(
                    "fixture-writer".into(),
                    serde_json::json!({"disconnect_timeout_ms": 19}),
                )]),
                bundle: "0001".into(),
                revision: "reviewed-revision".into(),
            });
        }
        let bound = config.digest().unwrap();
        assert_ne!(old, bound);
        config.persist().unwrap();
        config.persist().unwrap();
        let stored = std::fs::read(
            config
                .write_dir
                .with_extension("policies")
                .join(format!("{bound}.json")),
        )
        .unwrap();
        assert_eq!(Hash32::from_bytes(Sha256::digest(&stored).into()), bound);
        let decoded: serde_json::Value = serde_json::from_slice(&stored).unwrap();
        assert_eq!(
            decoded["operating_policy"]["packages"]["fixture-writer"]["disconnect_timeout_ms"],
            19
        );
        assert_eq!(decoded["operating_policy"]["revision"], "reviewed-revision");
        assert!(toml::from_str::<Config>("resolved = 'cannot-inject'\n").is_err());
        // Kill-switch words come from the layout; anything else stops writes.
        std::fs::write(&config.kill_switch, "off\n").unwrap();
        assert_eq!(config.kill(), Some(false));
        std::fs::write(&config.kill_switch, "on\n").unwrap();
        assert_eq!(config.kill(), Some(true));
        std::fs::write(&config.kill_switch, "maybe\n").unwrap();
        assert_eq!(config.kill(), None);
        std::fs::write(&renamed.kill_switch, "stop\n").unwrap();
        assert_eq!(renamed.kill(), Some(true));
    }
}
