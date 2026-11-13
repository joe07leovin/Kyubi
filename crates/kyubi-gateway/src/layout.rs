//! Names, words and numbers the gateway uses, as data. The shipped file
//! reproduces the original behaviour; a site supplies a whole replacement.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Complete gateway layout; every field is required in a replacement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    /// Bounds and rates that are deployment choices.
    pub limits: Limits,
    /// Intake address segments.
    pub intake: Intake,
    /// Request field names.
    pub request: RequestFields,
    /// Approval field names.
    pub approval: ApprovalFields,
    /// Result field names.
    pub result: ResultFields,
    /// Refusal, note and switch words.
    pub words: Words,
}
/// Deployment bounds; each was a fixed number before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Max targets.
    pub max_targets: usize,
    /// Max requesters.
    pub max_requesters: usize,
    /// Max approvers.
    pub max_approvers: usize,
    /// Max name bytes.
    pub max_name_bytes: usize,
    /// Max ttl ms.
    pub max_ttl_ms: u32,
    /// Max confirmation ms.
    pub max_confirmation_ms: u32,
    /// Max observation age ms.
    pub max_observation_age_ms: u32,
    /// Max payload bytes.
    pub max_payload_bytes: usize,
    /// Rate window ms.
    pub rate_window_ms: u64,
    /// Principal per window.
    pub principal_per_window: u32,
    /// Gateway dispatch per window.
    pub gateway_dispatch_per_window: u32,
    /// Target dispatch per window.
    pub target_dispatch_per_window: u32,
    /// Worker queue.
    pub worker_queue: usize,
    /// Max ledger commands.
    pub max_ledger_commands: usize,
    /// Intake hosts.
    pub intake_hosts: Vec<String>,
    /// Largest write package frame, before and after its declaration.
    pub max_package_frame_bytes: usize,
    /// Deadline for write package control exchanges (ms).
    pub package_control_ms: u64,
}
/// Action names and the intake client name; the transport's own address
/// layout is the intake's data (configuration `topics`), not the gateway's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intake {
    /// Request action.
    pub request_action: String,
    /// Approve action.
    pub approve_action: String,
    /// Client suffix.
    pub client_suffix: String,
}
/// Request message field names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestFields {
    /// Id.
    pub id: String,
    /// Target.
    pub target: String,
    /// Value.
    pub value: String,
    /// Issued at ms.
    pub issued_at_ms: String,
    /// Expires at ms.
    pub expires_at_ms: String,
    /// Policy digest.
    pub policy_digest: String,
    /// Reason.
    pub reason: String,
}
/// Approval message field names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalFields {
    /// Id.
    pub id: String,
    /// Policy digest.
    pub policy_digest: String,
}
/// Result message field names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResultFields {
    /// Id.
    pub id: String,
    /// State.
    pub state: String,
    /// Record.
    pub record: String,
    /// Request.
    pub request: String,
    /// Duplicate.
    pub duplicate: String,
    /// Error.
    pub error: String,
    /// Policy.
    pub policy: String,
}
/// Words a site may want in its own language.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Words {
    /// Unknown principal.
    pub unknown_principal: String,
    /// Rejected input.
    pub rejected_input: String,
    /// Invalid request.
    pub invalid_request: String,
    /// Invalid request id.
    pub invalid_request_id: String,
    /// Not allowlisted.
    pub not_allowlisted: String,
    /// Policy mismatch.
    pub policy_mismatch: String,
    /// Invalid values.
    pub invalid_values: String,
    /// Conflict.
    pub conflict: String,
    /// Invalid approval.
    pub invalid_approval: String,
    /// Invalid approval id.
    pub invalid_approval_id: String,
    /// Unknown request.
    pub unknown_request: String,
    /// No longer allowlisted.
    pub no_longer_allowlisted: String,
    /// Not permitted.
    pub not_permitted: String,
    /// Worker unavailable.
    pub worker_unavailable: String,
    /// Attempt note.
    pub attempt_note: String,
    /// Confirmation expired.
    pub confirmation_expired: String,
    /// Kill on.
    pub kill_on: String,
    /// Kill off.
    pub kill_off: String,
    /// Shown state words by stable state name.
    #[serde(default)]
    pub states: BTreeMap<String, String>,
}
/// Logical run-time document key of the gateway layout.
pub const DOCUMENT: &str = "gateway-layout.toml";
/// Compiled default of [`DOCUMENT`], equal to the original behaviour.
pub const SHIPPED: &str = include_str!("gateway-layout.toml");
impl Layout {
    /// The selected layout: a reviewed run-time document when one is supplied
    /// through the package data envelope, else the compiled default.
    pub fn shipped() -> Result<Self, String> {
        Self::parse(&kyubi_process::data::text(DOCUMENT, SHIPPED)?)
    }
    /// Parse and check a complete replacement.
    pub fn parse(text: &str) -> Result<Self, String> {
        let layout: Self = toml::from_str(text).map_err(|e| format!("gateway layout: {e}"))?;
        layout.validate()?;
        Ok(layout)
    }
    fn validate(&self) -> Result<(), String> {
        let l = &self.limits;
        let names = [&self.intake.request_action, &self.intake.approve_action];
        let request = &self.request;
        let fields = [
            &request.id,
            &request.target,
            &request.value,
            &request.issued_at_ms,
            &request.expires_at_ms,
            &request.policy_digest,
            &request.reason,
        ];
        let unique = |items: &[&String]| {
            items
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                == items.len()
        };
        if [
            l.max_targets,
            l.max_requesters,
            l.max_approvers,
            l.max_name_bytes,
            l.max_payload_bytes,
            l.worker_queue,
            l.max_ledger_commands,
            l.max_package_frame_bytes,
        ]
        .contains(&0)
            || [
                l.max_ttl_ms,
                l.max_confirmation_ms,
                l.max_observation_age_ms,
            ]
            .contains(&0)
            || l.rate_window_ms == 0
            || l.package_control_ms == 0
            || [
                l.principal_per_window,
                l.gateway_dispatch_per_window,
                l.target_dispatch_per_window,
            ]
            .contains(&0)
            || l.intake_hosts.is_empty()
            || names.iter().any(|s| s.is_empty() || s.contains('/'))
            || names[0] == names[1]
            || !unique(&fields)
            || fields.iter().any(|s| s.is_empty())
            || self.approval.id == self.approval.policy_digest
            || self.words.kill_on == self.words.kill_off
        {
            return Err("gateway layout has an empty, zero or repeated entry".into());
        }
        Ok(())
    }
    /// Bounds for write package control exchanges.
    pub fn package_bounds(&self) -> crate::package::Bounds {
        crate::package::Bounds {
            frame_bytes: self.limits.max_package_frame_bytes,
            control: std::time::Duration::from_millis(self.limits.package_control_ms),
        }
    }
    /// Word shown for a stable state name.
    pub fn state_word(&self, state: &str) -> String {
        self.words
            .states
            .get(state)
            .cloned()
            .unwrap_or_else(|| state.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shipped_layout_is_complete_and_a_broken_replacement_is_refused_with_its_cause() {
        let shipped = Layout::shipped().unwrap();
        assert_eq!(shipped.limits.max_targets, 64);
        assert_eq!(shipped.state_word("Confirmed"), "Confirmed");
        let renamed = include_str!("gateway-layout.toml").replace(
            "[words.states]",
            "[words.states]\nConfirmed = \"Bestätigt\"",
        );
        assert_eq!(
            Layout::parse(&renamed).unwrap().state_word("Confirmed"),
            "Bestätigt"
        );
        let broken =
            include_str!("gateway-layout.toml").replace("max_targets = 64", "max_targets = 0");
        assert!(Layout::parse(&broken).unwrap_err().contains("zero"));
        let missing = include_str!("gateway-layout.toml").replace("max_targets = 64\n", "");
        assert!(Layout::parse(&missing).unwrap_err().contains("max_targets"));
    }
}
