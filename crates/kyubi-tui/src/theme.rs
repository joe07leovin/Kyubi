//! Terminal presentation policy: status vocabulary, ANSI colours and fallbacks.

use kyubi_context::mapping_confidence::Confidence;
use kyubi_context::mapping_rules::MappingStatus;
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::border;
use unicode_width::UnicodeWidthStr;

/// Semantic ANSI palette shared by every terminal screen.
/// The terminal owns exact RGB values; no true-colour support is required.
pub struct Palette;
impl Palette {
    /// Main canvas.
    pub const BACKGROUND: Color = Color::Reset;
    /// Primary text.
    pub const TEXT: Color = Color::Reset;
    /// Section headings and key facts.
    pub const HEADING: Color = Color::Reset;
    /// Navigation, borders and interactive emphasis.
    pub const ACCENT: Color = Color::Cyan;
    /// Confirmed or high-confidence evidence.
    pub const POSITIVE: Color = Color::Green;
    /// Uncertainty and warnings.
    pub const CAUTION: Color = Color::Yellow;
    /// Rejected mappings and failures.
    pub const NEGATIVE: Color = Color::Red;
}

/// Configurable branding and RGB palette for the application shell.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(skip)]
    pub(crate) inspection: kyubi_adapter_contract::configuration::InspectionPolicy,
    #[serde(skip, default = "default_ui_policy")]
    pub(crate) policy: kyubi_adapter_contract::configuration::UiPolicy,
    #[serde(flatten)]
    appearance: kyubi_presentation::appearance::Appearance,
}

pub(crate) use kyubi_presentation::appearance::ActivityColors;
impl std::ops::Deref for Settings {
    type Target = kyubi_presentation::appearance::Appearance;
    fn deref(&self) -> &Self::Target {
        &self.appearance
    }
}

impl Settings {
    /// Capture read-only inspection policy at terminal startup; saves require reopen.
    pub fn with_inspection(
        mut self,
        policy: kyubi_adapter_contract::configuration::InspectionPolicy,
    ) -> Self {
        self.inspection = policy;
        self
    }

    /// Inject one validated host snapshot; no database access occurs in rendering.
    pub fn with_policy(mut self, policy: kyubi_adapter_contract::configuration::UiPolicy) -> Self {
        self.policy = policy;
        self
    }
    /// Immutable behavior captured for this terminal session.
    pub fn policy(&self) -> kyubi_adapter_contract::configuration::UiPolicy {
        self.policy
    }
    /// Parse a complete terminal settings file.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut value: Self = toml::from_str(text).map_err(|e| format!("{e}"))?;
        value.appearance.validate().map_err(str::to_owned)?;
        if value.appearance.semantic.is_none() {
            value.appearance.semantic = Self::default().appearance.semantic;
        }
        Ok(value)
    }
}

const DEFAULT_SETTINGS: &str = include_str!("../../../config/tui.toml");
pub(crate) fn default_ui_policy() -> kyubi_adapter_contract::configuration::UiPolicy {
    #[derive(serde::Deserialize)]
    struct Seed {
        ui: kyubi_adapter_contract::configuration::UiPolicy,
    }
    #[allow(
        clippy::expect_used,
        reason = "the complete shipped policy is checked by configuration gates"
    )]
    toml::from_str::<Seed>(include_str!("../../../config/runtime-defaults.toml"))
        .expect("valid UI bootstrap policy")
        .ui
}

impl Default for Settings {
    fn default() -> Self {
        bundled_settings().clone()
    }
}

// Cache only the immutable compiled bootstrap asset, never a workspace's live
// settings. Theme construction also serves the standalone legacy review renderer.
#[allow(
    clippy::expect_used,
    reason = "bundled appearance is checked by theme tests"
)]
fn bundled_settings() -> &'static Settings {
    static ASSET: std::sync::OnceLock<Settings> = std::sync::OnceLock::new();
    ASSET.get_or_init(|| toml::from_str(DEFAULT_SETTINGS).expect("valid bundled TUI settings"))
}

