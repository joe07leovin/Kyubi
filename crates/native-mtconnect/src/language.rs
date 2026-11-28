//! MTConnect observations on the shared translation port. One observation element at its
//! data item id decodes into the value model the reading is sealed from; its quality is the
//! reviewed `quality.toml`.
use crate::{policy, xml};
use kyubi_adapter_contract::adapter_source::SourceFailure;
use kyubi_clr::{
    Error,
    labels::LabelQuality,
    profile::{Capability, Language, Model, Wire},
};
use kyubi_core::Hash32;
use kyubi_plant_source::config;
use serde_json::value::RawValue;
use std::collections::BTreeMap;

/// Observations bounded by the package policy.
#[derive(Debug)]
pub struct ObservationLanguage {
    quality: LabelQuality,
    frame_bytes: usize,
    pending: usize,
    digest: Hash32,
}

impl ObservationLanguage {
    /// The reviewed quality table under the package policy.
    /// # Errors
    /// The table or the policy is invalid.
    pub fn load() -> Result<Self, SourceFailure> {
        let p = policy().map_err(config)?;
        let quality = kyubi_plant_source::labels(
            include_str!("../../../connectors/native-mtconnect/quality.toml"),
            &p,
        )?;
        let digest = kyubi_clr::digest(format!("mtconnect-observations/1 {quality:?}").as_bytes());
        Ok(Self {
            quality,
            frame_bytes: p.frame_bytes.get(),
            pending: p.pending.get(),
            digest,
        })
    }

    /// The value model of one observation: its sealed payload, source time and quality.
    pub(crate) fn model(&self, row: &xml::Observation) -> Result<Model, SourceFailure> {
        let time = observation_time(&row.timestamp)
            .ok_or_else(|| config("invalid observation timestamp"))?;
        let quality = self.quality.quality(|field| match field {
            "value" => Some(row.value.as_str()),
            "element" => Some(row.kind.as_str()),
            _ => field
                .strip_prefix('@')
                .and_then(|name| row.attributes.get(name))
                .map(String::as_str),
        });
        let value = serde_json::json!({"data_item_id":row.id,"sequence":row.sequence,"timestamp":row.timestamp,"kind":row.kind,"attributes":row.attributes,"value":row.value});
        let payload = kyubi_plant_source::json(&value, self.frame_bytes)?;
        Ok(Model {
            key: row.id.clone(),
            value: RawValue::from_string(String::from_utf8(payload).map_err(config)?)
                .map_err(config)?,
            time_ms: Some(time),
            quality: Some(quality),
            unit: None,
            status: None,
        })
    }
}

fn name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
}

impl Language for ObservationLanguage {
    fn digest(&self) -> Hash32 {
        self.digest
    }
    fn capability(&self) -> Capability {
        Capability::Both
    }
    fn fidelity(&self) -> &'static str {
        "semantic: element, attributes and text are exact; XML escaping, CDATA and attribute order are not kept"
    }
    fn decode(&self, wire: &Wire) -> Result<Model, Error> {
        if wire.bytes.len() > self.frame_bytes {
            return Err(Error::Budget("message bytes"));
        }
        // The element is read by the package's one bounded parser, inside a streams document.
        let mut document =
            br#"<MTConnectStreams xmlns="urn:mtconnect.org:MTConnectStreams:2.2"><Header instanceId="0"/>"#
                .to_vec();
        document.extend(&wire.bytes);
        document.extend(b"</MTConnectStreams>");
        let doc = xml::decode(&document, self.pending).map_err(|_| Error::Wire("observation"))?;
        let [row] = doc.observations.as_slice() else {
            return Err(Error::Wire("exactly one observation"));
        };
        if row.id != wire.path {
            return Err(Error::Wire("observation does not match its data item"));
        }
        self.model(row)
            .map_err(|_| Error::Wire("observation value"))
    }
    fn encode(&self, model: &Model) -> Result<Wire, Error> {
        #[derive(serde::Deserialize)]
        struct Sealed {
            kind: String,
            attributes: BTreeMap<String, String>,
            value: String,
        }
        let sealed: Sealed = serde_json::from_str(model.value.get())?;
        if !name(&sealed.kind) || sealed.attributes.keys().any(|k| !name(k)) {
            return Err(Error::Wire("observation names"));
        }
        let mut text = format!("<{}", sealed.kind);
        for (k, v) in &sealed.attributes {
            text += &format!(" {k}=\"{}\"", quick_xml::escape::escape(v.as_str()));
        }
        text += &format!(
            ">{}</{}>",
            quick_xml::escape::escape(sealed.value.as_str()),
            sealed.kind
        );
        let wire = Wire {
            path: model.key.clone(),
            bytes: text.into_bytes(),
        };
        // Only what decodes back to this exact model is encoded.
        if serde_json::to_vec(&self.decode(&wire)?)? != serde_json::to_vec(model)? {
            return Err(Error::Wire("model is not an exact observation"));
        }
        Ok(wire)
    }
}

