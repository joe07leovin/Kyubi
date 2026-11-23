//! The model both forms read into: text, lists and tables, each with where it was written.
use crate::{At, Limits, Refused};
use serde_saphyr::granit_parser::{Event, Parser, ScalarStyle};

/// One value as written. Two tables are the same when they hold the same keys and values,
/// whatever order they were written in (TOML and YAML order keys differently).
#[derive(Debug, Clone, Eq)]
pub enum Value {
    /// A value, as text (a plain YAML value, a quoted one, a TOML string, number or flag).
    Text(String),
    /// A list.
    List(Vec<Node>),
    /// A table, its keys in the order written.
    Table(Vec<(String, Node)>),
    /// No value (an empty YAML document or an empty value: `key:`).
    Empty,
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => a == b,
            (Self::List(a), Self::List(b)) => a == b,
            (Self::Empty, Self::Empty) => true,
            (Self::Table(a), Self::Table(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .all(|(k, v)| b.iter().any(|(k2, v2)| k == k2 && v == v2))
            }
            _ => false,
        }
    }
}

/// A value and where it was written.
#[derive(Debug, Clone)]
pub struct Node {
    /// The value.
    pub value: Value,
    /// Where (YAML only; TOML values are not placed).
    pub at: Option<At>,
}

/// Two models are the same when their values are, wherever they were written.
impl PartialEq for Node {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl Eq for Node {}

struct Count {
    nodes: usize,
    limits: Limits,
}

impl Count {
    fn one(&mut self, at: Option<At>) -> Result<(), Refused> {
        self.nodes += 1;
        if self.nodes > self.limits.nodes {
            return Err(Refused::new(
                format!("more than {} values in one file", self.limits.nodes),
                at,
            ));
        }
        Ok(())
    }

