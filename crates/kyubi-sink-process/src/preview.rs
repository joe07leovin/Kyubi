//! Preview pieces ("Will send"): a delivering package's own rendered output, each part marked
//! with the contract line whose field produced it. Nothing here renders anything of its own;
//! one shared place, used by every package that previews.
use kyubi_adapter_contract::adapter_sink::{MappedLine, PreviewItem, PreviewPiece};
use serde_json::Value;

/// The column, key or tag name a line's output field gives: the part after its container
/// (`reading.measured` gives `measured`, `payload.value` gives `value`), or the whole field.
#[must_use]
pub fn column(field: &str) -> &str {
    field.rsplit_once('.').map_or(field, |(_, c)| c)
}

/// The line field whose column is `name`, if a line maps it.
#[must_use]
pub fn field_of<'a>(lines: &'a [MappedLine], name: &str) -> Option<&'a str> {
    lines
        .iter()
        .find(|l| column(&l.field) == name)
        .map(|l| l.field.as_str())
}

/// A value as a person reads it: a string without its quotes, anything else as JSON.
#[must_use]
pub fn plain(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

/// Append framing text, joined to the framing before it.
pub fn push(out: &mut Vec<PreviewPiece>, text: impl Into<String>) {
    let text = text.into();
    match out.last_mut() {
        Some(last) if last.field.is_none() && last.value.is_none() => last.text.push_str(&text),
        _ => out.push(PreviewPiece {
            text,
            field: None,
            value: None,
        }),
    }
}

fn object(value: &Value, lines: &[MappedLine], depth: usize, out: &mut Vec<PreviewPiece>) {
    let Value::Object(map) = value else {
        push(out, value.to_string());
        return;
    };
    let pad = "  ".repeat(depth + 1);
    push(out, "{\n");
    let count = map.len();
    for (index, (key, member)) in map.iter().enumerate() {
        push(out, pad.clone());
        let key_text = Value::String(key.clone()).to_string();
        match (member, field_of(lines, key)) {
            (Value::Object(_), _) => {
                push(out, format!("{key_text}: "));
                object(member, lines, depth + 1, out);
            }
            (_, Some(field)) => out.push(PreviewPiece {
                text: format!("{key_text}: {member}"),
                field: Some(field.to_owned()),
                value: plain(member),
            }),
            (_, None) => push(out, format!("{key_text}: {member}")),
        }
        push(out, if index + 1 < count { ",\n" } else { "\n" });
    }
    push(out, format!("{}}}", "  ".repeat(depth)));
}

/// A JSON body (webhook) as the delivery builds it with `Layout::object`.
#[must_use]
pub fn json(body: &Value, lines: &[MappedLine]) -> Vec<PreviewPiece> {
    let mut out = Vec::new();
    object(body, lines, 0, &mut out);
    out
}

/// An Influx line as `kyubi_clr::influx_line::write` writes it, split at its unescaped commas and
/// spaces so each `name=value` is one piece.
#[must_use]
pub fn influx(text: &str, lines: &[MappedLine]) -> Vec<PreviewPiece> {
    let mut out = Vec::new();
    let (mut token, mut escaped, mut quoted) = (String::new(), false, false);
    let flush = |token: &mut String, out: &mut Vec<PreviewPiece>| {
        if token.is_empty() {
            return;
        }
        let name = token
            .split_once('=')
            .map(|(k, _)| k.replace("\\ ", " ").replace("\\,", ","));
        match name.as_deref().and_then(|n| field_of(lines, n)) {
            Some(field) => out.push(PreviewPiece {
                text: token.clone(),
                field: Some(field.to_owned()),
                value: token
                    .split_once('=')
                    .map(|(_, v)| v.trim_matches('"').trim_end_matches(['i', 'u']).to_owned()),
            }),
            None => push(out, token.clone()),
        }
        token.clear();
    };
    for ch in text.chars() {
        if escaped {
            token.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' => {
                escaped = true;
                token.push(ch);
            }
            '"' => {
                quoted = !quoted;
                token.push(ch);
            }
            ',' | ' ' | '\n' if !quoted => {
                flush(&mut token, &mut out);
                push(&mut out, ch.to_string());
            }
            _ => token.push(ch),
        }
    }
    flush(&mut token, &mut out);
    out
}

/// A message body as sent: JSON (an object) laid out as [`json`] does, with each line's key
/// marked; any other body by its size and its first bytes in hex (a sealed record is binary).
#[must_use]
pub fn body(bytes: &[u8], lines: &[MappedLine], shown_bytes: usize) -> Vec<PreviewPiece> {
    if let Ok(value @ Value::Object(_)) = serde_json::from_slice::<Value>(bytes) {
        return json(&value, lines);
    }
    let mut out = Vec::new();
    let hex = kyubi_fs::hex::encode(&bytes[..bytes.len().min(shown_bytes)]);
    let rest = if bytes.len() > shown_bytes {
        "\u{2026}"
    } else {
        ""
    };
    push(&mut out, format!("{} bytes: {hex}{rest}\n", bytes.len()));
    out
}

/// One item.
#[must_use]
pub fn item(place: impl Into<String>, pieces: Vec<PreviewPiece>) -> PreviewItem {
    PreviewItem {
        place: place.into(),
        pieces,
    }
}

/// A record the output's format declares it does not send, as "Will send" shows it: where it
/// is, its kind and why (the format's own words), so nothing leaves the log unseen.
#[must_use]
pub fn declared(at: u64, kind: &str, why: &str) -> PreviewItem {
    item(
        "not sent",
        vec![PreviewPiece {
            text: format!("record {at} ({kind}) is not sent: {why}"),
            field: None,
            value: None,
        }],
    )
}
