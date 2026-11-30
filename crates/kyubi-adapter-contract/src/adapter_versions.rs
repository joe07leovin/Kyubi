//! Opaque labels and explicit version/representation declarations. No driver dispatch.

/// Failure while validating adapter versions.
#[derive(Debug, thiserror::Error)]
pub enum VersionError {
    /// An observation names a label absent from the package declaration.
    #[error("Undeclared peer version label: {0}")]
    UndeclaredLabel(String),

    /// Invalid peer version text.
    #[error("Invalid peer version text")]
    PeerText,
    /// Invalid package version declaration.
    #[error("Invalid package version declaration")]
    Declaration,
    /// Invalid or duplicate served representation.
    #[error("Invalid or duplicate served representation")]
    Representation,
    /// Duplicate peer version observation.
    #[error("Duplicate peer version observation")]
    DuplicateObservation,
    /// Missing peer version observation; report unannounced versions explicitly.
    #[error("Missing peer version observation; report unannounced versions explicitly")]
    MissingObservation,
    /// Peer {label} announced {version}; package accepts {accepted}.
    #[error("Peer {label} announced {version}; package accepts {accepted}")]
    UnsupportedPeer {
        /// Declared version label.
        label: String,
        /// Announced peer version.
        version: String,
        /// Rendered accepted tokens or range.
        accepted: String,
    },
    /// Package upgrade drops served level {level} / shape {shape}.
    #[error("Package upgrade drops served level {level} / shape {shape}")]
    DroppedRepresentation {
        /// Selected protocol level.
        level: String,
        /// Selected representation.
        shape: String,
    },
    /// Undeclared served level {level} / shape {shape}.
    #[error("Undeclared served level {level} / shape {shape}")]
    Selection {
        /// Selected protocol level.
        level: String,
        /// Selected representation.
        shape: String,
    },
}

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
/// The setting that names the format a package writes (`id@version`, one of its served shapes):
/// one setting per connection (hole 60).
pub const FORMAT: &str = "format";

/// Exact accepted tokens or inclusive dotted-numeric bounds, supplied by a package.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VersionRule {
    /// Human-readable, opaque identity of the far-side version.
    pub label: String,
    /// Exact accepted tokens; empty selects the numeric bounds instead.
    #[serde(default)]
    pub accepted: Vec<String>,
    /// Inclusive minimum dotted-numeric version.
    pub minimum: Option<String>,
    /// Inclusive maximum dotted-numeric version; absent means no upper bound.
    pub maximum: Option<String>,
}
/// One available destination representation, never permission to publish.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Served {
    /// Package-defined protocol level.
    pub level: String,
    /// Package-defined payload representation.
    pub shape: String,
}
/// Actual peer evidence. None explicitly means the peer announced no version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerVersion {
    /// Must name a version declaration in the reviewed package.
    pub label: String,
    /// Observed or successfully negotiated value, never a guessed release number.
    pub version: Option<String>,
}
/// Captured metadata for all installed package directions.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compatibility {
    /// Far-side versions the implementation supports.
    #[serde(default)]
    pub speaks: Vec<VersionRule>,
    /// Supported protocol-level/payload-shape combinations.
    #[serde(default)]
    pub serves: Vec<Served>,
    /// Settings an earlier version of this package saved that this version names otherwise:
    /// how each carries over. A site's saved settings are rewritten once, as a recorded upgrade
    /// revision ([`Self::carry`]); no reader ever takes the old name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carries: Vec<Carry>,
    /// The earlier versions of this package whose connections move onto this one (its declared
    /// upgrade path): at start each such connection is carried ([`Self::carry`]) and re-pinned
    /// here, as a recorded upgrade revision; a chain of versions is walked one step at a time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upgrades_from: Vec<String>,
}

