//! Annotations: the notes, comments and highlights a person added to a PDF, each a finding with
//! its page and position. What it is about is the first tag its words name (the site's tag
//! pattern), else its page; a person confirms it like any other finding.
use crate::pdf::Page;
use crate::{Finding, Refused, Settings, Sure, refused};
use regex::Regex;

/// The annotations on each page.
///
/// # Errors
/// The tag pattern is not valid.
pub fn read(pages: &[Page], settings: &Settings) -> Result<Vec<Finding>, Refused> {
    let tags =
        Regex::new(&settings.tag_pattern).map_err(|e| refused(format!("tag_pattern: {e}")))?;
    let mut findings = Vec::new();
    for (index, page) in pages.iter().enumerate() {
        let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
        for note in &page.notes {
            let subject = tags
                .find(&note.text)
                .map_or_else(|| format!("page {number}"), |tag| tag.as_str().to_owned());
            findings.push(Finding {
                item: None,
                other_item: None,
                status: None,
                frame: None,
                position: None,
                relation: None,
                name: None,
                kind: "annotation".into(),
                subject,
                value: note.text.clone(),
                page: number,
                place: format!("note at x {:.0}, y {:.0}", note.x, note.y),
                sure: Sure::Low,
                how: "annotation".into(),
            });
        }
    }
    Ok(findings)
}
