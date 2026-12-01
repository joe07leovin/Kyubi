//! Definitions exchanged through Git (promotion (removed, in git history)). The sealed log is the only write
//! side; a definition file is what a site exports for review and what another environment reads
//! as a proposal, never applied until a person there approves it into that site's log.
//!
//! [`file`]: one definition as a signed strict-YAML file, written and read with every refusal.
/// The promotion check between two environments.
pub mod check;
/// Drift between a site's log and its environment's tree.
pub mod drift;
/// Sealed definitions written into a working tree.
pub mod export;
pub mod file;
/// The site's export key.
pub mod key;
/// An environment's trust list.
pub mod trust;

#[cfg(test)]
mod tests;
