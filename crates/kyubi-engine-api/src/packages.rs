//! The packages that came with the program, on the engine API: which are offered and which are
//! installed. The installers install them; the screens only list them.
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
    pub version: String,
    /// `plant`, `business` or `out`: what it connects.
    pub group: String,
    /// One short line from its card; empty when the card has none.
    pub description: String,
    /// Its picture (plain SVG path data, checked), from its card.
    pub icon: Vec<String>,
    /// Its tags, from its card.
    pub tags: Vec<String>,
    /// The catalogue group its card files it under; empty when the card names none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub section: String,
    /// Suggested for this box's install profile.
    pub suggested: bool,
    pub installed: bool,
}

/// Which way a package's data moves, as its card says (never derived from its group or tags):
/// read in, sent out, both, or neither (a scanner). The one reader of a card's `direction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardDirection {
    /// Reads from systems.
    In,
    /// Sends to systems.
    Out,
    /// Reads and sends.
    Both,
    /// Neither (a scanner).
    Other,
}

impl CardDirection {
    /// Whether the package sends data out.
    #[must_use]
    pub fn sends(self) -> bool {
        matches!(self, Self::Out | Self::Both)
    }
}

impl CardDirection {
    /// Every direction, in the order `config/card-directions.toml` lists them.
    pub const ALL: [Self; 4] = [Self::In, Self::Out, Self::Both, Self::Other];

    /// The word a card and the installers use for it.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Out => "out",
            Self::Both => "both",
            Self::Other => "other",
        }
    }
}


#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallOutcome {
    /// Not reached yet.
    Waiting,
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
    pub id: String,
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
    pub installing: bool,
    /// Each package of the last install since the engine started, with its result.
    pub last: Vec<InstallResultView>,
}

#[cfg(test)]
mod tests {
    use super::CardDirection;

    #[test]
    fn the_card_directions_are_the_ones_the_installers_read() {
        #[derive(serde::Deserialize)]
        struct File {
            directions: Vec<String>,
        }
        let file: File = toml::from_str(include_str!("../../../config/card-directions.toml"))
            .unwrap_or_else(|e| panic!("{e}"));
        let words: Vec<&str> = CardDirection::ALL.iter().map(|d| d.word()).collect();
        assert_eq!(file.directions, words);
        for word in &file.directions {
            let read: CardDirection = serde_json::from_value(serde_json::json!(word))
                .unwrap_or_else(|e| panic!("{word}: {e}"));
            assert_eq!(read.word(), word);
        }
    }
}
