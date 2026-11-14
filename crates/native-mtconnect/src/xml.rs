//! Bounded MTConnect Devices/Streams XML interpretation; no DTD or external entities.
use kyubi_core::adapter_source::SourceFailure as E;
use kyubi_plant_source::config;
use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};
use std::collections::BTreeMap;
#[derive(Clone)]
pub struct Observation {
    pub id: String,
    pub sequence: u64,
    pub timestamp: String,
    pub kind: String,
    pub attributes: BTreeMap<String, String>,
    pub value: String,
}
pub struct Document {
    pub version: String,
    pub instance: u64,
    pub first: u64,
    pub next: u64,
    pub items: Vec<String>,
    pub observations: Vec<Observation>,
}
fn attrs(e: &BytesStart<'_>, reader: &Reader<&[u8]>) -> Result<BTreeMap<String, String>, E> {
    let mut out = BTreeMap::new();
    for attr in e.attributes() {
        let attr = attr.map_err(config)?;
        let name = std::str::from_utf8(attr.key.as_ref())
            .map_err(config)?
            .to_owned();
        let value = attr
            .decode_and_unescape_value(reader.decoder())
            .map_err(config)?
            .into_owned();
        if out.insert(name, value).is_some() {
            return Err(E::Configuration);
        }
    }
    Ok(out)
}
pub fn decode(body: &[u8], maximum: usize) -> Result<Document, E> {
    let mut reader = Reader::from_reader(body);
    let mut doc = Document {
        version: String::new(),
        instance: 0,
        first: 0,
        next: 0,
        items: vec![],
        observations: vec![],
    };
    let mut depth = 0usize;
    let mut observation: Option<(usize, Observation)> = None;
    let mut root = false;
    let mut completed = false;
    let mut header = false;
    loop {
        match reader.read_event().map_err(config)? {
            Event::Start(ref e) | Event::Empty(ref e) => {
                if completed {
                    return Err(E::Configuration);
                }
                let a = attrs(e, &reader)?;
                let name = std::str::from_utf8(e.local_name().as_ref())
                    .map_err(config)?
                    .to_owned();
                let is_empty =
                    body.get(reader.buffer_position().saturating_sub(2) as usize) == Some(&b'/');
                if observation.is_some() {
                    return Err(E::Unsupported);
                }
                if !root {
                    if !matches!(name.as_str(), "MTConnectDevices" | "MTConnectStreams") {
                        return Err(E::Configuration);
                    }
                    let namespace = a
                        .iter()
                        .find(|(k, v)| {
                            k.starts_with("xmlns") && v.starts_with("urn:mtconnect.org:MTConnect")
                        })
                        .map(|(_, v)| v)
                        .ok_or(E::Configuration)?;
                    doc.version = namespace
                        .rsplit(':')
                        .next()
                        .ok_or(E::Configuration)?
                        .to_owned();
                    root = true;
                }
                if name == "Header" {
                    if header {
                        return Err(E::Configuration);
                    }
                    header = true;
                    doc.instance = a
                        .get("instanceId")
                        .ok_or(E::Configuration)?
                        .parse()
                        .map_err(config)?;
                    doc.first = a
                        .get("firstSequence")
                        .map(|s| s.parse())
                        .transpose()
                        .map_err(config)?
                        .unwrap_or(0);
                    doc.next = a
                        .get("nextSequence")
                        .map(|s| s.parse())
                        .transpose()
                        .map_err(config)?
                        .unwrap_or(0);
                }
                if name == "DataItem" {
                    let id = a.get("id").ok_or(E::Configuration)?.clone();
                    if doc.items.contains(&id) {
                        return Err(E::Configuration);
                    }
                    doc.items.push(id);
                    if doc.items.len() > maximum {
                        return Err(E::Budget);
                    }
                }
                if let Some(id) = a.get("dataItemId") {
                    let obs = Observation {
                        id: id.clone(),
                        sequence: a
                            .get("sequence")
                            .ok_or(E::Configuration)?
                            .parse()
                            .map_err(config)?,
                        timestamp: a.get("timestamp").ok_or(E::Configuration)?.clone(),
                        kind: name,
                        attributes: a,
                        value: String::new(),
                    };
                    if is_empty {
                        doc.observations.push(obs);
                    } else {
                        observation = Some((depth + 1, obs));
                    }
                }
                if !is_empty {
                    depth += 1;
                    if depth > maximum {
                        return Err(E::Budget);
                    }
                }
            }
            Event::End(_) => {
                if depth == 0 {
                    return Err(E::Configuration);
                }
                if observation.as_ref().is_some_and(|(at, _)| *at == depth)
                    && let Some((_, obs)) = observation.take()
                {
                    doc.observations.push(obs);
                }
                depth -= 1;
                if depth == 0 {
                    completed = true;
                }
            }
            Event::Text(e) => {
                if let Some((_, obs)) = &mut observation {
                    let text = e.decode().map_err(config)?;
                    obs.value
                        .push_str(&quick_xml::escape::unescape(&text).map_err(config)?);
                }
            }
            Event::GeneralRef(e) => {
                if let Some((_, obs)) = &mut observation {
                    let name = e.decode().map_err(config)?;
                    let text = format!("&{name};");
                    obs.value
                        .push_str(&quick_xml::escape::unescape(&text).map_err(config)?);
                } else {
                    return Err(E::Configuration);
                }
            }
            Event::CData(e) => {
                if let Some((_, obs)) = &mut observation {
                    obs.value.push_str(&e.decode().map_err(config)?);
                }
            }
            Event::DocType(_) => return Err(E::Unsupported),
            Event::Eof => break,
            _ => {}
        }
        if doc.observations.len() > maximum {
            return Err(E::Budget);
        }
    }
    if !root || !header || depth != 0 || observation.is_some() {
        return Err(E::Configuration);
    }
    Ok(doc)
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn source_clock_sequence_and_native_flags_survive() {
        let xml=br#"<MTConnectStreams xmlns="urn:mtconnect.org:MTConnectStreams:2.2"><Header instanceId="7" firstSequence="1" nextSequence="10"/><Streams><Samples><Temperature dataItemId="temp" sequence="9" timestamp="2026-01-01T00:00:00Z" quality="VALID">1.250</Temperature></Samples></Streams></MTConnectStreams>"#;
        let d = decode(xml, 64).unwrap();
        assert_eq!(d.version, "2.2");
        assert_eq!(d.observations[0].value, "1.250");
        assert_eq!(d.observations[0].sequence, 9);
        assert_eq!(d.observations[0].attributes["quality"], "VALID");
    }
    #[test]
    fn escaped_text_and_numeric_references_are_preserved() {
        let xml = br#"<MTConnectStreams xmlns="urn:mtconnect.org:MTConnectStreams:2.2"><Header instanceId="1" firstSequence="1" nextSequence="2"/><Streams><Message dataItemId="m" sequence="1" timestamp="2026-01-01T00:00:00Z">A&amp;B&#x21;</Message></Streams></MTConnectStreams>"#;
        assert_eq!(decode(xml, 64).unwrap().observations[0].value, "A&B!");
        let two_roots = [xml.as_slice(), xml.as_slice()].concat();
        assert!(decode(&two_roots, 64).is_err());
    }
    #[test]
    fn dtd_nested_values_and_missing_header_fail() {
        assert!(
            decode(
                br#"<!DOCTYPE foo [<!ENTITY x SYSTEM "file:///etc/passwd">]><MTConnectStreams/>"#,
                64
            )
            .is_err()
        );
        assert!(decode(b"<MTConnectStreams/>", 64).is_err());
    }
}
