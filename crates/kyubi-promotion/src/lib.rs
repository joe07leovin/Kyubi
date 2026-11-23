//! Definitions exchanged through Git (tasks/lanes/promotion.md). The sealed log is the only write
//! side; a definition file is what a site exports for review and what another environment reads
//! as a proposal, never applied until a person there approves it into that site's log.
//!
//! [`file`]: one definition as a signed strict-YAML file, written and read with every refusal.
/// Sealed definitions written into a working tree.
pub mod export;
pub mod file;
/// The site's export key.
pub mod key;

#[cfg(test)]
mod tests;
