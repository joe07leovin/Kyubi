//! Rule write suggestions as a destination package: reads the rules log the rules role opens to
//! outputs that declare the rules capability, and hands each approved rule's `suggest_write`
//! action to the write gateway as a request, left in its inbox folder and asked by the rule
//! (`rule-<id>`). A rule never writes: the request waits on the Writes screen for a person to
//! approve or refuse it, and the gateway checks the point's limits, sends at most once, reads
//! back and seals the result.
//!
//! Once each: a ledger keyed by the action id is synced before the batch is confirmed, and the
//! request's id is derived from the action id, so the one possible duplicate (a crash between
//! leaving the file and recording it) is the same request to the gateway, never a second write.
//! An action past its time, or retracted, is recorded and not handed over.
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter_sink::{Capability, MappingRow},
    adapter_versions::{PeerVersion, VersionRule},
    adapter_write::InboxCommand,
    connection_setup::SetupDraft,
};
use kyubi_core::{LogId, SeqId};
use kyubi_credentials::CredentialValues;
use kyubi_rules_contract::rules::{ActionRequest, RulesRecord};
use kyubi_sink_process::{Error, ledger::Ledger, server::Backend};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// The operation a rule names to suggest a write.
pub const OPERATION: &str = "suggest_write";
/// The operation a rule names to suggest a business record (a work order) on a business point;
/// its `fields` are the record's, checked by the point's profile when it is sent.
pub const WORK_ORDER: &str = "suggest_work_order";

/// Reviewed package documents.
pub static DOCUMENTS: kyubi_sql_sink::Documents<'static> = kyubi_sql_sink::Documents {
    sql: None,
    setup: include_str!("../../../connectors/native-write-suggest/setup.toml"),
    credentials: include_str!("../../../connectors/native-write-suggest/credentials.toml"),
    delivery: include_str!("../../../connectors/native-write-suggest/delivery.toml"),
    versions: include_str!("../../../connectors/native-write-suggest/versions.toml"),
    rating: include_str!("../../../connectors/native-write-suggest/rating.toml"),
    namespace: "write-suggest",
    describes: false,
    writes_lines: true,
};

/// Package bounds (policy.toml).
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Ledger entries kept.
    pub ledger_entries: usize,
    /// Longest reason passed on, in characters.
    pub reason_chars: usize,
}

/// The package's bounds.
///
/// # Errors
/// The policy data is not valid.
pub fn policy() -> Result<Policy, String> {
    kyubi_process::data::toml(
        "policy.toml",
        include_str!("../../../connectors/native-write-suggest/policy.toml"),
    )
}

/// Exact native inventory: a destination that declares the rules capability and speaks the
/// rules records' version.
///
/// # Errors
/// The package documents are not valid.
pub fn manifest(
    path: String,
    hash: String,
    bytes: u64,
) -> Result<kyubi_adapter_contract::adapter::AdapterManifest, String> {
    let mut manifest = DOCUMENTS.manifest(path, hash, bytes)?;
    manifest
        .sink
        .as_mut()
        .ok_or("Missing sink declaration")?
        .capabilities
        .insert(Capability::Rules);
    manifest.compatibility.speaks.push(VersionRule {
        label: kyubi_rules_contract::rules::LABEL.into(),
        accepted: vec![kyubi_rules_contract::rules::VERSION.into()],
        minimum: None,
        maximum: None,
    });
    Ok(manifest)
}

/// What a `suggest_write` action's parameters hold.
#[derive(serde::Deserialize)]
struct Parameters {
    point: String,
    value: i64,
    #[serde(default)]
    reason: Option<String>,
}

/// What a `suggest_work_order` action's parameters hold.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkOrder {
    point: String,
    fields: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    reason: Option<String>,
}

/// One opened output.
#[derive(Default)]
pub struct Native {
    inbox: Option<PathBuf>,
    policy_file: Option<PathBuf>,
    lifetime_ms: i64,
    ledger: Option<Ledger>,
    retracted: VecDeque<String>,
    policy: Option<Policy>,
    /// The ledger's folder; tests set it, a running package takes the host's data folder.
    pub folder: Option<PathBuf>,
    /// The clock; tests pin it.
    pub now: Option<fn() -> i64>,
}

