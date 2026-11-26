//! Structured Text, line by line: comments kept beside the code they sit on, then declarations
//! (VAR blocks, TYPE enumerations) and code (CASE labels, comparisons with numbers, boolean
//! assignments and the IF conditions around them). Linear in the text; never recursive.
use super::Out;
use crate::{Refused, Sure};
use std::collections::BTreeSet;

/// One source line: its number, its code without comments, and its comments.
struct Line {
    no: u32,
    code: String,
    comment: String,
}

/// Split text into lines of code and comment. `(* *)`, `/* */`, `//` comments and `{ }` pragmas
/// are taken out of the code; strings are kept whole.
fn lines(text: &str, first: u32) -> Vec<Line> {
    #[derive(Clone, Copy, PartialEq)]
    enum In {
        Code,
        Paren,
        Slash,
        Pragma,
        Quote(char),
    }
    let mut out = Vec::new();
    let mut state = In::Code;
    for (i, raw) in text.lines().enumerate() {
        let mut code = String::new();
        let mut comment = String::new();
        let chars: Vec<char> = raw.chars().collect();
        let mut j = 0;
        while j < chars.len() {
            let c = chars[j];
            let next = chars.get(j + 1).copied();
            match state {
                In::Code => match (c, next) {
                    ('(', Some('*')) => {
                        state = In::Paren;
                        j += 1;
                    }
                    ('/', Some('*')) => {
                        state = In::Slash;
                        j += 1;
                    }
                    ('/', Some('/')) => {
                        comment.push(' ');
                        comment.extend(&chars[j + 2..]);
                        break;
                    }
                    ('{', _) => state = In::Pragma,
                    ('\'' | '"', _) => {
                        state = In::Quote(c);
                        code.push(c);
                    }
                    _ => code.push(c),
                },
                In::Paren | In::Slash => {
                    let end = if state == In::Paren {
                        ('*', ')')
                    } else {
                        ('*', '/')
                    };
                    if (c, next) == (end.0, Some(end.1)) {
                        state = In::Code;
                        comment.push(' ');
                        j += 1;
                    } else {
                        comment.push(c);
                    }
                }
                In::Pragma => {
                    if c == '}' {
                        state = In::Code;
                    }
                }
                In::Quote(q) => {
                    code.push(c);
                    if c == q {
                        state = In::Code;
                    }
                }
            }
            j += 1;
        }
        if let In::Quote(_) = state {
            // A string does not run past its line.
            state = In::Code;
        }
        out.push(Line {
            no: first.saturating_add(u32::try_from(i).unwrap_or(u32::MAX)),
            code,
            comment: comment.split_whitespace().collect::<Vec<_>>().join(" "),
        });
    }
    out
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident(word: &str) -> bool {
    word.chars().next().is_some_and(is_ident_start)
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

/// Words of a code line: identifiers (with dots), numbers, operators.
fn tokens(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = code.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if is_ident_start(c) {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '.')
            {
                i += 1;
            }
            // Typed literals (T#5s, INT#3) stay one word.
            if i < chars.len() && chars[i] == '#' {
                i += 1;
                while i < chars.len()
                    && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '_' | '.' | '-'))
                {
                    i += 1;
                }
            }
            out.push(chars[start..i].iter().collect());
        } else if c.is_ascii_digit()
            || (c == '-' && chars.get(i + 1).is_some_and(char::is_ascii_digit) && {
                // A minus is a sign only where an operand starts.
                out.last().is_none_or(|t: &String| {
                    !is_ident(t) && !t.chars().all(|c| c.is_ascii_digit() || c == '.') && t != ")"
                })
            })
        {
            let start = i;
            i += 1;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '.' | '_' | '#'))
            {
                i += 1;
            }
            out.push(chars[start..i].iter().collect());
        } else if c == '\'' || c == '"' {
            let start = i;
            i += 1;
            while i < chars.len() && chars[i] != c {
                i += 1;
            }
            i = (i + 1).min(chars.len());
            out.push(chars[start..i].iter().collect());
        } else {
            let two: String = chars[i..chars.len().min(i + 2)].iter().collect();
            if matches!(two.as_str(), ":=" | ">=" | "<=" | "<>" | "=>" | "**") {
                out.push(two);
                i += 2;
            } else {
                out.push(c.to_string());
                i += 1;
            }
        }
    }
    out
}

