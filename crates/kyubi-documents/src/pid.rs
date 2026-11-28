//! P&IDs: the tag labels in a drawing's text layer, each a proposal with its page and position.
//! Lines and symbols are drawn, not written, so they are not read here; a scan without a text
//! layer gives nothing (known hole: OCR). A person confirms every label.
use crate::pdf::Page;
use crate::{Finding, Refused, Settings, Sure, refused};
use regex::Regex;

/// Tag labels on each page, once per tag and page.
///
/// # Errors
/// The tag pattern is not valid.
pub fn read(pages: &[Page], settings: &Settings) -> Result<Vec<Finding>, Refused> {
    let tags =
        Regex::new(&settings.tag_pattern).map_err(|e| refused(format!("tag_pattern: {e}")))?;
    let mut findings = Vec::new();
    for (index, page) in pages.iter().enumerate() {
        let mut seen = std::collections::BTreeSet::new();
        for run in &page.runs {
            for tag in tags.find_iter(&run.text) {
                if !seen.insert(tag.as_str().to_owned()) {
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
                    kind: "tag".into(),
                    subject: tag.as_str().to_owned(),
                    value: run.text.trim().to_owned(),
                    page: u32::try_from(index + 1).unwrap_or(u32::MAX),
                    place: format!("x {:.0}, y {:.0}", run.x, run.y),
                    sure: Sure::Low,
                    how: "pid".into(),
                });
            }
        }
    }
    Ok(findings)
}
