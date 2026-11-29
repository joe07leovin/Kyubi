//! The template language of Kyubi's packs (deploy bundles, generated documents, diagrams, SCADA
//! files), small on purpose: placeholders, lists and conditions. A template cannot run code,
//! read a file or reach the network: the language has no such construct.
//!
//! - `{{ path }}` writes the value quoted (JSON string syntax, which YAML, HCL and JSON all
//!   read as one string), so a value can never end its quotes and add a key or a command.
//! - `{{ id path }}` writes a checked identifier bare (lower-case letters, digits, - and _), for
//!   keys, file names and resource names; anything else is refused.
//! - `{{ num path }}` writes a number bare; `{{ json path }}` writes any value as JSON.
//! - `{{ csv path }}` writes a value as one CSV field (always quoted, quotes doubled, and a
//!   leading `=`, `+`, `-`, `@`, tab or carriage return made inert with a `'`, so a spreadsheet
//!   never runs it as a formula); `{{ md path }}` as Markdown text (one line, table bars and
//!   markup characters escaped); `{{ xml path }}` as XML text or attribute (`& < > " '`
//!   escaped, control characters refused).
//! - `{{ flux_json path }}` writes a Flux string literal inside a JSON query string.
//! - `{{#each path as name}} … {{/each}}` repeats for each item of a list;
//!   `{{#if path}} … {{/if}}` keeps its body when the value is set (true, non-empty, non-zero);
//!   inside a list, `name_more` is set on every item but the last (for separators).
//! - `{{ lbrace }}` and `{{ rbrace }}` write `{{` and `}}`, for files whose own language uses them.
//!
//! An unknown placeholder, an unclosed block or an output larger than the cap is refused. Its
//! bounds (block depth, identifier length) are the caller's settings ([`Bounds`]).

use serde_json::Value;

/// Why a template was refused, in plain words.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Error(String);

type Result<T> = std::result::Result<T, Error>;

macro_rules! fail {
    ($($t:tt)*) => { Error(format!($($t)*)) };
}
macro_rules! bail {
    ($($t:tt)*) => { return Err(fail!($($t)*)) };
}
macro_rules! ensure {
    ($cond:expr, $($t:tt)*) => { if !$cond { bail!($($t)*); } };
}

fn json(value: &impl serde::Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|e| fail!("cannot write a value: {e}"))
}

/// The caller's bounds on templates (its settings, never constants here).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// Deepest nesting of `#each` and `#if` blocks.
    pub depth: usize,
    /// Longest identifier (`{{ id … }}`, loop names).
    pub name_chars: usize,
}

/// A name used in files, paths and identifiers: lower-case letters, digits, `-` and `_`,
/// starting with a letter or digit, at most `name_chars` bytes.
pub fn is_identifier(text: &str, name_chars: usize) -> bool {
    !text.is_empty()
        && text.len() <= name_chars
        && text
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Text(String),
    Put(Put, Vec<String>),
    Each(Vec<String>, String, Vec<Node>),
    If(Vec<String>, Vec<Node>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Put {
    Quoted,
    Id,
    Num,
    Json,
    Csv,
    Markdown,
    Xml,
    FluxJson,
}

/// A parsed template, ready to render many times.
#[derive(Debug, Clone)]
pub struct Template {
    nodes: Vec<Node>,
    bounds: Bounds,
}

impl Template {
    /// Parse `text` within `bounds`; `name` is said in errors.
    ///
    /// # Errors
    /// An unclosed tag or block, an unknown construct, a bad path or loop name, or blocks nested
    /// deeper than the bounds.
    pub fn parse(name: &str, text: &str, bounds: Bounds) -> Result<Self> {
        let named = |e: Error| fail!("template {name}: {}", e.0);
        let mut tokens = tokens(text).map_err(named)?.into_iter();
        let nodes = block(&mut tokens, None, 0, bounds).map_err(named)?;
        Ok(Self { nodes, bounds })
    }

    /// Render with `context`; the output may not pass `cap` bytes.
    ///
    /// # Errors
    /// An unknown placeholder, a value of the wrong kind, or an output over `cap`.
    pub fn render(&self, context: &Value, cap: usize) -> Result<String> {
        let mut out = String::new();
        let mut scope = Vec::new();
        write(&self.nodes, context, &mut scope, &mut out, cap, self.bounds)?;
        Ok(out)
    }
}

enum Token {
    Text(String),
    Tag(String),
}

fn tokens(text: &str) -> Result<Vec<Token>> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        if start > 0 {
            out.push(Token::Text(rest[..start].to_owned()));
        }
        let after = &rest[start + 2..];
        let end = after
            .find("}}")
            .ok_or_else(|| fail!("a `{{{{` has no `}}}}`"))?;
        out.push(Token::Tag(after[..end].trim().to_owned()));
        rest = &after[end + 2..];
    }
    if !rest.is_empty() {
        out.push(Token::Text(rest.to_owned()));
    }
    Ok(out)
}