fn upper(word: &str) -> String {
    word.to_ascii_uppercase()
}

pub(super) fn number(word: &str) -> bool {
    let w = word.strip_prefix('-').unwrap_or(word);
    let w = w.rsplit('#').next().unwrap_or(w);
    !w.is_empty()
        && w.chars().next().is_some_and(|c| c.is_ascii_digit())
        && w.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | '_' | 'e' | 'E' | '+' | '-'))
}

const KEYWORDS: &[&str] = &[
    "AND",
    "OR",
    "XOR",
    "NOT",
    "MOD",
    "TRUE",
    "FALSE",
    "IF",
    "THEN",
    "ELSIF",
    "ELSE",
    "END_IF",
    "CASE",
    "OF",
    "END_CASE",
    "FOR",
    "TO",
    "BY",
    "DO",
    "END_FOR",
    "WHILE",
    "END_WHILE",
    "REPEAT",
    "UNTIL",
    "END_REPEAT",
    "RETURN",
    "EXIT",
    "AND_THEN",
    "OR_ELSE",
    "THIS",
    "SUPER",
];

/// A name an expression reads (not a keyword, not a literal).
pub(super) fn operand(word: &str) -> bool {
    is_ident(word) && !keyword(word)
}

fn keyword(word: &str) -> bool {
    KEYWORDS.contains(&upper(word).as_str())
}

/// Function-block types a text declares (`FUNCTION_BLOCK FB_Pump`), upper case.
pub(super) fn declared_blocks(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in lines(text, 1) {
        let t = tokens(&line.code);
        for pair in t.windows(2) {
            if upper(&pair[0]) == "FUNCTION_BLOCK" && is_ident(&pair[1]) {
                out.insert(upper(&pair[1]));
            }
        }
        // FUNCTION_BLOCK PUBLIC FB_X / FUNCTION_BLOCK ABSTRACT FB_X
        if t.len() >= 3
            && upper(&t[0]) == "FUNCTION_BLOCK"
            && matches!(
                upper(&t[1]).as_str(),
                "PUBLIC" | "INTERNAL" | "ABSTRACT" | "FINAL"
            )
        {
            out.insert(upper(&t[2]));
        }
    }
    out
}

#[derive(PartialEq)]
enum Mode {
    Code,
    Var {
        constant: bool,
    },
    Struct,
    Enum {
        name: String,
        next: i64,
    },
    /// `TYPE Name :` with what it is on a later line.
    Pending(String),
}

/// The identifiers of an expression, NOT kept before the one it negates.
fn operands(tokens: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut not = false;
    for (i, t) in tokens.iter().enumerate() {
        if upper(t) == "NOT" {
            not = true;
            continue;
        }
        let call = tokens.get(i + 1).is_some_and(|n| n == "(");
        if is_ident(t) && !keyword(t) && !call && !t.contains('#') {
            let name = if not { format!("NOT {t}") } else { t.clone() };
            if !out.contains(&name) {
                out.push(name);
            }
        }
        if t != "(" {
            not = false;
        }
    }
    out
}

fn boolean(tokens: &[String]) -> bool {
    tokens.iter().any(|t| {
        matches!(
            upper(t).as_str(),
            "AND" | "OR" | "NOT" | "XOR" | "AND_THEN" | "OR_ELSE"
        )
    })
}

