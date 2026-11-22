//! The scan contract (`scan-v1`): a package that checks a file before Kyubi parses it (a
//! malware scanner). One run per file: the host starts the package with [`SCAN_ARGUMENT`], its
//! settings document (TOML) in [`SETTINGS_ENV`] and the file's bytes on standard input; the
//! package answers one [`Verdict`] as JSON on standard output. A package never sees where the
//! file came from, and a verdict is all the host takes back.
use serde::{Deserialize, Serialize};

/// The contract a scan package declares.
pub const SCAN_CONTRACT: &str = "scan-v1";
/// The argument that starts a scan package for one file.
pub const SCAN_ARGUMENT: &str = "--scan";
/// The environment variable holding the scanner's settings document (TOML).
pub const SETTINGS_ENV: &str = "KYUBI_SCAN_SETTINGS";

/// What a scanner says about one file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case", deny_unknown_fields)]
pub enum Verdict {
    /// Nothing found: the file may be parsed.
    Clean {
        /// The scanner and its signature version, as it names them.
        by: String,
    },
    /// Something found: the file is never parsed.
    Flagged {
        /// What was found, in the scanner's words (a signature name).
        found: String,
    },
    /// The scanner could not say (not running, timed out, file too large for it).
    Unavailable {
        /// Why, in plain words.
        reason: String,
    },
}
