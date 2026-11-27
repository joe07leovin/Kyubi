use crate::{Central, EdgeSchema, Refused, Settings};
use std::collections::BTreeSet;

/// An edge schema ready to publish as a pack, with the review the owner sees first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exported {
    /// The pack text to publish.
    pub text: String,
    /// What it contains, line by line, for the owner to read before publishing.
    pub review: Vec<String>,
}

/// Export an edge schema for other customers: schema only. Refused if it carries any of this
/// site's names, tags or values (`site_words`: site, area and machine names, tag names, and
/// values seen), anywhere in its text. Nothing is shared automatically; this is only what an
/// explicit export by the owner makes.
///
/// # Errors
/// The text is not an edge schema, or it carries a site word.
pub fn export(
    text: &str,
    site_words: &BTreeSet<String>,
    central: &Central,
    settings: &Settings,
) -> Result<Exported, Refused> {
    let schema = EdgeSchema::parse(text, central, settings)?;
    let lower = text.to_lowercase();
    let found: Vec<&String> = site_words
        .iter()
        .filter(|w| !w.trim().is_empty() && lower.contains(&w.to_lowercase()))
        .collect();
    if !found.is_empty() {
        let names: Vec<&str> = found.iter().map(|w| w.as_str()).collect();
        return Err(Refused::new(format!(
            "export refused: it carries this site's names, tags or values ({}); schemas only",
            names.join(", ")
        )));
    }
    let mut review = vec![
        format!(
            "{} ({}), version {}",
            schema.title, schema.id, schema.version
        ),
        format!("shape: {}", schema.style),
    ];
    if let Some(t) = &schema.template {
        review.push(format!("template: {t}"));
    }
    for f in &schema.field {
        review.push(format!(
            "field {} ({}){}",
            f.name,
            f.kind,
            f.from
                .as_ref()
                .map(|p| format!(" from {p}"))
                .unwrap_or_default()
        ));
    }
    Ok(Exported {
        text: text.into(),
        review,
    })
}