pub(crate) fn rgb([r, g, b]: [u8; 3]) -> Color {
    Color::Rgb(r, g, b)
}

fn color(value: kyubi_presentation::appearance::AppearanceColor) -> Color {
    use kyubi_presentation::appearance::{AppearanceColor, TerminalColor};
    match value {
        AppearanceColor::Rgb(value) => rgb(value),
        AppearanceColor::Named(value) => match value {
            TerminalColor::Default => Color::Reset,
            TerminalColor::Red => Color::Red,
            TerminalColor::Green => Color::Green,
            TerminalColor::Yellow => Color::Yellow,
            TerminalColor::Cyan => Color::Cyan,
            TerminalColor::Magenta => Color::Magenta,
            TerminalColor::Blue => Color::Blue,
            TerminalColor::White => Color::White,
            TerminalColor::Black => Color::Black,
            TerminalColor::Gray => Color::Gray,
        },
    }
}

/// Terminal presentation capabilities; no review decisions live here.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    /// Whether ANSI colours are disabled.
    pub no_color: bool,
    /// Whether Unicode decorations are supported.
    pub utf8: bool,
    /// Private-use glyphs are enabled only with an explicitly selected Nerd Font.
    pub nerd_icons: bool,
    pub(crate) focus_enabled: bool,
    accent: Color,
    semantic: kyubi_presentation::appearance::SemanticColors,
}

