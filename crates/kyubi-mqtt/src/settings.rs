//! Captured adapter-owned policy; no per-observation metadata/file reads.
use kyubi_adapter_contract::connection_setup::{
    ConfigurationSettingsOwner, SetupAdapter, SetupDeclaration, SetupDraft,
};
use serde::{Deserialize, Serialize};
use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};
/// Settings metadata for this native publishing implementation.
pub const SETTINGS_DECLARATION: &str = include_str!("settings.toml");
include!(concat!(env!("OUT_DIR"), "/mqtt_defaults.rs"));
/// Requested operating policy, captured and validated at a component boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MqttSettings {
    /// Sealed records read per compacted-view rebuild batch (records).
    #[serde(default = "legacy_view_rebuild_records")]
    pub view_rebuild_records: u64,
    /// Most sealed-data publishes awaiting acknowledgement (messages).
    pub window: u64,
    /// Admission ceiling, also bounded by transport in-flight and acknowledgement capacity (messages).
    pub max_window: u64,
    /// Wait for records or acknowledgements; no longer than acknowledgement timeout (ms).
    pub poll_ms: u64,
    /// No-progress timeout before replay from the persisted position (ms).
    pub ack_timeout_ms: u64,
    /// Operating admission floor for acknowledgement timeout (ms).
    pub min_ack_timeout_ms: u64,
    /// Operating admission ceiling for acknowledgement timeout (ms).
    pub max_ack_timeout_ms: u64,
    /// Consecutive failed attempts before trying the next configured broker (attempts).
    pub failover_after: u64,
    /// Per-phase publisher drain and offline-publication timeout (ms).
    pub shutdown_timeout_ms: u64,
    /// Operating admission ceiling for publisher shutdown phases (ms).
    pub max_shutdown_timeout_ms: u64,
    /// MQTT keepalive; zero explicitly disables protocol keepalive (s).
    pub keepalive_s: u64,
    /// Deadline for a broker CONNECT attempt (ms).
    pub connect_timeout_ms: u64,
    /// Delay between failed event-loop reconnect attempts (ms).
    pub reconnect_delay_ms: u64,
    /// Deadline for writing the clean DISCONNECT packet (ms).
    pub disconnect_flush_ms: u64,
    /// Bounded client-to-driver request handoff (entries).
    pub request_capacity: u64,
    /// Maximum wire packet IDs in flight; must accommodate the publisher window (messages).
    pub inflight_limit: u64,
    /// Maximum MQTT remaining-length payload accepted from a broker (bytes).
    pub incoming_packet_bytes: u64,
    /// Maximum MQTT outgoing packet payload (bytes).
    pub outgoing_packet_bytes: u64,
    /// Throttle between retransmitted pending requests (ms).
    pub pending_throttle_ms: u64,
    /// MQTT library connection/network operation deadline (s).
    pub network_timeout_s: u64,
    /// Zero preserves operating-system selection (bytes).
    pub tcp_send_buffer_bytes: u64,
    /// Zero preserves operating-system selection (bytes).
    pub tcp_recv_buffer_bytes: u64,
    /// Bound on queued, in-flight and acknowledged-but-unconsumed tokens; drain before publishing more (messages).
    pub ack_capacity: u64,
    /// Optional timing observations; never controls durable delivery (entries).
    pub measurement_capacity: u64,
    /// Ask the broker for a fresh session on CONNECT.
    pub clean_session: bool,
    /// Disable Nagle buffering on the network socket.
    pub tcp_nodelay: bool,
}
fn legacy_view_rebuild_records() -> u64 {
    LEGACY_VIEW_REBUILD_RECORDS
}
/// Existing file fields retained as a compatibility input, never a second authority.
#[derive(Default, Deserialize)]
pub struct LegacyMqttSettings {
    /// Previous publisher window override.
    pub window: Option<u64>,
    /// Previous no-progress deadline override.
    pub ack_timeout_ms: Option<u64>,
    /// Previous broker failover override.
    pub failover_after: Option<u64>,
    /// Previous shutdown phase deadline override.
    pub shutdown_timeout_ms: Option<u64>,
    /// Previous keepalive override.
    pub keepalive_s: Option<u64>,
}
impl Default for MqttSettings {
    fn default() -> Self {
        DEFAULT_SETTINGS
    }
}
fn schema() -> Result<&'static SetupAdapter, String> {
    static SCHEMA: OnceLock<Result<SetupAdapter, String>> = OnceLock::new();
    SCHEMA
        .get_or_init(|| {
            let declaration: SetupDeclaration = toml::from_str(SETTINGS_DECLARATION)
                .map_err(|_| "Invalid MQTT settings declaration")?;
            declaration.validate()?;
            Ok(declaration.adapter)
        })
        .as_ref()
        .map_err(Clone::clone)
}
impl MqttSettings {
    /// Requested scalar values for the common file/form schema.
    pub fn draft(self) -> Result<SetupDraft, String> {
        let table = toml::Value::try_from(self).map_err(|_| "Invalid MQTT settings")?;
        let values = table
            .as_table()
            .ok_or("Invalid MQTT settings table")?
            .iter()
            .map(|(key, value)| (key.clone(), value.to_string()))
            .collect();
        Ok(SetupDraft {
            adapter: schema()?.id.clone(),
            values,
        })
    }
    /// Parse the exact complete form, without defaulting missing stored values.
    pub fn from_draft(draft: &SetupDraft) -> Result<Self, String> {
        schema()?
            .validate_draft_details(draft)
            .map_err(|error| error.to_string())?;
        let table: toml::Table = schema()?
            .fields
            .iter()
            .map(|field| {
                let text = &draft.values[&field.id];
                let value = if matches!(
                    field.kind,
                    kyubi_adapter_contract::connection_setup::SetupValueKind::Boolean
                ) {
                    text.parse::<bool>()
                        .map(toml::Value::Boolean)
                        .map_err(|_| "Invalid MQTT boolean")
                } else {
                    text.parse::<i64>()
                        .map(toml::Value::Integer)
                        .map_err(|_| "Invalid MQTT whole number")
                }?;
                Ok((field.id.clone(), value))
            })
            .collect::<Result<_, String>>()?;
        let value: Self = toml::Value::Table(table)
            .try_into()
            .map_err(|_| "Invalid MQTT policy")?;
        value.validate()?;
        Ok(value)
    }
    /// Validate cross-field, target-platform and timer representability constraints.
    pub fn validate(self) -> Result<(), String> {
        schema()?
            .validate_draft_details(&self.draft()?)
            .map_err(|error| error.to_string())?;
        if self.window > self.max_window
            || self.window > self.inflight_limit
            || self.window > self.ack_capacity
        {
            return Err("Publishing window must fit its admission, in-flight and unconsumed acknowledgement budgets".into());
        }
        if self.min_ack_timeout_ms > self.max_ack_timeout_ms
            || !(self.min_ack_timeout_ms..=self.max_ack_timeout_ms).contains(&self.ack_timeout_ms)
        {
            return Err("Acknowledgement timeout must fit the configured admission range".into());
        }
        if self.poll_ms > self.ack_timeout_ms {
            return Err("Publisher poll interval must not exceed acknowledgement timeout".into());
        }
        if self.shutdown_timeout_ms > self.max_shutdown_timeout_ms {
            return Err("Shutdown timeout exceeds its configured admission".into());
        }
        for count in [
            self.window,
            self.view_rebuild_records,
            self.request_capacity,
            self.incoming_packet_bytes,
            self.outgoing_packet_bytes,
            self.ack_capacity,
            self.measurement_capacity,
        ] {
            usize::try_from(count)
                .map_err(|_| "MQTT resource budget exceeds this platform's capacity")?;
        }
        for duration in [
            Duration::from_millis(self.max_ack_timeout_ms),
            Duration::from_millis(self.max_shutdown_timeout_ms),
            Duration::from_millis(self.connect_timeout_ms),
            Duration::from_millis(self.reconnect_delay_ms),
            Duration::from_millis(self.disconnect_flush_ms),
            Duration::from_millis(self.pending_throttle_ms),
            Duration::from_secs(self.network_timeout_s),
        ] {
            if Instant::now().checked_add(duration).is_none() {
                return Err("MQTT deadline exceeds this platform's timer range".into());
            }
        }
        Ok(())
    }
    /// This publisher's bdSeq/rebirth profile uses a fresh broker session.
    pub fn validate_sparkplug_session(self) -> Result<(), String> {
        if self.clean_session {
            Ok(())
        } else {
            Err("The current Sparkplug publisher requires clean_session=true; use a clean session or disable the Sparkplug face".into())
        }
    }
    /// Resolve historical fields without changing their effective defaults.
    pub fn resolve(tuning: Option<Self>, legacy: LegacyMqttSettings) -> Result<Self, String> {
        let any_legacy = legacy.window.is_some()
            || legacy.ack_timeout_ms.is_some()
            || legacy.failover_after.is_some()
            || legacy.shutdown_timeout_ms.is_some()
            || legacy.keepalive_s.is_some();
        if tuning.is_some() && any_legacy {
            return Err("Use either legacy publishing tuning fields or kokonoe.tuning, not both; review a single requested policy".into());
        }
        let policy = if let Some(policy) = tuning {
            policy
        } else {
            let mut policy = Self::default();
            if let Some(value) = legacy.window {
                policy.window = value;
            }
            if let Some(value) = legacy.ack_timeout_ms {
                policy.ack_timeout_ms = value;
            }
            if let Some(value) = legacy.failover_after {
                policy.failover_after = value;
            }
            if let Some(value) = legacy.shutdown_timeout_ms {
                policy.shutdown_timeout_ms = value;
            }
            if let Some(value) = legacy.keepalive_s {
                policy.keepalive_s = value;
            }
            policy.poll_ms = policy.poll_ms.min(policy.ack_timeout_ms);
            policy
        };
        policy.validate()?;
        Ok(policy)
    }
    /// Legacy file scalars or the declared tuning table; conflicting authorities fail.
    pub fn from_document(document: &toml::Value) -> Result<Self, String> {
        let Some(kokonoe) = document.get("kokonoe") else {
            return Ok(Self::default());
        };
        let table = kokonoe
            .as_table()
            .ok_or("Invalid publishing settings table")?;
        let legacy = [
            "window",
            "ack_timeout_ms",
            "failover_after",
            "shutdown_timeout_ms",
            "keepalive_s",
        ];
        let values: toml::Table = legacy
            .into_iter()
            .filter_map(|key| table.get(key).map(|value| (key.to_owned(), value.clone())))
            .collect();
        let legacy = toml::Value::Table(values)
            .try_into()
            .map_err(|_| "Invalid legacy MQTT tuning")?;
        let tuning = table
            .get("tuning")
            .map(|value| {
                value
                    .clone()
                    .try_into()
                    .map_err(|_| "Invalid MQTT tuning fields")
            })
            .transpose()?;
        let policy = Self::resolve(tuning, legacy)?;
        if table.get("enabled").and_then(toml::Value::as_bool) == Some(true)
            && table.get("sparkplug").and_then(toml::Value::as_bool) != Some(false)
        {
            policy.validate_sparkplug_session()?;
        }
        Ok(policy)
    }
}
/// Owner of the existing publisher's scalar policy, not a new adapter runtime.
pub struct MqttSettingsOwner;
impl ConfigurationSettingsOwner for MqttSettingsOwner {
    fn activation(&self) -> kyubi_adapter_contract::connection_setup::SettingsActivation {
        kyubi_adapter_contract::connection_setup::SettingsActivation::ReviewedWorkerReplacement
    }
    fn declaration(
        &self,
    ) -> Result<SetupAdapter, kyubi_adapter_contract::connection_setup::SetupError> {
        schema().cloned().map_err(Into::into)
    }
    fn read(
        &self,
        configuration: &str,
    ) -> Result<SetupDraft, kyubi_adapter_contract::connection_setup::SetupError> {
        let document: toml::Value = toml::from_str(configuration).map_err(|source| {
            kyubi_adapter_contract::connection_setup::SetupError::Failed {
                message: "Invalid captured configuration".into(),
                source: Box::new(source),
            }
        })?;
        let value = MqttSettings::from_document(&document)?;
        value.validate()?;
        value.draft().map_err(Into::into)
    }
    fn restore_saved(
        &self,
        configuration: &str,
        retained: &SetupDraft,
    ) -> Result<String, kyubi_adapter_contract::connection_setup::SetupError> {
        let mut migrated = retained.clone();
        migrated
            .values
            .entry("view_rebuild_records".into())
            .or_insert_with(|| LEGACY_VIEW_REBUILD_RECORDS.to_string());
        // Strict overlay still rejects every other missing/unknown/invalid field.
        self.overlay(configuration, &migrated)
    }
    fn overlay(
        &self,
        configuration: &str,
        requested: &SetupDraft,
    ) -> Result<String, kyubi_adapter_contract::connection_setup::SetupError> {
        let policy = MqttSettings::from_draft(requested)?;
        let mut document: toml::Value = toml::from_str(configuration).map_err(|source| {
            kyubi_adapter_contract::connection_setup::SetupError::Failed {
                message: "Invalid captured configuration".into(),
                source: Box::new(source),
            }
        })?;
        let root = document
            .as_table_mut()
            .ok_or("Invalid captured configuration root")?;
        let section = root
            .entry("kokonoe")
            .or_insert_with(|| toml::Value::Table(Default::default()));
        let section = section
            .as_table_mut()
            .ok_or("Invalid publishing settings table")?;
        for key in [
            "window",
            "ack_timeout_ms",
            "failover_after",
            "shutdown_timeout_ms",
            "keepalive_s",
        ] {
            section.remove(key);
        }
        section.insert(
            "tuning".into(),
            toml::Value::try_from(policy).map_err(|source| {
                kyubi_adapter_contract::connection_setup::SetupError::Failed {
                    message: "Invalid MQTT policy".into(),
                    source: Box::new(source),
                }
            })?,
        );
        toml::to_string(&document).map_err(|source| {
            kyubi_adapter_contract::connection_setup::SetupError::Failed {
                message: "Cannot overlay requested MQTT settings".into(),
                source: Box::new(source),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn declaration_and_snapshot_share_defaults_and_reject_cross_field_overcommit() {
        let owner = MqttSettingsOwner;
        let schema = owner.declaration().unwrap();
        assert_eq!(
            schema.initial_draft().unwrap(),
            DEFAULT_SETTINGS.draft().unwrap()
        );
        let mut draft = schema.initial_draft().unwrap();
        draft.values.insert("ack_capacity".into(), "1".into());
        assert!(
            MqttSettings::from_draft(&draft)
                .unwrap_err()
                .contains("budgets")
        );
        draft.values.insert("window".into(), "1".into());
        let policy = MqttSettings::from_draft(&draft).unwrap();
        assert_eq!(policy.ack_capacity, 1);
        assert_eq!(policy.window, 1);
    }
    #[test]
    fn persistent_json_sessions_cannot_silently_change_the_existing_sparkplug_profile() {
        let owner = MqttSettingsOwner;
        assert!(
            owner
                .read("[kokonoe]\nenabled=true\n[kokonoe.tuning]\nclean_session=false\n")
                .is_err()
        );
        let draft = owner
            .read(
                "[kokonoe]\nenabled=true\nsparkplug=false\n[kokonoe.tuning]\nclean_session=false\n",
            )
            .unwrap();
        assert_eq!(draft.values["clean_session"], "false");
    }

    #[test]
    fn historical_tuning_retains_custom_values_and_new_batch_has_strict_form_validation() {
        let owner = MqttSettingsOwner;
        let mut saved = toml::Value::try_from(MqttSettings {
            window: 7,
            poll_ms: 13,
            ..Default::default()
        })
        .unwrap();
        saved.as_table_mut().unwrap().remove("view_rebuild_records");
        let original = format!("[kokonoe.tuning]\n{}", toml::to_string(&saved).unwrap());
        let mut draft = owner.read(&original).unwrap();
        assert_eq!(draft.values["view_rebuild_records"], "1024");
        assert_eq!(draft.values["window"], "7");
        assert_eq!(draft.values["poll_ms"], "13");
        draft
            .values
            .insert("view_rebuild_records".into(), "2".into());
        let reviewed = owner.overlay(&original, &draft).unwrap();
        assert_eq!(owner.read(&reviewed).unwrap(), draft);
        draft
            .values
            .insert("view_rebuild_records".into(), "0".into());
        assert!(owner.overlay(&original, &draft).is_err());
        draft.values.remove("view_rebuild_records");
        assert!(owner.overlay(&original, &draft).is_err());
        let restored = owner.restore_saved(&original, &draft).unwrap();
        let restored = owner.read(&restored).unwrap();
        assert_eq!(restored.values["view_rebuild_records"], "1024");
        assert_eq!(restored.values["window"], "7");
        draft.values.remove("window");
        assert!(owner.restore_saved(&original, &draft).is_err());
    }
    #[test]
    fn legacy_values_migrate_only_in_memory_and_competing_authorities_fail() {
        let owner = MqttSettingsOwner;
        let original = "[edge]\nid='edge'\n[kokonoe]\nwindow=7\nack_timeout_ms=20\npassword='env:DO_NOT_RESOLVE'\n";
        let before = owner.read(original).unwrap();
        assert_eq!(before.values["poll_ms"], "20");
        assert_eq!(before.values["window"], "7");
        let mut requested = before.clone();
        requested.values.insert("poll_ms".into(), "13".into());
        let overlay = owner.overlay(original, &requested).unwrap();
        let parsed: toml::Value = toml::from_str(&overlay).unwrap();
        assert_eq!(
            parsed["kokonoe"]["password"].as_str(),
            Some("env:DO_NOT_RESOLVE")
        );
        assert!(parsed["kokonoe"].get("window").is_none());
        assert_eq!(owner.read(&overlay).unwrap(), requested);
        assert!(
            owner
                .read(&format!("{original}[kokonoe.tuning]\nwindow=9\n"))
                .is_err()
        );
        assert!(owner.read("[kokonoe.tuning]\nwindow=0\n").is_err());
        assert!(owner.read("[kokonoe.tuning]\nunknown=1\n").is_err());
    }
}