/// Read Structured Text: `first` is the file line of its first line, `unit` the program unit
/// it belongs to (empty for a whole file).
pub(super) fn read(text: &str, first: u32, unit: &str, out: &mut Out<'_>) -> Result<(), Refused> {
    let lines = lines(text, first);
    let mut mode = Mode::Code;
    // The CASE selectors open, innermost last; IF conditions open, innermost last.
    let mut cases: Vec<String> = Vec::new();
    let mut conditions: Vec<(Vec<String>, u32)> = Vec::new();
    // A statement may run over lines: its tokens and the line it started on.
    let mut statement: Vec<String> = Vec::new();
    let mut started = 0;
    let mut comment_of_statement = String::new();
    for line in &lines {
        let t = tokens(&line.code);
        let head = t.first().map(|w| upper(w)).unwrap_or_default();
        // Program unit headers stand alone: no statement runs across them.
        if matches!(
            head.as_str(),
            "PROGRAM"
                | "FUNCTION_BLOCK"
                | "FUNCTION"
                | "METHOD"
                | "ACTION"
                | "PROPERTY"
                | "INTERFACE"
                | "END_PROGRAM"
                | "END_FUNCTION_BLOCK"
                | "END_FUNCTION"
                | "END_METHOD"
                | "END_ACTION"
                | "END_PROPERTY"
                | "END_INTERFACE"
                | "ORGANIZATION_BLOCK"
                | "DATA_BLOCK"
                | "BEGIN"
                | "END_ORGANIZATION_BLOCK"
                | "END_DATA_BLOCK"
        ) {
            statement.clear();
            continue;
        }
        // Declarations.
        if head.starts_with("VAR") && head != "VAR_IN_OUT" || head == "VAR_IN_OUT" {
            mode = Mode::Var {
                constant: t.iter().any(|w| upper(w) == "CONSTANT"),
            };
            continue;
        }
        if head == "END_VAR" || head == "END_TYPE" || head == "END_STRUCT" {
            mode = Mode::Code;
            continue;
        }
        if head == "TYPE" {
            // TYPE Name : ( A, B := 3 ) ... ; or TYPE Name : STRUCT, here or on the next line.
            if let Some(name) = t.get(1).filter(|w| is_ident(w)) {
                mode = Mode::Pending(name.clone());
                open_type(&t[2..], line, unit, &mut mode, out)?;
            }
            continue;
        }
        if let Mode::Pending(_) = &mode {
            open_type(&t, line, unit, &mut mode, out)?;
            continue;
        }
        match &mode {
            Mode::Var { constant } => {
                declaration(&t, line, unit, *constant, out)?;
                continue;
            }
            Mode::Struct | Mode::Pending(_) => continue,
            Mode::Enum { .. } => {
                enum_items(&t, line, unit, &mut mode, out)?;
                continue;
            }
            Mode::Code => {}
        }
        // Code.
        if line.code.trim().is_empty() {
            continue;
        }
        if statement.is_empty() {
            started = line.no;
            comment_of_statement.clear();
        }
        // CASE labels: `0:`, `1, 2:`, `3..5:` at the start of a line inside a CASE.
        if let Some(selector) = cases.last()
            && let Some(colon) = t.iter().position(|w| w == ":")
            && colon > 0
            && t[..colon].iter().all(|w| {
                number(w) || w == "," || w == ".." || w == "." || is_ident(w) && w.contains('.')
            })
        {
            let labels: Vec<&String> = t[..colon].iter().filter(|w| w.as_str() != ",").collect();
            if !line.comment.is_empty() && labels.iter().all(|w| number(w)) {
                for label in &labels {
                    out.push(
                        "meaning",
                        selector,
                        &format!("{label} = {}", line.comment),
                        line.no,
                        unit,
                        Sure::Medium,
                    )?;
                }
            }
            statement.extend_from_slice(&t[colon + 1..]);
        } else {
            statement.extend(t.iter().cloned());
        }
        if !line.comment.is_empty() {
            comment_of_statement = line.comment.clone();
        }
        // Statements end at `;`, or at a line ending in THEN / OF / ELSE / DO.
        let ends_block = statement.last().is_some_and(|w| {
            matches!(
                upper(w).as_str(),
                "THEN" | "OF" | "ELSE" | "DO" | "END_IF" | "END_CASE" | "END_FOR" | "END_WHILE"
            )
        });
        if !(statement.last().is_some_and(|w| w == ";") || ends_block) {
            continue;
        }
        let words = std::mem::take(&mut statement);
        statement_of(
            &words,
            started,
            unit,
            &comment_of_statement,
            &mut cases,
            &mut conditions,
            out,
        )?;
    }
    Ok(())
}