fn path(text: &str) -> Result<Vec<String>> {
    let parts: Vec<String> = text.split('.').map(str::to_owned).collect();
    ensure!(
        parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')),
        "`{text}` is not a placeholder path"
    );
    Ok(parts)
}

fn block(
    tokens: &mut impl Iterator<Item = Token>,
    closing: Option<&str>,
    depth: usize,
    bounds: Bounds,
) -> Result<Vec<Node>> {
    ensure!(
        depth <= bounds.depth,
        "blocks nest deeper than {}",
        bounds.depth
    );
    let mut nodes = Vec::new();
    while let Some(token) = tokens.next() {
        let tag = match token {
            Token::Text(text) => {
                nodes.push(Node::Text(text));
                continue;
            }
            Token::Tag(tag) => tag,
        };
        let words: Vec<&str> = tag.split_whitespace().collect();
        match words.as_slice() {
            ["/each"] | ["/if"] => {
                ensure!(
                    closing == Some(words[0]),
                    "`{{{{{tag}}}}}` closes nothing open"
                );
                return Ok(nodes);
            }
            ["#each", list, "as", name] => {
                ensure!(
                    is_identifier(name, bounds.name_chars) && !name.contains('-'),
                    "`{name}` is not a loop name"
                );
                let body = block(tokens, Some("/each"), depth + 1, bounds)?;
                nodes.push(Node::Each(path(list)?, (*name).to_owned(), body));
            }
            ["#if", value] => {
                let body = block(tokens, Some("/if"), depth + 1, bounds)?;
                nodes.push(Node::If(path(value)?, body));
            }
            // Literal braces, for files whose own language uses them (Ansible, Grafana).
            ["lbrace"] => nodes.push(Node::Text("{{".into())),
            ["rbrace"] => nodes.push(Node::Text("}}".into())),
            ["id", value] => nodes.push(Node::Put(Put::Id, path(value)?)),
            ["num", value] => nodes.push(Node::Put(Put::Num, path(value)?)),
            ["json", value] => nodes.push(Node::Put(Put::Json, path(value)?)),
            ["csv", value] => nodes.push(Node::Put(Put::Csv, path(value)?)),
            ["md", value] => nodes.push(Node::Put(Put::Markdown, path(value)?)),
            ["flux_json", value] => nodes.push(Node::Put(Put::FluxJson, path(value)?)),
            ["xml", value] => nodes.push(Node::Put(Put::Xml, path(value)?)),
            [value] => nodes.push(Node::Put(Put::Quoted, path(value)?)),
            _ => bail!("`{{{{{tag}}}}}` is not a placeholder, list or condition"),
        }
    }
    match closing {
        Some(close) => bail!("a block is not closed with `{{{{{close}}}}}`"),
        None => Ok(nodes),
    }
}

fn lookup<'a>(path: &[String], root: &'a Value, scope: &'a [(String, Value)]) -> Result<&'a Value> {
    let (first, rest) = path
        .split_first()
        .ok_or_else(|| fail!("an empty placeholder"))?;
    let mut value = scope
        .iter()
        .rev()
        .find(|(name, _)| name == first)
        .map(|(_, v)| v)
        .or_else(|| root.get(first))
        .ok_or_else(|| fail!("unknown placeholder `{}`", path.join(".")))?;
    for part in rest {
        value = value
            .get(part)
            .ok_or_else(|| fail!("unknown placeholder `{}`", path.join(".")))?;
    }
    Ok(value)
}

/// A scalar as text; null as empty.
fn scalar(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// One CSV field (RFC 4180), with spreadsheet formulas made inert.
fn csv(text: &str) -> String {
    let inert = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        "'"
    } else {
        ""
    };
    format!("\"{inert}{}\"", text.replace('"', "\"\""))
}