/// The observation contract's RFC 3339 input; calendar conversion is shared, format is local.
fn observation_time(text: &str) -> Option<i64> {
    use time::{format_description::BorrowedFormatItem as Item, macros::format_description};
    const DATE: &[Item<'static>] = format_description!("[year]-[month]-[day]");
    const CLOCK: &[Item<'static>] = format_description!("[hour]:[minute]:[second]");
    const FRACTION: &[Item<'static>] = format_description!(".[subsecond digits:1+]");
    const FRACTION_ITEM: Item<'static> = Item::Compound(FRACTION);
    const SEPARATORS: &[Item<'static>] = &[
        Item::StringLiteral("T"),
        Item::StringLiteral("t"),
        Item::StringLiteral(" "),
    ];
    const UTC: &[Item<'static>] = &[Item::StringLiteral("Z"), Item::StringLiteral("z")];
    const OFFSET: &[Item<'static>] =
        format_description!("[offset_hour sign:mandatory]:[offset_minute]");
    const BASE: &[Item<'static>] = &[
        Item::Compound(DATE),
        Item::First(SEPARATORS),
        Item::Compound(CLOCK),
        Item::Optional(&FRACTION_ITEM),
    ];
    const UTC_TIME: &[Item<'static>] = &[Item::Compound(BASE), Item::First(UTC)];
    const OFFSET_TIME: &[Item<'static>] = &[Item::Compound(BASE), Item::Compound(OFFSET)];
    let year = text.split_once('-')?.0;
    if year.len() != "0000".len() || !year.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let mut fields = kyubi_fs::calendar::parse_fields(text, UTC_TIME)
        .or_else(|| kyubi_fs::calendar::parse_fields(text, OFFSET_TIME))?;
    if fields.offset_hour().is_none() {
        fields.set_offset_hour(0)?;
    }
    kyubi_fs::calendar::to_unix_millis(kyubi_fs::calendar::instant(fields)?)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod time_tests {
    use super::*;
    #[test]
    fn observations_keep_their_original_timestamp_and_exact_source_millis() {
        let language = ObservationLanguage::load().unwrap();
        for (text, expected) in [
            ("2026-11-28 00:00:00Z", Some(1795824000000)),
            ("2026-11-28T01:02:03.123456789012Z", Some(1795827723123)),
            ("2026-11-28T01:02:03.Z", None),
            ("2026-11-28T01:02:03-00:30", Some(1795829523000)),
            ("2026-1-1T1:2:3Z", None),
            ("1969-12-31T23:59:59.999Z", Some(-1)),
            ("1969-12-31T23:59:59.000000001Z", Some(-1000)),
            ("2000-02-29T00:00:00+05:30", Some(951762600000)),
            ("2016-12-31T23:59:60Z", Some(1483228800000)),
            ("2016-12-31T23:59:60.123456789Z", Some(1483228800123)),
            ("2017-01-01t00:00:00z", Some(1483228800000)),
            ("2026-11-28T01:00:00+01:00", Some(1795824000000)),
            ("2026-11-28T01:00:00+23:59", Some(1795741260000)),
            ("+10000-01-01T00:00:00Z", None),
            ("2026-13-28T25:61:00Z", None),
            ("2016-12-31T23:59:59.999999999Z", Some(1483228799999)),
            ("2026-11-15T10:20:60.250Z", Some(1794738060250)),
            ("2017-01-01T00:59:60.125+01:00", Some(1483228800125)),
            ("2026-11-28T00:00:00+00:60", None),
            ("2026-11-28T00:00:00", None),
            ("-0001-01-01T00:00:00Z", None),
        ] {
            let row = xml::Observation {
                id: "point".into(),
                sequence: 1,
                timestamp: text.into(),
                kind: "Position".into(),
                attributes: BTreeMap::new(),
                value: "1".into(),
            };
            let model = language.model(&row);
            if let Some(expected) = expected {
                let model = model.unwrap();
                assert_eq!(model.time_ms, Some(expected), "{text}");
                let payload: serde_json::Value = serde_json::from_str(model.value.get()).unwrap();
                assert_eq!(
                    payload["timestamp"], text,
                    "original evidence must not be reformatted"
                );
            } else {
                assert!(model.is_err(), "{text}");
            }
        }
    }
}
