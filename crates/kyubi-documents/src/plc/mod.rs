//! PLC programs (IEC 61131-3): one generic reader for Structured Text, and for ladder and
//! function-block networks as a graph of named elements, pointed at each vendor's export by a
//! profile that is data (config/plc-profiles.toml): PLCopen TC6 XML (and CODESYS PLCopenXML),
//! Beckhoff TwinCAT objects, Rockwell L5X, Siemens TIA Openness XML and SCL, plain ST, Beremiz
//! SVGHMI pages.
//!
//! Findings, each with its line: the symbol table (`tag`: name, type, address, comment), value
//! meanings (`meaning`: enumerations, CASE labels with their comments, HMI states), constants,
//! function-block instances as machine kinds (`machine`), outputs and interlocks as
//! relationships (`relationship`), alarm limits and setpoints (`limit`), units from comments
//! (`unit`). Evidence a person confirms; nothing here changes the model. The reader is linear
//! (no recursion over the program text), bounded by the document settings, and runs confined
//! (the screen role parses in a sandboxed child).
mod st;
mod table;
mod xml;

use crate::{Finding, Refused, Settings, Sure, refused};
use serde::Deserialize;
use std::collections::BTreeSet;

/// The shipped profiles.
const SHIPPED: &str = include_str!("../../../../config/plc-profiles.toml");

/// Words the reader knows.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Words {
    /// Elementary data types.
    pub elementary: Vec<String>,
    /// Standard function blocks (logic, not machines).
    pub standard_blocks: Vec<String>,
    /// Prefixes of function-block types that are machine kinds.
    pub machine_prefixes: Vec<String>,
    /// Words in a variable name that make it a limit or setpoint.
    pub limit_words: Vec<String>,
    /// Units read from comments.
    pub units: Vec<String>,
    /// Name endings that make a symbol a copy of another (a backup twin), shown once.
    #[serde(default)]
    pub copy_suffixes: Vec<String>,
}

/// Function-block types declared in an export.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FbTypes {
    element: String,
    name: String,
    #[serde(default)]
    when_attr: Option<String>,
    #[serde(default)]
    when: Option<String>,
}

/// Where an export keeps its variables.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variables {
    element: String,
    name: String,
    #[serde(default)]
    type_attr: Option<String>,
    #[serde(default)]
    type_child: Option<String>,
    #[serde(default)]
    address_attr: Option<String>,
    #[serde(default)]
    address_child: Option<String>,
    #[serde(default)]
    comment_child: Option<String>,
    #[serde(default)]
    constant_parent_attr: Option<String>,
}

/// Where an export keeps enumerations.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Enums {
    element: String,
    name: String,
    value: String,
    value_name: String,
    value_number: String,
}

/// Code kept one line per element (L5X `STContent/Line`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeLines {
    container: String,
    line: String,
}

/// A network of elements joined by references (PLCopen LD and FBD).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    id: String,
    reference: String,
    outputs: Vec<String>,
    leaves: Vec<String>,
    names: Vec<String>,
    negated: String,
    blocks: Vec<String>,
    block_type: String,
}

/// Ladder rungs as instruction text (L5X `XIC(A)XIO(B)OTE(C);`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rungs {
    element: String,
    text: String,
    outputs: Vec<String>,
    open: Vec<String>,
    closed: Vec<String>,
}

/// A symbol table as delimited text (label and device-comment exports): the columns by their
/// header names, any of several spellings.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    /// Column separators tried, in order (`\t`, `,`, `;`).
    delimiters: Vec<String>,
    /// The name column (required to know the table).
    name: Vec<String>,
    #[serde(default, rename = "type")]
    type_: Vec<String>,
    #[serde(default)]
    address: Vec<String>,
    #[serde(default)]
    comment: Vec<String>,
    #[serde(default)]
    initial: Vec<String>,
    /// A column only this vendor's table has, so the right profile takes it.
    #[serde(default)]
    marker: Vec<String>,
}

/// HMI widgets bound to variables, with their states.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hmi {
    label: String,
    widget: String,
    states: Vec<String>,
}

