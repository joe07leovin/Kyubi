//! How output looks on the terminal: colours with a meaning, tables and progress.
//!
//! Colour is never the only signal: every coloured thing also says a word, and the ✔ / ✘ marks
//! are added only while styling is on, so plain output (not a terminal, `NO_COLOR`,
//! `--color never`) is the same words without them. Green is ok, yellow a gap, warning, guess or
//! proposal, red an alarm or error, dim what is unmapped, bold a name. `--json` output is never
//! styled. Until [`init`] runs (as in the tests) nothing is styled.

use std::fmt::Display;
use std::io::IsTerminal as _;
use std::sync::OnceLock;
use std::time::Duration;

use clap::ValueEnum;
use comfy_table::presets::{ASCII_FULL_CONDENSED, UTF8_FULL_CONDENSED};
use comfy_table::{ContentArrangement, Table};
use indicatif::{ProgressBar, ProgressStyle};

/// `--color`: when to style the output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum ColorChoice {
    /// On for a terminal, unless `NO_COLOR` is set.
    #[default]
    Auto,
    /// Always, even into a pipe or with `NO_COLOR` set.
    Always,
    /// Never.
    Never,
}

/// The stream a line goes to; each is decided on its own (`kyubi read | less` has a terminal
/// on standard error only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    /// Standard output.
    Out,
    /// Standard error.
    Err,
}

/// What a piece of text means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Fine: green.
    Ok,
    /// A gap, warning, guess or proposal: yellow.
    Warn,
    /// An alarm or error: red.
    Bad,
    /// Unmapped or secondary: dim.
    Dim,
    /// A name: bold.
    Bold,
}

impl Tone {
    fn code(self) -> &'static str {
        match self {
            Self::Ok => "32",
            Self::Warn => "33",
            Self::Bad => "31",
            Self::Dim => "2",
            Self::Bold => "1",
        }
    }
}

/// Styling on for (standard output, standard error); unset means off.
static ENABLED: OnceLock<(bool, bool)> = OnceLock::new();

/// Decides styling for both streams from `--color`, `NO_COLOR` and the terminals. Call once.
pub fn init(choice: ColorChoice) {
    let no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
    let _ = ENABLED.set((
        decide(choice, no_color, std::io::stdout().is_terminal()),
        decide(choice, no_color, std::io::stderr().is_terminal()),
    ));
}

fn decide(choice: ColorChoice, no_color: bool, terminal: bool) -> bool {
    match choice {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => terminal && !no_color,
    }
}

/// Whether `stream` is styled.
pub fn enabled(stream: Stream) -> bool {
    ENABLED.get().is_some_and(|(out, err)| match stream {
        Stream::Out => *out,
        Stream::Err => *err,
    })
}

/// `text` in `tone` for `stream`; as it is when that stream is not styled.
pub fn paint(stream: Stream, tone: Tone, text: impl Display) -> String {
    paint_if(enabled(stream), tone, text)
}

fn paint_if(on: bool, tone: Tone, text: impl Display) -> String {
    if on {
        format!("\x1b[{}m{text}\x1b[0m", tone.code())
    } else {
        text.to_string()
    }
}

/// `✔ text` in green; just `text` when not styled.
pub fn ok(stream: Stream, text: impl Display) -> String {
    marked_if(enabled(stream), Tone::Ok, "✔", text)
}

/// `✘ text` in red; just `text` when not styled.
pub fn bad(stream: Stream, text: impl Display) -> String {
    marked_if(enabled(stream), Tone::Bad, "✘", text)
}

fn marked_if(on: bool, tone: Tone, mark: &str, text: impl Display) -> String {
    if on {
        paint_if(true, tone, format!("{mark} {text}"))
    } else {
        text.to_string()
    }
}

/// An empty table with these column headers: boxes in Unicode and bold headers when styled, plain
/// ASCII otherwise.
pub fn table(header: &[&str]) -> Table {
    let styled = enabled(Stream::Out);
    let mut table = Table::new();
    table
        .load_style(if styled {
            UTF8_FULL_CONDENSED
        } else {
            ASCII_FULL_CONDENSED
        })
        .set_content_arrangement(ContentArrangement::Dynamic)
        .set_header(header.iter().map(|h| paint(Stream::Out, Tone::Bold, h)));
    table
}

/// A spinner with `message` on standard error while a slow step runs; nothing is drawn unless
/// standard error is a terminal. Finish it with `finish_and_clear` before printing anything.
pub fn spinner(
    message: impl Into<std::borrow::Cow<'static, str>>,
    policy: kyubi_adapter_contract::configuration::PresentationPolicy,
) -> ProgressBar {
    let bar = ProgressBar::new_spinner();
    if let Ok(style) = ProgressStyle::with_template("{spinner} {msg}") {
        bar.set_style(style);
    }
    bar.set_message(message);
    bar.enable_steady_tick(Duration::from_millis(policy.spinner_ms.get()));
    bar
}

/// The engine's report on the terminal: styled when standard output is a terminal.
pub struct Terminal;

impl kyubi_collector::engine_ports::Report for Terminal {
    fn paint(&self, tone: kyubi_collector::engine_ports::Tone, text: &str) -> String {
        use kyubi_collector::engine_ports::Tone as T;
        let tone = match tone {
            T::Ok => Tone::Ok,
            T::Warn => Tone::Warn,
            T::Bad => Tone::Bad,
            T::Bold => Tone::Bold,
            T::Dim => Tone::Dim,
        };
        paint(Stream::Out, tone, text)
    }
    fn ok(&self, text: &str) -> String {
        ok(Stream::Out, text)
    }
    fn line(&self, text: &str) {
        use std::io::Write as _;
        let mut out = std::io::stdout().lock();
        // A closed terminal stops nothing: the engine keeps sealing.
        let _ = writeln!(out, "{text}").and_then(|()| out.flush());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_follows_the_terminal_and_no_color_and_the_flag_overrides() {
        assert!(decide(ColorChoice::Auto, false, true));
        assert!(!decide(ColorChoice::Auto, false, false));
        assert!(!decide(ColorChoice::Auto, true, true));
        assert!(decide(ColorChoice::Always, true, false));
        assert!(!decide(ColorChoice::Never, false, true));
    }

    #[test]
    fn unstyled_text_is_the_plain_words_with_no_marks() {
        // `init` never ran in the tests.
        assert_eq!(paint(Stream::Out, Tone::Bad, "alarm"), "alarm");
        assert_eq!(ok(Stream::Out, "fine"), "fine");
        assert_eq!(bad(Stream::Err, "broken"), "broken");
    }

    #[test]
    fn styled_text_pairs_the_colour_with_a_mark_and_resets_it() {
        assert_eq!(marked_if(true, Tone::Ok, "✔", "x"), "\x1b[32m✔ x\x1b[0m");
        assert_eq!(marked_if(true, Tone::Bad, "✘", "x"), "\x1b[31m✘ x\x1b[0m");
        assert_eq!(paint_if(true, Tone::Bold, "n"), "\x1b[1mn\x1b[0m");
        assert_eq!(marked_if(false, Tone::Bad, "✘", "x"), "x");
    }
}
