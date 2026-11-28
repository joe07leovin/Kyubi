//! Datasheets and manuals: the machine they are about, its type, ranges with units and alarm
//! limits, each with the page it is on. Two readers: rules (patterns any datasheet uses) and Ask
//! through kyubi-ask, whose answer is kept only where the cited page says it.
use crate::pdf::Page;
use crate::{Finding, Sure};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

/// The measured quantities a range or alarm is about, as datasheets name them.
const QUANTITY: &str =
    r"(?i)\b(flow|pressure|head|temperature|speed|level|power|current|voltage|frequency)\b";
/// A number, optionally decimal and signed.
const NUMBER: &str = r"-?\d+(?:[.,]\d+)?";
/// A unit: letters, degree sign, per cent, superscripts and one slash.
const UNIT: &str = r"(°[CF]|%|[A-Za-zµ³²]+[0-9]?(?:/[A-Za-z³²]+[0-9]?)?)";

#[allow(clippy::expect_used, reason = "fixed patterns, checked by the tests")]
static RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"{QUANTITY}[^\n\d-]*?({NUMBER})\s*(?:to|–|\.\.\.|…|-)\s*({NUMBER})\s*{UNIT}"
    ))
    .expect("range pattern")
});
#[allow(clippy::expect_used, reason = "fixed patterns, checked by the tests")]
static ALARM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)\b(high[- ]high|low[- ]low|high|low)\s+{}\s+alarm[^\n\d-]*?({NUMBER})\s*{UNIT}",
        &QUANTITY[4..]
    ))
    .expect("alarm pattern")
});
#[allow(clippy::expect_used, reason = "fixed patterns, checked by the tests")]
static TYPE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^\s*(?:equipment\s+)?type\s*[:=]\s*([^\n]{3,60})$").expect("type pattern")
});
#[allow(clippy::expect_used, reason = "fixed patterns, checked by the tests")]
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?im)^\s*(?:tag|item|equipment\s+tag)\s*(?:no\.?)?\s*[:=]\s*([A-Z0-9][A-Z0-9-]{1,30})",
    )
    .expect("tag pattern")
});

/// The machine a datasheet is about: its `Tag:` line on the first page that has one.
pub fn subject(pages: &[Page]) -> String {
    pages
        .iter()
        .find_map(|p| TAG.captures(&p.text).map(|c| c[1].to_owned()))
        .unwrap_or_else(|| "document".to_owned())
}

fn place(page: &Page, at: usize) -> String {
    let line = page.text[..at].matches('\n').count() + 1;
    format!("line {line}")
}

/// What the rules find, page by page.
pub fn rules(pages: &[Page]) -> Vec<Finding> {
    let subject = subject(pages);
    let mut findings = Vec::new();
    let found = |kind: &str, value: String, page: u32, place: String| Finding {
        item: None,
        other_item: None,
        status: None,
        frame: None,
        position: None,
        relation: None,
        name: None,
        kind: kind.into(),
        subject: subject.clone(),
        value,
        page,
        place,
        sure: Sure::Medium,
        how: "rules".into(),
    };
    for (index, page) in pages.iter().enumerate() {
        let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
        for c in TYPE.captures_iter(&page.text) {
            let at = c.get(0).map_or(0, |m| m.start());
            findings.push(found(
                "type",
                c[1].trim().to_owned(),
                number,
                place(page, at),
            ));
        }
        for c in RANGE.captures_iter(&page.text) {
            let at = c.get(0).map_or(0, |m| m.start());
            let quantity = c[1].to_lowercase();
            let unit = c[4].to_owned();
            findings.push(found(
                "range",
                format!("{quantity} {} to {} {unit}", &c[2], &c[3]),
                number,
                place(page, at),
            ));
            findings.push(found(
                "unit",
                format!("{quantity} {unit}"),
                number,
                place(page, at),
            ));
        }
        for c in ALARM.captures_iter(&page.text) {
            let at = c.get(0).map_or(0, |m| m.start());
            findings.push(found(
                "alarm",
                format!(
                    "{} {} {} {}",
                    c[1].to_lowercase(),
                    c[2].to_lowercase(),
                    &c[3],
                    &c[4]
                ),
                number,
                place(page, at),
            ));
        }
    }
    findings
}

/// What Ask is told, the same for every datasheet.
const INSTRUCTIONS: &str = "You read one page of a plant equipment datasheet or manual. Report only what the page states: the equipment type, measured ranges with units, and alarm limits. Quote the exact words of the page for each finding. Never infer a value that is not printed on the page.";

/// The frozen answer format.
fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "findings": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "kind": {"enum": ["type", "range", "alarm", "unit"]},
                        "value": {"type": "string"},
                        "quote": {"type": "string"}
                    },
                    "required": ["kind", "value", "quote"]
                }
            }
        },
        "required": ["findings"]
    })
}

/// Keep only findings whose quote is on the page and whose numbers are in the quote.
fn check(answer: &str, page: &Page) -> Result<Vec<(String, String, String)>, String> {
    let value: Value = serde_json::from_str(answer).map_err(|_| "answer is not JSON".to_owned())?;
    let items = value
        .get("findings")
        .and_then(Value::as_array)
        .ok_or("answer has no findings list")?;
    let squash = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = squash(&page.text);
    let mut kept = Vec::new();
    for item in items {
        let field = |key: &str| item.get(key).and_then(Value::as_str).unwrap_or("").trim();
        let (kind, found, quote) = (field("kind"), field("value"), squash(field("quote")));
        if !["type", "range", "alarm", "unit"].contains(&kind)
            || found.is_empty()
            || quote.is_empty()
        {
            continue;
        }
        let numbers_quoted = found
            .split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .filter(|w| !w.is_empty() && w.chars().any(|c| c.is_ascii_digit()))
            .all(|n| quote.contains(n));
        if text.contains(&quote) && numbers_quoted {
            kept.push((kind.to_owned(), found.to_owned(), quote));
        }
    }
    Ok(kept)
}

/// Ask extracts a datasheet's findings page by page; a finding is kept only where its quote is
/// on the cited page and its numbers are in the quote (sure: medium, how: ask).
///
/// # Errors
/// No provider answered a page with a checked answer.
pub async fn ask(
    pages: &[Page],
    providers: &[&dyn kyubi_ask::Drafter],
    limits: &kyubi_ask::Limits,
) -> Result<Vec<Finding>, kyubi_ask::AskError> {
    let subject = subject(pages);
    let schema = schema();
    let site = json!({});
    let mut findings = Vec::new();
    for (index, page) in pages.iter().enumerate() {
        if page.text.trim().is_empty() {
            continue;
        }
        let request = kyubi_ask::Request {
            instructions: INSTRUCTIONS,
            frozen_schema: "findings: [{kind: type|range|alarm|unit, value, quote}]",
            site: &site,
            schema: &schema,
            output_schema: Some(&schema),
            sentence: &page.text,
            examples: &[],
            correction: None,
        };
        let asked = kyubi_ask::ask(
            providers,
            &request,
            limits,
            |answer| check(answer, page).map_err(std::borrow::Cow::Owned),
            &|_| {},
        )
        .await?;
        let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
        for (kind, value, quote) in asked.value {
            findings.push(Finding {
                item: None,
                other_item: None,
                status: None,
                frame: None,
                position: None,
                relation: None,
                name: None,
                kind,
                subject: subject.clone(),
                value,
                page: number,
                place: format!("quote \"{}\"", quote.chars().take(80).collect::<String>()),
                sure: Sure::Medium,
                how: "ask".into(),
            });
        }
    }
    Ok(findings)
}