/// One vendor export.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Its name, shown as the reader of its findings (`plc:<name>`).
    pub name: String,
    /// File extensions it takes (lower case).
    pub extensions: Vec<String>,
    /// The XML root element (local name); `None` for text.
    #[serde(default)]
    pub root: Option<String>,
    /// Plain Structured Text.
    #[serde(default)]
    pub text: bool,
    #[serde(default)]
    units: Vec<String>,
    #[serde(default)]
    unit_name: Option<String>,
    #[serde(default)]
    declarations: Vec<String>,
    #[serde(default)]
    code: Vec<String>,
    #[serde(default)]
    code_lines: Option<CodeLines>,
    #[serde(default)]
    fb_types: Option<FbTypes>,
    #[serde(default)]
    variables: Option<Variables>,
    #[serde(default)]
    tags: Option<Variables>,
    #[serde(default)]
    enums: Option<Enums>,
    #[serde(default)]
    graph: Option<Graph>,
    #[serde(default)]
    rungs: Option<Rungs>,
    #[serde(default)]
    hmi: Option<Hmi>,
    #[serde(default)]
    table: Option<Table>,
}

/// The profiles and words.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    /// Words the reader knows.
    pub words: Words,
    /// The vendor exports.
    pub profile: Vec<Profile>,
}

impl Profiles {
    /// The shipped profiles.
    ///
    /// # Errors
    /// The shipped file is not valid (a build fault).
    pub fn shipped() -> Result<Self, String> {
        Self::parse(SHIPPED)
    }

    /// Profiles from a file's text.
    ///
    /// # Errors
    /// Not valid profiles, or an HMI widget pattern that is not a regular expression.
    pub fn parse(text: &str) -> Result<Self, String> {
        let profiles: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        for p in &profiles.profile {
            if let Some(hmi) = &p.hmi {
                regex::Regex::new(&hmi.widget).map_err(|e| format!("{}: {e}", p.name))?;
            }
            if p.table
                .as_ref()
                .is_some_and(|t| t.name.is_empty() || t.delimiters.is_empty())
            {
                return Err(format!(
                    "{}: a table names its name column and delimiters",
                    p.name
                ));
            }
            if p.root.is_none() && !p.text {
                return Err(format!("{}: a profile is XML (root) or text", p.name));
            }
        }
        Ok(profiles)
    }

    /// The profile for a file: by its XML root when it is XML, else by its extension.
    pub fn choose(&self, name: &str, bytes: &[u8]) -> Option<&Profile> {
        let lower = name.to_ascii_lowercase();
        let text = std::str::from_utf8(strip_bom(bytes)).ok()?;
        if let Some(root) = root_name(text) {
            return self
                .profile
                .iter()
                .find(|p| p.root.as_deref() == Some(root.as_str()));
        }
        // Text that holds control characters is not a program.
        if text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        {
            return None;
        }
        // A symbol table is known by its header, whatever the file is called.
        if let Some(table) = self.profile.iter().find(|p| {
            p.table
                .as_ref()
                .is_some_and(|t| table::header(t, text).is_some())
        }) {
            return Some(table);
        }
        let by_extension = self
            .profile
            .iter()
            .filter(|p| p.text && p.table.is_none())
            .find(|p| p.extensions.iter().any(|e| lower.ends_with(e.as_str())));
        // A file of unknown name (the kind was said, not guessed) is read as text.
        by_extension.or_else(|| {
            (lower.is_empty() || !lower.contains('.'))
                .then(|| self.profile.iter().find(|p| p.text && p.table.is_none()))
                .flatten()
        })
    }
}