fn detail(text: impl Into<String>) -> Error {
    Error::Detail(text.into())
}

/// `rule hot-tank v3` asks as `rule-hot-tank`: the name the gateway's requesters list holds.
fn asker(principal: &str) -> Option<String> {
    let id = principal.strip_prefix("rule ")?.split(' ').next()?;
    let id: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(64)
        .collect();
    (!id.is_empty()).then(|| format!("rule-{id}"))
}

fn checked(s: &SetupDraft) -> Result<(PathBuf, PathBuf, i64), Error> {
    DOCUMENTS.validate(s)?;
    let value = |k: &str| s.values.get(k).cloned().unwrap_or_default();
    let inbox = PathBuf::from(value("inbox"));
    let policy_file = PathBuf::from(value("policy_file"));
    if !inbox.is_absolute() || !policy_file.is_absolute() {
        return Err(detail(
            "the inbox folder and the policy file must be absolute paths",
        ));
    }
    let lifetime = value("lifetime_ms")
        .parse::<i64>()
        .ok()
        .filter(|ms| *ms > 0)
        .ok_or_else(|| detail("the request lifetime must be a number of milliseconds"))?;
    Ok((inbox, policy_file, lifetime))
}

impl Native {
    /// An output whose ledger lives in `folder` and whose clock is `now` (tests, tools).
    pub fn at(folder: PathBuf, now: fn() -> i64) -> Self {
        Self {
            folder: Some(folder),
            now: Some(now),
            ..Self::default()
        }
    }

    fn now(&self) -> i64 {
        self.now.map_or_else(
            || {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
            },
            |f| f(),
        )
    }

    /// The gateway's policy in force, as it wrote it at its last start.
    fn gateway_policy(path: &Path) -> Result<String, Error> {
        let text = std::fs::read_to_string(path).map_err(|_| {
            detail("the gateway's policy file cannot be read; is the gateway running?")
        })?;
        let text = text.trim();
        if text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(text.to_owned())
        } else {
            Err(detail(
                "the gateway's policy file does not hold a policy digest",
            ))
        }
    }

    /// Leave the request for this action in the inbox; `false` when the action holds no usable
    /// suggestion (it is recorded as such and never retried).
    fn leave(&self, request: &ActionRequest, now: i64) -> Result<bool, Error> {
        let bytes = &request.parameters.0;
        // A device value or a business record's fields: never both, never neither.
        let (point, what, reason) = if request.operation == WORK_ORDER {
            let Ok(order) = serde_json::from_slice::<WorkOrder>(bytes) else {
                return Ok(false);
            };
            (
                order.point,
                ("parameters", serde_json::Value::Object(order.fields)),
                order.reason,
            )
        } else {
            let Ok(write) = serde_json::from_slice::<Parameters>(bytes) else {
                return Ok(false);
            };
            (
                write.point,
                ("value", serde_json::json!(write.value)),
                write.reason,
            )
        };
        let Some(actor) = asker(&request.principal) else {
            return Ok(false);
        };
        let policy = self.policy.as_ref().ok_or(Error::Protocol)?;
        let inbox = self.inbox.as_ref().ok_or(Error::Protocol)?;
        let digest = Self::gateway_policy(self.policy_file.as_ref().ok_or(Error::Protocol)?)?;
        let reason: String = reason
            .unwrap_or_else(|| format!("suggested by {}", request.principal))
            .chars()
            .filter(|c| !c.is_control())
            .take(policy.reason_chars)
            .collect();
        let id = format!(
            "r{}",
            &kyubi_fs::hex::encode(request.action_id.as_bytes())[..40]
        );
        let mut body = serde_json::json!({
            "id": id, "target": point,
            "issued_at_ms": now,
            "expires_at_ms": request.valid_until_wall.min(now.saturating_add(self.lifetime_ms)),
            "policy_digest": digest, "reason": reason, "replace": false,
        });
        body[what.0] = what.1;
        let command = InboxCommand {
            actor,
            action: "request".into(),
            body,
            // A rule asks; it never signs, so it can never approve (hole 63).
            assertion: None,
        };
        let bytes = serde_json::to_vec(&command).map_err(|_| Error::Protocol)?;
        let at = u64::try_from(now).unwrap_or(0);
        kyubi_fs::save(&inbox.join(InboxCommand::file_name(at, &id)), &bytes)
            .map_err(|_| detail("the gateway's inbox folder cannot be written"))?;
        Ok(true)
    }
}

