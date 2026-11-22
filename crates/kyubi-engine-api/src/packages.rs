//! The packages that came with the program, on the engine API: which are offered and installed,
//! the reviewed change that installs some of them (admin's set-up rights, a job), and each
//! package's result of the last install with its reason.
use crate::Digest;
use serde::{Deserialize, Serialize};

/// One package that came with the program, as its card shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BundledPackageView {
    /// The package's manifest id: what is installed when it is chosen.
    pub id: String,
    /// Its name as people say it, from its card; empty when the card has none.
    #[serde(default)]
    pub title: String,
    /// Its version.
    pub version: String,
    /// `plant`, `business` or `out`: what it connects.
    pub group: String,
    /// One short line from its card; empty when the card has none.
    pub description: String,
    /// Its picture (plain SVG path data, checked), from its card.
    pub icon: Vec<String>,
    /// Its tags, from its card.
    pub tags: Vec<String>,
    /// Suggested for this box's install profile.
    pub suggested: bool,
    /// Already installed.
    pub installed: bool,
}

/// What became of one chosen package.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallOutcome {
    /// Not reached yet.
    Waiting,
    /// Installed now.
    Installed,
    /// It was installed before; nothing done.
    AlreadyInstalled,
    /// Not offered or not allowed; nothing done.
    Refused,
    /// The install was tried and did not succeed.
    Failed,
}

/// One chosen package's result, with the reason when it was refused or failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallResultView {
    /// The package id.
    pub id: String,
    /// What became of it.
    pub result: InstallOutcome,
    /// Why, for `refused` and `failed`.
    pub reason: Option<String>,
}

/// The packages that came with the program and the last install of some of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackagesView {
    /// What was offered and installed when this was read; an install chosen on another is
    /// refused.
    pub view: Digest,
    /// The packages that came with the program; empty when it has none beside it.
    pub bundled: Vec<BundledPackageView>,
    /// Whether an install is running.
    pub installing: bool,
    /// Each package of the last install since the engine started, with its result.
    pub last: Vec<InstallResultView>,
}

/// Install these packages that came with the program, chosen on the view with this digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackagesChange {
    /// The view it was chosen on.
    pub view: Digest,
    /// The package ids, each once.
    pub install: Vec<String>,
}
