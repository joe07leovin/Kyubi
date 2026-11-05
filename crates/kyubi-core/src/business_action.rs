//! Business action intent, independent of vendor APIs and execution adapters.
use crate::ValueError;
use crate::business::{IdentityPart, Revision, payload_digest};
use crate::command::{CommandContext, CommandId};

/// Exact resource ownership, independent of vendor URLs and location paths.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BusinessTarget {
    /// Stable dataset namespace.
    pub scope: IdentityPart,
    /// Configured adapter instance.
    pub instance: IdentityPart,
    /// Explicit vendor resource kind.
    pub entity_kind: IdentityPart,
    /// Exact external resource identity.
    pub external_id: IdentityPart,
}

/// Validated reviewed data, without an execution capability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusinessActionRequest {
    id: CommandId,
    target: BusinessTarget,
    expected: Revision,
    action: IdentityPart,
    parameters: Vec<u8>,
    context: CommandContext,
}
impl BusinessActionRequest {
    /// Bounds exact parameter bytes and validates the common request context.
    /// Vendor schema validation and local authorization remain separate checks.
    pub fn new(
        id: CommandId,
        target: BusinessTarget,
        expected: Revision,
        action: IdentityPart,
        parameters: Vec<u8>,
        context: CommandContext,
    ) -> Result<Self, ValueError> {
        context.validate()?;
        payload_digest(&parameters).map_err(|_| ValueError::InvalidBusiness)?;
        Ok(Self {
            id,
            target,
            expected,
            action,
            parameters,
            context,
        })
    }
    /// Stable identity across retries.
    pub fn id(&self) -> &CommandId {
        &self.id
    }
    /// Exact resource ownership.
    pub fn target(&self) -> &BusinessTarget {
        &self.target
    }
    /// Revision used to review the request; not an atomic vendor precondition.
    pub fn expected(&self) -> &Revision {
        &self.expected
    }
    /// Named adapter capability.
    pub fn action(&self) -> &IdentityPart {
        &self.action
    }
    /// Exact reviewed bytes; no implicit JSON or numeric normalization.
    pub fn parameters(&self) -> &[u8] {
        &self.parameters
    }
    /// Requester, policy, reason and exclusive expiry.
    pub fn context(&self) -> &CommandContext {
        &self.context
    }
    /// Only receive time may differ on an otherwise identical redelivery.
    pub fn same_intent(&self, other: &Self) -> bool {
        self.id == other.id
            && self.target == other.target
            && self.expected == other.expected
            && self.action == other.action
            && self.parameters == other.parameters
            && self.context.same_intent(&other.context)
    }
}
