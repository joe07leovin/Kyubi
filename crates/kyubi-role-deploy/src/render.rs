//! The template language of deploy packs, small on purpose: placeholders, lists and conditions.
//!
//! - `{{ path }}` writes the value quoted (JSON string syntax, which YAML, HCL and JSON all
//!   read as one string), so a value can never end its quotes and add a key or a command.
//! - `{{ id path }}` writes a checked identifier bare (lower-case letters, digits, - and _), for
//!   keys, file names and resource names; anything else is refused.
//! - `{{ num path }}` writes a number bare; `{{ json path }}` writes any value as JSON.
//! - `{{#each path as name}} … {{/each}}` repeats for each item of a list;
//!   `{{#if path}} … {{/if}}` keeps its body when the value is set (true, non-empty, non-zero);
//!   inside a list, `name_more` is set on every item but the last (for separators).
//! - `{{ lbrace }}` and `{{ rbrace }}` write `{{` and `}}`, for files whose own language uses them.
//!
//! An unknown placeholder, an unclosed block or an output larger than the cap is refused.

use anyhow::{Context as _, anyhow, bail, ensure};
use serde_json::Value;

use crate::plan::is_identifier;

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
}

/// A parsed template, ready to render many times.
#[derive(Debug, Clone)]
pub struct Template {
    nodes: Vec<Node>,
}

impl Template {
    /// Parse `text`; `name` is said in errors.
    pub fn parse(name: &str, text: &str) -> anyhow::Result<Self> {
        let mut tokens = tokens(text)
            .with_context(|| format!("template {name}"))?
            .into_iter();
        let nodes = block(&mut tokens, None, 0).with_context(|| format!("template {name}"))?;
        Ok(Self { nodes })
    }

    /// Render with `context`; the output may not pass `cap` bytes.
    pub fn render(&self, context: &Value, cap: usize) -> anyhow::Result<String> {
        let mut out = String::new();
        let mut scope = Vec::new();
        write(&self.nodes, context, &mut scope, &mut out, cap)?;
        Ok(out)
    }
}

enum Token {
    Text(String),
    Tag(String),
}

fn tokens(text: &str) -> anyhow::Result<Vec<Token>> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        if start > 0 {
            out.push(Token::Text(rest[..start].to_owned()));
        }
        let after = &rest[start + 2..];
        let end = after
            .find("}}")
            .ok_or_else(|| anyhow!("a `{{{{` has no `}}}}`"))?;
        out.push(Token::Tag(after[..end].trim().to_owned()));
        rest = &after[end + 2..];
    }
    if !rest.is_empty() {
        out.push(Token::Text(rest.to_owned()));
    }
    Ok(out)
}

fn path(text: &str) -> anyhow::Result<Vec<String>> {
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
) -> anyhow::Result<Vec<Node>> {
    ensure!(
        depth <= crate::limits::get().template_depth,
        "blocks nest deeper than {}",
        crate::limits::get().template_depth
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
                    is_identifier(name) && !name.contains('-'),
                    "`{name}` is not a loop name"
                );
                let body = block(tokens, Some("/each"), depth + 1)?;
                nodes.push(Node::Each(path(list)?, (*name).to_owned(), body));
            }
            ["#if", value] => {
                let body = block(tokens, Some("/if"), depth + 1)?;
                nodes.push(Node::If(path(value)?, body));
            }
            // Literal braces, for files whose own language uses them (Ansible, Grafana).
            ["lbrace"] => nodes.push(Node::Text("{{".into())),
            ["rbrace"] => nodes.push(Node::Text("}}".into())),
            ["id", value] => nodes.push(Node::Put(Put::Id, path(value)?)),
            ["num", value] => nodes.push(Node::Put(Put::Num, path(value)?)),
            ["json", value] => nodes.push(Node::Put(Put::Json, path(value)?)),
            [value] => nodes.push(Node::Put(Put::Quoted, path(value)?)),
            _ => bail!("`{{{{{tag}}}}}` is not a placeholder, list or condition"),
        }
    }
    match closing {
        Some(close) => bail!("a block is not closed with `{{{{{close}}}}}`"),
        None => Ok(nodes),
    }
}

fn lookup<'a>(
    path: &[String],
    root: &'a Value,
    scope: &'a [(String, Value)],
) -> anyhow::Result<&'a Value> {
    let (first, rest) = path
        .split_first()
        .ok_or_else(|| anyhow!("an empty placeholder"))?;
    let mut value = scope
        .iter()
        .rev()
        .find(|(name, _)| name == first)
        .map(|(_, v)| v)
        .or_else(|| root.get(first))
        .ok_or_else(|| anyhow!("unknown placeholder `{}`", path.join(".")))?;
    for part in rest {
        value = value
            .get(part)
            .ok_or_else(|| anyhow!("unknown placeholder `{}`", path.join(".")))?;
    }
    Ok(value)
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
) -> anyhow::Result<()> {
    for node in nodes {
        match node {
            Node::Text(text) => out.push_str(text),
            Node::Put(kind, at) => {
                let value = lookup(at, root, scope)?;
                let name = at.join(".");
                match (kind, value) {
                    (Put::Quoted, Value::String(s)) => out.push_str(&serde_json::to_string(s)?),
                    (Put::Quoted | Put::Num, Value::Number(n)) => out.push_str(&n.to_string()),
                    (Put::Quoted, Value::Bool(b)) => {
                        out.push_str(if *b { "true" } else { "false" })
                    }
                    (Put::Id, Value::String(s)) if is_identifier(s) => out.push_str(s),
                    (Put::Id, _) => bail!("`{name}` is not an identifier: {value}"),
                    (Put::Num, _) => bail!("`{name}` is not a number"),
                    (Put::Json, v) => out.push_str(&serde_json::to_string(v)?),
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
                    let done = write(body, root, scope, out, cap);
                    scope.truncate(scope.len() - 2);
                    done?;
                }
            }
            Node::If(at, body) => {
                if lookup(at, root, scope).is_ok_and(truthy) {
                    write(body, root, scope, out, cap)?;
                }
            }
        }
        ensure!(out.len() <= cap, "the output is larger than {cap} bytes");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn render(template: &str, context: &Value) -> anyhow::Result<String> {
        Template::parse("t", template)?.render(context, 1 << 20)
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
            assert!(Template::parse("t", bad).is_err(), "{bad:?}");
        }
        assert!(render("{{ missing }}", &json!({})).is_err());
        assert!(render("{{ list }}", &json!({"list": [1]})).is_err());
        let big = json!({"items": vec![json!("x"); 100]});
        assert!(
            Template::parse("t", "{{#each items as i}}{{ i }}{{/each}}")
                .unwrap()
                .render(&big, 50)
                .is_err()
        );
    }
}
