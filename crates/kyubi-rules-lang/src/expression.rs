//! Kyubi bounded expressions: the section 14 fallback after CEL's dependency scan.
//! This freezes syntax only. No function is executable here; runtime typing, units,
//! cost and Kleene evaluation belong to the evaluator. There is no ambient I/O.

/// Syntax tree independent of hash-map iteration, clocks and process state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expression {
    /// Literal number/duration/string or semantic name, preserving its source spelling.
    Atom(String),
    /// Prefix operator and operand.
    Unary(String, Box<Expression>),
    /// Infix operator, left and right operands.
    Binary(String, Box<Expression>, Box<Expression>),
    /// Function name and ordered positional or named arguments.
    Call(String, Vec<(Option<String>, Expression)>),
}
/// A bounded syntax refusal at an exact token offset.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("expression token {token}: {cause}")]
pub struct Error {
    /// Zero-based token offset.
    pub token: usize,
    /// Plain syntax or budget cause.
    pub cause: &'static str,
}
/// Parse the same sentence expressions used in the rule schema.
/// # Errors
/// Refuses malformed operators/arguments, unclosed strings and configured budgets.
pub fn parse(source: &str, max_bytes: usize, max_depth: usize) -> Result<Expression, Error> {
    if source.len() > max_bytes {
        return Err(Error {
            token: 0,
            cause: "expression byte budget exceeded",
        });
    }
    let tokens = lex(source)?;
    let mut parser = Parser {
        tokens,
        position: 0,
        max_depth,
    };
    let tree = parser.expression(0, 0)?;
    if parser.position != parser.tokens.len() {
        return Err(parser.error("unexpected trailing token"));
    }
    Ok(tree)
}
fn lex(source: &str) -> Result<Vec<String>, Error> {
    let mut chars = source.char_indices().peekable();
    let mut tokens = Vec::new();
    while let Some((start, c)) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        if c == '"' || c == '\'' {
            let mut closed = false;
            let mut end = start + c.len_utf8();
            while let Some((i, ch)) = chars.next() {
                end = i + ch.len_utf8();
                if ch == '\\' {
                    if let Some((i, ch)) = chars.next() {
                        end = i + ch.len_utf8();
                    }
                } else if ch == c {
                    closed = true;
                    break;
                }
            }
            if !closed {
                return Err(Error {
                    token: tokens.len(),
                    cause: "unclosed string",
                });
            }
            tokens.push(source[start..end].into());
            continue;
        }
        if c.is_ascii_alphanumeric() || c == '_' {
            let mut end = start + c.len_utf8();
            while let Some(&(i, ch)) = chars.peek() {
                if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' {
                    end = i + ch.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
            let token = &source[start..end];
            if c.is_ascii_digit() && token.parse::<f64>().is_err() {
                let suffix = token.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
                if !suffix.is_empty() && !matches!(suffix, "s" | "m" | "h" | "d") {
                    return Err(Error {
                        token: tokens.len(),
                        cause: "duration uses s, m, h or d",
                    });
                }
            }
            tokens.push(token.into());
            continue;
        }
        if "()+-*/,<>!=:&|".contains(c) {
            let mut token = c.to_string();
            if let Some(&(_, next)) = chars.peek()
                && (("<>!=".contains(c) && next == '=')
                    || (c == '&' && next == '&')
                    || (c == '|' && next == '|'))
            {
                token.push(next);
                chars.next();
            }
            tokens.push(token);
            continue;
        }
        return Err(Error {
            token: tokens.len(),
            cause: "invalid expression character",
        });
    }
    Ok(tokens)
}
struct Parser {
    tokens: Vec<String>,
    position: usize,
    max_depth: usize,
}
impl Parser {
    fn error(&self, cause: &'static str) -> Error {
        Error {
            token: self.position,
            cause,
        }
    }
    fn peek(&self) -> Option<&str> {
        self.tokens.get(self.position).map(String::as_str)
    }
    fn take(&mut self) -> Result<String, Error> {
        let t = self
            .tokens
            .get(self.position)
            .cloned()
            .ok_or_else(|| self.error("expected expression"))?;
        self.position += 1;
        Ok(t)
    }
    fn require(&mut self, token: &str) -> Result<(), Error> {
        if self.peek() != Some(token) {
            return Err(self.error("missing closing delimiter or argument separator"));
        }
        self.position += 1;
        Ok(())
    }
    fn expression(&mut self, minimum: u8, depth: usize) -> Result<Expression, Error> {
        if depth >= self.max_depth {
            return Err(self.error("expression nesting budget exceeded"));
        }
        let token = self.take()?;
        let mut left = match token.as_str() {
            "not" | "!" | "-" | "+" => {
                Expression::Unary(token, Box::new(self.expression(7, depth + 1)?))
            }
            "(" => {
                let e = self.expression(0, depth + 1)?;
                self.require(")")?;
                e
            }
            ")" | "," | ":" | "*" | "/" | "=" | "==" | "!=" | "<" | ">" | "<=" | ">=" | "and"
            | "or" | "xor" | "&" | "|" | "&&" | "||" => return Err(self.error("expected operand")),
            _ => {
                if self.peek() == Some("(") {
                    self.position += 1;
                    let mut arguments = Vec::new();
                    if self.peek() != Some(")") {
                        loop {
                            let name = if self.tokens.get(self.position + 1).map(String::as_str)
                                == Some(":")
                            {
                                let n = self.take()?;
                                self.position += 1;
                                Some(n)
                            } else {
                                None
                            };
                            arguments.push((name, self.expression(0, depth + 1)?));
                            if self.peek() != Some(",") {
                                break;
                            }
                            self.position += 1;
                        }
                    }
                    self.require(")")?;
                    Expression::Call(token, arguments)
                } else {
                    Expression::Atom(token)
                }
            }
        };
        let mut operators = depth;
        while let Some(op) = self.peek() {
            let precedence = match op {
                "or" | "||" => 1,
                "xor" => 2,
                "and" | "&&" => 3,
                "==" | "!=" | "<" | ">" | "<=" | ">=" => 4,
                "+" | "-" => 5,
                "*" | "/" => 6,
                _ => break,
            };
            if precedence < minimum {
                break;
            }
            operators += 1;
            if operators >= self.max_depth {
                return Err(self.error("expression nesting budget exceeded"));
            }
            let operator = self.take()?;
            let right = self.expression(precedence + 1, depth + 1)?;
            left = Expression::Binary(operator, Box::new(left), Box::new(right));
        }
        Ok(left)
    }
}
