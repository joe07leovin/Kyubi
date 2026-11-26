//! `{name}` templates rendered for one position. The template text comes from a profile
//! (reviewed data); the values come from outside and are never trusted: each position has
//! its own rule so that a value cannot leave it.
//!
//! - [`Position::PathSegment`]: one raw segment; the client percent-encodes it, so `/`,
//!   `?`, `#` and `%` stay inside it. An empty, `.` or `..` segment is refused.
//! - [`Position::Query`]: one raw query value; the client form-encodes it (`&`, `=`).
//! - [`Position::Header`]: visible ASCII and spaces only; CR, LF and other controls refused.
//! - [`Position::Body`]: the value goes through the caller's [`BodyEscape`] for the body's
//!   format (a JSON string, a form field...); this crate knows no body format but forms.
//!
//! `{{` and `}}` are literal braces. Names are lower-case letters, digits and `_`.
use crate::Error;
use std::collections::BTreeMap;

/// Escapes one value for the body format it is placed in.
pub trait BodyEscape {
    /// The escaped text to put in place of the variable.
    ///
    /// # Errors
    /// The value cannot be represented safely.
    fn escape(&self, value: &str) -> Result<String, Error>;
}

/// `application/x-www-form-urlencoded` field values.
#[derive(Debug, Clone, Copy, Default)]
pub struct FormEscape;
impl BodyEscape for FormEscape {
    fn escape(&self, value: &str) -> Result<String, Error> {
        Ok(url::form_urlencoded::byte_serialize(value.as_bytes()).collect())
    }
}

/// Where a rendered template is placed.
#[derive(Clone, Copy)]
pub enum Position<'a> {
    /// One path segment.
    PathSegment,
    /// One query value (or name).
    Query,
    /// One header value.
    Header,
    /// A request body with its format's escaping.
    Body(&'a dyn BodyEscape),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Var(String),
}

/// A parsed template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    parts: Vec<Part>,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl Template {
    /// Parse a template.
    ///
    /// # Errors
    /// An unclosed or empty `{}`, a stray `}`, or a name outside `[a-z0-9_]`.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let mut parts = Vec::new();
        let mut literal = String::new();
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '{' if chars.peek() == Some(&'{') => {
                    chars.next();
                    literal.push('{');
                }
                '}' if chars.peek() == Some(&'}') => {
                    chars.next();
                    literal.push('}');
                }
                '{' => {
                    let mut name = String::new();
                    loop {
                        match chars.next() {
                            Some('}') => break,
                            Some(c) => name.push(c),
                            None => return Err(Error::Template("unclosed {")),
                        }
                    }
                    if !valid_name(&name) {
                        return Err(Error::Template("variable names are [a-z0-9_]"));
                    }
                    if !literal.is_empty() {
                        parts.push(Part::Text(std::mem::take(&mut literal)));
                    }
                    parts.push(Part::Var(name));
                }
                '}' => return Err(Error::Template("stray }")),
                c => literal.push(c),
            }
        }
        if !literal.is_empty() {
            parts.push(Part::Text(literal));
        }
        Ok(Self { parts })
    }
    /// The variable names used, in order (repeats included).
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().filter_map(|p| match p {
            Part::Var(name) => Some(name.as_str()),
            Part::Text(_) => None,
        })
    }
    /// Whether the template is exactly one variable and nothing else.
    pub fn sole_variable(&self) -> Option<&str> {
        match self.parts.as_slice() {
            [Part::Var(name)] => Some(name),
            _ => None,
        }
    }
    /// Render for `position`.
    ///
    /// # Errors
    /// A missing variable, or a value (or result) the position does not admit.
    pub fn render(
        &self,
        values: &BTreeMap<String, String>,
        position: Position<'_>,
    ) -> Result<String, Error> {
        let mut out = String::new();
        for part in &self.parts {
            match part {
                Part::Text(text) => out.push_str(text),
                Part::Var(name) => {
                    let value = values
                        .get(name)
                        .ok_or(Error::Template("a variable has no value"))?;
                    match position {
                        Position::PathSegment | Position::Query => {
                            if value.chars().any(char::is_control) {
                                return Err(Error::Template("a value holds a control character"));
                            }
                            out.push_str(value);
                        }
                        Position::Header => out.push_str(value),
                        Position::Body(escape) => out.push_str(&escape.escape(value)?),
                    }
                }
            }
        }
        match position {
            Position::PathSegment if out.is_empty() || out == "." || out == ".." => {
                Err(Error::Template("a path segment is empty, . or .."))
            }
            Position::Header if !header_value_ok(&out) => Err(Error::Template(
                "a header value holds a character it cannot hold",
            )),
            _ => Ok(out),
        }
    }
}

/// Visible ASCII, space and tab; no leading or trailing white space (RFC 9110 5.5).
pub fn header_value_ok(value: &str) -> bool {
    value
        .bytes()
        .all(|b| b == b'\t' || (0x20..0x7f).contains(&b))
        && !value.starts_with([' ', '\t'])
        && !value.ends_with([' ', '\t'])
}
