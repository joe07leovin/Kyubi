//! Notes and logbooks: each dated line that names a plant tag is an event of that machine, with
//! its line number. A line without a date is kept as low-confidence; a line without a tag is not
//! about a machine and is left out.
use crate::{Finding, Refused, Settings, Sure, refused};
use regex::Regex;
use std::sync::LazyLock;

#[allow(clippy::expect_used, reason = "fixed pattern, checked by the tests")]
static DATED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(\d{4}-\d{2}-\d{2}(?:[ T]\d{2}:\d{2})?)\b").expect("date pattern")
});

/// Read a logbook's events per machine.
///
/// # Errors
/// The text is not UTF-8, the tag pattern is not valid, or it has more lines than allowed.
pub fn read(bytes: &[u8], settings: &Settings) -> Result<Vec<Finding>, Refused> {
    let text = std::str::from_utf8(bytes).map_err(|_| refused("a logbook is UTF-8 text"))?;
    let tags =
        Regex::new(&settings.tag_pattern).map_err(|e| refused(format!("tag_pattern: {e}")))?;
    let mut findings = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if index >= settings.lines {
            return Err(refused("the logbook has more lines than lines allows"));
        }
        let dated = DATED.captures(line).map(|c| c[1].to_owned());
        let event: String = line.trim().chars().take(settings.event_chars).collect();
        let mut seen = std::collections::BTreeSet::new();
        for tag in tags.find_iter(line) {
            if !seen.insert(tag.as_str()) {
                continue;
            }
            findings.push(Finding {
                item: None,
                other_item: None,
                status: None,
                frame: None,
                position: None,
                relation: None,
                name: None,
                kind: "event".into(),
                subject: tag.as_str().to_owned(),
                value: event.clone(),
                page: u32::try_from(index + 1).unwrap_or(u32::MAX),
                place: dated
                    .clone()
                    .map_or_else(|| "undated".to_owned(), |d| format!("dated {d}")),
                sure: if dated.is_some() {
                    Sure::Medium
                } else {
                    Sure::Low
                },
                how: "logbook".into(),
            });
        }
    }
    Ok(findings)
}