/// Whether a file is a PLC program or HMI export: its XML root is a PLC profile's (an SVG only
/// with HMI widgets), or its extension a program's.
pub fn is_program(name: &str, bytes: &[u8]) -> bool {
    let Ok(profiles) = Profiles::shipped() else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    let Ok(text) = std::str::from_utf8(strip_bom(bytes)) else {
        return false;
    };
    match root_name(text) {
        Some(root) if root == "svg" => text.contains("HMI:"),
        Some(root) => profiles
            .profile
            .iter()
            .any(|p| p.root.as_deref() == Some(root.as_str())),
        None if profiles.profile.iter().any(|p| {
            p.table
                .as_ref()
                .is_some_and(|t| table::header(t, text).is_some())
        }) =>
        {
            true
        }
        None => profiles
            .profile
            .iter()
            .filter(|p| p.text && p.table.is_none())
            .flat_map(|p| &p.extensions)
            .filter(|e| e.as_str() != ".txt")
            .any(|e| lower.ends_with(e.as_str())),
    }
}

/// The local name of an XML document's root element, when the text is XML.
pub(crate) fn root_name(text: &str) -> Option<String> {
    let mut rest = text.trim_start();
    loop {
        if let Some(after) = rest.strip_prefix("<?") {
            rest = after.split_once("?>")?.1.trim_start();
        } else if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.split_once("-->")?.1.trim_start();
        } else {
            break;
        }
    }
    let after = rest.strip_prefix('<')?;
    let name: String = after
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '>' && *c != '/')
        .collect();
    let local = name.rsplit(':').next().unwrap_or(&name).to_owned();
    (!local.is_empty()).then_some(local)
}

fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

/// What the reader collects: findings within the settings' bound.
pub(crate) struct Out<'a> {
    findings: Vec<Finding>,
    limit: usize,
    how: String,
    words: &'a Words,
    /// Function-block types declared in the export (machine kinds).
    fb_types: BTreeSet<String>,
}

impl Out<'_> {
    fn push(
        &mut self,
        kind: &str,
        subject: &str,
        value: &str,
        line: u32,
        unit: &str,
        sure: Sure,
    ) -> Result<(), Refused> {
        if subject.trim().is_empty() {
            return Ok(());
        }
        if self.findings.len() >= self.limit {
            return Err(refused(
                "the program holds more findings than findings allows",
            ));
        }
        self.findings.push(Finding {
            item: None,
            other_item: None,
            status: None,
            frame: None,
            position: None,
            relation: None,
            name: None,
            kind: kind.into(),
            subject: subject.trim().into(),
            value: value.trim().into(),
            page: line,
            place: if unit.is_empty() {
                format!("line {line}")
            } else {
                format!("{unit}, line {line}")
            },
            sure,
            how: self.how.clone(),
        });
        Ok(())
    }

    /// One symbol: its tag finding, and what its declaration also says (a constant, a limit or
    /// setpoint by its name, a machine kind by its type, a unit in its comment).
    #[allow(clippy::too_many_arguments)]
    fn symbol(
        &mut self,
        name: &str,
        ty: &str,
        address: Option<&str>,
        comment: &str,
        init: Option<&str>,
        constant: bool,
        line: u32,
        unit: &str,
    ) -> Result<(), Refused> {
        let ty = ty.trim();
        let mut value = ty.to_owned();
        if let Some(address) = address.filter(|a| !a.trim().is_empty()) {
            value.push_str(&format!(" at {}", address.trim()));
        }
        let comment = comment.split_whitespace().collect::<Vec<_>>().join(" ");
        if !comment.is_empty() {
            value.push_str(&format!(" — {comment}"));
        }
        self.push("tag", name, &value, line, unit, Sure::High)?;
        if let Some(init) = init.map(str::trim).filter(|i| !i.is_empty()) {
            if constant {
                self.push(
                    "constant",
                    name,
                    &format!("= {init}"),
                    line,
                    unit,
                    Sure::High,
                )?;
            }
            if self.limit_name(name) && st::number(init) {
                self.push(
                    "limit",
                    name,
                    &format!("= {init}"),
                    line,
                    unit,
                    Sure::Medium,
                )?;
            }
        }
        if self.machine_kind(ty) {
            self.push(
                "machine",
                name,
                ty.trim_matches('"'),
                line,
                unit,
                Sure::High,
            )?;
        }
        if let Some(found) = self.unit_in(&comment) {
            self.push("unit", name, &found, line, unit, Sure::Low)?;
        }
        Ok(())
    }

    /// Whether a type is a machine kind: a function block of the export, or named as one.
    fn machine_kind(&self, ty: &str) -> bool {
        let ty = ty.trim().trim_matches('"');
        let upper = ty.to_ascii_uppercase();
        if ty.is_empty()
            || self.words.elementary.iter().any(|e| e == &upper)
            || self.words.standard_blocks.iter().any(|e| e == &upper)
            || upper.starts_with("ARRAY")
            || upper.starts_with("STRING")
            || upper.starts_with("POINTER")
            || upper.starts_with("REFERENCE")
        {
            return false;
        }
        self.fb_types.contains(&upper)
            || self
                .words
                .machine_prefixes
                .iter()
                .any(|p| upper.starts_with(&p.to_ascii_uppercase()))
    }

    /// Whether a variable name says it is a limit or setpoint.
    fn limit_name(&self, name: &str) -> bool {
        words_of(name)
            .iter()
            .any(|word| self.words.limit_words.iter().any(|w| w == word))
    }

    /// The unit a comment names: `[unit]`, else a known unit as a word.
    fn unit_in(&self, comment: &str) -> Option<String> {
        if let Some((_, rest)) = comment.split_once('[')
            && let Some((inner, _)) = rest.split_once(']')
            && self.words.units.iter().any(|u| u == inner.trim())
        {
            return Some(inner.trim().to_owned());
        }
        comment
            .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')'))
            .map(|w| w.trim_end_matches('.'))
            .find(
                |w| { w.len() > 1 || matches!(*w, "%") } && self.words.units.iter().any(|u| u == w),
            )
            .map(str::to_owned)
    }
}

