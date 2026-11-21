use crate::{
    codec,
    point::{Kind, Point},
};
use kyubi_adapter_contract::connection_setup::{SetupAdapter, SetupDeclaration, SetupDraft};
use std::{
    collections::BTreeSet,
    net::{Ipv4Addr, SocketAddrV4},
    time::Duration,
};
pub(crate) fn declaration(id: &str) -> Result<SetupAdapter, String> {
    let mut d: SetupDeclaration =
        kyubi_source_process::data::toml("setup.toml", include_str!("setup.toml"))
            .map_err(|_| "Invalid setup declaration")?;
    let security: SetupDeclaration = kyubi_source_process::data::toml(
        "package-security.toml",
        include_str!("package-security.toml"),
    )
    .map_err(|_| "Invalid transport declaration")?;
    d.adapter.id = id.into();
    d.adapter.fields.extend(security.adapter.fields);
    d.validate().map_err(str::to_owned)?;
    Ok(d.adapter)
}
pub(crate) fn channel_declaration(id: &str) -> Result<SetupAdapter, String> {
    let mut d: SetupDeclaration =
        kyubi_source_process::data::toml("source-setup.toml", include_str!("source-setup.toml"))
            .map_err(|_| "Invalid point declaration")?;
    d.adapter.id = format!("{id}-channel");
    d.validate().map_err(str::to_owned)?;
    Ok(d.adapter)
}
#[derive(Clone)]
pub(crate) struct Settings {
    pub endpoint: SocketAddrV4,
    pub tcp: bool,
    pub dna: u8,
    pub da1: Option<u8>,
    pub da2: u8,
    pub sna: u8,
    pub sa1: u8,
    pub timeout: Duration,
    pub retries: u64,
    pub poll: Duration,
    pub max_words: u16,
    pub ranges: Vec<Point>,
}
impl Settings {
    pub fn parse(id: &str, draft: &SetupDraft) -> Result<Self, String> {
        declaration(id)?
            .validate_draft_details(draft)
            .map_err(|error| error.to_string())?;
        let value = |key| {
            draft
                .values
                .get(key)
                .map(String::as_str)
                .ok_or("Missing connection setting")
        };
        let integer = |key| {
            value(key)?
                .parse::<u64>()
                .map_err(|_| "Invalid numeric setting")
        };
        if value("acknowledge_insecure")? != "true" {
            return Err("Unprotected transport requires explicit acknowledgement: values and identity are not protected by signing or encryption".into());
        }
        let endpoint = if value("endpoint")?.contains(':') {
            value("endpoint")?
                .parse()
                .map_err(|_| "Use an IPv4 address and port")?
        } else {
            SocketAddrV4::new(
                value("endpoint")?
                    .parse::<Ipv4Addr>()
                    .map_err(|_| "Use a numeric IPv4 address")?,
                codec::PORT,
            )
        };
        if endpoint.port() == 0
            || endpoint.ip().is_unspecified()
            || endpoint.ip().is_multicast()
            || endpoint.ip().is_broadcast()
        {
            return Err("Use one unicast endpoint".into());
        }
        let da1 = match value("da1")? {
            "" => None,
            s => Some(s.parse::<u8>().map_err(|_| "Invalid destination node")?),
        };
        if da1.is_none() && !matches!(endpoint.ip().octets()[3], 1..=codec::NODE_MAX) {
            return Err("Endpoint needs an explicit destination node".into());
        }
        let cap = integer("browse_words")? as usize;
        let mut ranges = Vec::new();
        let mut seen = BTreeSet::new();
        for range in value("browse_ranges")?
            .split(',')
            .filter(|v| !v.trim().is_empty())
        {
            let (first, last) = range
                .trim()
                .split_once('-')
                .ok_or("Use inclusive word ranges")?;
            let first: Point = first.parse()?;
            let last: u16 = last.parse().map_err(|_| "Invalid range end")?;
            if first.bit.is_some() || first.word > last {
                return Err("Invalid word range".into());
            }
            for word in first.word..=last {
                if !seen.insert((first.area, word)) {
                    continue;
                }
                if ranges.len() >= cap {
                    return Err("Probe range exceeds browse_words".into());
                }
                ranges.push(Point {
                    area: first.area,
                    word,
                    bit: None,
                    kind: Kind::word()?,
                });
            }
        }
        Ok(Self {
            endpoint,
            tcp: value("transport")? == "tcp",
            dna: integer("dna")? as u8,
            da1,
            da2: integer("da2")? as u8,
            sna: integer("sna")? as u8,
            sa1: integer("sa1")? as u8,
            timeout: Duration::from_millis(integer("timeout_ms")?),
            retries: integer("retries")?,
            poll: Duration::from_millis(integer("poll_ms")?),
            max_words: integer("max_words")? as u16,
            ranges,
        })
    }
    pub fn destination(&self) -> u8 {
        self.da1.unwrap_or(self.endpoint.ip().octets()[3])
    }
}
pub(crate) fn model(data: &[u8]) -> Result<(String, String), String> {
    const TEXT_WIDTH: usize = 20;
    if data.len() < TEXT_WIDTH * 2 {
        return Err("Truncated controller description".into());
    }
    let text = |bytes: &[u8]| -> Result<String, String> {
        if bytes
            .iter()
            .any(|b| *b != 0 && !b.is_ascii_graphic() && *b != b' ')
        {
            return Err("Invalid controller text".into());
        }
        Ok(String::from_utf8(bytes.to_vec())
            .map_err(|_| "Invalid controller text")?
            .trim_matches(['\0', ' '])
            .to_owned())
    };
    Ok((
        text(&data[..TEXT_WIDTH])?,
        text(&data[TEXT_WIDTH..TEXT_WIDTH * 2])?,
    ))
}
#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn insecure_refused_and_ranges_are_bounded() {
        let mut d = declaration(crate::package::ID)
            .unwrap()
            .initial_draft()
            .unwrap();
        d.values.insert("endpoint".into(), "127.0.0.1".into());
        assert!(Settings::parse(crate::package::ID, &d).is_err());
        d.values
            .insert("acknowledge_insecure".into(), "true".into());
        d.values
            .insert("browse_ranges".into(), "DM0-1,EM1:200-201,CIO0-0".into());
        let s = Settings::parse(crate::package::ID, &d).unwrap();
        assert_eq!(s.endpoint.port(), codec::PORT);
        assert_eq!(s.ranges.len(), 5);
        assert_eq!(s.ranges[2].area, "EM1".parse().unwrap());
        d.values.insert("browse_words".into(), "4".into());
        assert!(Settings::parse(crate::package::ID, &d).is_err());
    }
}
