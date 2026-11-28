//! SCADA/HMI projects: exports that map device addresses (Modbus registers, PLC tags) to tag
//! names, units, alarm texts and state texts. Profiles are data (config/scada-profiles.toml):
//! JSON exports are walked for objects carrying a name and an address; table exports are read
//! by their header. Each finding carries its line; a person confirms.
use crate::{Finding, Refused, Settings, Sure, refused};
use serde::Deserialize;

/// A JSON export.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JsonProfile {
    name: String,
    marker: String,
    name_keys: Vec<String>,
    address_keys: Vec<String>,
    type_keys: Vec<String>,
    unit_keys: Vec<String>,
    description_keys: Vec<String>,
    alarm_list: String,
    alarm_name_keys: Vec<String>,
    alarm_limit_keys: Vec<String>,
    state_keys: Vec<String>,
}

/// A table export.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableProfile {
    name: String,
    marker: Vec<String>,
    name_cols: Vec<String>,
    address_cols: Vec<String>,
    type_cols: Vec<String>,
    unit_cols: Vec<String>,
    description_cols: Vec<String>,
    alarm_cols: Vec<String>,
    state_cols: Vec<String>,
}

/// The profiles.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    json: Vec<JsonProfile>,
    table: Vec<TableProfile>,
}

impl Profiles {
    /// The shipped profiles.
    ///
    /// # Errors
    /// The shipped file is not valid (a build fault).
    pub fn shipped() -> Result<Self, Refused> {
        toml::from_str(include_str!("../../../config/scada-profiles.toml"))
            .map_err(|e| refused(e.to_string()))
    }
}

/// What a finding's line is: the first line at or after `from` holding `needle` as a JSON
/// string, advancing `from` past it.
fn line_of(raw: &str, from: &mut usize, needle: &str) -> u32 {
    let quoted = format!("\"{needle}\"");
    let at = raw
        .get(*from..)
        .and_then(|r| r.find(&quoted))
        .map(|i| i + *from);
    let at = at.unwrap_or(*from);
    *from = at.saturating_add(quoted.len()).min(raw.len());
    u32::try_from(raw[..at.min(raw.len())].matches('\n').count() + 1).unwrap_or(u32::MAX)
}

fn text(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn first(o: &serde_json::Map<String, serde_json::Value>, keys: &[String]) -> Option<String> {
    keys.iter().find_map(|k| o.get(k).and_then(text))
}

struct Out<'a> {
    findings: Vec<Finding>,
    limit: usize,
    how: &'a str,
}

impl Out<'_> {
    fn push(&mut self, kind: &str, subject: &str, value: String, line: u32) -> Result<(), Refused> {
        if self.findings.len() >= self.limit {
            return Err(refused(
                "the project holds more findings than findings allows",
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
            subject: subject.into(),
            value,
            page: line,
            place: format!("line {line}"),
            sure: Sure::Medium,
            how: self.how.into(),
        });
        Ok(())
    }
}