#[async_trait]
impl Backend for Native {
    fn speaks(&self) -> Vec<PeerVersion> {
        vec![PeerVersion {
            label: kyubi_rules_contract::rules::LABEL.into(),
            version: Some(kyubi_rules_contract::rules::VERSION.into()),
        }]
    }
    fn peer_versions(&self) -> Vec<PeerVersion> {
        DOCUMENTS
            .compatibility()
            .map(|c| c.unannounced())
            .unwrap_or_default()
    }
    async fn validate(&mut self, s: SetupDraft) -> Result<(), Error> {
        checked(&s).map(|_| ())
    }
    async fn open(
        &mut self,
        log: LogId,
        s: SetupDraft,
        _: Vec<MappingRow>,
        _: CredentialValues,
    ) -> Result<(), Error> {
        let (inbox, policy_file, lifetime) = checked(&s)?;
        if !inbox.is_dir() {
            return Err(detail("the gateway's inbox folder does not exist"));
        }
        let policy = policy().map_err(detail)?;
        let folder = match &self.folder {
            Some(folder) => folder.clone(),
            None => std::env::var_os(kyubi_adapter_contract::adapter_source::DATA_DIRECTORY_ENV)
                .map(PathBuf::from)
                .ok_or_else(|| detail("no data folder for the ledger"))?,
        };
        let destination = std::env::var(kyubi_adapter_contract::adapter_sink::DESTINATION_ID_ENV)
            .unwrap_or_else(|_| "write-suggest".into());
        let name: String = destination
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let path = folder.join(format!(
            "{name}-{}.ledger",
            kyubi_fs::hex::encode(log.genesis().as_bytes())
        ));
        self.ledger = Some(
            Ledger::open(&path, policy.ledger_entries)
                .map_err(|e| detail(format!("the ledger cannot be read: {e}")))?,
        );
        self.inbox = Some(inbox);
        self.policy_file = Some(policy_file);
        self.lifetime_ms = lifetime;
        self.policy = Some(policy);
        Ok(())
    }
    async fn deliver(&mut self, envelopes: Vec<kyubi_core::Envelope>) -> Result<SeqId, Error> {
        let through = envelopes.last().ok_or(Error::Protocol)?.id();
        let cap = self.policy.as_ref().ok_or(Error::Protocol)?.ledger_entries;
        for envelope in envelopes {
            let Some(Ok(record)) = envelope.record().open::<RulesRecord>() else {
                continue;
            };
            match record {
                RulesRecord::ActionRetraction(retraction) => {
                    self.retracted
                        .push_back(kyubi_fs::hex::encode(retraction.action_id.as_bytes()));
                    while self.retracted.len() > cap {
                        self.retracted.pop_front();
                    }
                }
                RulesRecord::ActionRequest(request)
                    if request.operation == OPERATION || request.operation == WORK_ORDER =>
                {
                    let id = kyubi_fs::hex::encode(request.action_id.as_bytes());
                    if self.ledger.as_ref().ok_or(Error::Protocol)?.has(&id) {
                        continue;
                    }
                    let now = self.now();
                    let how = if self.retracted.contains(&id) {
                        "retracted"
                    } else if now >= request.valid_until_wall {
                        "expired"
                    } else if self.leave(&request, now)? {
                        "requested"
                    } else {
                        "unusable"
                    };
                    self.ledger
                        .as_mut()
                        .ok_or(Error::Protocol)?
                        .record(&id, how)
                        .map_err(|e| detail(format!("the ledger cannot be written: {e}")))?;
                }
                _ => {}
            }
        }
        Ok(through)
    }
    async fn close(&mut self) -> Result<(), Error> {
        self.ledger = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_asks_by_its_id_and_nothing_else_asks() {
        assert_eq!(asker("rule hot-tank v3").as_deref(), Some("rule-hot-tank"));
        assert_eq!(asker("rule a/b;c v1").as_deref(), Some("rule-abc"));
        assert_eq!(asker("person bea"), None);
        assert_eq!(asker("rule  v1"), None);
    }
}
