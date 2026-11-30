//! One unchanged suite for a controlled fake or real engine fixture. The fixture
//! supplies already-known evidence; no engine-specific setup is hidden here.
use crate::*;
/// One known observation; every query is repeated to catch destructive reads.
pub struct LookCase {
    /// Query under test.
    pub query: LookQuery,
    /// Exact expected engine evidence.
    pub expected: LookReply,
}
/// Contract failure has a typed cause and a case number, never an engine string.
#[derive(Debug, PartialEq, Eq)]
pub enum Violation {
    /// Backend refused a controlled valid case.
    Refused(usize, Error),
    /// Evidence differs or a read consumed/changed it.
    Changed(usize),
    /// Invalid canonical evidence returned.
    InvalidEvidence(usize),
    /// The query/collection exceeded the passed budget.
    Budget(usize),
}
/// Run the read-only contract without a transport or concrete engine dependency.
pub async fn look(
    engine: &dyn Look,
    caller: &Caller,
    budget: ReadBudget,
    cases: &[LookCase],
) -> Result<(), Violation> {
    for (index, case) in cases.iter().enumerate() {
        for _ in 0..2 {
            let reply = engine
                .look(caller, case.query.clone(), budget)
                .await
                .map_err(|e| Violation::Refused(index, e))?;
            if reply != case.expected {
                return Err(Violation::Changed(index));
            }
            match &reply {
                LookReply::Log(page) => {
                    if page.items.len() > budget.items.get() {
                        return Err(Violation::Budget(index));
                    }
                    let mut bytes = 0usize;
                    for row in &page.items {
                        bytes = bytes
                            .checked_add(row.envelope.len())
                            .ok_or(Violation::Budget(index))?;
                        if bytes > budget.bytes.get() {
                            return Err(Violation::Budget(index));
                        }
                        kyubi_core::Envelope::decode(&row.envelope)
                            .map_err(|_| Violation::InvalidEvidence(index))?;
                    }
                }
                LookReply::Status(s)
                    if s.sources.len() > budget.items.get()
                        || s.faces.len() > budget.items.get() =>
                {
                    return Err(Violation::Budget(index));
                }
                LookReply::Alarms(p) if p.items.len() > budget.items.get() => {
                    return Err(Violation::Budget(index));
                }
                LookReply::Lag(p) if p.len() > budget.items.get() => {
                    return Err(Violation::Budget(index));
                }
                _ => {}
            }
        }
    }
    Ok(())
}
/// Shared negative apply case for every mutation capability. Implementations must
/// recheck inside apply; a door-side check is not permission to act.
macro_rules! unknown_case {
    ($function:ident,$port:ident) => {
        /// Refuse a digest which the controlled fixture never reviewed.
        pub async fn $function(
            port: &dyn $port,
            caller: &Caller,
            digest: Digest,
        ) -> Result<(), Violation> {
            match port
                .apply(
                    caller,
                    Apply {
                        digest,
                        approvals: vec![],
                        signature: None,
                    },
                )
                .await
            {
                Err(Error::UnknownReview) => Ok(()),
                Err(error) => Err(Violation::Refused(0, error)),
                Ok(_) => Err(Violation::Changed(0)),
            }
        }
    };
}
unknown_case!(unknown_review, Run);
unknown_case!(unknown_setup_review, SetUp);
unknown_case!(unknown_context_review, Context);
unknown_case!(unknown_command_review, Act);
unknown_case!(unknown_move_review, MoveData);