impl Theme {
    /// Builds a theme; a non-UTF-8 terminal is always monochrome.
    #[allow(
        clippy::expect_used,
        reason = "bundled appearance is checked by theme tests"
    )]
    pub fn new(no_color: bool, utf8: bool) -> Self {
        Self {
            no_color: no_color || !utf8,
            utf8,
            nerd_icons: false,
            focus_enabled: true,
            accent: rgb(bundled_settings().colors.configure),
            semantic: bundled_settings()
                .semantic
                .expect("bundled semantic colors"),
        }
    }

    /// Capture deployment appearance once; no reads occur during rendering.
    pub fn with_settings(mut self, settings: &Settings) -> Self {
        self.accent = rgb(settings.colors.configure);
        if let Some(semantic) = settings.semantic {
            self.semantic = semantic;
        }
        self
    }
    /// Modal ownership suppresses the underlying keyboard-focus outline.
    pub(crate) fn without_focus(mut self) -> Self {
        self.focus_enabled = false;
        self
    }
    /// Select an activity hue while retaining independent severity tokens.
    pub fn with_accent(mut self, color: [u8; 3]) -> Self {
        self.accent = rgb(color);
        self
    }
    fn colour(self, colour: Color) -> Style {
        if self.no_color {
            Style::default()
        } else {
            Style::default().fg(colour)
        }
    }

    /// Consistent canvas, while respecting NO_COLOR and monochrome terminals.
    pub fn surface(self) -> Style {
        if self.no_color {
            Style::default()
        } else {
            Style::default()
                .fg(color(self.semantic.text))
                .bg(color(self.semantic.background))
        }
    }
    /// Section headings use weight as well as colour.
    pub fn heading(self) -> Style {
        self.accent().add_modifier(Modifier::BOLD)
    }
    /// Selection is visible in both coloured and monochrome terminals.
    pub fn selection(self) -> Style {
        self.accent()
            .add_modifier(Modifier::REVERSED | Modifier::BOLD)
    }
    /// Shared border and title accent.
    pub fn accent(self) -> Style {
        self.colour(self.accent)
    }
    /// Header/footer bar, with non-colour emphasis retained.
    pub fn bar(self) -> Style {
        if self.no_color {
            Style::default().add_modifier(Modifier::BOLD | Modifier::REVERSED)
        } else {
            self.surface().add_modifier(Modifier::BOLD)
        }
    }
    /// Opt in to Nerd Font glyphs without changing the default portable theme.
    pub fn with_nerd_icons(mut self, enabled: bool) -> Self {
        self.nerd_icons = enabled && self.utf8;
        self
    }
    /// Semantic tree glyphs from the Nerd Fonts Font Awesome set.
    pub fn tree_icon(self, depth: usize) -> &'static str {
        if !self.nerd_icons {
            return "";
        }
        match depth {
            0 => "\u{f1e6} ",
            1 => "\u{f1ad} ",
            2 => "\u{f07b} ",
            3 => "\u{f1b3} ",
            _ => "\u{f1b2} ",
        }
    }
    /// Warnings remain distinct without colour through their text.
    pub fn warning(self) -> Style {
        self.colour(color(self.semantic.caution))
    }
    /// Successful operations share the positive semantic colour.
    pub fn success(self) -> Style {
        self.colour(color(self.semantic.positive))
    }
    /// Failures remain distinct without colour through their text.
    pub fn failure(self) -> Style {
        self.colour(color(self.semantic.negative))
    }
    /// Low-priority hints and empty values.
    pub fn dim(self) -> Style {
        self.colour(color(self.semantic.muted))
            .add_modifier(Modifier::DIM)
    }
    /// A labelled connection chip; unavailable evidence cannot masquerade as Up.
    pub fn link_label(
        self,
        state: Option<kyubi_adapter_contract::operations::LinkState>,
        fresh: bool,
    ) -> String {
        use kyubi_adapter_contract::operations::LinkState;
        let (icon, ascii, label) = if !fresh {
            ("◌", "?", "Stale")
        } else {
            match state {
                Some(LinkState::Up) => ("●", "*", "Up"),
                Some(LinkState::Connecting) => ("◐", "~", "Connecting"),
                Some(LinkState::Down) => ("●", "x", "Down"),
                Some(LinkState::Closed) => ("●", "x", "Closed"),
                Some(LinkState::Failed) => ("●", "x", "Failed"),
                None => ("◌", "?", "Unavailable"),
            }
        };
        format!("{} {label}", if self.utf8 { icon } else { ascii })
    }
    /// Pad a selected line to the panel edge using display cells, not byte count.
    pub(crate) fn row(self, text: &str, width: usize) -> String {
        let clipped = self.fit(text, width);
        let padding = width.saturating_sub(clipped.width());
        format!("{clipped}{}", " ".repeat(padding))
    }
    /// A row edited in this review session.
    pub fn edited(self) -> Style {
        self.colour(self.accent)
    }
    /// The effective status, never an adapter-specific status string.
    pub fn status(self, status: MappingStatus) -> Style {
        self.colour(match status {
            MappingStatus::Confirmed => color(self.semantic.positive),
            MappingStatus::Ignore => color(self.semantic.negative),
            MappingStatus::Suggested => color(self.semantic.caution),
        })
    }
    /// Adapter-observed session health; independent of mapping review decisions.
    pub fn link(self, state: Option<kyubi_adapter_contract::operations::LinkState>) -> Style {
        use kyubi_adapter_contract::operations::LinkState::*;
        match state {
            Some(Up) => self.colour(color(self.semantic.positive)),
            Some(Down | Failed) => self.failure(),
            Some(Connecting) => self.warning(),
            Some(Closed) | None => self.dim(),
        }
    }
    /// Confidence uses the same green/yellow/red progression.
    pub fn confidence(self, text: &str) -> Style {
        match Confidence::parse(text) {
            Some(Confidence::High) => self.colour(color(self.semantic.positive)),
            Some(Confidence::Medium) => self.colour(color(self.semantic.caution)),
            Some(Confidence::Low) => self.colour(color(self.semantic.negative)),
            None => self.dim(),
        }
    }
    /// Icon plus the one shared user-facing status label.
    pub fn status_text(self, status: MappingStatus) -> String {
        let icon = match (self.utf8, status) {
            (true, MappingStatus::Confirmed) => "✓",
            (true, MappingStatus::Ignore) => "✗",
            (true, MappingStatus::Suggested) => "?",
            (false, MappingStatus::Confirmed) => "[Y]",
            (false, MappingStatus::Ignore) => "[N]",
            (false, MappingStatus::Suggested) => "[?]",
        };
        format!("{icon} {}", status_label(status))
    }
    /// An explicit empty-value marker.
    pub fn empty(self) -> &'static str {
        if self.utf8 { "—" } else { "-" }
    }
    /// Portable disclosure controls for hierarchy branches.
    pub fn chevron(self, expanded: bool) -> &'static str {
        match (self.utf8, expanded) {
            (true, true) => "▾",
            (true, false) => "▸",
            (false, true) => "v",
            (false, false) => ">",
        }
    }
    /// A hierarchy leaf without requiring an icon font.
    pub fn leaf(self) -> &'static str {
        if self.utf8 { "·" } else { "-" }
    }
    /// Header rule character.
    pub fn rule(self) -> &'static str {
        if self.utf8 { "─" } else { "-" }
    }
    /// Borders remain readable in an ASCII locale.
    pub fn borders(self) -> border::Set<'static> {
        if self.utf8 {
            border::ROUNDED
        } else {
            border::Set {
                top_left: "+",
                top_right: "+",
                bottom_left: "+",
                bottom_right: "+",
                vertical_left: "|",
                vertical_right: "|",
                horizontal_top: "-",
                horizontal_bottom: "-",
            }
        }
    }
    /// Clip a single line by terminal display width, never by byte offset.
    pub fn fit(self, text: &str, width: usize) -> String {
        let text: String = text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        if text.width() <= width {
            return text;
        }
        let ellipsis = if self.utf8 { "…" } else { "..." };
        if width < ellipsis.width() {
            return ".".repeat(width);
        }
        let budget = width - ellipsis.width();
        let mut out = String::new();
        for c in text.chars() {
            out.push(c);
            if out.width() > budget {
                out.pop();
                break;
            }
        }
        out.push_str(ellipsis);
        out
    }
    /// Classify existing diagnostic messages without changing their content.
    pub fn message(self, text: &str) -> Style {
        let lower = text.to_ascii_lowercase();
        if lower.contains("failed") || lower.contains("cannot") || lower.contains("invalid") {
            self.failure()
        } else if lower.contains("changed on disk") || lower.contains("warning") {
            self.warning()
        } else {
            self.dim()
        }
    }
}

