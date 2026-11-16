//! Opaque labels and explicit version/representation declarations. No driver dispatch.
use serde::{Deserialize, Serialize};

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
}
fn token(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}
fn numeric(value: &str) -> Option<Vec<u64>> {
    value.split('.').map(|part| part.parse().ok()).collect()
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
    pub fn validate(&self) -> Result<(), String> {
        if !token(&self.label) || self.version.as_ref().is_some_and(|v| !token(v)) {
            return Err("Invalid peer version text".into());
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
    /// Preserve legacy manifest bytes when no version metadata was declared.
    pub fn is_empty(&self) -> bool {
        self.speaks.is_empty() && self.serves.is_empty()
    }
    /// Validate declarations without interpreting any label or driver name.
    ///
    /// # Errors
    /// A version rule or served representation is invalid or duplicated.
    pub fn validate(&self) -> Result<(), String> {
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
                return Err("Invalid package version declaration".into());
            }
        }
        let mut combinations = std::collections::BTreeSet::new();
        for served in &self.serves {
            if !token(&served.level)
                || !token(&served.shape)
                || !combinations.insert((&served.level, &served.shape))
            {
                return Err("Invalid or duplicate served representation".into());
            }
        }
        Ok(())
    }
    /// Require one honest observation for each declaration, including unknowns.
    ///
    /// # Errors
    /// An observation is missing, duplicated, undeclared, malformed, or outside the supported range.
    pub fn check_peer(&self, observations: &[PeerVersion]) -> Result<(), String> {
        self.validate()?;
        let mut seen = std::collections::BTreeSet::new();
        for peer in observations {
            if !token(&peer.label) || peer.version.as_ref().is_some_and(|v| !token(v)) {
                return Err("Invalid peer version text".into());
            }
            let rule = self
                .speaks
                .iter()
                .find(|rule| rule.label == peer.label)
                .ok_or_else(|| format!("Undeclared peer version label: {}", peer.label))?;
            if !seen.insert(&peer.label) {
                return Err("Duplicate peer version observation".into());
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
                return Err(format!(
                    "Peer {} announced {}; package accepts {accepted}",
                    peer.label, version
                ));
            }
        }
        if seen.len() != self.speaks.len() {
            return Err(
                "Missing peer version observation; report unannounced versions explicitly".into(),
            );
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
    pub fn preserves(&self, previous: &Self) -> Result<(), String> {
        for served in &previous.serves {
            if !self.serves.contains(served) {
                return Err(format!(
                    "Package upgrade drops served level {} / shape {}",
                    served.level, served.shape
                ));
            }
        }
        Ok(())
    }
    /// Admit the exact combination selected by the operator, defaulting only to
    /// the declaration's first combination for an existing unselected setup.
    ///
    /// # Errors
    /// The selected level and shape are not declared by the package.
    pub fn check_selection(
        &self,
        settings: &crate::connection_setup::SetupDraft,
    ) -> Result<(), String> {
        let Some(default) = self.serves.first() else {
            return Ok(());
        };
        let level = settings
            .values
            .get("protocol_level")
            .unwrap_or(&default.level);
        let shape = settings
            .values
            .get("payload_shape")
            .unwrap_or(&default.shape);
        if !self
            .serves
            .iter()
            .any(|served| &served.level == level && &served.shape == shape)
        {
            return Err(format!("Undeclared served level {level} / shape {shape}"));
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
                "payload_shape",
                "Payload shape",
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
        assert!(cause.contains("3.0") && cause.contains("2.0") && cause.contains("fixture"));
        assert!(declaration.check_peer(&declaration.unannounced()).is_ok());
        assert!(
            declaration
                .check_peer(&[PeerVersion {
                    label: "fixture".into(),
                    version: Some("\u{1b}[31m".into())
                }])
                .unwrap_err()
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
                .contains("additional")
        );
        let settings = crate::connection_setup::SetupDraft {
            adapter: "fixture".into(),
            values: [("payload_shape".into(), "undeclared".into())].into(),
        };
        assert!(
            next.check_selection(&settings)
                .unwrap_err()
                .contains("undeclared")
        );
    }
}
