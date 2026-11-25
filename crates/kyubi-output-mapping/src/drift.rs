use crate::{Contract, Description};

/// One way a contract no longer matches its target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Break {
    /// The target no longer has a mapped field.
    Gone(String),
    /// A mapped field's type changed on the target.
    TypeChanged {
        /// The field.
        field: String,
        /// The type the contract expects.
        was: String,
        /// The type the target now has.
        now: String,
    },
}

impl std::fmt::Display for Break {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Gone(field) => write!(f, "contract broken: `{field}` is gone"),
            Self::TypeChanged { field, was, now } => {
                write!(f, "contract broken: `{field}` was {was}, is now {now}")
            }
        }
    }
}

/// Check a contract against the target's own description: every mapped field still there,
/// with a type that still reads as the contract expects. `expected` gives the central type each
/// mapped field was made for (from the edge schema).
#[must_use]
pub fn drift(
    contract: &Contract,
    described: &Description,
    expected: impl Fn(&str) -> Option<String>,
) -> Vec<Break> {
    let mut out = Vec::new();
    for l in &contract.line {
        match described.fields.get(&l.field) {
            None => out.push(Break::Gone(l.field.clone())),
            Some(desc) => {
                if let (Some(was), Some(now)) = (expected(&l.field), desc.kind.as_ref())
                    && &was != now
                    && !crate::Central::fits(&was, now)
                {
                    out.push(Break::TypeChanged {
                        field: l.field.clone(),
                        was,
                        now: now.clone(),
                    });
                }
            }
        }
    }
    out
}

/// What an output does with its next batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// Deliver it, citing this contract (`output@version`).
    Deliver(String),
    /// Hold it, and everything behind it, in order: the contract is broken. The bookmark does
    /// not move; nothing is skipped or reordered; the log keeps everything.
    Pause(Vec<Break>),
}

/// The per-output gate before each batch: it reads the target's description when it is older
/// than `describe_every_ms` (or after a refusal), checks drift, and says deliver or pause. Only
/// this output's gate pauses; every other output has its own.
#[derive(Debug, Clone)]
pub struct Gate {
    contract: Contract,
    described: Option<(Description, u64)>,
    describe_every_ms: u64,
}

impl Gate {
    /// A gate for one output's signed contract.
    #[must_use]
    pub fn new(contract: Contract, describe_every_ms: u64) -> Self {
        Self {
            contract,
            described: None,
            describe_every_ms,
        }
    }

    /// Whether the target must be described again before the next batch.
    #[must_use]
    pub fn needs_description(&self, now_ms: u64) -> bool {
        self.described
            .as_ref()
            .is_none_or(|(_, at)| now_ms.saturating_sub(*at) >= self.describe_every_ms)
    }

    /// Take a fresh description of the target.
    pub fn described(&mut self, description: Description, now_ms: u64) {
        self.described = Some((description, now_ms));
    }

    /// The target refused a batch: trust its description no longer.
    pub fn refused(&mut self) {
        self.described = None;
    }

    /// A newly signed contract (the fix of a broken one): the next batch is checked against it.
    pub fn signed(&mut self, contract: Contract) {
        self.contract = contract;
        self.described = None;
    }

    /// Deliver or pause the next batch. With no description yet the gate pauses: it never sends a
    /// shape it has not checked.
    #[must_use]
    pub fn next(&self, expected: impl Fn(&str) -> Option<String>) -> Next {
        let Some((described, _)) = &self.described else {
            return Next::Pause(Vec::new());
        };
        let breaks = drift(&self.contract, described, expected);
        if breaks.is_empty() {
            Next::Deliver(self.contract.cite())
        } else {
            Next::Pause(breaks)
        }
    }
}
