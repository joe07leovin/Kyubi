//! Business mutation boundary. Review, durable intent and retries belong to
//! the coordinator; vendor addressing and parameter schemas belong to adapters.
use kyubi_adapter_contract::submission::{IdentityPart, Revision, payload_digest};
use kyubi_business::business::BusinessError;
use kyubi_business::business_action::BusinessActionRequest;
use kyubi_business::business_action::BusinessTarget;
use kyubi_command_contract::command::CommandId;
use kyubi_command_contract::write::{NotSentReason, WriteTimeout};
use kyubi_core::BoxFuture;

/// Bounded data for one business mutation attempt, never an execution permit.
///
/// Construction does not approve an action. The caller must durably seal intent
/// and recheck policy, expiry and ownership before invoking a driver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusinessWrite {
    id: CommandId,
    target: BusinessTarget,
    expected: Revision,
    action: IdentityPart,
    parameters: Vec<u8>,
    timeout: WriteTimeout,
}
impl BusinessWrite {
    /// Extracts driver data from a validated request, without granting approval.
    pub fn from_request(request: &BusinessActionRequest, timeout: WriteTimeout) -> Self {
        Self {
            id: request.id().clone(),
            target: request.target().clone(),
            expected: request.expected().clone(),
            action: request.action().clone(),
            parameters: request.parameters().to_vec(),
            timeout,
        }
    }
    /// Retains exact parameter bytes under the shared business payload bound.
    /// The adapter must validate its supported action and parameter schema before
    /// sending. A content revision alone does not provide an atomic vendor guard.
    pub fn new(
        id: CommandId,
        target: BusinessTarget,
        expected: Revision,
        action: IdentityPart,
        parameters: Vec<u8>,
        timeout: WriteTimeout,
    ) -> Result<Self, BusinessError> {
        payload_digest(&parameters)?;
        Ok(Self {
            id,
            target,
            expected,
            action,
            parameters,
            timeout,
        })
    }
    /// Retry-stable correlation identity; never an instruction to retry.
    pub fn id(&self) -> &CommandId {
        &self.id
    }
    /// Exact configured resource ownership.
    pub fn target(&self) -> &BusinessTarget {
        &self.target
    }
    /// Observation revision reviewed before the attempt.
    pub fn expected(&self) -> &Revision {
        &self.expected
    }
    /// Named adapter capability, never an arbitrary HTTP method or URL.
    pub fn action(&self) -> &IdentityPart {
        &self.action
    }
    /// Exact reviewed bytes; interpretation stays in the adapter.
    pub fn parameters(&self) -> &[u8] {
        &self.parameters
    }
    /// Deadline budget for this single attempt.
    pub fn timeout(&self) -> WriteTimeout {
        self.timeout
    }
}

/// A vendor response is separate from independent normal-source confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BusinessWriteOutcome {
    /// Vendor accepted; normal-source readback is still required.
    Accepted {
        /// Optional vendor receipt/change identity.
        receipt: Option<IdentityPart>,
    },
    /// Definite refusal with a bounded adapter-specific code, never raw secrets.
    Rejected(IdentityPart),
    /// The vendor atomically rejected the supplied revision/precondition.
    PreconditionFailed,
    /// Possible dispatch without a definite outcome; retain ownership/reconcile.
    Uncertain,
    /// The adapter establishes that no mutation was sent.
    NotSent(NotSentReason),
}

/// One independently owned business action adapter.
///
/// Implementations reject foreign targets and unsupported actions before sending.
/// No approval, WAL ownership, retry loop or confirmation belongs here. A timeout
/// after possible dispatch is uncertain. Drivers must not claim atomic revision
/// protection when the vendor offers only a separate read-before-write check.
pub trait BusinessWriteDriver: Send {
    /// Performs one bounded attempt after the caller's durable execution guard.
    fn write<'a>(&'a mut self, command: &'a BusinessWrite) -> BoxFuture<'a, BusinessWriteOutcome>;
}

/// Pure comparison of action semantics against independently collected data.
/// The runtime first resolves and verifies the normal-source WAL observation.
/// Implementations reject unsupported schemas and perform no network operation.
pub trait BusinessReadbackVerifier: Send + Sync {
    /// Whether the requested state matches this normal-source observation.
    fn confirms(
        &self,
        request: &BusinessActionRequest,
        observation: &kyubi_business::business::BusinessObservation,
    ) -> bool;
}