/// User-facing labels are defined once; storage spellings remain unchanged.
pub fn status_label(status: MappingStatus) -> &'static str {
    match status {
        MappingStatus::Confirmed => "Yes",
        MappingStatus::Ignore => "No",
        MappingStatus::Suggested => "Not sure",
    }
}

/// Whether the selected locale is UTF-8. Unset locale defaults to modern UTF-8.
pub fn utf8_locale() -> bool {
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .filter_map(std::env::var_os)
        .find(|s| !s.is_empty());
    locale.is_none_or(|s| s.to_str().is_some_and(locale_is_utf8))
}

fn locale_is_utf8(locale: &str) -> bool {
    locale
        .to_ascii_lowercase()
        .replace('-', "")
        .contains("utf8")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipping_handles_wide_combining_and_multibyte_names() {
        let t = Theme::new(false, true);
        for text in [
            "槽温度測定装置",
            "éééééé",
            "e\u{301}e\u{301}e\u{301}",
            "🧑‍🔧 pump",
            "a\nb\tc",
        ] {
            for width in 0..12 {
                let clipped = t.fit(text, width);
                assert!(clipped.width() <= width, "{clipped:?}");
                assert!(!clipped.contains(['\n', '\t']));
            }
        }
        assert_eq!(t.fit("温度信号", 5), "温度…");
        assert_eq!(t.fit("e\u{301}e\u{301}", 1), "…");
    }
    #[test]
    fn ascii_locale_disables_colour_and_keeps_status_and_emphasis() {
        let t = Theme::new(false, false);
        assert_eq!(t.status_text(MappingStatus::Suggested), "[?] Not sure");
        assert_eq!(t.status(MappingStatus::Confirmed).fg, None);
        assert!(t.bar().add_modifier.contains(Modifier::REVERSED));
        assert!(!locale_is_utf8("C"));
        assert!(locale_is_utf8("en_IE.UTF-8"));
    }
}
