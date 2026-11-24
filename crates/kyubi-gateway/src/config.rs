use anyhow::{Result, anyhow, ensure};
use kyubi_adapter_contract::adapter::ResourceKind;
use kyubi_adapter_contract::adapter_write::Declaration;
use kyubi_adapter_contract::connection_setup::SetupDraft;
use kyubi_command_contract::command::{CommandLimits, CommandPolicy};
use kyubi_core::{
    ActorId, ChannelAddress, DeviceId, EdgeId, Hash32, PayloadEncoding, SourceChannel,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;
#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    pub edge: String,
    pub write_dir: PathBuf,
    pub raw_dir: PathBuf,
    /// State directory holding the installed packages (as `kyubi adapters install` put them).
    pub packages: PathBuf,
    /// Package-private state, one folder per target alias.
    pub driver_dir: PathBuf,
    pub kill_switch: PathBuf,
    pub acknowledge_insecure_simulator: bool,
    pub gateway_user: String,
    #[serde(deserialize_with = "kyubi_credentials::deserialize_reference")]
    pub username: String,
    #[serde(deserialize_with = "kyubi_credentials::deserialize_reference")]
    pub password: String,
    pub requesters: Vec<String>,
    pub approvers: Vec<String>,
    /// The installed write-driver package every device target is written through.
    pub driver: DriverPin,
    /// The installed business write package every business point (`datatype = "json"`) is
    /// written through; its settings document names the system's write profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub business_driver: Option<DriverPin>,
    /// Bounds of business writes; required with a business point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub business_limits: Option<BusinessLimits>,
    /// The installed command-intake package requests and results travel through.
    pub intake: IntakePin,
    pub points: Vec<Point>,
    /// Global dispatches per second, captured at startup; old files inherit shipped data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch_per_second: Option<std::num::NonZeroU32>,
    /// Warm standby: the file holding this box's fencing number (written by
    /// `kyubi standby take-over`), sent with every write; absent or missing file: 0, no takeover
    /// yet. A file that cannot be read stops the gateway: never a guess at the number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fence_file: Option<PathBuf>,
    #[serde(skip)]
    pub resolved_operating: Option<ResolvedOperating>,
    #[serde(skip)]
    pub launches: Option<Launches>,
}
/// Bounds of business writes (settings, rules.md 13).
#[derive(Deserialize, Serialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub(crate) struct BusinessLimits {
    /// Most bytes a request's fields (a JSON object) may have.
    pub parameters_bytes: std::num::NonZeroUsize,
    /// Longest id a business system may give a created record; a longer one is uncertain.
    pub external_id_bytes: std::num::NonZeroUsize,
    /// Most created ids held for read-back at once; one dropped ends as not reached.
    pub created_ids: std::num::NonZeroUsize,
}
/// An exact installed package: id, version and digest as review printed them.
#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct DriverPin {
    pub adapter: String,
    pub version: String,
    pub digest: String,
    /// The driver's own settings document (TOML), when no workspace is selected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<PathBuf>,
    /// Credential references (`env:NAME`) the gateway resolves and hands the package when it
    /// opens (a package runs with an empty environment).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credentials: Vec<String>,
}
#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct IntakePin {
    pub adapter: String,
    pub version: String,
    pub digest: String,
    /// The intake package's own settings, opaque to the gateway.
    #[serde(default)]
    pub settings: toml::Table,
}
/// Verified launches of the two pinned packages; never configuration input.
#[derive(Clone)]
pub(crate) struct Launches {
    pub driver: Launch,
    pub intake: Launch,
    pub business: Option<Launch>,
}
#[derive(Clone)]
pub(crate) struct Launch {
    pub owner: String,
    pub spec: kyubi_process::ProcessSpec,
    pub declaration: Declaration,
}
impl Launches {
    /// The adapter id of the channels the driver writes.
    pub fn adapter(&self) -> &str {
        self.driver
            .declaration
            .adapter
            .as_deref()
            .unwrap_or_default()
    }
}
/// Internal result of verified settings capture; raw command TOML cannot set it.
#[derive(Serialize, Clone)]
pub(crate) struct ResolvedOperating {
    /// Each target's canonical driver settings, as its package reported them.
    pub settings: BTreeMap<String, serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bundle: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}