/// The words of a name, upper case: `TankLevel_Max` and `TANK_LEVEL_MAX` are TANK, LEVEL, MAX.
fn words_of(name: &str) -> Vec<String> {
    // Each part between separators whole (HIHI in Temp_HiHi), and its camel-case words.
    let mut words: Vec<String> = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(str::to_ascii_uppercase)
        .collect();
    let mut word = String::new();
    let mut previous_lower = false;
    for c in name.chars() {
        if !c.is_ascii_alphanumeric() {
            words.push(std::mem::take(&mut word));
            previous_lower = false;
            continue;
        }
        if c.is_ascii_uppercase() && previous_lower {
            words.push(std::mem::take(&mut word));
        }
        previous_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        word.push(c.to_ascii_uppercase());
    }
    words.push(word);
    words.retain(|w| !w.is_empty());
    words
}

/// Read a PLC program export into findings. `name` chooses the profile when the file is not XML.
///
/// # Errors
/// No profile takes the file, it is not UTF-8, not well-formed, or beyond the bounds.
pub fn read(name: &str, bytes: &[u8], settings: &Settings) -> Result<Vec<Finding>, Refused> {
    let profiles = Profiles::shipped().map_err(refused)?;
    read_with(&profiles, name, bytes, settings)
}

/// [`read`] with given profiles.
///
/// # Errors
/// As [`read`].
pub fn read_with(
    profiles: &Profiles,
    name: &str,
    bytes: &[u8],
    settings: &Settings,
) -> Result<Vec<Finding>, Refused> {
    if bytes.len() > settings.document_bytes {
        return Err(refused("the program is larger than document_bytes"));
    }
    let text = std::str::from_utf8(strip_bom(bytes))
        .map_err(|_| refused("a PLC program export is UTF-8 text or XML"))?;
    let profile = profiles
        .choose(name, bytes)
        .ok_or_else(|| refused("no PLC export profile takes this file"))?;
    let mut out = Out {
        findings: Vec::new(),
        limit: settings.findings,
        how: format!("plc:{}", profile.name),
        words: &profiles.words,
        fb_types: BTreeSet::new(),
    };
    if profile.text {
        if text.lines().count() > settings.lines {
            return Err(refused("the program has more lines than lines allows"));
        }
        if let Some(t) = &profile.table {
            table::read(t, text, &mut out)?;
            return Ok(out.findings);
        }
        out.fb_types = st::declared_blocks(text);
        st::read(text, 1, "", &mut out)?;
    } else {
        xml::read(profile, text, settings, &mut out)?;
    }
    Ok(out.findings)
}

