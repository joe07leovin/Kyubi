use crate::codec;
use kyubi_adapter_contract::{
    adapter_source::WireChannel,
    connection_setup::{SetupAdapter, SetupDeclaration, SetupDraft},
};
use std::{collections::BTreeSet, time::Duration};

pub(crate) fn declaration(id: &str) -> Result<SetupAdapter, String> {
    let mut a: SetupDeclaration =
        kyubi_source_process::data::toml("setup.toml", include_str!("setup.toml"))
            .map_err(|_| "Invalid setup")?;
    let b: SetupDeclaration = kyubi_source_process::data::toml(
        "package-security.toml",
        include_str!("package-security.toml"),
    )
    .map_err(|_| "Invalid security setup")?;
    a.adapter.id = id.into();
    a.adapter.fields.extend(b.adapter.fields);
    a.adapter.actions = b.adapter.actions;
    a.validate().map_err(str::to_owned)?;
    Ok(a.adapter)
}
pub(crate) fn channel_declaration(id: &str) -> Result<SetupAdapter, String> {
    let mut a: SetupDeclaration =
        kyubi_source_process::data::toml("source-setup.toml", include_str!("source-setup.toml"))
            .map_err(|_| "Invalid point setup")?;
    a.adapter.id = format!("{id}-channel");
    a.validate().map_err(str::to_owned)?;
    Ok(a.adapter)
}
#[derive(Clone)]
pub(crate) struct Settings {
    pub endpoints: Vec<(String, u16)>,
    pub tls: bool,
    pub casdu: u16,
    pub k: usize,
    pub w: u16,
    pub t0: Duration,
    pub t1: Duration,
    pub t2: Duration,
    pub t3: Duration,
    pub reconnect: Duration,
    pub pull: Duration,
    pub browse_points: usize,
    pub browse_timeout: Duration,
    pub trust_files: usize,
    pub expiry_warning_days: u64,
    pub offset: i32,
    pub server_ca: String,
}
impl Settings {
    pub fn parse(id: &str, draft: &SetupDraft) -> Result<Self, String> {
        declaration(id)?
            .validate_draft_details(draft)
            .map_err(|error| error.to_string())?;
        let value = |key: &str| {
            draft
                .values
                .get(key)
                .map(String::as_str)
                .ok_or_else(|| format!("Missing {key}"))
        };
        let integer = |key: &str| {
            value(key)?
                .parse::<u64>()
                .map_err(|_| format!("Invalid {key}"))
        };
        let duration = |key| integer(key).map(Duration::from_millis);
        let mut endpoints = Vec::new();
        for item in value("endpoints")?.split(',') {
            let (host, port) = item
                .trim()
                .rsplit_once(':')
                .ok_or("Use host:port endpoints")?;
            let host = host
                .strip_prefix('[')
                .and_then(|v| v.strip_suffix(']'))
                .unwrap_or(host);
            if host.is_empty()
                || host.chars().any(|c| {
                    c.is_whitespace() || c.is_control() || matches!(c, '/' | '@' | '?' | '#')
                })
            {
                return Err("Invalid endpoint host".into());
            }
            let port: u16 = port.parse().map_err(|_| "Invalid endpoint port")?;
            if port == 0 || endpoints.contains(&(host.to_owned(), port)) {
                return Err("Invalid or duplicate endpoint".into());
            }
            endpoints.push((host.into(), port));
        }
        let tls = value("transport")? == "tls";
        if !tls && value("acknowledge_insecure")? != "true" {
            return Err("Explicit insecure acknowledgement required".into());
        }
        let offset = value("clock_offset_minutes")?
            .parse::<i32>()
            .map_err(|_| "Invalid device clock offset")?;
        if !(-1440..=1440).contains(&offset) {
            return Err("Device UTC offset outside one day".into());
        }
        let s = Self {
            endpoints,
            tls,
            casdu: integer("casdu")? as u16,
            k: integer("k")? as usize,
            w: integer("w")? as u16,
            t0: duration("t0_ms")?,
            t1: duration("t1_ms")?,
            t2: duration("t2_ms")?,
            t3: duration("t3_ms")?,
            reconnect: duration("reconnect_ms")?,
            pull: duration("pull_ms")?,
            browse_points: integer("browse_points")? as usize,
            browse_timeout: duration("browse_timeout_ms")?,
            trust_files: integer("trust_files")? as usize,
            expiry_warning_days: integer("expiry_warning_days")?,
            offset,
            server_ca: value("server_ca")?.into(),
        };
        if s.w as usize > s.k || s.t2 >= s.t1 || s.t1 >= s.t3 {
            return Err("Require w <= k and t2 < t1 < t3".into());
        }
        Ok(s)
    }
    pub fn channels(&self, id: &str, channels: &[WireChannel]) -> Result<(), String> {
        let schema = channel_declaration(id)?;
        let mut seen = BTreeSet::new();
        for c in channels {
            let draft = SetupDraft {
                adapter: schema.id.clone(),
                values: c.settings.clone(),
            };
            schema
                .validate_draft_details(&draft)
                .map_err(|error| error.to_string())?;
            let (ca, ioa, tid) = point(c)?;
            if c.protocol.namespace != "iec104"
                || c.encoding != "bytes"
                || ca != self.casdu
                || !seen.insert((ca, ioa))
                || codec::layout(tid).is_none()
            {
                return Err("Invalid or duplicate IEC 104 point".into());
            }
        }
        Ok(())
    }
}
pub(crate) fn point(c: &WireChannel) -> Result<(u16, u32, u8), String> {
    let ca: u16 = c
        .settings
        .get("casdu")
        .ok_or("Missing CASDU")?
        .parse()
        .map_err(|_| "Invalid CASDU")?;
    let ioa: u32 = c
        .settings
        .get("ioa")
        .ok_or("Missing IOA")?
        .parse()
        .map_err(|_| "Invalid IOA")?;
    let tid: u8 = c
        .settings
        .get("type_id")
        .ok_or("Missing type id")?
        .parse()
        .map_err(|_| "Invalid type id")?;
    if ca == 0
        || ca == u16::MAX
        || ioa > codec::IOA_MAX
        || c.address != format!("{ca}/{ioa}")
        || codec::layout(tid).is_none()
    {
        return Err("Point address/type mismatch".into());
    }
    Ok((ca, ioa, tid))
}
pub(crate) fn channel(object: &codec::Object) -> WireChannel {
    WireChannel {
        protocol: kyubi_adapter_contract::adapter_source::WireProtocol {
            namespace: "iec104".into(),
        },
        address: format!("{}/{}", object.casdu, object.ioa),
        encoding: "bytes".into(),
        settings: [
            ("casdu".into(), object.casdu.to_string()),
            ("ioa".into(), object.ioa.to_string()),
            ("type_id".into(), object.type_id.to_string()),
        ]
        .into(),
    }
}