/// The settings the adapter contract itself renamed (`config/setting-carries.toml`): every
/// package whose set-up took a rename carries it ([`Compatibility::carry`]), with no code of its
/// own.
///
/// # Errors
/// The shipped document does not read.
pub fn contract_carries() -> Result<Vec<Carry>, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Document {
        carries: Vec<Carry>,
    }
    // Read on each use (a few lines), never held as process-wide state.
    toml::from_str::<Document>(include_str!("../../../config/setting-carries.toml"))
        .map(|document| document.carries)
        .map_err(|e| format!("the contract's setting renames do not read: {e}"))
}

/// One setting an earlier version saved, and what this version makes of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Carry {
    /// The setting as it was saved.
    pub setting: String,
    /// The setting it is now; none: it is no longer a setting (its meaning moved elsewhere,
    /// said in `why`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// Each saved value and the value it is now; empty: the value carries unchanged. A saved
    /// value not listed does not carry, and is named.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, String>,
    /// Why, in words, for the revision's record.
    pub why: String,
}
fn token(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}
fn numeric(value: &str) -> Option<Vec<u64>> {
    value.split('.').map(|part| part.parse().ok()).collect()
}
/// Two dotted-numeric versions in order; `None` when either is not one.
#[must_use]
pub fn compare_versions(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    compare(a, b)
}
fn compare(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    let mut a = numeric(a)?;
    let mut b = numeric(b)?;
    let width = a.len().max(b.len());
    a.resize(width, 0); // Missing dotted components are structural zeroes.
    b.resize(width, 0);
    Some(a.cmp(&b))
}
impl PeerVersion {
    /// Reject control-bearing text before status/error presentation.
    ///
    /// # Errors
    /// The label or announced version is empty or contains controls.
    pub fn validate(&self) -> Result<(), VersionError> {
        if !token(&self.label) || self.version.as_ref().is_some_and(|v| !token(v)) {
            return Err(VersionError::PeerText);
        }
        Ok(())
    }
}
impl VersionRule {
    fn accepts(&self, value: &str) -> bool {
        if !self.accepted.is_empty() {
            return self.accepted.iter().any(|allowed| allowed == value);
        }
        numeric(value).is_some()
            && self
                .minimum
                .as_ref()
                .is_none_or(|minimum| compare(value, minimum).is_some_and(|o| !o.is_lt()))
            && self
                .maximum
                .as_ref()
                .is_none_or(|maximum| compare(value, maximum).is_some_and(|o| !o.is_gt()))
    }
}
impl Compatibility {
    /// `draft` as this version names its settings (`setup`, the package's set-up), with what
    /// changed in words for the upgrade revision; `None` when it holds no setting an earlier
    /// version saved otherwise. The package's own `carries` apply, and every rename the contract
    /// made ([`contract_carries`]) that this set-up took.
    ///
    /// # Errors
    /// A saved value this version does not carry (named with its setting), a setting carried
    /// onto one the draft already holds, or the contract's renames do not read.
    pub fn carry(
        &self,
        setup: &crate::connection_setup::SetupAdapter,
        draft: &crate::connection_setup::SetupDraft,
    ) -> Result<Option<(crate::connection_setup::SetupDraft, Vec<String>)>, String> {
        let names = |id: &str| setup.fields.iter().any(|field| field.id == id);
        // The contract's own renames apply to every package whose set-up took them (names the
        // new setting, no longer the old); the package's own carry of a setting decides it.
        let renamed = contract_carries()?;
        let shared = renamed.iter().filter(|carry| {
            !self.carries.iter().any(|own| own.setting == carry.setting)
                && !names(&carry.setting)
                && carry.to.as_deref().is_none_or(names)
        });
        let mut out = draft.clone();
        let mut said = Vec::new();
        for carry in self.carries.iter().chain(shared) {
            let Some(old) = out.values.remove(&carry.setting) else {
                continue;
            };
            let new = if carry.values.is_empty() {
                old.clone()
            } else {
                match carry.values.get(&old) {
                    Some(new) => new.clone(),
                    // A setting carried onto itself (a value this version renamed): any other
                    // saved value is already this version's, and stays as it is.
                    None if carry.to.as_deref() == Some(carry.setting.as_str()) => {
                        out.values.insert(carry.setting.clone(), old);
                        continue;
                    }
                    None => {
                        return Err(format!(
                            "saved setting `{}` = `{old}` does not carry into this version",
                            carry.setting
                        ));
                    }
                }
            };
            match &carry.to {
                Some(to) => {
                    if out.values.insert(to.clone(), new.clone()).is_some() {
                        return Err(format!(
                            "saved setting `{}` carries onto `{to}`, which is saved too",
                            carry.setting
                        ));
                    }
                    said.push(format!(
                        "`{}` = `{old}` is now `{to}` = `{new}` ({})",
                        carry.setting, carry.why
                    ));
                }
                None => said.push(format!(
                    "`{}` = `{old}` is no longer a setting ({})",
                    carry.setting, carry.why
                )),
            }
        }
        Ok((!said.is_empty()).then_some((out, said)))
    }
    /// Preserve legacy manifest bytes when no version metadata was declared.
    pub fn is_empty(&self) -> bool {
        self.speaks.is_empty()
            && self.serves.is_empty()
            && self.carries.is_empty()
            && self.upgrades_from.is_empty()
    }
    /// Validate declarations without interpreting any label or driver name.
    ///
    /// # Errors
    /// A version rule or served representation is invalid or duplicated.
    pub fn validate(&self) -> Result<(), VersionError> {
        let mut labels = std::collections::BTreeSet::new();
        for rule in &self.speaks {
            if !token(&rule.label)
                || !labels.insert(&rule.label)
                || rule.accepted.iter().any(|value| !token(value))
                || (!rule.accepted.is_empty() && (rule.minimum.is_some() || rule.maximum.is_some()))
                || (rule.accepted.is_empty() && rule.minimum.is_none() && rule.maximum.is_none())
                || rule
                    .minimum
                    .iter()
                    .chain(rule.maximum.iter())
                    .any(|v| numeric(v).is_none())
                || matches!((&rule.minimum, &rule.maximum), (Some(min), Some(max)) if compare(min, max).is_some_and(|o| o.is_gt()))
            {
                return Err(VersionError::Declaration);
            }
        }
        let mut combinations = std::collections::BTreeSet::new();
        for served in &self.serves {
            if !token(&served.level)
                || !token(&served.shape)
                || !combinations.insert((&served.level, &served.shape))
            {
                return Err(VersionError::Representation);
            }
        }
        if self.upgrades_from.iter().any(|version| !token(version)) {
            return Err(VersionError::Declaration);
        }
        Ok(())
    }
    /// Require one honest observation for each declaration, including unknowns.
    ///
    /// # Errors
    /// An observation is missing, duplicated, undeclared, malformed, or outside the supported range.
    pub fn check_peer(&self, observations: &[PeerVersion]) -> Result<(), VersionError> {
        self.validate()?;
        let mut seen = std::collections::BTreeSet::new();
        for peer in observations {
            if !token(&peer.label) || peer.version.as_ref().is_some_and(|v| !token(v)) {
                return Err(VersionError::PeerText);
            }
            let rule = self
                .speaks
                .iter()
                .find(|rule| rule.label == peer.label)
                .ok_or_else(|| VersionError::UndeclaredLabel(peer.label.clone()))?;
            if !seen.insert(&peer.label) {
                return Err(VersionError::DuplicateObservation);
            }
            if let Some(version) = &peer.version
                && (!token(version) || !rule.accepts(version))
            {
                let accepted = if !rule.accepted.is_empty() {
                    rule.accepted.join(", ")
                } else {
                    match (&rule.minimum, &rule.maximum) {
                        (Some(min), Some(max)) => format!("from {min} through {max}, inclusive"),
                        (Some(min), None) => format!("{min} or newer"),
                        (None, Some(max)) => format!("{max} or older"),
                        (None, None) => String::new(),
                    }
                };
                return Err(VersionError::UnsupportedPeer {
                    label: peer.label.clone(),
                    version: version.clone(),
                    accepted,
                });
            }
        }
        if seen.len() != self.speaks.len() {
            return Err(VersionError::MissingObservation);
        }
        Ok(())
    }
    /// A protocol without a version announcement must not invent evidence.
    pub fn unannounced(&self) -> Vec<PeerVersion> {
        self.speaks
            .iter()
            .map(|rule| PeerVersion {
                label: rule.label.clone(),
                version: None,
            })
            .collect()
    }
    /// An upgrade may add representations, but must not remove a declared one.
    ///
    /// # Errors
    /// The new declaration drops a previously served representation.
    pub fn preserves(&self, previous: &Self) -> Result<(), VersionError> {
        for served in &previous.serves {
            // A shape this version carries saved connections off, onto one it serves at the
            // same level, is kept: those connections still load.
            let carried = self.carries.iter().any(|carry| {
                carry.to.as_deref() == Some(FORMAT)
                    && carry.values.get(&served.shape).is_some_and(|shape| {
                        self.serves
                            .iter()
                            .any(|now| now.level == served.level && &now.shape == shape)
                    })
            });
            if !self.serves.contains(served) && !carried {
                return Err(VersionError::DroppedRepresentation {
                    level: served.level.clone(),
                    shape: served.shape.clone(),
                });
            }
        }
        Ok(())
    }
    /// The formats this package serves (`id@version`), in the order its setup offers them.
    #[must_use]
    pub fn formats(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for served in &self.serves {
            if !out.contains(&served.shape) {
                out.push(served.shape.clone());
            }
        }
        out
    }
    /// Admit the exact combination selected by the operator, defaulting only to
    /// the declaration's first combination for an existing unselected setup.
    ///
    /// # Errors
    /// The selected level and shape are not declared by the package.
    pub fn check_selection(
        &self,
        settings: &crate::connection_setup::SetupDraft,
    ) -> Result<(), VersionError> {
        let Some(default) = self.serves.first() else {
            return Ok(());
        };
        let level = settings
            .values
            .get("protocol_level")
            .unwrap_or(&default.level);
        let shape = settings.values.get(FORMAT).unwrap_or(&default.shape);
        if !self
            .serves
            .iter()
            .any(|served| &served.level == level && &served.shape == shape)
        {
            return Err(VersionError::Selection {
                level: level.clone(),
                shape: shape.clone(),
            });
        }
        Ok(())
    }
    /// Populate the ordinary typed setup form directly from offered metadata.
    pub fn setup(
        &self,
        mut setup: crate::connection_setup::SetupAdapter,
    ) -> crate::connection_setup::SetupAdapter {
        use crate::connection_setup::{SetupField, SetupOption, SetupValueKind};
        for (id, label, values) in [
            (
                "protocol_level",
                "Protocol level",
                self.serves.iter().map(|v| &v.level).collect::<Vec<_>>(),
            ),
            (
                FORMAT,
                "Format",
                self.serves.iter().map(|v| &v.shape).collect(),
            ),
        ] {
            if values.is_empty() {
                continue;
            }
            let default = values[0].clone();
            let unique = values
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>();
            let Some(max_bytes) = unique
                .iter()
                .map(|v| v.len())
                .max()
                .and_then(std::num::NonZeroUsize::new)
            else {
                continue;
            };
            setup.fields.push(SetupField {
                essential: None,
                draft: None,
                id: id.into(),
                label: label.into(),
                help: "Choose a representation declared by this installed package".into(),
                required: false,
                max_bytes,
                default: Some(default),
                kind: SetupValueKind::Choice {
                    options: unique
                        .into_iter()
                        .map(|v| SetupOption {
                            value: v.clone(),
                            label: v.clone(),
                        })
                        .collect(),
                },
                apply: None,
            });
        }
        setup
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn declared() -> Compatibility {
        Compatibility {
            speaks: vec![VersionRule {
                label: "fixture".into(),
                accepted: vec![],
                minimum: Some("1.2".into()),
                maximum: Some("2.0".into()),
            }],
            serves: vec![Served {
                level: "first".into(),
                shape: "original".into(),
            }],
            carries: vec![],
            upgrades_from: vec![],
        }
    }
    #[test]
    fn opaque_peer_versions_are_checked_with_an_actionable_cause() {
        let declaration = declared();
        for version in ["1.2.0", "1.9", "2.0"] {
            assert!(
                declaration
                    .check_peer(&[PeerVersion {
                        label: "fixture".into(),
                        version: Some(version.into())
                    }])
                    .is_ok()
            );
        }
        let cause = declaration
            .check_peer(&[PeerVersion {
                label: "fixture".into(),
                version: Some("3.0".into()),
            }])
            .unwrap_err();
        assert!(
            cause.to_string().contains("3.0")
                && cause.to_string().contains("2.0")
                && cause.to_string().contains("fixture")
        );
        assert!(declaration.check_peer(&declaration.unannounced()).is_ok());
        assert!(
            declaration
                .check_peer(&[PeerVersion {
                    label: "fixture".into(),
                    version: Some("\u{1b}[31m".into())
                }])
                .unwrap_err()
                .to_string()
                .contains("Invalid peer")
        );
    }
    #[test]
    fn added_shapes_are_allowed_but_dropped_shapes_and_undeclared_choices_are_refused() {
        let previous = declared();
        let mut next = previous.clone();
        next.serves.push(Served {
            level: "next".into(),
            shape: "additional".into(),
        });
        assert!(next.preserves(&previous).is_ok());
        assert!(
            previous
                .preserves(&next)
                .unwrap_err()
                .to_string()
                .contains("additional")
        );
        let settings = crate::connection_setup::SetupDraft {
            adapter: "fixture".into(),
            values: [(FORMAT.into(), "undeclared".into())].into(),
        };
        assert!(
            next.check_selection(&settings)
                .unwrap_err()
                .to_string()
                .contains("undeclared")
        );
    }

    /// A saved setting an earlier version named otherwise carries once: renamed with its value
    /// mapped, or dropped, each said; a value the package does not carry is refused and named;
    /// a draft with nothing to carry is left alone.
    #[test]
    fn saved_settings_carry_by_the_package_data_or_are_refused_by_name() {
        let declared = Compatibility {
            carries: vec![
                Carry {
                    setting: "payload_shape".into(),
                    to: Some(FORMAT.into()),
                    values: [("old@2".into(), "new@2".into())].into(),
                    why: "one format".into(),
                },
                Carry {
                    setting: "layout".into(),
                    to: None,
                    values: BTreeMap::new(),
                    why: "the format says".into(),
                },
            ],
            ..declared()
        };
        let draft = |values: &[(&str, &str)]| crate::connection_setup::SetupDraft {
            adapter: "fixture".into(),
            values: values
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        };
        let saved = draft(&[
            ("payload_shape", "old@2"),
            ("layout", "shipped"),
            ("topic", "t"),
        ]);
        let setup = declared.setup(blank());
        let (carried, said) = declared.carry(&setup, &saved).unwrap().unwrap();
        assert_eq!(carried, draft(&[(FORMAT, "new@2"), ("topic", "t")]));
        assert_eq!(said.len(), 2);
        assert!(said[0].contains("`payload_shape` = `old@2` is now `format` = `new@2`"));
        assert!(said[1].contains("`layout` = `shipped` is no longer a setting"));
        assert_eq!(
            declared.carry(&setup, &carried).unwrap(),
            None,
            "carried once"
        );
        let unknown = declared
            .carry(&setup, &draft(&[("payload_shape", "sealed@1")]))
            .unwrap_err();
        assert!(
            unknown.contains("`payload_shape` = `sealed@1`"),
            "{unknown}"
        );
        let both = declared
            .carry(
                &setup,
                &draft(&[("payload_shape", "old@2"), (FORMAT, "new@2")]),
            )
            .unwrap_err();
        assert!(both.contains("which is saved too"), "{both}");
    }

    fn blank() -> crate::connection_setup::SetupAdapter {
        crate::connection_setup::SetupAdapter {
            device_identity: vec![],
            id: "fixture".into(),
            label: "Fixture".into(),
            description: "Fixture".into(),
            fields: vec![],
            actions: vec![],
        }
    }

    /// The contract's own rename (`payload_shape` to `format`) carries on a package that
    /// declares no carry of its own, from the contract's data, value unchanged; a set-up that
    /// still names the old setting is left alone.
    #[test]
    fn the_contracts_renames_carry_on_every_package_whose_setup_took_them() {
        let renamed = contract_carries().unwrap();
        assert!(
            renamed
                .iter()
                .any(|c| c.setting == "payload_shape" && c.to.as_deref() == Some(FORMAT)),
            "{renamed:?}"
        );
        let declared = declared();
        assert!(declared.carries.is_empty());
        let saved = crate::connection_setup::SetupDraft {
            adapter: "fixture".into(),
            values: [
                ("protocol_level".into(), "first".into()),
                ("payload_shape".into(), "original".into()),
            ]
            .into(),
        };
        let setup = declared.setup(blank());
        let (carried, said) = declared.carry(&setup, &saved).unwrap().unwrap();
        assert_eq!(carried.values[FORMAT], "original");
        assert!(!carried.values.contains_key("payload_shape"));
        assert!(said[0].contains("`payload_shape` = `original` is now `format`"));
        setup.validate_draft_details(&carried).unwrap();
        declared.check_selection(&carried).unwrap();
        // A set-up that still names the old setting did not take the rename.
        let mut old = blank();
        old.fields = setup.fields.clone();
        for field in &mut old.fields {
            if field.id == FORMAT {
                field.id = "payload_shape".into();
            }
        }
        assert_eq!(declared.carry(&old, &saved).unwrap(), None);
    }

    /// A shape an upgrade stops serving is kept when the upgrade carries saved connections off
    /// it onto a shape it serves at the same level; otherwise the upgrade is refused.
    #[test]
    fn a_dropped_shape_the_upgrade_carries_is_preserved() {
        let previous = declared();
        let mut next = Compatibility {
            serves: vec![Served {
                level: "first".into(),
                shape: "renamed@1".into(),
            }],
            ..declared()
        };
        assert!(next.preserves(&previous).is_err());
        next.carries.push(Carry {
            setting: "payload_shape".into(),
            to: Some(FORMAT.into()),
            values: [("original".into(), "renamed@1".into())].into(),
            why: "renamed".into(),
        });
        next.preserves(&previous).unwrap();
        // Carried onto a shape served at another level only: not kept.
        next.serves[0].level = "second".into();
        assert!(next.preserves(&previous).is_err());
    }

    /// A format value this version renamed carries onto the same setting once; a value it
    /// already serves stays as it is, with no upgrade said.
    #[test]
    fn a_renamed_format_value_carries_onto_the_same_setting_and_a_current_one_stays() {
        let mut next = declared();
        next.carries.push(Carry {
            setting: FORMAT.into(),
            to: Some(FORMAT.into()),
            values: [("old-shape".into(), "original".into())].into(),
            why: "versioned".into(),
        });
        let setup = next.setup(blank());
        let draft = |value: &str| crate::connection_setup::SetupDraft {
            adapter: "fixture".into(),
            values: [(FORMAT.into(), value.into())].into(),
        };
        let (carried, said) = next.carry(&setup, &draft("old-shape")).unwrap().unwrap();
        assert_eq!(carried.values[FORMAT], "original");
        assert_eq!(said.len(), 1);
        assert_eq!(next.carry(&setup, &draft("original")).unwrap(), None);
    }
}