/// What a pending `TYPE Name :` is, from the words after it: an enumeration (its items read
/// from here), a structure, an alias.
fn open_type(
    t: &[String],
    line: &Line,
    unit: &str,
    mode: &mut Mode,
    out: &mut Out<'_>,
) -> Result<(), Refused> {
    let Mode::Pending(name) = mode else {
        return Ok(());
    };
    let name = name.clone();
    if t.iter().any(|w| upper(w) == "STRUCT") {
        *mode = Mode::Struct;
    } else if let Some(open) = t.iter().position(|w| w == "(") {
        *mode = Mode::Enum { name, next: 0 };
        enum_items(&t[open + 1..], line, unit, mode, out)?;
    } else if t.iter().any(|w| w == ";") {
        // An alias (`TYPE T : INT; END_TYPE`).
        *mode = Mode::Struct;
    }
    Ok(())
}

fn enum_items(
    t: &[String],
    line: &Line,
    unit: &str,
    mode: &mut Mode,
    out: &mut Out<'_>,
) -> Result<(), Refused> {
    let Mode::Enum { name, next } = mode else {
        return Ok(());
    };
    let name = name.clone();
    let mut i = 0;
    while i < t.len() {
        let w = &t[i];
        if w == ")" {
            *mode = Mode::Code;
            return Ok(());
        }
        if is_ident(w) {
            let mut value = *next;
            if t.get(i + 1).is_some_and(|w| w == ":=")
                && let Some(v) = t.get(i + 2)
            {
                value = v
                    .rsplit('#')
                    .next()
                    .and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or(value);
                i += 2;
            }
            let words = if line.comment.is_empty() {
                format!("{value} = {w}")
            } else {
                format!("{value} = {w} ({})", line.comment)
            };
            out.push("meaning", &name, &words, line.no, unit, Sure::High)?;
            *next = value.saturating_add(1);
        }
        i += 1;
    }
    Ok(())
}

/// One declaration line: `A, B AT %IX0.0 : TYPE := init; (* comment *)`.
fn declaration(
    t: &[String],
    line: &Line,
    unit: &str,
    constant: bool,
    out: &mut Out<'_>,
) -> Result<(), Refused> {
    let Some(colon) = t.iter().position(|w| w == ":") else {
        return Ok(());
    };
    let mut names = Vec::new();
    let mut address = None;
    let mut i = 0;
    while i < colon {
        let w = &t[i];
        if upper(w) == "AT" {
            // %IX0.0 tokenizes as `%`, `IX0.0`.
            let addr: String = t[i + 1..colon].concat();
            address = Some(addr);
            break;
        }
        if is_ident(w) {
            names.push(w.clone());
        }
        i += 1;
    }
    let end = t
        .iter()
        .position(|w| w == ":=" || w == ";")
        .unwrap_or(t.len());
    let ty = t[colon + 1..end]
        .join(" ")
        .replace(" ( ", "(")
        .replace(" )", ")");
    let init = t.iter().position(|w| w == ":=").map(|at| {
        t[at + 1..]
            .iter()
            .take_while(|w| w.as_str() != ";")
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")
    });
    for name in &names {
        out.symbol(
            name,
            &ty,
            address.as_deref(),
            &line.comment,
            init.as_deref(),
            constant,
            line.no,
            unit,
        )?;
    }
    Ok(())
}

