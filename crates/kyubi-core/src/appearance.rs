//! Terminal-independent appearance document shared by file and form consumers.
use serde::{Deserialize, Serialize};

/// A terminal color or an exact RGB triplet; color never conveys permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AppearanceColor {
    /// RGB channels, each bounded by the u8 format.
    Rgb([u8; 3]),
    /// Portable named terminal color.
    Named(TerminalColor),
}
/// Portable terminal color names accepted by the appearance schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalColor {
    /// Terminal default.
    Default,
    /// Red.
    Red,
    /// Green.
    Green,
    /// Yellow.
    Yellow,
    /// Cyan.
    Cyan,
    /// Magenta.
    Magenta,
    /// Blue.
    Blue,
    /// White.
    White,
    /// Black.
    Black,
    /// Gray.
    Gray,
}
/// Severity and text styles, independent from activity-domain hues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SemanticColors {
    /// Successful evidence.
    pub positive: AppearanceColor,
    /// Warning or uncertain evidence.
    pub caution: AppearanceColor,
    /// Failed evidence.
    pub negative: AppearanceColor,
    /// Secondary labels and hints.
    pub muted: AppearanceColor,
    /// Primary values.
    pub text: AppearanceColor,
    /// Canvas.
    pub background: AppearanceColor,
}
/// Activity domains; independent from transport/vendor identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivityColors {
    /// Configuration.
    pub configure: [u8; 3],
    /// Incoming observations.
    pub ingress: [u8; 3],
    /// Publication.
    pub egress: [u8; 3],
    /// Audited writes and WAL append activity, labelled separately.
    pub writes: [u8; 3],
    /// Reads and model views.
    pub reads: [u8; 3],
    /// Ontology.
    pub ontology: [u8; 3],
}
/// Workspace-file-owned appearance; numeric operating policy stays separate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Appearance {
    /// App name.
    pub wordmark: String,
    /// Optional single-line artwork.
    pub logo: String,
    /// Terminal columns needed before artwork is displayed.
    pub logo_min_width: u16,
    /// Artwork RGB.
    pub logo_color: [u8; 3],
    /// Full app-bar background RGB.
    pub header_background: [u8; 3],
    /// Full app-bar foreground RGB.
    pub header_foreground: [u8; 3],
    /// Domain palette.
    pub colors: ActivityColors,
    /// Absent only in legacy documents; resolve from the owned asset on loading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic: Option<SemanticColors>,
}
impl Appearance {
    /// Refuse terminal control injection; file size admission belongs to the host.
    ///
    /// # Errors
    /// The wordmark is empty or the branding contains control characters.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.wordmark.trim().is_empty() {
            return Err("Appearance wordmark cannot be empty");
        }
        if self
            .wordmark
            .chars()
            .chain(self.logo.chars())
            .any(char::is_control)
        {
            return Err("Appearance branding must be single-line text without control characters");
        }
        Ok(())
    }
}
