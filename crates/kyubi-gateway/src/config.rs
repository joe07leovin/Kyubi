use anyhow::{Result, ensure};
use kyubi_core::command::{CommandLimits, CommandPolicy};
use kyubi_core::{
    ActorId, ChannelAddress, DeviceId, EdgeId, Hash32, PayloadEncoding, SourceChannel,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    #[serde(
        default,
        skip_serializing_if = "kyubi_command_mqtt::TopicLayout::is_default"
    )]
    pub topics: kyubi_command_mqtt::TopicLayout,
    pub edge: String,
    pub write_dir: PathBuf,
    pub raw_dir: PathBuf,
    pub pki_dir: PathBuf,
    pub kill_switch: PathBuf,
    pub acknowledge_insecure_simulator: bool,
    pub broker_host: String,
    pub broker_port: u16,
    pub gateway_user: String,
    #[serde(deserialize_with = "kyubi_core::credentials::deserialize_reference")]
    pub username: String,
    #[serde(deserialize_with = "kyubi_core::credentials::deserialize_reference")]
    pub password: String,
    pub requesters: Vec<String>,
    pub approvers: Vec<String>,
    pub points: Vec<Point>,
    #[serde(skip)]
    pub resolved_operating: Option<ResolvedOperating>,
}
/// Internal result of verified workspace capture; raw command TOML cannot set it.
#[derive(Serialize, Clone)]
pub(crate) struct ResolvedOperating {
    pub settings: kyubi_opcua_common::write_settings::WriteSettings,
    pub bundle: String,
    pub revision: String,
}
#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Point {
    pub alias: String,
    pub device: String,
    pub endpoint: String,
    pub address: String,
    pub minimum: i16,
    pub maximum: i16,
    pub max_step: u16,
    pub ttl_ms: u32,
    pub observation_age_ms: u32,
    pub write_timeout_ms: u32,
    pub confirmation_timeout_ms: u32,
}
impl Point {
    pub fn target(&self) -> Result<SourceChannel> {
        Ok(SourceChannel {
            device: DeviceId::new(&self.device)?,
            adapter: "opcua".into(),
            address: ChannelAddress::new(&self.address)?,
            encoding: PayloadEncoding::I16Be,
        })
    }
    pub fn policy(&self, config: &Config, digest: Hash32) -> Result<CommandPolicy> {
        Ok(CommandPolicy::new(
            self.target()?,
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
}
pub(crate) fn topic_name(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
impl Config {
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
    pub fn load(
        path: &std::path::Path,
        policy: &kyubi_core::configuration::ConfigurationPolicy,
    ) -> Result<Self> {
        let bytes =
            kyubi_config::input::read_bounded(path, policy.runtime.runtime_input_max_bytes)?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| anyhow::anyhow!("Gateway configuration must be UTF-8"))?;
        let mut c: Self = kyubi_config::input::parse_toml(text)?;
        c.topics.validate().map_err(anyhow::Error::msg)?;
        EdgeId::new(&c.edge)?;
        ensure!(
            topic_name(&c.edge) && topic_name(&c.gateway_user),
            "invalid broker identity"
        );
        ensure!(
            c.acknowledge_insecure_simulator,
            "explicit simulator consent required"
        );
        ensure!(
            matches!(c.broker_host.as_str(), "127.0.0.1" | "localhost" | "::1")
                && c.broker_port != 0,
            "local demo broker required"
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
            [&c.write_dir, &c.raw_dir, &c.pki_dir, &c.kill_switch]
                .iter()
                .all(|p| p.is_absolute()),
            "absolute state paths required"
        );
        ensure!(
            c.write_dir != c.raw_dir,
            "write audit must have its own directory"
        );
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
                    && targets.insert(p.target()?.id()),
                "duplicate or invalid target"
            );
            ensure!(
                (1..=30_000).contains(&p.ttl_ms)
                    && (1..=30_000).contains(&p.write_timeout_ms)
                    && (1..=30_000).contains(&p.confirmation_timeout_ms)
                    && (1..=60_000).contains(&p.observation_age_ms),
                "invalid deadline"
            );
            p.policy(&c, c.digest()?)?;
            kyubi_opcua_write::OpcUaWriteDriver::demo(
                p.endpoint.clone(),
                p.target()?,
                c.pki_dir.join(&p.alias),
                true,
            )?;
        }
        Ok(c)
    }
    pub fn operating_settings(&self) -> kyubi_opcua_common::write_settings::WriteSettings {
        self.resolved_operating.as_ref().map_or_else(
            kyubi_opcua_common::write_settings::WriteSettings::legacy_019,
            |resolved| resolved.settings,
        )
    }
    pub fn select_workspace(
        &mut self,
        configuration: &std::path::Path,
        store: &std::path::Path,
        policy: &kyubi_core::configuration::ConfigurationPolicy,
    ) -> Result<()> {
        use kyubi_core::connection_setup::ConfigurationSettingsOwner as _;
        use kyubi_opcua_common::write_settings::{WriteSettings, WriteSettingsOwner};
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
            .map_err(|_| anyhow::anyhow!("Workspace configuration must be UTF-8"))?;
        let owner = WriteSettingsOwner;
        let identity = owner.declaration().map_err(anyhow::Error::msg)?.id;
        let document = match snapshot
            .component_settings
            .iter()
            .find(|draft| draft.adapter == identity)
        {
            Some(draft) => owner
                .restore_saved(text, draft)
                .map_err(anyhow::Error::msg)?,
            None => text.to_owned(),
        };
        let requested = owner.read(&document).map_err(anyhow::Error::msg)?;
        let settings = WriteSettings::from_draft(&requested).map_err(anyhow::Error::msg)?;
        for point in &self.points {
            kyubi_opcua_write::OpcUaWriteDriver::demo_with_settings(
                point.endpoint.clone(),
                point.target()?,
                self.pki_dir.join(&point.alias),
                true,
                settings,
            )?;
        }
        self.resolved_operating = Some(ResolvedOperating {
            settings,
            bundle: snapshot.bundle,
            revision: snapshot.revision,
        });
        Ok(())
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
            pki_dir: root.path().join("pki"),
            kill_switch: root.path().join("kill"),
            acknowledge_insecure_simulator: true,
            broker_host: "127.0.0.1".into(),
            broker_port: 1883,
            gateway_user: "gateway".into(),
            username: "env:TEST_USERNAME_REF".into(),
            password: "env:TEST_PASSWORD_REF".into(),
            requesters: vec!["requester".into()],
            approvers: vec!["approver".into()],
            points: vec![],
            resolved_operating: None,
            topics: Default::default(),
        };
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
        let settings = kyubi_opcua_common::write_settings::WriteSettings {
            disconnect_timeout_ms: 19,
            ..Default::default()
        };
        config.resolved_operating = Some(ResolvedOperating {
            settings,
            bundle: "0001".into(),
            revision: "reviewed-revision".into(),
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
            decoded["operating_policy"]["settings"]["disconnect_timeout_ms"],
            19
        );
        assert_eq!(decoded["operating_policy"]["revision"], "reviewed-revision");
        assert_eq!(serde_json::to_vec(&config).unwrap(), original);
        assert!(toml::from_str::<Config>("resolved_operating = 'cannot-inject'\n").is_err());
    }
}