/// `0=Stopped;1=Running` or `{"0": "Stopped"}`.
fn states(v: &serde_json::Value) -> Vec<String> {
    match v {
        serde_json::Value::String(s) => s
            .split([';', ',', '|'])
            .filter_map(|p| {
                let (k, t) = p.split_once('=').or_else(|| p.split_once(':'))?;
                (k.trim().parse::<i64>().is_ok() && !t.trim().is_empty())
                    .then(|| format!("{} = {}", k.trim(), t.trim()))
            })
            .collect(),
        serde_json::Value::Object(o) => o
            .iter()
            .filter_map(|(k, t)| Some(format!("{k} = {}", text(t)?)))
            .collect(),
        _ => vec![],
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "one walk's bounded state, passed down"
)]
fn walk(
    v: &serde_json::Value,
    p: &JsonProfile,
    raw: &str,
    from: &mut usize,
    depth: usize,
    nodes: &mut usize,
    settings: &Settings,
    out: &mut Out<'_>,
) -> Result<(), Refused> {
    *nodes += 1;
    if depth > settings.xml_depth || *nodes > settings.xml_nodes {
        return Err(refused(
            "the project is nested deeper or holds more than the bounds allow",
        ));
    }
    match v {
        serde_json::Value::Array(items) => {
            for item in items {
                walk(item, p, raw, from, depth + 1, nodes, settings, out)?;
            }
        }
        serde_json::Value::Object(o) => {
            if let (Some(name), Some(address)) = (first(o, &p.name_keys), first(o, &p.address_keys))
            {
                let line = line_of(raw, from, &name);
                let mut value = address;
                if let Some(t) = first(o, &p.type_keys) {
                    value.push_str(&format!(" {t}"));
                }
                if let Some(d) = first(o, &p.description_keys) {
                    value.push_str(&format!(" — {d}"));
                }
                out.push("tag", &name, value, line)?;
                if let Some(u) = first(o, &p.unit_keys) {
                    out.push("unit", &name, u, line)?;
                }
                for key in &p.state_keys {
                    for s in o.get(key).map(states).unwrap_or_default() {
                        out.push("meaning", &name, s, line)?;
                    }
                }
                if let Some(serde_json::Value::Array(alarms)) = o.get(&p.alarm_list) {
                    for alarm in alarms {
                        let serde_json::Value::Object(a) = alarm else {
                            continue;
                        };
                        let said = first(a, &p.alarm_name_keys).unwrap_or_else(|| "alarm".into());
                        let limit = first(a, &p.alarm_limit_keys);
                        out.push(
                            "alarm",
                            &name,
                            limit.map_or(said.clone(), |l| format!("{said} at {l}")),
                            line,
                        )?;
                    }
                }
            }
            for child in o.values() {
                walk(child, p, raw, from, depth + 1, nodes, settings, out)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn cells(row: &str) -> Vec<String> {
    let d = if row.contains('\t') {
        '\t'
    } else if row.matches(';').count() > row.matches(',').count() {
        ';'
    } else {
        ','
    };
    let mut out = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = row.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == d && !quoted => out.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    out.push(cell);
    out.into_iter().map(|c| c.trim().to_owned()).collect()
}

fn col(header: &[String], names: &[String]) -> Option<usize> {
    header
        .iter()
        .position(|h| names.iter().any(|n| n.eq_ignore_ascii_case(h)))
}

fn table_header<'p>(profiles: &'p Profiles, line: &str) -> Option<&'p TableProfile> {
    let row = cells(line);
    profiles.table.iter().find(|t| {
        col(&row, &t.name_cols).is_some()
            && col(&row, &t.address_cols).is_some()
            && t.marker
                .iter()
                .all(|m| col(&row, std::slice::from_ref(m)).is_some())
    })
}

/// Whether a file is a SCADA/HMI export a profile takes.
pub fn is_project(bytes: &[u8]) -> bool {
    let (Ok(profiles), Ok(text)) = (Profiles::shipped(), std::str::from_utf8(bytes)) else {
        return false;
    };
    let t = text.trim_start();
    if t.starts_with('{') || t.starts_with('[') {
        return profiles
            .json
            .iter()
            .any(|p| text.contains(&format!("\"{}\"", p.marker)));
    }
    text.lines()
        .take(10)
        .any(|l| table_header(&profiles, l).is_some())
}

/// Read a SCADA/HMI export.
///
/// # Errors
/// No profile takes it, it is not UTF-8 or not well-formed, or beyond the bounds.
pub fn read(bytes: &[u8], settings: &Settings) -> Result<Vec<Finding>, Refused> {
    if bytes.len() > settings.document_bytes {
        return Err(refused("the project is larger than document_bytes"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| refused("a SCADA export is UTF-8 text"))?;
    let profiles = Profiles::shipped()?;
    let t = text.trim_start();
    if t.starts_with('{') || t.starts_with('[') {
        let p = profiles
            .json
            .iter()
            .find(|p| text.contains(&format!("\"{}\"", p.marker)))
            .ok_or_else(|| refused("no SCADA export profile takes this JSON"))?;
        // serde_json bounds recursion itself (128); the walk adds the settings' bounds.
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| refused(format!("not readable JSON: {e}")))?;
        let how = format!("scada:{}", p.name);
        let mut out = Out {
            findings: Vec::new(),
            limit: settings.findings,
            how: &how,
        };
        let (mut from, mut nodes) = (0, 0);
        walk(
            &value, p, text, &mut from, 0, &mut nodes, settings, &mut out,
        )?;
        return Ok(out.findings);
    }
    if text.lines().count() > settings.lines {
        return Err(refused("the export has more lines than lines allows"));
    }
    let (at, p) = text
        .lines()
        .take(10)
        .enumerate()
        .find_map(|(i, l)| table_header(&profiles, l).map(|p| (i, p)))
        .ok_or_else(|| refused("no SCADA export profile takes this table"))?;
    let header = cells(text.lines().nth(at).unwrap_or(""));
    let how = format!("scada:{}", p.name);
    let mut out = Out {
        findings: Vec::new(),
        limit: settings.findings,
        how: &how,
    };
    let c = |names: &[String]| col(&header, names);
    let (name, address) = (c(&p.name_cols), c(&p.address_cols));
    for (i, line) in text.lines().enumerate().skip(at + 1) {
        let row = cells(line);
        let get = |i: Option<usize>| i.and_then(|i| row.get(i)).map_or("", String::as_str);
        let (tag, addr) = (get(name), get(address));
        if tag.is_empty() || addr.is_empty() {
            continue;
        }
        let n = u32::try_from(i + 1).unwrap_or(u32::MAX);
        let mut value = addr.to_owned();
        let ty = get(c(&p.type_cols));
        if !ty.is_empty() {
            value.push_str(&format!(" {ty}"));
        }
        let d = get(c(&p.description_cols));
        if !d.is_empty() {
            value.push_str(&format!(" — {d}"));
        }
        out.push("tag", tag, value, n)?;
        let unit = get(c(&p.unit_cols));
        if !unit.is_empty() {
            out.push("unit", tag, unit.to_owned(), n)?;
        }
        let alarm = get(c(&p.alarm_cols));
        if !alarm.is_empty() {
            out.push("alarm", tag, alarm.to_owned(), n)?;
        }
        for s in states(&serde_json::Value::String(get(c(&p.state_cols)).to_owned())) {
            out.push("meaning", tag, s, n)?;
        }
    }
    Ok(out.findings)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings::shipped().unwrap()
    }

    #[test]
    fn ignition_tags_with_units_and_alarms() {
        let export = r#"{
  "name": "EXAMPLE",
  "tagType": "Folder",
  "tags": [
    {
      "name": "Tank1_Level",
      "tagType": "AtomicTag",
      "opcItemPath": "ns=1;s=[EXAMPLE]HR100",
      "dataType": "Float4",
      "engUnit": "m",
      "alarms": [ { "name": "High level", "setpointA": 4.5 } ]
    }
  ]
}"#;
        let f = read(export.as_bytes(), &settings()).unwrap();
        assert!(f.iter().all(|f| f.how == "scada:ignition"));
        let tag = f.iter().find(|f| f.kind == "tag").unwrap();
        assert_eq!(
            (tag.subject.as_str(), tag.value.as_str(), tag.page),
            ("Tank1_Level", "ns=1;s=[EXAMPLE]HR100 Float4", 6)
        );
        assert!(f.iter().any(|f| f.kind == "unit" && f.value == "m"));
        assert!(
            f.iter()
                .any(|f| f.kind == "alarm" && f.value == "High level at 4.5")
        );
    }

    #[test]
    fn fuxa_devices_and_generic_tag_tables_with_state_texts() {
        let fuxa = r#"{"devices": {"d1": {"name": "EXAMPLE PLC", "tags": {"t1": {"name": "Pump_State", "address": "40001", "memaddress": "40001", "type": "Int16"}}}}}"#;
        let f = read(fuxa.as_bytes(), &settings()).unwrap();
        assert!(f.iter().any(|f| f.how == "scada:fuxa"
            && f.subject == "Pump_State"
            && f.value.starts_with("40001")));
        let table = "Tag,Address,Unit,Description,Alarm,States\nPump_101,40001,,EXAMPLE pump,Pump tripped,0=Stopped;1=Running;2=Fault\nFlow_7,30005,m3/h,EXAMPLE flow,,\n";
        let f = read(table.as_bytes(), &settings()).unwrap();
        assert!(f.iter().all(|f| f.how == "scada:tag-table"));
        assert!(f.iter().any(|f| f.kind == "tag"
            && f.subject == "Pump_101"
            && f.value == "40001 — EXAMPLE pump"
            && f.page == 2));
        assert!(
            f.iter()
                .any(|f| f.kind == "meaning" && f.value == "2 = Fault")
        );
        assert!(
            f.iter()
                .any(|f| f.kind == "alarm" && f.value == "Pump tripped")
        );
        assert!(
            f.iter()
                .any(|f| f.kind == "unit" && f.subject == "Flow_7" && f.value == "m3/h")
        );
        let wincc = "Name\tConnection\tAddress\tDataType\tComment\nTemp_1\tEXAMPLE_PLC\t%MW10\tInt\tEXAMPLE temperature\n";
        let f = read(wincc.as_bytes(), &settings()).unwrap();
        assert!(
            f.iter()
                .any(|f| f.how == "scada:wincc" && f.value == "%MW10 Int — EXAMPLE temperature")
        );
        assert!(is_project(table.as_bytes()) && is_project(fuxa.as_bytes()));
        assert!(!is_project(b"time,event\n2026,EXAMPLE"));
    }

    #[test]
    fn hostile_projects_are_refused_with_a_reason() {
        let s = settings();
        assert!(read(b"\xff", &s).is_err());
        assert!(read(b"{\"tagType\": ", &s).unwrap_err().0.contains("JSON"));
        let deep = format!("{}\"tagType\"{}", "[".repeat(200), "]".repeat(200));
        assert!(read(deep.as_bytes(), &s).is_err());
        let mut few = s.clone();
        few.findings = 1;
        let table = "Tag,Address\nA,1\nB,2\n";
        assert!(
            read(table.as_bytes(), &few)
                .unwrap_err()
                .0
                .contains("findings")
        );
        assert!(
            read(b"just some text", &s)
                .unwrap_err()
                .0
                .contains("profile")
        );
    }
}