    fn text(&self, text: &str, at: Option<At>) -> Result<(), Refused> {
        if text.len() > self.limits.scalar_bytes {
            return Err(Refused::new(
                format!(
                    "a value of {} bytes, more than {}",
                    text.len(),
                    self.limits.scalar_bytes
                ),
                at,
            ));
        }
        Ok(())
    }
}

fn place(marker: &serde_saphyr::granit_parser::Marker) -> At {
    At {
        line: marker.line(),
        column: marker.col() + 1,
    }
}

/// A key read, waiting for its value, with where it was written.
type Key = (String, Option<At>);

pub(crate) fn from_yaml(text: &str, limits: Limits) -> Result<Node, Refused> {
    let mut parser = Parser::new_from_str(text);
    let mut count = Count { nodes: 0, limits };
    let mut stack: Vec<(Node, Option<Key>)> = Vec::new();
    let mut root: Option<Node> = None;
    let mut documents = 0;
    let refuse = |what: &str, at: At| {
        Err(Refused::new(
            format!("{what} is not taken here: write the value out in full"),
            Some(at),
        ))
    };
    while let Some(event) = parser.next_event() {
        let (event, span) = event.map_err(|e| {
            let m = e.marker();
            Refused::new(
                if e.info().contains("unknown anchor") {
                    "an alias (*name) is not taken here: write the value out in full".to_owned()
                } else {
                    format!("not YAML: {}", e.info())
                },
                Some(At {
                    line: m.line(),
                    column: m.col() + 1,
                }),
            )
        })?;
        let at = place(&span.start);
        let value = match event {
            Event::DocumentStart(..) => {
                documents += 1;
                if documents > 1 {
                    return Err(Refused::new("one document per file", Some(at)));
                }
                continue;
            }
            Event::Alias(_) | Event::UnresolvedAlias(_) => return refuse("an alias (*name)", at),
            Event::Anchor(..) => return refuse("an anchor (&name)", at),
            Event::Scalar(text, style, anchor, tag) => {
                if anchor != 0 {
                    return refuse("an anchor (&name)", at);
                }
                if tag.is_some() {
                    return refuse("a tag (!name)", at);
                }
                count.one(Some(at))?;
                count.text(&text, Some(at))?;
                if style == ScalarStyle::Plain && text == "<<" {
                    return refuse("a merge key (<<)", at);
                }
                let value = if style == ScalarStyle::Plain
                    && (text.is_empty() || text == "~" || text == "null")
                    && stack
                        .last()
                        .is_some_and(|(n, k)| matches!(n.value, Value::Table(_)) && k.is_some())
                {
                    // `key:` and `key: ~` hold no value; a key named `null` is text.
                    Value::Empty
                } else {
                    Value::Text(text.into_owned())
                };
                Some(Node {
                    value,
                    at: Some(at),
                })
            }
            Event::SequenceStart(_, anchor, ref tag) | Event::MappingStart(_, anchor, ref tag) => {
                if anchor != 0 {
                    return refuse("an anchor (&name)", at);
                }
                if tag.is_some() {
                    return refuse("a tag (!name)", at);
                }
                count.one(Some(at))?;
                if stack.len() >= limits.depth {
                    return Err(Refused::new(
                        format!("nested more than {} deep", limits.depth),
                        Some(at),
                    ));
                }
                let value = if matches!(event, Event::SequenceStart(..)) {
                    Value::List(Vec::new())
                } else {
                    Value::Table(Vec::new())
                };
                stack.push((
                    Node {
                        value,
                        at: Some(at),
                    },
                    None,
                ));
                None
            }
            Event::SequenceEnd | Event::MappingEnd => {
                let (node, pending) = stack
                    .pop()
                    .ok_or_else(|| Refused::new("not YAML: an end without a start", Some(at)))?;
                if let Some((key, key_at)) = pending {
                    return Err(Refused::new(format!("{key} has no value"), key_at));
                }
                Some(node)
            }
            _ => continue,
        };
        let Some(node) = value else { continue };
        match stack.last_mut() {
            None => root = Some(node),
            Some((parent, pending)) => match &mut parent.value {
                Value::List(items) => items.push(node),
                Value::Table(entries) => match pending.take() {
                    None => {
                        let Value::Text(key) = node.value else {
                            return Err(Refused::new(
                                "a key is a plain name, not a list or a table",
                                node.at,
                            ));
                        };
                        if entries.iter().any(|(k, _)| *k == key) {
                            return Err(Refused::new(format!("{key} is written twice"), node.at));
                        }
                        *pending = Some((key, node.at));
                    }
                    Some((key, _)) => entries.push((key, node)),
                },
                _ => {}
            },
        }
    }
    Ok(root.unwrap_or(Node {
        value: Value::Empty,
        at: None,
    }))
}

fn from_toml_value(value: toml::Value, depth: usize, count: &mut Count) -> Result<Node, Refused> {
    count.one(None)?;
    if depth > count.limits.depth {
        return Err(Refused::new(
            format!("nested more than {} deep", count.limits.depth),
            None,
        ));
    }
    let value = match value {
        toml::Value::String(s) => {
            count.text(&s, None)?;
            Value::Text(s)
        }
        toml::Value::Integer(n) => Value::Text(n.to_string()),
        toml::Value::Float(f) => {
            Value::Text(if f.fract() == 0.0 && f.is_finite() && f.abs() < 1e15 {
                format!("{f:.1}")
            } else {
                f.to_string()
            })
        }
        toml::Value::Boolean(b) => Value::Text(b.to_string()),
        toml::Value::Datetime(d) => Value::Text(d.to_string()),
        toml::Value::Array(items) => Value::List(
            items
                .into_iter()
                .map(|v| from_toml_value(v, depth + 1, count))
                .collect::<Result<_, _>>()?,
        ),
        toml::Value::Table(table) => Value::Table(
            table
                .into_iter()
                .map(|(k, v)| Ok((k, from_toml_value(v, depth + 1, count)?)))
                .collect::<Result<_, Refused>>()?,
        ),
    };
    Ok(Node { value, at: None })
}

pub(crate) fn from_toml(text: &str, limits: Limits) -> Result<Node, Refused> {
    let table: toml::Table = toml::from_str(text).map_err(|e| {
        let at = e.span().map(|span| {
            let before = &text[..span.start.min(text.len())];
            At {
                line: before.matches('\n').count() + 1,
                column: before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1,
            }
        });
        Refused::new(format!("not TOML: {}", e.message()), at)
    })?;
    let mut count = Count { nodes: 0, limits };
    from_toml_value(toml::Value::Table(table), 0, &mut count)
}