fn statement_of(
    words: &[String],
    line: u32,
    unit: &str,
    comment: &str,
    cases: &mut Vec<String>,
    conditions: &mut Vec<(Vec<String>, u32)>,
    out: &mut Out<'_>,
) -> Result<(), Refused> {
    let head = words.first().map(|w| upper(w)).unwrap_or_default();
    match head.as_str() {
        "CASE" => {
            if let Some(selector) = words.get(1).filter(|w| is_ident(w)) {
                cases.push(selector.clone());
            }
            return Ok(());
        }
        "END_CASE" => {
            cases.pop();
            return Ok(());
        }
        "IF" | "ELSIF" | "WHILE" => {
            let end = words
                .iter()
                .position(|w| matches!(upper(w).as_str(), "THEN" | "DO"))
                .unwrap_or(words.len());
            let condition = &words[1..end];
            comparisons(condition, line, unit, out)?;
            if head == "ELSIF" {
                conditions.pop();
            }
            conditions.push((condition.to_vec(), line));
            return Ok(());
        }
        "ELSE" => {
            if let Some((condition, _)) = conditions.last_mut() {
                let mut negated = vec!["NOT".to_owned(), "(".to_owned()];
                negated.extend(condition.iter().cloned());
                negated.push(")".into());
                *condition = negated;
            }
            return Ok(());
        }
        "END_IF" | "END_WHILE" => {
            conditions.pop();
            return Ok(());
        }
        _ => {}
    }
    comparisons(words, line, unit, out)?;
    // Assignments: `Out := a AND NOT b;` is a relationship; `Out := TRUE;` inside an IF is an
    // interlock on the IF's condition.
    if let Some(at) = words.iter().position(|w| w == ":=")
        && at == 1
        && is_ident(&words[0])
    {
        let target = &words[0];
        let value: Vec<String> = words[at + 1..]
            .iter()
            .take_while(|w| w.as_str() != ";")
            .cloned()
            .collect();
        let fixed =
            value.len() == 1 && matches!(upper(&value[0]).as_str(), "TRUE" | "FALSE" | "0" | "1");
        if boolean(&value) {
            let mut said = format!("depends on {}", operands(&value).join(", "));
            if !comment.is_empty() {
                said.push_str(&format!(" — {comment}"));
            }
            out.push("relationship", target, &said, line, unit, Sure::Medium)?;
        } else if fixed && let Some((condition, _)) = conditions.last() {
            let names = operands(condition);
            if !names.is_empty() {
                out.push(
                    "relationship",
                    target,
                    &format!("set {} when {}", value[0], names.join(", ")),
                    line,
                    unit,
                    Sure::Medium,
                )?;
            }
        }
    }
    Ok(())
}

/// `Level > 80.0` and `80.0 < Level`: a limit on the variable.
fn comparisons(words: &[String], line: u32, unit: &str, out: &mut Out<'_>) -> Result<(), Refused> {
    for (i, op) in words.iter().enumerate() {
        if !matches!(op.as_str(), ">" | "<" | ">=" | "<=") || i == 0 {
            continue;
        }
        let (left, right) = (&words[i - 1], words.get(i + 1));
        let Some(right) = right else { continue };
        if is_ident(left) && !keyword(left) && number(right) {
            out.push(
                "limit",
                left,
                &format!("{op} {right}"),
                line,
                unit,
                Sure::Medium,
            )?;
        } else if number(left) && is_ident(right) && !keyword(right) {
            let flipped = match op.as_str() {
                ">" => "<",
                "<" => ">",
                ">=" => "<=",
                _ => ">=",
            };
            out.push(
                "limit",
                right,
                &format!("{flipped} {left}"),
                line,
                unit,
                Sure::Medium,
            )?;
        }
    }
    Ok(())
}
