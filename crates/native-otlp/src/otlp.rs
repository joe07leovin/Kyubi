//! The OTLP/HTTP JSON subset this package writes and its simulator reads: one
//! ExportLogsServiceRequest, lowerCamelCase fields, 64-bit integers as strings and
//! bytes as standard base64, as the OTLP JSON encoding requires.
use base64::{Engine, engine::general_purpose::STANDARD};
use kyubi_core::{Envelope, LogId, Record, TimestampMs};
use kyubi_sink_layout::{Field, Layout, Rules};
use serde_json::{Value, json};

/// Path of the logs signal below the receiver's base address.
pub const LOGS_PATH: &str = "v1/logs";

/// An attribute name this package may write: not the resource's own `service.name`.
fn attribute_name(name: &str) -> Result<(), String> {
    if name == "service.name" {
        return Err("service.name is the resource attribute of the service name setting".into());
    }
    Ok(())
}
const LAYOUT_RULES: Rules = Rules {
    allowed: &[Field::Log, Field::Sequence, Field::Key, Field::Kind],
    required: &[Field::Sequence],
    name: attribute_name,
};
/// The attribute layout: the shipped one when `site` is empty, else the site's file.
/// The body (evidence) and the record times are OTLP's own fields, not attributes.
pub fn layout(site: &str) -> Result<Layout, String> {
    Layout::select(
        include_str!("../../../connectors/native-otlp/layout.toml"),
        site,
        &LAYOUT_RULES,
    )
}

/// Channel identity a destination keys ordering by; the log id for log-wide records.
pub fn key(log: &LogId, envelope: &Envelope) -> String {
    match envelope.record() {
        Record::RawPayload(value) => value.channel.id().to_string(),
        Record::DataGap(gap) => gap.channel.to_string(),
        _ => log.to_string(),
    }
}

fn nanos(time: TimestampMs) -> Option<String> {
    u64::try_from(time.get())
        .ok()?
        .checked_mul(1_000_000)
        .map(|nanos| nanos.to_string())
}

fn text(key: &str, value: String) -> Value {
    json!({"key": key, "value": {"stringValue": value}})
}

/// One log record per envelope: the sealed bytes as the body, identity as the
/// layout's attributes.
fn record(layout: &Layout, log: &LogId, envelope: &Envelope) -> Value {
    // Device time where the record has one; Kyubi's own observation time otherwise.
    let (time, observed) = match envelope.record() {
        Record::RawPayload(value) => (value.t_origin.and_then(nanos), nanos(value.t_wall)),
        Record::DataGap(gap) => (nanos(gap.detected_at), nanos(gap.detected_at)),
        _ => (None, None),
    };
    let attributes: Vec<Value> = layout
        .outputs()
        .iter()
        .filter_map(|output| match output.field {
            Field::Log => Some(text(&output.name, log.to_string())),
            Field::Sequence => Some(json!({
                "key": output.name,
                "value": {"intValue": envelope.id().get().to_string()},
            })),
            Field::Key => Some(text(&output.name, key(log, envelope))),
            Field::Kind => Some(text(&output.name, kyubi_sink_layout::kind(envelope))),
            // Not allowed by the rules: the body and the record times carry these.
            Field::Evidence | Field::SourceTime | Field::ObservedTime => None,
        })
        .collect();
    let mut record = json!({
        "body": {"bytesValue": STANDARD.encode(envelope.to_bytes())},
        "attributes": attributes,
    });
    if let Some(time) = time {
        record["timeUnixNano"] = time.into();
    }
    if let Some(observed) = observed {
        record["observedTimeUnixNano"] = observed.into();
    }
    record
}

/// What one export names: the attribute layout, the resource's service name and the
/// instrumentation scope name.
pub struct Names<'a> {
    /// Attribute layout of every log record.
    pub layout: &'a Layout,
    /// Value of the resource's service.name.
    pub service: &'a str,
    /// Instrumentation scope name.
    pub scope: &'a str,
}

/// The JSON request body for these envelopes, in envelope order.
pub fn export(names: &Names<'_>, log: &LogId, envelopes: &[Envelope]) -> Vec<u8> {
    let records: Vec<Value> = envelopes
        .iter()
        .map(|e| record(names.layout, log, e))
        .collect();
    json!({"resourceLogs": [{
        "resource": {"attributes": [text("service.name", names.service.to_owned())]},
        "scopeLogs": [{
            "scope": {"name": names.scope, "version": env!("CARGO_PKG_VERSION")},
            "logRecords": records,
        }],
    }]})
    .to_string()
    .into_bytes()
}

/// A 64-bit integer as the JSON encoding allows it: a decimal string or a number.
pub fn integer(value: &Value) -> Option<u64> {
    match value {
        Value::String(text) => text.parse().ok(),
        other => other.as_u64(),
    }
}

/// Rejected record count and the receiver's message from an export reply body.
/// An empty body or one without `partialSuccess` means everything was accepted.
pub fn rejected(body: &[u8]) -> Result<(u64, String), String> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok((0, String::new()));
    }
    let reply: Value = serde_json::from_slice(body)
        .map_err(|_| "OTLP receiver sent an export reply that is not JSON".to_owned())?;
    let Some(partial) = reply.get("partialSuccess") else {
        return Ok((0, String::new()));
    };
    let count = match partial.get("rejectedLogRecords") {
        None => 0,
        Some(value) => integer(value).ok_or_else(|| {
            "OTLP receiver sent an unreadable rejected log record count".to_owned()
        })?,
    };
    let message = partial
        .get("errorMessage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    Ok((count, message))
}

/// The `message` of a google.rpc.Status error body, if the receiver sent one.
pub fn status_message(body: &[u8]) -> String {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|status| status.get("message")?.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Sequence (the attribute named `name`) and sealed bytes of every log record of a
/// request, in order.
pub fn records(body: &[u8], name: &str) -> Result<Vec<(u64, Vec<u8>)>, String> {
    let request: Value =
        serde_json::from_slice(body).map_err(|_| "request is not OTLP JSON".to_owned())?;
    let list = |value: &Value, field: &str| -> Vec<Value> {
        value
            .get(field)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let mut out = Vec::new();
    for resource in list(&request, "resourceLogs") {
        for scope in list(&resource, "scopeLogs") {
            for record in list(&scope, "logRecords") {
                let sequence = list(&record, "attributes")
                    .iter()
                    .find(|attribute| attribute["key"] == name)
                    .and_then(|attribute| integer(&attribute["value"]["intValue"]))
                    .ok_or_else(|| format!("log record without {name}"))?;
                let bytes = record["body"]["bytesValue"]
                    .as_str()
                    .and_then(|text| STANDARD.decode(text).ok())
                    .ok_or_else(|| "log record body is not base64 bytes".to_owned())?;
                out.push((sequence, bytes));
            }
        }
    }
    Ok(out)
}
