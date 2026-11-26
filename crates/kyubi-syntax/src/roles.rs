//! Which schema level each position of a site's names is proposed to fill. A source's package
//! may declare how its names are built (a naming profile, data under `syntax/profiles`): the
//! MQTT and Sparkplug B package reads `<group>/<node>/<device>/<metric>`. Without a profile the
//! shape of each position read from the names decides (the `[roles]` settings). Levels are the
//! site's schema levels; nothing here names one. Only a proposal: a person confirms it.
use crate::pattern::Reading;
use crate::settings::Refused;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

/// The levels proposed for a position by its shape, each list in order of preference.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleRules {
    /// A position with one value in every name.
    pub constant: Vec<String>,
    /// The last position.
    pub last: Vec<String>,
    /// A position of type letters and a number (P101).
    pub typed: Vec<String>,
    /// A position with at most `few_values` distinct values.
    pub few: Vec<String>,
    /// Any other position.
    pub other: Vec<String>,
    /// Distinct values up to which a position counts as few.
    pub few_values: u64,
}

/// One position of a profile: what it is, and the levels it fills, in order of preference.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfilePosition {
    /// What the position is in the package's own words (`device`).
    pub kind: String,
    /// The schema levels it fills, first one the site has.
    pub levels: Vec<String>,
}

/// How one package builds its point names.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// The profile's name, shown with a proposal.
    pub name: String,
    /// The packages whose sources name points this way.
    pub adapters: Vec<String>,
    /// The source setting that selects this way of naming, if any (`language`).
    #[serde(default)]
    pub setting: Option<String>,
    /// Values of that setting that select it.
    #[serde(default)]
    pub values: Vec<String>,
    /// Whether a source without the setting is named this way (its package's default).
    #[serde(default)]
    pub when_absent: bool,
    /// The separator between positions.
    pub separator: String,
    /// The positions, in order.
    pub positions: Vec<ProfilePosition>,
}

impl Profile {
    /// A profile from text, checked.
    ///
    /// # Errors
    /// Not TOML, an unknown key, no adapter, no separator or no position.
    pub fn parse(text: &str) -> Result<Self, Refused> {
        let p: Self = toml::from_str(text).map_err(|e| Refused(format!("naming profile: {e}")))?;
        if p.name.trim().is_empty()
            || p.adapters.is_empty()
            || p.separator.is_empty()
            || p.positions.is_empty()
            || p.positions.iter().any(|q| q.kind.trim().is_empty())
            || (p.setting.is_some() && p.values.is_empty())
        {
            return Err(Refused(format!(
                "naming profile {}: it needs a name, a package, a separator and positions",
                p.name
            )));
        }
        Ok(p)
    }

    /// Every `*.toml` profile in `folder`; none when the folder is not there.
    ///
    /// # Errors
    /// A profile cannot be read, is larger than `bytes`, or is refused.
    pub fn load_all(folder: &Path, bytes: usize) -> Result<Vec<Self>, Refused> {
        let entries = match std::fs::read_dir(folder) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(Refused(format!("{}: {e}", folder.display()))),
        };
        let mut paths: Vec<_> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "toml"))
            .collect();
        paths.sort();
        paths
            .iter()
            .map(|path| {
                let size = std::fs::metadata(path)
                    .map_err(|e| Refused(format!("{}: {e}", path.display())))?
                    .len();
                if usize::try_from(size).map_or(true, |s| s > bytes) {
                    return Err(Refused(format!(
                        "{}: larger than pack_bytes",
                        path.display()
                    )));
                }
                let text = std::fs::read_to_string(path)
                    .map_err(|e| Refused(format!("{}: {e}", path.display())))?;
                Self::parse(&text).map_err(|e| Refused(format!("{}: {e}", path.display())))
            })
            .collect()
    }

    /// Whether a source of `adapter` with `settings` names its points this way.
    #[must_use]
    pub fn applies(&self, adapter: &str, settings: &BTreeMap<String, String>) -> bool {
        self.adapters.iter().any(|a| a == adapter)
            && match &self.setting {
                None => true,
                Some(key) => match settings.get(key).map(|v| v.trim()) {
                    None | Some("") => self.when_absent,
                    Some(v) => self.values.iter().any(|w| w == v),
                },
            }
    }

    /// Whether the names read as `reading` are built this way.
    #[must_use]
    pub fn fits(&self, reading: &Reading) -> bool {
        reading.separator == self.separator && reading.positions.len() == self.positions.len()
    }
}

/// Letters then digits (P101): a type and which one.
fn type_and_number(value: &str) -> bool {
    let cut = value
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(value.len());
    let (letters, digits) = value.split_at(cut);
    !letters.is_empty()
        && !digits.is_empty()
        && letters.chars().all(char::is_alphabetic)
        && digits.chars().all(|c| c.is_ascii_digit())
}

/// A level proposed for one position, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposed {
    /// The level (one of `levels`), or empty when none is proposed.
    pub role: String,
    /// Why, in words: the profile and the position's kind, or its shape.
    pub why: String,
}

/// The level proposed for each position of `reading`, among the site's `levels`; each level at
/// most once, in position order. A `profile` that fits the names decides; else the shape.
#[must_use]
pub fn propose(
    reading: &Reading,
    levels: &[String],
    profile: Option<&Profile>,
    rules: &RoleRules,
) -> Vec<Proposed> {
    let mut taken: Vec<String> = Vec::new();
    let mut pick = |wanted: &[String]| -> String {
        wanted
            .iter()
            .find_map(|w| {
                levels
                    .iter()
                    .find(|l| l.eq_ignore_ascii_case(w))
                    .filter(|l| !taken.iter().any(|t| t.eq_ignore_ascii_case(l)))
                    .cloned()
            })
            .inspect(|l| taken.push(l.clone()))
            .unwrap_or_default()
    };
    let profile = profile.filter(|p| p.fits(reading));
    let count = reading.positions.len();
    // Of the positions that read as type and number (PK1, P101), the one with the most values is
    // the machine; the others are places with a few values.
    let machine = reading
        .positions
        .iter()
        .enumerate()
        .filter(|(at, l)| {
            at + 1 < count
                && l.distinct > 1
                && (l.typed || l.values.iter().all(|v| type_and_number(&v.value)))
        })
        .max_by_key(|(at, l)| (l.distinct, *at))
        .map(|(at, _)| at);
    reading
        .positions
        .iter()
        .enumerate()
        .map(|(at, learned)| {
            if let Some(p) = profile {
                let position = &p.positions[at];
                return Proposed {
                    role: pick(&position.levels),
                    why: format!("{}: {}", p.name, position.kind),
                };
            }
            let (wanted, why) = if at + 1 == count {
                (&rules.last, "the last part of every name")
            } else if learned.distinct == 1 {
                (&rules.constant, "the same in every name")
            } else if machine == Some(at) {
                (&rules.typed, "letters for the type, digits for which one")
            } else if learned.distinct <= rules.few_values {
                (&rules.few, "a few values")
            } else {
                (&rules.other, "many values")
            };
            let role = pick(wanted);
            Proposed {
                why: if role.is_empty() {
                    String::new()
                } else {
                    why.to_owned()
                },
                role,
            }
        })
        .collect()
}