/// The program's symbols an HMI export shows with states (names compared without case): the
/// HMI confirms what their values mean. Their meanings become sure; the names are returned.
pub fn confirmed_by_hmi(program: &mut [Finding], hmi: &[Finding]) -> Vec<String> {
    let shown: BTreeSet<String> = hmi
        .iter()
        .filter(|f| f.kind == "meaning" && f.how == "plc:svghmi")
        .map(|f| f.subject.to_ascii_lowercase())
        .collect();
    let mut confirmed = BTreeSet::new();
    for f in program.iter_mut() {
        let last = f.subject.rsplit('.').next().unwrap_or(&f.subject);
        if !matches!(f.kind.as_str(), "meaning" | "tag")
            || f.how == "plc:svghmi"
            || !(shown.contains(&f.subject.to_ascii_lowercase())
                || shown.contains(&last.to_ascii_lowercase()))
        {
            continue;
        }
        if f.kind == "meaning" {
            f.sure = Sure::High;
        }
        confirmed.insert(f.subject.clone());
    }
    confirmed.into_iter().collect()
}

/// The task name of a confined PLC read (the sandboxed child of the program).
pub const CONFINED_TASK: &str = "read-plc-program";

/// What the confined child is handed: the site's bounds, then the program's bytes.
pub fn confined_input(settings: &Settings, bytes: &[u8]) -> Vec<u8> {
    let bounds = serde_json::to_vec(settings).unwrap_or_default();
    let mut out = Vec::with_capacity(4 + bounds.len() + bytes.len());
    out.extend_from_slice(
        &u32::try_from(bounds.len())
            .unwrap_or(u32::MAX)
            .to_be_bytes(),
    );
    out.extend_from_slice(&bounds);
    out.extend_from_slice(bytes);
    out
}

/// The confined child's work: read the program within the bounds it was handed; answer its
/// findings.
///
/// # Errors
/// The input is not [`confined_input`], or the program is refused (the reason).
pub fn confined_read(input: &[u8]) -> Result<Vec<u8>, String> {
    let len = input
        .get(..4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .ok_or("no bounds")?;
    let end = 4usize.checked_add(len).ok_or("no bounds")?;
    let settings: Settings =
        serde_json::from_slice(input.get(4..end).ok_or("no bounds")?).map_err(|e| e.to_string())?;
    let found = read("", input.get(end..).unwrap_or(&[]), &settings).map_err(|e| e.0)?;
    let rows: Vec<(&str, &str, &str, u32, &str, &str, &str)> = found
        .iter()
        .map(|f| {
            (
                f.kind.as_str(),
                f.subject.as_str(),
                f.value.as_str(),
                f.page,
                f.place.as_str(),
                f.sure.as_str(),
                f.how.as_str(),
            )
        })
        .collect();
    serde_json::to_vec(&rows).map_err(|e| e.to_string())
}

/// The findings a confined child answered.
///
/// # Errors
/// The answer is not findings.
pub fn confined_findings(answer: &[u8]) -> Result<Vec<Finding>, Refused> {
    let rows: Vec<(String, String, String, u32, String, String, String)> =
        serde_json::from_slice(answer)
            .map_err(|_| refused("the confined reader answered nothing readable"))?;
    Ok(rows
        .into_iter()
        .map(|(kind, subject, value, page, place, sure, how)| Finding {
            item: None,
            other_item: None,
            status: None,
            frame: None,
            position: None,
            relation: None,
            name: None,
            kind,
            subject,
            value,
            page,
            place,
            sure: match sure.as_str() {
                "high" => Sure::High,
                "medium" => Sure::Medium,
                _ => Sure::Low,
            },
            how,
        })
        .collect())
}

#[cfg(test)]
mod tests;
