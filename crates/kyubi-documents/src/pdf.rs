//! A PDF's text layer, page by page, with where each run of text sits. Written here, bounded:
//! objects are found by their `obj` markers, pages followed from the catalogue's page tree (else
//! in file order), content streams inflated (Flate) within a size and ratio bound, and the text
//! operators (Tj, TJ, ', ") read with their position (Tm, Td, TD, T*). Simple fonts only: a font
//! with its own glyph mapping (CID fonts) and scans without a text layer give no text, which is a
//! known hole, not an error. A page's annotations (notes, comments, highlights a person added) are
//! read too: their written contents and where they sit; links, form fields and pop-ups are not.
use crate::{Refused, Settings, refused};
use std::collections::BTreeMap;
use std::io::Read as _;

/// One run of text and where it starts on its page (PDF points from the lower left).
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// Horizontal position.
    pub x: f64,
    /// Vertical position.
    pub y: f64,
    /// The text.
    pub text: String,
}

/// One page: its runs in drawing order and its text as lines.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Page {
    /// Runs in drawing order.
    pub runs: Vec<Run>,
    /// The page's text, one line per row of runs.
    pub text: String,
    /// Annotations a person added (their contents, at the lower left of their rectangle).
    pub notes: Vec<Run>,
}

/// Annotation subtypes that carry a person's words; links, widgets and pop-ups do not.
const MARKUP: [&[u8]; 9] = [
    b"/Text",
    b"/FreeText",
    b"/Highlight",
    b"/Underline",
    b"/StrikeOut",
    b"/Squiggly",
    b"/Square",
    b"/Circle",
    b"/Stamp",
];

/// The written contents of a page's annotations, within what is left of the page's characters.
fn notes(page: &[u8], objects: &BTreeMap<u32, Object<'_>>, mut left: usize) -> Vec<Run> {
    let mut found = Vec::new();
    for number in references(page, b"/Annots") {
        let Some(annot) = objects.get(&number) else {
            continue;
        };
        let dict = annot.dict;
        let subtype = find(dict, b"/Subtype", 0).map(|at| dict[at + 8..].trim_ascii_start());
        if !subtype.is_some_and(|s| {
            MARKUP.iter().any(|m| {
                s.starts_with(m) && !s[m.len()..].first().is_some_and(u8::is_ascii_alphanumeric)
            })
        }) {
            continue;
        }
        let Some(at) = find(dict, b"/Contents", 0) else {
            continue;
        };
        let rest = dict[at + 9..].trim_ascii_start();
        let start = dict.len() - rest.len();
        let bytes = match rest.first() {
            Some(b'(') => literal(dict, start).0,
            Some(b'<') if rest.get(1) != Some(&b'<') => hex_string(dict, start).0,
            _ => continue,
        };
        let text = text_string(&bytes);
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() || text.len() > left {
            continue;
        }
        left -= text.len();
        let (x, y) = rect(dict);
        found.push(Run { x, y, text });
    }
    found
}

/// A PDF text string: UTF-16BE when it starts with its byte order mark, else Latin-1.
fn text_string(bytes: &[u8]) -> String {
    match bytes.strip_prefix(&[0xFE, 0xFF]) {
        Some(wide) => {
            let units: Vec<u16> = wide
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u16::from_be_bytes(*p))
                .collect();
            String::from_utf16_lossy(&units)
                .chars()
                .filter(|c| !c.is_control() || *c == '\n')
                .collect()
        }
        None => decode(bytes),
    }
}

/// The lower left of an annotation's `/Rect`, or the origin when it has none.
fn rect(dict: &[u8]) -> (f64, f64) {
    let Some(at) = find(dict, b"/Rect", 0) else {
        return (0.0, 0.0);
    };
    let rest = dict[at + 5..].trim_ascii_start();
    let Some(close) = rest
        .strip_prefix(b"[")
        .and_then(|r| find(r, b"]", 0).map(|c| &r[..c]))
    else {
        return (0.0, 0.0);
    };
    let numbers: Vec<f64> = std::str::from_utf8(close)
        .unwrap_or("")
        .split_whitespace()
        .filter_map(|w| w.parse().ok())
        .collect();
    match numbers.as_slice() {
        [x0, y0, x1, y1, ..] => (x0.min(*x1), y0.min(*y1)),
        _ => (0.0, 0.0),
    }
}

struct Object<'a> {
    dict: &'a [u8],
    stream: Option<&'a [u8]>,
}

fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

/// Every `n g obj ... endobj`, by object number.
fn objects(bytes: &[u8]) -> BTreeMap<u32, Object<'_>> {
    let mut found = BTreeMap::new();
    let mut at = 0;
    while let Some(start) = find(bytes, b" obj", at) {
        // The object number is the second word before " obj".
        let head = &bytes[start.saturating_sub(24)..start];
        let words: Vec<&[u8]> = head
            .split(|b| b.is_ascii_whitespace())
            .filter(|w| !w.is_empty())
            .collect();
        let number = words
            .len()
            .checked_sub(2)
            .and_then(|i| std::str::from_utf8(words[i]).ok())
            .and_then(|w| w.parse::<u32>().ok());
        let body_start = start + 4;
        let Some(end) = find(bytes, b"endobj", body_start) else {
            break;
        };
        let body = &bytes[body_start..end];
        let (dict, stream) = match find(body, b"stream", 0) {
            Some(s) if !body[..s].ends_with(b"end") => {
                let mut data = s + b"stream".len();
                if body.get(data) == Some(&b'\r') {
                    data += 1;
                }
                if body.get(data) == Some(&b'\n') {
                    data += 1;
                }
                let stop = find(body, b"endstream", data).unwrap_or(body.len());
                (&body[..s], Some(trim_eol(&body[data..stop])))
            }
            _ => (body, None),
        };
        if let Some(number) = number {
            found.insert(number, Object { dict, stream });
        }
        at = end + b"endobj".len();
    }
    found
}

fn trim_eol(data: &[u8]) -> &[u8] {
    let mut end = data.len();
    while end > 0 && matches!(data[end - 1], b'\r' | b'\n') {
        end -= 1;
    }
    &data[..end]
}

/// The object numbers `n g R` a dictionary names after `key`.
fn references(dict: &[u8], key: &[u8]) -> Vec<u32> {
    let Some(at) = find(dict, key, 0) else {
        return vec![];
    };
    let rest = &dict[at + key.len()..];
    let rest = rest.trim_ascii_start();
    let span = if rest.first() == Some(&b'[') {
        let close = find(rest, b"]", 0).unwrap_or(rest.len());
        &rest[1..close]
    } else {
        let stop = find(rest, b"R", 0).map_or(rest.len(), |r| r + 1);
        &rest[..stop]
    };
    let words: Vec<&str> = std::str::from_utf8(span)
        .unwrap_or("")
        .split_whitespace()
        .collect();
    words
        .windows(3)
        .filter(|w| w[2] == "R")
        .filter_map(|w| w[0].parse().ok())
        .collect()
}

fn has(dict: &[u8], word: &[u8]) -> bool {
    find(dict, word, 0).is_some()
}

fn is_page(dict: &[u8]) -> bool {
    has(dict, b"/Type /Page") && !has(dict, b"/Type /Pages")
        || has(dict, b"/Type/Page") && !has(dict, b"/Type/Pages")
}

/// Pages in the page tree's order, else in file order.
fn page_order(objects: &BTreeMap<u32, Object<'_>>, max: usize) -> Vec<u32> {
    let root = objects
        .iter()
        .find(|(_, o)| has(o.dict, b"/Type /Catalog") || has(o.dict, b"/Type/Catalog"))
        .and_then(|(_, o)| references(o.dict, b"/Pages").first().copied());
    let mut order = Vec::new();
    if let Some(root) = root {
        let mut stack = vec![root];
        let mut seen = std::collections::BTreeSet::new();
        while let Some(number) = stack.pop() {
            if order.len() >= max || !seen.insert(number) {
                continue;
            }
            let Some(object) = objects.get(&number) else {
                continue;
            };
            if is_page(object.dict) {
                order.push(number);
            } else {
                let mut kids = references(object.dict, b"/Kids");
                kids.reverse();
                stack.extend(kids);
            }
        }
    }
    if order.is_empty() {
        order = objects
            .iter()
            .filter(|(_, o)| is_page(o.dict))
            .map(|(n, _)| *n)
            .take(max)
            .collect();
    }
    order
}

