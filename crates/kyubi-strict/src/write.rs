//! The model written back: YAML with every value quoted, TOML with every value as text. Both
//! read back into the same model.
use crate::Refused;
use crate::node::{Node, Value};
use std::fmt::Write as _;

fn quoted(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn yaml_into(node: &Node, indent: usize, out: &mut String) {
    let pad = "  ".repeat(indent);
    match &node.value {
        Value::Text(t) => {
            out.push(' ');
            out.push_str(&quoted(t));
            out.push('\n');
        }
        Value::Empty => out.push('\n'),
        Value::List(items) if items.is_empty() => out.push_str(" []\n"),
        Value::Table(entries) if entries.is_empty() => out.push_str(" {}\n"),
        Value::List(items) => {
            out.push('\n');
            for item in items {
                let _ = write!(out, "{pad}-");
                match &item.value {
                    Value::Table(_) | Value::List(_) if !is_empty(item) => {
                        out.push('\n');
                        let _ = write!(out, "{pad}  ");
                        let mut inner = String::new();
                        yaml_block(item, indent + 1, &mut inner);
                        out.push_str(inner.trim_start());
                    }
                    _ => yaml_into(item, indent + 1, out),
                }
            }
        }
        Value::Table(entries) => {
            out.push('\n');
            for (key, value) in entries {
                let _ = write!(out, "{pad}{}:", quoted(key));
                yaml_into(value, indent + 1, out);
            }
        }
    }
}

fn is_empty(node: &Node) -> bool {
    matches!(&node.value, Value::List(v) if v.is_empty())
        || matches!(&node.value, Value::Table(v) if v.is_empty())
}

/// A list or table at `indent`, without a leading line break.
fn yaml_block(node: &Node, indent: usize, out: &mut String) {
    let mut text = String::new();
    yaml_into(node, indent, &mut text);
    out.push_str(text.strip_prefix('\n').unwrap_or(&text));
}

pub(crate) fn yaml(node: &Node) -> String {
    match &node.value {
        Value::Table(_) | Value::List(_) if !is_empty(node) => {
            let mut out = String::new();
            yaml_block(node, 0, &mut out);
            out
        }
        Value::Text(t) => format!("{}\n", quoted(t)),
        Value::Empty => String::new(),
        Value::List(_) => "[]\n".into(),
        Value::Table(_) => "{}\n".into(),
    }
}

fn toml_value(node: &Node) -> Result<toml::Value, Refused> {
    Ok(match &node.value {
        Value::Text(t) => toml::Value::String(t.clone()),
        Value::List(items) => {
            toml::Value::Array(items.iter().map(toml_value).collect::<Result<_, _>>()?)
        }
        Value::Table(entries) => {
            let mut table = toml::Table::new();
            for (k, v) in entries {
                if matches!(v.value, Value::Empty) {
                    continue;
                }
                table.insert(k.clone(), toml_value(v)?);
            }
            toml::Value::Table(table)
        }
        Value::Empty => return Err(Refused::new("TOML has no empty value", node.at)),
    })
}

pub(crate) fn toml(node: &Node) -> Result<String, Refused> {
    let toml::Value::Table(table) = toml_value(node)? else {
        return Err(Refused::new("a TOML file is a table", node.at));
    };
    toml::to_string(&table)
        .map_err(|e| Refused::new(format!("cannot be written as TOML: {e}"), None))
}