/// The settings document a driver reads, and where it came from.
pub(crate) struct DriverDocument {
    pub text: Option<String>,
    pub saved: Option<SetupDraft>,
    pub bundle: Option<String>,
    pub revision: Option<String>,
}
/// A point the gateway may write: the shape is shared with the screens (kyubi-config); the
/// rules about it stay here.
pub(crate) use kyubi_config::gateway::WritePoint as Point;
/// The gateway's rules on a declared point.
pub(crate) trait PointRules {
    /// Whether the point creates business records rather than writing a device value.
    fn is_business(&self) -> bool;
    fn target(&self, adapter: &str) -> Result<SourceChannel>;
    /// The paired process value's channel, when the point names one.
    fn pv_target(&self, adapter: &str) -> Option<Result<SourceChannel>>;
    /// Whether `channel` is this point's set point or its process value.
    fn watches(&self, adapter: &str, channel: &kyubi_core::ChannelId) -> bool {
        self.target(adapter).is_ok_and(|t| t.id() == *channel)
            || self
                .pv_target(adapter)
                .is_some_and(|t| t.is_ok_and(|t| t.id() == *channel))
    }
    fn policy(&self, config: &Config, digest: Hash32) -> Result<CommandPolicy>;
    /// The open frame for this target's driver process.
    fn open(
        &self,
        config: &Config,
        document: &DriverDocument,
    ) -> kyubi_adapter_contract::adapter_write::DriverOpen;
}
impl PointRules for Point {
    fn is_business(&self) -> bool {
        PayloadEncoding::from_name(&self.datatype) == Some(PayloadEncoding::Json)
    }
    fn target(&self, adapter: &str) -> Result<SourceChannel> {
        Ok(SourceChannel {
            device: DeviceId::new(&self.device)?,
            adapter: adapter.into(),
            address: ChannelAddress::new(&self.address)?,
            encoding: datatype(&self.datatype)?,
        })
    }
    fn pv_target(&self, adapter: &str) -> Option<Result<SourceChannel>> {
        let pv = self.pv.as_deref()?;
        Some((|| {
            Ok(SourceChannel {
                device: DeviceId::new(&self.device)?,
                adapter: adapter.into(),
                address: ChannelAddress::new(pv)?,
                encoding: datatype(self.pv_datatype.as_deref().unwrap_or(&self.datatype))?,
            })
        })())
    }
    fn policy(&self, config: &Config, digest: Hash32) -> Result<CommandPolicy> {
        Ok(CommandPolicy::new(
            self.target(config.adapter_of(self))?,
            CommandLimits {
                minimum: self.minimum,
                maximum: self.maximum,
                max_step: self.max_step,
                max_ttl_ms: self.ttl_ms,
                max_observation_age_ms: self.observation_age_ms,
            },
            digest,
            config
                .requesters
                .iter()
                .map(ActorId::new)
                .collect::<Result<Vec<_>, _>>()?,
            config
                .approvers
                .iter()
                .map(ActorId::new)
                .collect::<Result<Vec<_>, _>>()?,
        )?)
    }
    fn open(
        &self,
        config: &Config,
        document: &DriverDocument,
    ) -> kyubi_adapter_contract::adapter_write::DriverOpen {
        kyubi_adapter_contract::adapter_write::DriverOpen {
            device: self.device.clone(),
            address: self.address.clone(),
            endpoint: self.endpoint.clone(),
            state: config.driver_dir.join(&self.alias).display().to_string(),
            acknowledge_insecure: config.acknowledge_insecure_simulator,
            document: document.text.clone(),
            saved: document.saved.clone(),
            encoding: PayloadEncoding::from_name(&self.datatype).map(|e| e.name().to_owned()),
            secrets: Default::default(),
        }
    }
}
/// A point's datatype: a payload encoding a command can write (a number or a boolean), or
/// `json` for a business point.
fn datatype(name: &str) -> Result<PayloadEncoding> {
    PayloadEncoding::from_name(name)
        .filter(|e| {
            kyubi_command_contract::command::value::writable(*e) || *e == PayloadEncoding::Json
        })
        .ok_or_else(|| anyhow!("datatype {name:?} is not a number, boolean or json encoding"))
}
pub(crate) fn topic_name(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
fn launch(
    config: &Config,
    pin: (&str, &str, &str),
    resource: ResourceKind,
    policy: &kyubi_adapter_contract::configuration::ConfigurationPolicy,
) -> Result<Launch> {
    let (adapter, version, digest) = pin;
    let resolved = kyubi_config::installed_sources::resolve_native(
        &config.packages,
        adapter,
        version,
        digest,
        policy.packages,
    )
    .map_err(anyhow::Error::msg)?;
    let manifest = &resolved.package.manifest;
    ensure!(
        manifest.resources == resource,
        "pinned package {adapter} is not a gateway {resource:?} package"
    );
    let declaration = manifest
        .command
        .clone()
        .ok_or_else(|| anyhow!("pinned package {adapter} declares no gateway contract"))?;
    Ok(Launch {
        owner: manifest.id.clone(),
        spec: kyubi_process::ProcessSpec {
            executable: resolved.executable,
            arguments: resolved.arguments,
            environment: resolved.data_environment,
        },
        declaration,
    })
}
impl Config {
    /// The adapter id of the channels the pinned driver writes.
    pub fn adapter(&self) -> &str {
        self.launches.as_ref().map_or("", Launches::adapter)
    }
    /// The adapter id of a point's channel: the business package's for a business point.
    pub fn adapter_of(&self, point: &Point) -> &str {
        if point.is_business() {
            self.launches
                .as_ref()
                .and_then(|l| l.business.as_ref())
                .and_then(|l| l.declaration.adapter.as_deref())
                .unwrap_or_default()
        } else {
            self.adapter()
        }
    }
    pub fn launches(&self) -> Result<&Launches> {
        self.launches
            .as_ref()
            .ok_or_else(|| anyhow!("gateway packages not resolved"))
    }
    pub fn credentials(
        &self,
        provider: &dyn kyubi_credentials::CredentialProvider,
        limit: std::num::NonZeroUsize,
    ) -> Result<(
        kyubi_credentials::SecretValue,
        kyubi_credentials::SecretValue,
    )> {
        provider.validate(&self.username)?;
        provider.validate(&self.password)?;
        Ok((
            provider.resolve(&self.username, limit)?,
            provider.resolve(&self.password, limit)?,
        ))
    }
    pub fn load(
        path: &std::path::Path,
        policy: &kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> Result<Self> {
        let bytes =
            kyubi_config::input::read_bounded(path, policy.runtime.runtime_input_max_bytes)?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| anyhow::anyhow!("Gateway configuration must be UTF-8"))?;
        let mut c = Self::parse(text)?;
        EdgeId::new(&c.edge)?;
        ensure!(
            topic_name(&c.edge) && topic_name(&c.gateway_user),
            "invalid transport identity"
        );
        ensure!(
            c.acknowledge_insecure_simulator,
            "explicit simulator consent required"
        );
        ensure!((1..=64).contains(&c.points.len()), "expected 1..64 targets");
        ensure!(
            !c.requesters.is_empty()
                && !c.approvers.is_empty()
                && c.requesters.len() <= 32
                && c.approvers.len() <= 32,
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
                .all(|s| topic_name(s) && s != &c.gateway_user),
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
                &c.packages,
                &c.driver_dir,
                &c.kill_switch
            ]
            .iter()
            .all(|p| p.is_absolute())
                && c.driver.settings.as_ref().is_none_or(|p| p.is_absolute())
                && c.business_driver
                    .as_ref()
                    .is_none_or(|b| b.settings.as_ref().is_some_and(|p| p.is_absolute())),
            "absolute state paths required"
        );
        ensure!(
            c.write_dir != c.raw_dir,
            "write audit must have its own directory"
        );
        c.launches = Some(Launches {
            driver: launch(
                &c,
                (&c.driver.adapter, &c.driver.version, &c.driver.digest),
                ResourceKind::Write,
                policy,
            )?,
            intake: launch(
                &c,
                (&c.intake.adapter, &c.intake.version, &c.intake.digest),
                ResourceKind::Intake,
                policy,
            )?,
            business: c
                .business_driver
                .as_ref()
                .map(|b| {
                    launch(
                        &c,
                        (&b.adapter, &b.version, &b.digest),
                        ResourceKind::Write,
                        policy,
                    )
                })
                .transpose()?,
        });
        let mut aliases = std::collections::HashSet::new();
        let mut targets = std::collections::HashSet::new();
        let mut origins = std::collections::HashMap::new();
        for p in &c.points {
            if let Some(endpoint) = origins.insert(&p.device, &p.endpoint) {
                ensure!(
                    endpoint == &p.endpoint,
                    "one source device cannot name different endpoints"
                );
            }
            ensure!(
                topic_name(&p.alias)
                    && aliases.insert(p.alias.clone())
                    && targets.insert(p.target(c.adapter_of(p))?.id()),
                "duplicate or invalid target"
            );
            // A business point needs its package, and says where its records are read back.
            if p.is_business() {
                ensure!(
                    p.record.is_some()
                        && c.business_driver.is_some()
                        && c.business_limits.is_some()
                        && p.pv.is_none()
                        && p.settle_ms > 0,
                    "a business point (json) needs the business package, business_limits, its record binding and a settle time, and no process value"
                );
            } else {
                ensure!(
                    p.record.is_none(),
                    "only a business point reads back records"
                );
            }
            if let Some(pv) = p.pv_target(c.adapter_of(p)) {
                ensure!(
                    pv?.id() != p.target(c.adapter_of(p))?.id() && p.settle_ms > 0,
                    "a point's process value is another address, with a settle time"
                );
            }
            ensure!(
                (1..=30_000).contains(&p.ttl_ms)
                    && (1..=30_000).contains(&p.write_timeout_ms)
                    && (1..=30_000).contains(&p.confirmation_timeout_ms)
                    && (1..=60_000).contains(&p.observation_age_ms),
                "invalid deadline"
            );
            p.policy(&c, c.digest()?)?;
        }
        Ok(c)
    }
    /// The driver's own settings file, when one is named and no workspace is selected.
    pub fn driver_document(
        &self,
        policy: &kyubi_adapter_contract::configuration::ConfigurationPolicy,
    ) -> Result<DriverDocument> {
        let text = match &self.driver.settings {
            Some(path) => {
                let bytes = kyubi_config::input::read_bounded(
                    path,
                    policy.runtime.runtime_input_max_bytes,
                )?;
                Some(
                    String::from_utf8(bytes)
                        .map_err(|_| anyhow!("Driver settings must be UTF-8"))?,
                )
            }
            None => None,
        };
        Ok(DriverDocument {
            text,
            saved: None,
            bundle: None,
            revision: None,
        })
    }
    /// The verified workspace's configuration and the driver's retained draft.
    pub fn workspace_document(
        &self,
        configuration: &std::path::Path,
        store: &std::path::Path,
        policy: &kyubi_adapter_contract::configuration::ConfigurationPolicy,
        owners: &kyubi_core::KindOwners,
    ) -> Result<DriverDocument> {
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
                kyubi_wal::tail::last_record::<kyubi_context_contract::context_audit::MappingChange>(
                    &store.with_file_name("mapping-history"),
                    kyubi_core::LogKind::Mapping,
                    policy.storage,
                    owners,
                    |b| b.plaintext("the gateway process holds no site cipher"),
                )
                .map(|value| {
                    value.map(|(log, change)| kyubi_config::workspace_snapshot::MappingAudit {
                        log,
                        bundle: change.sealed_bundle().map(Into::into),
                    })
                })
            },
        )?;
        let text = String::from_utf8(bytes)
            .map_err(|_| anyhow::anyhow!("Workspace configuration must be UTF-8"))?;
        let owner = &self.launches()?.driver.owner;
        let saved = snapshot
            .component_settings
            .iter()
            .find(|draft| &draft.adapter == owner)
            .cloned();
        Ok(DriverDocument {
            text: Some(text),
            saved,
            bundle: Some(snapshot.bundle),
            revision: Some(snapshot.revision),
        })
    }
    /// Start one driver process per target with `document`; each refusal stops
    /// here with its reason. The canonical settings are bound into the digest
    /// whenever a document was given.
    pub async fn open_drivers(
        &mut self,
        document: &DriverDocument,
        provider: &dyn kyubi_credentials::CredentialProvider,
        limit: std::num::NonZeroUsize,
    ) -> Result<Vec<(String, kyubi_write_process::host::PackageDriver)>> {
        // The business package's credentials, resolved here and handed over at open only.
        let mut secrets = kyubi_adapter_contract::adapter_write::HostSecrets::default();
        for reference in self.business_driver.iter().flat_map(|b| &b.credentials) {
            provider.validate(reference)?;
            let value = provider.resolve(reference, limit)?;
            secrets
                .0
                .insert(reference.clone(), value.expose().to_owned());
        }
        let launch = self.launches()?.driver.clone();
        let fence = self.fence()?;
        let business = self.launches()?.business.clone();
        // A business point's settings are the business package's own document.
        let business_document = match self
            .business_driver
            .as_ref()
            .and_then(|b| b.settings.as_ref())
        {
            Some(path) => Some(DriverDocument {
                text: Some(
                    String::from_utf8(std::fs::read(path)?)
                        .map_err(|_| anyhow!("business driver settings must be UTF-8"))?,
                ),
                saved: None,
                bundle: None,
                revision: None,
            }),
            None => None,
        };
        let mut drivers = Vec::new();
        let mut settings = BTreeMap::new();
        for point in &self.points {
            let (launch, document) = match (point.is_business(), &business, &business_document) {
                (false, _, _) => (&launch, document),
                (true, Some(launch), Some(document)) => (launch, document),
                (true, ..) => return Err(anyhow!("target {}: no business package", point.alias)),
            };
            let (driver, canonical) = kyubi_write_process::host::PackageDriver::open(
                launch.spec.clone(),
                launch.declaration.clone(),
                {
                    let mut open = point.open(self, document);
                    if point.is_business() {
                        open.secrets = secrets.clone();
                    }
                    open
                },
            )
            .await
            .map_err(|error| anyhow!("target {}: {error}", point.alias))?;
            let mut driver = driver;
            driver.set_fence(fence);
            let value: serde_json::Value = serde_json::from_str(&canonical)
                .map_err(|_| anyhow!("target {}: driver settings are not JSON", point.alias))?;
            settings.insert(point.alias.clone(), value);
            drivers.push((point.alias.clone(), driver));
        }
        self.resolved_operating =
            (document.text.is_some() || business_document.is_some()).then(|| ResolvedOperating {
                settings,
                bundle: document.bundle.clone(),
                revision: document.revision.clone(),
            });
        Ok(drivers)
    }
    /// This box's fencing number: 0 without a fence file or before a takeover wrote it.
    pub fn fence(&self) -> Result<u64> {
        let Some(file) = &self.fence_file else {
            return Ok(0);
        };
        match std::fs::read_to_string(file) {
            Ok(text) => text
                .trim()
                .parse()
                .map_err(|_| anyhow!("fence file {} does not hold a number", file.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
            Err(error) => Err(anyhow!("fence file {}: {error}", file.display())),
        }
    }
    /// Capture missing operating policy from shipped data before resolving live resources.
    fn parse(text: &str) -> Result<Self> {
        let mut config: Self = kyubi_config::input::parse_toml(text)?;
        if config.dispatch_per_second.is_none() {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Operating {
                dispatch_per_second: std::num::NonZeroU32,
            }
            let shipped: Operating =
                toml::from_str(include_str!("../../../config/gateway-operating.toml"))?;
            config.dispatch_per_second = Some(shipped.dispatch_per_second);
        }
        Ok(config)
    }

    fn policy_bytes(&self) -> Result<Vec<u8>> {
        #[derive(Serialize)]
        struct Bound<'a> {
            configuration: &'a Config,
            operating_policy: &'a ResolvedOperating,
        }
        Ok(match &self.resolved_operating {
            Some(resolved) => serde_json::to_vec(&Bound {
                configuration: self,
                operating_policy: resolved,
            })?,
            None => serde_json::to_vec(self)?,
        })
    }
    pub fn digest(&self) -> Result<Hash32> {
        // Paths and credential environment references are part of the configured authority.
        Ok(Hash32::from_bytes(
            Sha256::digest(self.policy_bytes()?).into(),
        ))
    }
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
        // The policy in force now, for the screens: a request or approval left by a person
        // names the policy they saw.
        kyubi_fs::save(
            &directory.join(kyubi_config::gateway::CURRENT_POLICY),
            self.digest()?.to_string().as_bytes(),
        )?;
        kyubi_fs::sync_dir(&directory)?;
        Ok(())
    }
    pub fn kill(&self) -> Option<bool> {
        match std::fs::read_to_string(&self.kill_switch).ok()?.trim() {
            "off" => Some(false),
            "on" => Some(true),
            _ => None,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn legacy_policy_bytes_stay_exact_and_resolved_driver_policy_is_bound_and_archived() {
        let root = tempfile::tempdir().unwrap();
        let mut config = Config {
            edge: "archive-check".into(),
            write_dir: root.path().join("write"),
            raw_dir: root.path().join("raw"),
            packages: root.path().join("packages"),
            driver_dir: root.path().join("drivers"),
            kill_switch: root.path().join("kill"),
            acknowledge_insecure_simulator: true,
            gateway_user: "gateway".into(),
            username: "env:TEST_USERNAME_REF".into(),
            password: "env:TEST_PASSWORD_REF".into(),
            requesters: vec!["requester".into()],
            approvers: vec!["approver".into()],
            business_driver: None,
            business_limits: None,
            driver: DriverPin {
                credentials: Vec::new(),
                adapter: "driver".into(),
                version: "1".into(),
                digest: "d".into(),
                settings: None,
            },
            intake: IntakePin {
                adapter: "intake".into(),
                version: "1".into(),
                digest: "i".into(),
                settings: toml::Table::new(),
            },
            points: vec![],
            dispatch_per_second: None,
            fence_file: None,
            resolved_operating: None,
            launches: None,
        };
        let mut table: toml::Table = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
        let shipped: toml::Table =
            toml::from_str(include_str!("../../../config/gateway-operating.toml")).unwrap();
        let inherited = Config::parse(&toml::to_string(&table).unwrap()).unwrap();
        assert_eq!(
            i64::from(inherited.dispatch_per_second.unwrap().get()),
            shipped["dispatch_per_second"].as_integer().unwrap()
        );
        table.insert("dispatch_per_second".into(), toml::Value::Integer(2));
        let captured = Config::parse(&toml::to_string(&table).unwrap()).unwrap();
        table.insert("dispatch_per_second".into(), toml::Value::Integer(3));
        assert_eq!(captured.dispatch_per_second.unwrap().get(), 2);
        assert_eq!(
            Config::parse(&toml::to_string(&table).unwrap())
                .unwrap()
                .dispatch_per_second
                .unwrap()
                .get(),
            3
        );
        for invalid in [0, -1, i64::MAX] {
            table.insert("dispatch_per_second".into(), toml::Value::Integer(invalid));
            assert!(Config::parse(&toml::to_string(&table).unwrap()).is_err());
        }
        assert_eq!(config.fence().unwrap(), 0);
        let mut fenced = config.clone();
        fenced.fence_file = Some(root.path().join("fence"));
        assert_eq!(fenced.fence().unwrap(), 0, "no takeover yet");
        std::fs::write(root.path().join("fence"), "7\n").unwrap();
        assert_eq!(fenced.fence().unwrap(), 7);
        std::fs::write(root.path().join("fence"), "seven").unwrap();
        assert!(fenced.fence().is_err(), "never a guess at the number");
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
            !String::from_utf8(serde_json::to_vec(&fixture).unwrap())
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
        let original = serde_json::to_vec(&config).unwrap();
        assert_eq!(config.policy_bytes().unwrap(), original);
        let old = config.digest().unwrap();
        config.resolved_operating = Some(ResolvedOperating {
            settings: BTreeMap::from([(
                "point".to_owned(),
                serde_json::json!({"disconnect_timeout_ms": 19}),
            )]),
            bundle: Some("0001".into()),
            revision: Some("reviewed-revision".into()),
        });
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
            decoded["operating_policy"]["settings"]["point"]["disconnect_timeout_ms"],
            19
        );
        assert_eq!(decoded["operating_policy"]["revision"], "reviewed-revision");
        assert_eq!(serde_json::to_vec(&config).unwrap(), original);
        assert!(toml::from_str::<Config>("resolved_operating = 'cannot-inject'\n").is_err());
    }
}
