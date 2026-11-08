use anyhow::{Result, ensure};
use kyubi_core::command::{CommandLimits, CommandPolicy};
use kyubi_core::{
    ActorId, ChannelAddress, DeviceId, EdgeId, Hash32, PayloadEncoding, Protocol, SourceChannel,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    pub edge: String,
    pub write_dir: PathBuf,
    pub raw_dir: PathBuf,
    pub pki_dir: PathBuf,
    pub kill_switch: PathBuf,
    pub acknowledge_insecure_simulator: bool,
    pub broker_host: String,
    pub broker_port: u16,
    pub gateway_user: String,
    pub password_env: String,
    pub requesters: Vec<String>,
    pub approvers: Vec<String>,
    pub points: Vec<Point>,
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
            protocol: Protocol::OpcUa,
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
    pub fn load(
        path: &std::path::Path,
        policy: &kyubi_core::configuration::ConfigurationPolicy,
    ) -> Result<Self> {
        let bytes =
            kyubi_config::input::read_bounded(path, policy.runtime.runtime_input_max_bytes)?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| anyhow::anyhow!("Gateway configuration must be UTF-8"))?;
        let mut c: Self = kyubi_config::input::parse_toml(text)?;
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
    pub fn digest(&self) -> Result<Hash32> {
        // Paths and credential environment references are part of the configured authority.
        Ok(Hash32::from_bytes(
            Sha256::digest(serde_json::to_vec(self)?).into(),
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
        let bytes = serde_json::to_vec(self)?;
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