/// A content stream's bytes, inflated when it says so, within the bounds.
fn content(object: &Object<'_>, settings: &Settings) -> Result<Vec<u8>, Refused> {
    let raw = object.stream.unwrap_or(&[]);
    if !has(object.dict, b"/FlateDecode") {
        return Ok(raw.to_vec());
    }
    let cap = settings
        .stream_bytes
        .min(raw.len().saturating_mul(settings.inflate_ratio).max(1024));
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(raw)
        .take(u64::try_from(cap).unwrap_or(u64::MAX) + 1)
        .read_to_end(&mut out)
        .map_err(|_| refused("a PDF stream does not inflate"))?;
    if out.len() > cap {
        return Err(refused(
            "a PDF stream inflates beyond inflate_ratio or stream_bytes",
        ));
    }
    Ok(out)
}

/// The text layer of a PDF's pages.
///
/// # Errors
/// It is not a PDF, it has more pages than allowed, or a stream inflates beyond the bounds.
pub fn pages(bytes: &[u8], settings: &Settings) -> Result<Vec<Page>, Refused> {
    if !bytes.starts_with(b"%PDF-") {
        return Err(refused("not a PDF (no %PDF- header)"));
    }
    let objects = objects(bytes);
    let order = page_order(&objects, settings.pages.saturating_add(1));
    if order.len() > settings.pages {
        return Err(refused("the PDF has more pages than pages allows"));
    }
    let mut pages = Vec::new();
    for number in order {
        let page = &objects[&number];
        let mut stream = Vec::new();
        for part in references(page.dict, b"/Contents") {
            if let Some(object) = objects.get(&part) {
                stream.extend(content(object, settings)?);
                stream.push(b'\n');
            }
        }
        let mut read = text(&stream, settings.page_chars);
        let used: usize = read.runs.iter().map(|r| r.text.len()).sum();
        read.notes = notes(
            page.dict,
            &objects,
            settings.page_chars.saturating_sub(used),
        );
        pages.push(read);
    }
    Ok(pages)
}

/// A literal string `( ... )` starting at `at`; returns its bytes and the index after it.
fn literal(data: &[u8], at: usize) -> (Vec<u8>, usize) {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut i = at;
    while i < data.len() {
        let b = data[i];
        match b {
            b'\\' if i + 1 < data.len() => {
                i += 1;
                let e = data[i];
                match e {
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'0'..=b'7' => {
                        let mut v = u32::from(e - b'0');
                        let mut k = 1;
                        while k < 3 && i + 1 < data.len() && (b'0'..=b'7').contains(&data[i + 1]) {
                            i += 1;
                            v = v * 8 + u32::from(data[i] - b'0');
                            k += 1;
                        }
                        out.push(u8::try_from(v & 0xff).unwrap_or(b'?'));
                    }
                    b'\n' | b'\r' => {}
                    other => out.push(other),
                }
            }
            b'(' => {
                if depth > 0 {
                    out.push(b);
                }
                depth += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return (out, i + 1);
                }
                out.push(b);
            }
            _ => out.push(b),
        }
        i += 1;
    }
    (out, i)
}

fn hex_string(data: &[u8], at: usize) -> (Vec<u8>, usize) {
    let end = find(data, b">", at).unwrap_or(data.len());
    let digits: Vec<u8> = data[at + 1..end]
        .iter()
        .copied()
        .filter(u8::is_ascii_hexdigit)
        .collect();
    let bytes = digits
        .chunks(2)
        .filter_map(|pair| {
            let text = std::str::from_utf8(pair).ok()?;
            let text = if text.len() == 1 {
                format!("{text}0")
            } else {
                text.to_owned()
            };
            u8::from_str_radix(&text, 16).ok()
        })
        .collect();
    (bytes, end + 1)
}

/// WinAnsi-like simple text: bytes as Latin-1, control characters dropped.
fn decode(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| char::from(*b))
        .filter(|c| !c.is_control() || *c == '\n')
        .collect()
}

enum Token {
    Number(f64),
    Text(Vec<u8>),
    Array(Vec<Token>),
    Op(String),
}

