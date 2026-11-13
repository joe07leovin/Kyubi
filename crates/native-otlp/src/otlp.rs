//! The OTLP/HTTP JSON subset this package writes and its simulator reads: one
//! ExportLogsServiceRequest, lowerCamelCase fields, 64-bit integers as strings and
//! bytes as standard base64, as the OTLP JSON encoding requires.
use base64::{Engine, engine::general_purpose::STANDARD};
use kyubi_core::{Envelope, LogId, Record, TimestampMs};
use serde_json::{Value, json};

/// Path of the logs signal below the receiver's base address.
pub const LOGS_PATH: &str = "v1/logs";
/// Attribute that carries the envelope's sequence in its log.
pub const SEQUENCE: &str = "kyubi.sequence";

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

/// One log record per envelope: the sealed bytes as the body, identity as attributes.
fn record(log: &LogId, envelope: &Envelope) -> Value {
    // Device time where the record has one; Kyubi's own observation time otherwise.
    let (time, observed) = match envelope.record() {
        Record::RawPayload(value) => (value.t_origin.and_then(nanos), nanos(value.t_wall)),
        Record::DataGap(gap) => (nanos(gap.detected_at), nanos(gap.detected_at)),
        _ => (None, None),
    };
    let mut record = json!({
        "body": {"bytesValue": STANDARD.encode(envelope.to_bytes())},
        "attributes": [
            text("kyubi.log", log.to_string()),
            {"key": SEQUENCE, "value": {"intValue": envelope.id().get().to_string()}},
            text("kyubi.key", key(log, envelope)),
            text("kyubi.kind", format!("{:?}", envelope.record().kind())),
        ],
    });
    if let Some(time) = time {
        record["timeUnixNano"] = time.into();
    }
    if let Some(observed) = observed {
        record["observedTimeUnixNano"] = observed.into();
    }
    record
}

/// The JSON request body for these envelopes, in envelope order.
pub fn export(log: &LogId, service: &str, envelopes: &[Envelope]) -> Vec<u8> {
    let records: Vec<Value> = envelopes.iter().map(|e| record(log, e)).collect();
    json!({"resourceLogs": [{
        "resource": {"attributes": [text("service.name", service.to_owned())]},
        "scopeLogs": [{
            "scope": {"name": "kyubi", "version": env!("CARGO_PKG_VERSION")},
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

/// Sequence and sealed bytes of every log record of a request, in order.
pub fn records(body: &[u8]) -> Result<Vec<(u64, Vec<u8>)>, String> {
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
                    .find(|attribute| attribute["key"] == SEQUENCE)
                    .and_then(|attribute| integer(&attribute["value"]["intValue"]))
                    .ok_or_else(|| format!("log record without {SEQUENCE}"))?;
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