/// A Flux string literal embedded in JSON query text. Escape interpolation markers
/// as UTF-8 bytes so model names survive both dashboard and query evaluation.
fn flux_json(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut literal = String::from(r#"\""#);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'_' | b'-' | b'.') {
            literal.push(char::from(byte));
        } else {
            literal.push_str(r"\\x");
            literal.push(char::from(HEX[usize::from(byte >> 4)]));
            literal.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
    literal.push_str(r#"\""#);
    literal
}

/// Markdown text on one line: no table bar, no markup, no line break.
fn markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' | '\r' | '\t' => out.push(' '),
            c if c.is_control() => {}
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|' | '#' | '!' => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

/// XML text or attribute value; `None` for a character XML 1.0 cannot carry.
fn xml(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c.is_control() => return None,
            c => out.push(c),
        }
    }
    Some(out)
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn write(
    nodes: &[Node],
    root: &Value,
    scope: &mut Vec<(String, Value)>,
    out: &mut String,
    cap: usize,
    bounds: Bounds,
) -> Result<()> {
    for node in nodes {
        match node {
            Node::Text(text) => out.push_str(text),
            Node::Put(kind, at) => {
                let value = lookup(at, root, scope)?;
                let name = at.join(".");
                match (kind, value) {
                    (Put::Quoted, Value::String(s)) => out.push_str(&json(s)?),
                    (Put::Quoted | Put::Num, Value::Number(n)) => out.push_str(&n.to_string()),
                    (Put::Quoted, Value::Bool(b)) => {
                        out.push_str(if *b { "true" } else { "false" })
                    }
                    (Put::Id, Value::String(s)) if is_identifier(s, bounds.name_chars) => {
                        out.push_str(s);
                    }
                    (Put::Id, _) => bail!("`{name}` is not an identifier: {value}"),
                    (Put::Num, _) => bail!("`{name}` is not a number"),
                    (Put::FluxJson, Value::String(s)) => out.push_str(&flux_json(s)),
                    (Put::FluxJson, _) => bail!("flux_json requires text at {name}"),
                    (Put::Json, v) => out.push_str(&json(v)?),
                    (Put::Csv | Put::Markdown | Put::Xml, Value::Array(_) | Value::Object(_)) => {
                        bail!("`{name}` is a list or a table; use `#each`")
                    }
                    (Put::Csv, v) => out.push_str(&csv(&scalar(v))),
                    (Put::Markdown, v) => out.push_str(&markdown(&scalar(v))),
                    (Put::Xml, v) => out.push_str(
                        &xml(&scalar(v))
                            .ok_or_else(|| fail!("`{name}` holds a character XML cannot carry"))?,
                    ),
                    (Put::Quoted, _) => {
                        bail!("`{name}` is a list or a table; use `json` or `#each`")
                    }
                }
            }
            Node::Each(at, name, body) => {
                let items = match lookup(at, root, scope)? {
                    Value::Array(items) => items.clone(),
                    _ => bail!("`{}` is not a list", at.join(".")),
                };
                let count = items.len();
                for (at, item) in items.into_iter().enumerate() {
                    // `<name>_more` is set on every item but the last, for separators.
                    scope.push((format!("{name}_more"), Value::Bool(at + 1 < count)));
                    scope.push((name.clone(), item));
                    let done = write(body, root, scope, out, cap, bounds);
                    scope.truncate(scope.len() - 2);
                    done?;
                }
            }
            Node::If(at, body) => {
                if lookup(at, root, scope).is_ok_and(truthy) {
                    write(body, root, scope, out, cap, bounds)?;
                }
            }
        }
        ensure!(out.len() <= cap, "the output is larger than {cap} bytes");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::json;

    const BOUNDS: Bounds = Bounds {
        depth: 16,
        name_chars: 64,
    };

    #[test]
    fn query_text_preserves_data_across_dashboard_and_flux_quoting() {
        let doc = render(
            r#"{"query":"r[{{flux_json column}}]"}"#,
            &serde_json::json!({"column":"a\"$\u{7b}b}\\\n°"}),
        )
        .unwrap();
        let parsed: Value = serde_json::from_str(&doc).unwrap();
        assert_eq!(
            parsed["query"],
            r#"r["a\x22\x24\x7bb\x7d\x5c\x0a\xc2\xb0"]"#
        );
    }

    fn render(template: &str, context: &Value) -> Result<String> {
        Template::parse("t", template, BOUNDS)?.render(context, 1 << 20)
    }

    #[test]
    fn values_are_quoted_and_cannot_break_out() {
        let hostile =
            json!({"name": "x\"\nevil: true\n#", "port": 502, "list": [{"n": "a"}, {"n": "b"}]});
        let out = render(
            "name: {{ name }}\nport: {{ num port }}\n{{#each list as i}}- {{ i.n }}\n{{/each}}",
            &hostile,
        )
        .unwrap();
        assert_eq!(
            out,
            "name: \"x\\\"\\nevil: true\\n#\"\nport: 502\n- \"a\"\n- \"b\"\n"
        );
        // The quoted value stays one string.
        assert_eq!(out.lines().count(), 4);
    }

    #[test]
    fn csv_markdown_and_xml_values_stay_one_field_and_inert() {
        let c = json!({"v": "a\",b\nc", "f": "=HYPERLINK(\"x\")", "n": 2.5, "x": "<a & 'b'>", "bad": "\u{1}"});
        assert_eq!(
            render("{{ csv v }},{{ csv n }}", &c).unwrap(),
            "\"a\"\",b\nc\",\"2.5\""
        );
        assert_eq!(
            render("{{ csv f }}", &c).unwrap(),
            "\"'=HYPERLINK(\"\"x\"\")\""
        );
        assert_eq!(render("{{ md v }}", &c).unwrap(), "a\",b c");
        assert_eq!(render("{{ md x }}", &c).unwrap(), "\\<a & 'b'\\>");
        assert_eq!(
            render(
                "<t n={{ lbrace }}{{ rbrace }}{{ xml x }}/>",
                &json!({"x": "<a & 'b'>"})
            )
            .unwrap(),
            "<t n={{}}&lt;a &amp; &apos;b&apos;&gt;/>"
        );
        assert!(render("{{ xml bad }}", &c).is_err());
        assert!(render("{{ csv l }}", &json!({"l": [1]})).is_err());
    }

    #[test]
    fn an_identifier_placeholder_refuses_anything_else() {
        assert_eq!(
            render("{{ id n }}", &json!({"n": "press-1"})).unwrap(),
            "press-1"
        );
        for bad in ["../etc", "a b", "Press", "a\"b", "", "a/b"] {
            assert!(render("{{ id n }}", &json!({"n": bad})).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_list_knows_when_more_items_follow() {
        let c = json!({"xs": ["a", "b", "c"]});
        assert_eq!(
            render(
                "[{{#each xs as x}}{{ x }}{{#if x_more}}, {{/if}}{{/each}}]",
                &c
            )
            .unwrap(),
            "[\"a\", \"b\", \"c\"]"
        );
    }

    #[test]
    fn conditions_keep_their_body_only_when_set() {
        let c = json!({"on": true, "off": false, "empty": []});
        assert_eq!(
            render(
                "{{#if on}}A{{/if}}{{#if off}}B{{/if}}{{#if empty}}C{{/if}}{{#if missing}}D{{/if}}",
                &c
            )
            .unwrap(),
            "A"
        );
    }

    #[test]
    fn broken_templates_are_refused() {
        for bad in [
            "{{ a",
            "{{#each a as b}}x",
            "{{/each}}",
            "{{#if a}}{{/each}}",
            "{{ a b c }}",
            "{{ a/b }}",
            "{{#each a as ../x}}{{/each}}",
        ] {
            assert!(Template::parse("t", bad, BOUNDS).is_err(), "{bad:?}");
        }
        assert!(render("{{ missing }}", &json!({})).is_err());
        assert!(render("{{ list }}", &json!({"list": [1]})).is_err());
        // Deeper than the caller's bound, or a longer identifier: refused.
        let shallow = Bounds {
            depth: 1,
            name_chars: 3,
        };
        assert!(Template::parse("t", "{{#if a}}{{#if b}}{{/if}}{{/if}}", shallow).is_err());
        assert!(
            Template::parse("t", "{{ id n }}", shallow)
                .unwrap()
                .render(&json!({"n": "abcd"}), 100)
                .is_err()
        );
        let big = json!({"items": vec![json!("x"); 100]});
        assert!(
            Template::parse("t", "{{#each items as i}}{{ i }}{{/each}}", BOUNDS)
                .unwrap()
                .render(&big, 50)
                .is_err()
        );
    }
}
