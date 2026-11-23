//! The syntax engine (a library the front door drives; it depends on no other engine). Grammar
//! packs are data ([`pack`]); a text is read by a state machine over a grammar's segments
//! ([`check`]), real names are completed and corrected through a trie ([`trie`]), and a grammar
//! can be proposed from example names ([`infer`]). Limits are settings ([`settings`]).
pub mod check;
pub mod infer;
pub mod pack;
pub mod pattern;
pub mod roles;
pub mod settings;
pub mod trie;

pub use check::{
    Checked, Diagnostic, Model, Names, Offer, Severity, Span, Suggestion, Token, check, scan,
};
pub use infer::{Proposal, infer};
pub use pack::Grammar;
pub use settings::{Refused, Settings};
