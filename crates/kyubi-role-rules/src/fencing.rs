//! Site-owned exclusion evidence. A local counter is never this evidence.
use kyubi_core::BoxFuture;

/// The exact ownership transition a site verifier must check within its configured site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExclusionRequest {
    /// Owner last observed in the verified replica, if known.
    pub previous_owner: Option<String>,
    /// Collector asking to become the owner of this site.
    pub next_owner: String,
    /// Proposed monotonically increasing local generation.
    pub fence: u64,
}

/// A site's independently verified exclusion, bound to one ownership transition.
/// Only an evidence reference belongs here; never a credential or a device command.
#[derive(Debug, Clone)]
pub struct ExclusionProof {
    /// Transition actually checked by the verifier.
    pub request: ExclusionRequest,
    /// Reference to the site's durable target-side or isolation evidence.
    pub evidence: String,
}

impl ExclusionProof {
    pub(crate) fn check(&self, request: &ExclusionRequest) -> Result<(), String> {
        if &self.request != request
            || self.evidence.trim().is_empty()
            || self.evidence.chars().any(char::is_control)
        {
            return Err("site exclusion proof does not establish this takeover".into());
        }
        Ok(())
    }
}

/// Verifies the site's actual target-side fence, shared execution boundary or confirmed
/// isolation. A replica, local file, elapsed lease or an operator's name is not exclusion.
/// The mechanism must exclude all former writers persistently, including after restart,
/// and retain enforcement while the new owner acts. This port only checks evidence; it
/// never performs a PLC/business write or automatically undoes isolation.
pub trait SiteVerifier: Send + Sync {
    /// Check the precise transition against independent site authority. Implementations
    /// own bounded I/O, authentication and evidence verification; an ambiguous check fails.
    fn verify<'a>(
        &'a self,
        request: &'a ExclusionRequest,
    ) -> BoxFuture<'a, Result<ExclusionProof, String>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_is_bound_to_every_transition_field_and_is_a_plain_reference() {
        let request = ExclusionRequest {
            previous_owner: Some("box-a".into()),
            next_owner: "box-b".into(),
            fence: 2,
        };
        let original = ExclusionProof {
            request: request.clone(),
            evidence: "site/receipt/2".into(),
        };
        assert!(original.check(&request).is_ok());
        let mut proof = original.clone();
        proof.request.previous_owner = None;
        assert!(proof.check(&request).is_err());
        let mut proof = original.clone();
        proof.request.next_owner = "box-c".into();
        assert!(proof.check(&request).is_err());
        let mut proof = original.clone();
        proof.request.fence = 1;
        assert!(proof.check(&request).is_err());
        for evidence in ["", "  ", "receipt\nforged line", "receipt\0"] {
            let proof = ExclusionProof {
                evidence: evidence.into(),
                ..original.clone()
            };
            assert!(proof.check(&request).is_err());
        }
    }
}