fn tokens(data: &[u8]) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    let mut arrays: Vec<Vec<Token>> = Vec::new();
    let mut i = 0;
    let push =
        |t: Token, out: &mut Vec<Token>, arrays: &mut Vec<Vec<Token>>| match arrays.last_mut() {
            Some(a) => a.push(t),
            None => out.push(t),
        };
    while i < data.len() {
        let b = data[i];
        match b {
            b'(' => {
                let (s, next) = literal(data, i);
                push(Token::Text(s), &mut out, &mut arrays);
                i = next;
            }
            b'<' if data.get(i + 1) == Some(&b'<') => {
                // A dictionary (inline image parameters, marked content): skipped whole.
                i = find(data, b">>", i).map_or(data.len(), |e| e + 2);
            }
            b'<' => {
                let (s, next) = hex_string(data, i);
                push(Token::Text(s), &mut out, &mut arrays);
                i = next;
            }
            b'[' => {
                arrays.push(Vec::new());
                i += 1;
            }
            b']' => {
                if let Some(a) = arrays.pop() {
                    push(Token::Array(a), &mut out, &mut arrays);
                }
                i += 1;
            }
            b'%' => {
                i = find(data, b"\n", i).map_or(data.len(), |e| e + 1);
            }
            b if b.is_ascii_whitespace() => i += 1,
            _ => {
                let start = i;
                while i < data.len()
                    && !data[i].is_ascii_whitespace()
                    && !b"()<>[]/%".contains(&data[i])
                {
                    i += 1;
                }
                if i == start {
                    // A name (/F1): skipped.
                    i += 1;
                    while i < data.len()
                        && !data[i].is_ascii_whitespace()
                        && !b"()<>[]/%".contains(&data[i])
                    {
                        i += 1;
                    }
                    continue;
                }
                let word = String::from_utf8_lossy(&data[start..i]).into_owned();
                let token = word
                    .parse::<f64>()
                    .map_or_else(|_| Token::Op(word), Token::Number);
                push(token, &mut out, &mut arrays);
            }
        }
    }
    out
}

/// The runs of a page's content stream and its text as lines (runs on one row joined).
fn text(stream: &[u8], max_chars: usize) -> Page {
    let mut page = Page::default();
    let (mut x, mut y, mut leading) = (0.0_f64, 0.0_f64, 0.0_f64);
    let (mut line_x, mut line_y) = (0.0_f64, 0.0_f64);
    let mut operands: Vec<Token> = Vec::new();
    let mut chars = 0usize;
    let mut emit = |text: String, x: f64, y: f64, page: &mut Page| {
        if text.trim().is_empty() || chars >= max_chars {
            return;
        }
        chars += text.len();
        page.runs.push(Run { x, y, text });
    };
    for token in tokens(stream) {
        let Token::Op(op) = token else {
            operands.push(token);
            continue;
        };
        let nums: Vec<f64> = operands
            .iter()
            .filter_map(|t| {
                if let Token::Number(n) = t {
                    Some(*n)
                } else {
                    None
                }
            })
            .collect();
        match op.as_str() {
            "BT" => {
                (x, y, line_x, line_y) = (0.0, 0.0, 0.0, 0.0);
            }
            "Tm" if nums.len() >= 6 => {
                (x, y) = (nums[4], nums[5]);
                (line_x, line_y) = (x, y);
            }
            "Td" | "TD" if nums.len() >= 2 => {
                line_x += nums[0];
                line_y += nums[1];
                (x, y) = (line_x, line_y);
                if op == "TD" {
                    leading = -nums[1];
                }
            }
            "TL" if !nums.is_empty() => leading = nums[0],
            "T*" => {
                line_y -= leading;
                (x, y) = (line_x, line_y);
            }
            "Tj" | "'" | "\"" => {
                if op != "Tj" {
                    line_y -= leading;
                    (x, y) = (line_x, line_y);
                }
                if let Some(Token::Text(bytes)) = operands.last() {
                    emit(decode(bytes), x, y, &mut page);
                }
            }
            "TJ" => {
                if let Some(Token::Array(parts)) = operands.last() {
                    let mut joined = String::new();
                    for part in parts {
                        match part {
                            Token::Text(bytes) => joined.push_str(&decode(bytes)),
                            // A wide negative kerning is a word space.
                            Token::Number(n) if *n < -200.0 => joined.push(' '),
                            _ => {}
                        }
                    }
                    emit(joined, x, y, &mut page);
                }
            }
            _ => {}
        }
        operands.clear();
    }
    // Lines: runs on the same row (y within 2 points), left to right, rows top to bottom.
    let mut rows: Vec<(f64, Vec<&Run>)> = Vec::new();
    for run in &page.runs {
        match rows.iter_mut().find(|(ry, _)| (ry - run.y).abs() < 2.0) {
            Some((_, row)) => row.push(run),
            None => rows.push((run.y, vec![run])),
        }
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let lines: Vec<String> = rows
        .into_iter()
        .map(|(_, mut row)| {
            row.sort_by(|a, b| a.x.total_cmp(&b.x));
            row.iter()
                .map(|r| r.text.trim())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    page.text = lines.join("\n");
    page
}
