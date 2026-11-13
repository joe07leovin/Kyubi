//! Output names as data. A destination writes a few names its receiver's owner may
//! want to change: message headers, log record attributes, document fields, CSV
//! columns. A layout file lists those names, in order, and the neutral field each one
//! carries; the package ships a default layout equal to its original names and a site
//! may select its own file in setup. This is the same idea as the database lane's
//! table layout (one data file per output, the shipped one reproducing today's names).
//!
//! A layout is refused, with its cause, when it names an output twice, carries a field
//! twice, asks for a field that does not exist or that this destination cannot write,
//! or drops a field the destination needs (for example the evidence or the sequence).
use kyubi_core::{Envelope, LogId, Record, TimestampMs};
use serde::Deserialize;
use std::path::Path;

/// Setup field that selects a site's layout file; empty selects the shipped layout.
pub const SETTING: &str = "layout";
/// Largest layout file read.
pub const FILE_BYTES: u64 = 65_536;
/// Longest output name accepted.
pub const NAME_BYTES: usize = 128;

/// The neutral fields a layout can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    /// The evidence log the record belongs to.
    Log,
    /// The record's position (sequence) in its log.
    Sequence,
    /// Channel identity a destination keys ordering by; the log for log-wide records.
    Key,
    /// The record kind.
    Kind,
    /// The exact sealed envelope bytes.
    Evidence,
    /// Device (source) time in milliseconds since 1970, where the record has one.
    SourceTime,
    /// Kyubi's own observation time in milliseconds since 1970, where the record has one.
    ObservedTime,
}
impl Field {
    /// The field's name in a layout file.
    pub fn label(self) -> &'static str {
        match self {
            Self::Log => "log",
            Self::Sequence => "sequence",
            Self::Key => "key",
            Self::Kind => "kind",
            Self::Evidence => "evidence",
            Self::SourceTime => "source_time",
            Self::ObservedTime => "observed_time",
        }
    }
}

/// One output name and the field it carries.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    /// The name the receiver sees.
    pub name: String,
    /// The neutral field written under that name.
    pub field: Field,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    output: Vec<Output>,
}

/// What one destination can write and must write, and which names its protocol allows.
pub struct Rules {
    /// Fields this destination can write.
    pub allowed: &'static [Field],
    /// Fields this destination cannot do without.
    pub required: &'static [Field],
    /// Protocol rule for one output name (beyond nonempty, bounded, no control characters).
    pub name: fn(&str) -> Result<(), String>,
}

/// A checked layout: output names in the order the destination writes them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    outputs: Vec<Output>,
}
impl Layout {
    /// Parse and check one layout file's text.
    pub fn parse(text: &str, rules: &Rules) -> Result<Self, String> {
        let file: File = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        let mut seen_names: Vec<&str> = Vec::new();
        let mut seen_fields: Vec<Field> = Vec::new();
        for output in &file.output {
            let name = output.name.as_str();
            if name.is_empty() || name.len() > NAME_BYTES || name.chars().any(char::is_control) {
                return Err(format!(
                    "output name {name:?} must be 1 to {NAME_BYTES} bytes without control characters"
                ));
            }
            (rules.name)(name).map_err(|cause| format!("output name {name:?}: {cause}"))?;
            if seen_names.contains(&name) {
                return Err(format!("output name {name:?} is used twice"));
            }
            if seen_fields.contains(&output.field) {
                return Err(format!("field {} is named twice", output.field.label()));
            }
            if !rules.allowed.contains(&output.field) {
                return Err(format!(
                    "field {} cannot be written by this destination",
                    output.field.label()
                ));
            }
            seen_names.push(name);
            seen_fields.push(output.field);
        }
        if let Some(missing) = rules.required.iter().find(|f| !seen_fields.contains(f)) {
            return Err(format!(
                "the layout drops field {}, which this destination needs",
                missing.label()
            ));
        }
        Ok(Self {
            outputs: file.output,
        })
    }
    /// The shipped layout when `site` is empty, else the site's layout file at that
    /// absolute path. Every refusal names the layout and its cause.
    pub fn select(shipped: &str, site: &str, rules: &Rules) -> Result<Self, String> {
        if site.is_empty() {
            return Self::parse(shipped, rules).map_err(|cause| format!("Shipped layout: {cause}"));
        }
        let path = Path::new(site);
        if !path.is_absolute() {
            return Err("Layout file must be an absolute path".into());
        }
        let text = read(path).map_err(|cause| format!("Layout file {site}: {cause}"))?;
        Self::parse(&text, rules).map_err(|cause| format!("Layout file {site}: {cause}"))
    }
    /// Output names in writing order.
    pub fn outputs(&self) -> &[Output] {
        &self.outputs
    }
    /// The name `field` is written under, if the layout writes it.
    pub fn name(&self, field: Field) -> Option<&str> {
        self.outputs
            .iter()
            .find(|output| output.field == field)
            .map(|output| output.name.as_str())
    }
    /// Position of `field` in writing order, if the layout writes it.
    pub fn position(&self, field: Field) -> Option<usize> {
        self.outputs.iter().position(|output| output.field == field)
    }
}

/// Message key: the source channel identity a destination keys ordering by (a
/// reading's channel id, a gap's channel), the log id for log-wide records. The one
/// copy for every destination package.
pub fn key(log: &LogId, envelope: &Envelope) -> String {
    match envelope.record() {
        Record::RawPayload(value) => value.channel.id().to_string(),
        Record::DataGap(gap) => gap.channel.to_string(),
        _ => log.to_string(),
    }
}

/// The record kind as written by name (its Rust variant name, for example `RawPayload`).
pub fn kind(envelope: &Envelope) -> String {
    format!("{:?}", envelope.record().kind())
}

/// Source and observed time of a record, where it has them: a reading's device time
/// and Kyubi's observation time, a gap's detection time for both.
pub fn times(envelope: &Envelope) -> (Option<TimestampMs>, Option<TimestampMs>) {
    match envelope.record() {
        Record::RawPayload(value) => (value.t_origin, Some(value.t_wall)),
        Record::DataGap(gap) => (Some(gap.detected_at), Some(gap.detected_at)),
        _ => (None, None),
    }
}

/// A time field of `envelope` in milliseconds since 1970; `None` for other fields
/// and for records without that time.
pub fn time(field: Field, envelope: &Envelope) -> Option<i64> {
    let (source, observed) = times(envelope);
    match field {
        Field::SourceTime => source.map(TimestampMs::get),
        Field::ObservedTime => observed.map(TimestampMs::get),
        _ => None,
    }
}

fn read(path: &Path) -> Result<String, String> {
    use std::io::Read as _;
    let file = std::fs::File::open(path).map_err(|e| format!("cannot be read: {e}"))?;
    let mut text = String::new();
    file.take(FILE_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|e| format!("cannot be read as text: {e}"))?;
    if text.len() as u64 > FILE_BYTES {
        return Err(format!("is larger than {FILE_BYTES} bytes"));
    }
    Ok(text)
}

#[cfg(test)]
mod tests;
