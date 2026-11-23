//! Checking a text against a grammar: a state machine over the grammar's segments, one pass over
//! the text, tokens with their spans and meanings, diagnostics (error, warning, info) with
//! did-you-mean names, and what may come next at the cursor. Every step is counted (`work`).
use crate::pack::{Case, Class, Grammar, Kind, Segment};
use crate::settings::Settings;
use crate::trie::Trie;
use serde::Serialize;

/// Bytes `start..end` of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Span {
    /// First byte.
    pub start: usize,
    /// Past the last byte.
    pub end: usize,
}

/// How serious a diagnostic is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Not valid, or a name the model does not have.
    Error,
    /// Valid, but not in the model yet (a placeholder).
    Warning,
    /// Style or units.
    Info,
}

/// One recognised part of the text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Token {
    /// Where.
    pub span: Span,
    /// The segment it belongs to (`separator` for one).
    pub segment: String,
    /// The text.
    pub text: String,
    /// Its meaning from the pack's table, when it has one.
    pub meaning: Option<String>,
}

/// One finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    /// How serious.
    pub severity: Severity,
    /// Where.
    pub span: Span,
    /// What, in words.
    pub message: String,
    /// Real names or table words close to what was written.
    pub did_you_mean: Vec<String>,
    /// The text to put in its place, when there is one clear fix.
    pub fix: Option<String>,
}

/// What a suggestion offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Offer {
    /// A token from the pack's table.
    Token,
    /// A separator.
    Separator,
    /// Digits or a number go here.
    Number,
    /// A real name from the model.
    Name,
}

/// What may come next at the cursor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Suggestion {
    /// What it offers.
    pub offer: Offer,
    /// The text to put in place of the word at the cursor (for a token or separator, to add).
    pub insert: String,
    /// What it means, or which segment it fills.
    pub label: String,
}

/// The answer for one text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct Checked {
    /// Recognised parts.
    pub tokens: Vec<Token>,
    /// Findings, most serious first.
    pub diagnostics: Vec<Diagnostic>,
    /// What may come next at the cursor, ranked.
    pub suggestions: Vec<Suggestion>,
    /// Suggestions past the settings' bound.
    pub not_shown: usize,
    /// Steps taken: characters read and trie nodes visited.
    pub work: usize,
}

/// The model's real names, ready for checking (built once per model change).
#[derive(Debug, Clone, Default)]
pub struct Model {
    names: Trie,
    /// Names left out (past the settings' count or length).
    pub left_out: usize,
}

/// Where the model's names come from: the front door's model read side implements it.
pub trait Names {
    /// The real names (signals, tags), each once, with what each is when known.
    fn names(&self) -> Vec<(String, Option<String>)>;
}

impl Model {
    /// The names a read side gives, within the settings.
    pub fn from_names(names: &dyn Names, settings: &Settings) -> Self {
        let names = names.names();
        let (names, left_out) = Trie::labelled(
            names.iter().map(|(n, l)| (n.as_str(), l.as_deref())),
            settings.names,
            settings.name_chars,
        );
        Self { names, left_out }
    }

    /// The given names, within the settings.
    pub fn new<'a>(names: impl IntoIterator<Item = &'a str>, settings: &Settings) -> Self {
        let (names, left_out) = Trie::new(names, settings.names, settings.name_chars);
        Self { names, left_out }
    }

    /// How many names it holds.
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

/// Where the text ended in the grammar: inside or just after segment `index`, `count` of its
/// repetitions read.
#[derive(Debug, Clone, Copy)]
struct At {
    index: usize,
    count: usize,
}

struct Run<'a> {
    grammar: &'a Grammar,
    model: &'a Model,
    settings: &'a Settings,
    text: &'a str,
    pos: usize,
    tokens: Vec<Token>,
    diagnostics: Vec<Diagnostic>,
    work: usize,
    stopped: bool,
    /// An optional segment read as left out (a second reading when the first failed).
    skip: Option<usize>,
}

fn span(start: usize, end: usize) -> Span {
    Span { start, end }
}

/// Edit distance between two short words (table words; never model names, which go by trie).
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut next = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            next.push(
                (row[j] + usize::from(ca != *cb))
                    .min(row[j + 1] + 1)
                    .min(next[j] + 1),
            );
        }
        row = next;
    }
    row[b.len()]
}

impl<'a> Run<'a> {
    fn token(&mut self, start: usize, segment: &str, meaning: Option<&String>) {
        self.tokens.push(Token {
            span: span(start, self.pos),
            segment: segment.to_owned(),
            text: self.text[start..self.pos].to_owned(),
            meaning: meaning.cloned(),
        });
        if self.tokens.len() >= self.settings.tokens && self.pos < self.text.len() {
            self.say(
                Severity::Error,
                span(self.pos, self.text.len()),
                format!(
                    "more than {} parts; the rest is not checked",
                    self.settings.tokens
                ),
            );
            self.stopped = true;
        }
    }

    fn say(&mut self, severity: Severity, at: Span, message: String) {
        self.diagnostics.push(Diagnostic {
            severity,
            span: at,
            message,
            did_you_mean: Vec::new(),
            fix: None,
        });
    }

    fn next_char(&self) -> Option<char> {
        self.text[self.pos..].chars().next()
    }

    /// Table lookup of one letter, in the pack's case or the other; says when the case differs.
    fn letter(&mut self, segment: &Segment, c: char) -> Option<Option<String>> {
        let table = self.grammar.table(segment)?;
        let mut key = String::from(c);
        if let Some(meaning) = table.get(&key) {
            return Some(Some(meaning.clone()));
        }
        key = if c.is_lowercase() {
            c.to_uppercase().collect()
        } else {
            c.to_lowercase().collect()
        };
        let meaning = table.get(&key)?.clone();
        let wanted = match self.grammar.case {
            Case::Upper => "upper",
            Case::Lower => "lower",
            Case::Any => return Some(Some(meaning)),
        };
        let at = span(self.pos, self.pos + c.len_utf8());
        self.say(
            Severity::Info,
            at,
            format!(
                "{} letters are written in {wanted} case: {key}",
                self.grammar.name
            ),
        );
        Some(Some(meaning))
    }

    /// One tag segment; returns how many repetitions it read, or `None` when it was skipped.
    fn tag_segment(&mut self, segment: &Segment) -> Option<usize> {
        let separator_at = self.pos;
        if !segment.before.is_empty() {
            let rest = &self.text[self.pos..];
            let mut fits: Vec<&String> = segment
                .before
                .iter()
                .filter(|s| rest.starts_with(s.as_str()))
                .collect();
            fits.sort_by_key(|s| std::cmp::Reverse(s.len()));
            match fits.first() {
                Some(s) if !s.is_empty() => {
                    self.work += s.len();
                    self.pos += s.len();
                    self.token(separator_at, "separator", None);
                }
                Some(_) => {}
                None if rest.is_empty() => return Some(0),
                None if segment.optional => return None,
                None => {
                    let c = self.next_char().map_or(0, char::len_utf8);
                    let wanted: Vec<String> =
                        segment.before.iter().map(|s| format!("{s:?}")).collect();
                    self.say(
                        Severity::Error,
                        span(self.pos, self.pos + c),
                        format!(
                            "expected {} before the {}",
                            wanted.join(" or "),
                            segment.name
                        ),
                    );
                    self.stopped = true;
                    return Some(0);
                }
            }
        }
        let mut count = 0;
        while count < segment.max && !self.stopped {
            let Some(c) = self.next_char() else { break };
            self.work += 1;
            let start = self.pos;
            let meaning = match segment.class {
                Class::Letters => match self.letter(segment, c) {
                    Some(meaning) => meaning,
                    None => break,
                },
                Class::Digits if c.is_ascii_digit() => None,
                _ => break,
            };
            self.pos += c.len_utf8();
            count += 1;
            self.token(start, &segment.name, meaning.as_ref());
        }
        if count < segment.min && !self.stopped {
            if self.pos == self.text.len() {
                return Some(count);
            }
            if count == 0 && segment.optional && self.pos == separator_at {
                return None;
            }
            let c = self.next_char().map_or(0, char::len_utf8);
            let what = self.text[self.pos..self.pos + c].escape_debug().to_string();
            let expected = match segment.class {
                Class::Digits => "a digit".to_owned(),
                _ => {
                    let letters: Vec<&str> = self
                        .grammar
                        .table(segment)
                        .map(|t| t.keys().map(String::as_str).collect())
                        .unwrap_or_default();
                    format!("one of {}", letters.join(" "))
                }
            };
            self.say(
                Severity::Error,
                span(self.pos, self.pos + c),
                format!("{what:?} is not a {}: expected {expected}", segment.name),
            );
            self.stopped = true;
        }
        Some(count)
    }

    /// The tag's segments in order; where the text ended.
    fn tag(&mut self) -> At {
        let mut at = At { index: 0, count: 0 };
        for (index, segment) in self.grammar.segments.iter().enumerate() {
            if self.stopped {
                break;
            }
            let begin = self.pos;
            let read = if self.skip == Some(index) && segment.optional {
                None
            } else {
                self.tag_segment(segment)
            };
            if self.pos == self.text.len() && (self.pos > begin || index == 0) {
                at = At {
                    index,
                    count: read.unwrap_or(0),
                };
            }
            if self.pos == self.text.len() && !self.stopped {
                // The text ended: every later segment that is required is missing.
                let required_left = read.is_some_and(|n| n < segment.min)
                    || self.grammar.segments[index + 1..]
                        .iter()
                        .any(|s| !s.optional);
                if required_left && self.pos > 0 {
                    let missing = if read.is_some_and(|n| n < segment.min) {
                        segment.name.clone()
                    } else {
                        self.grammar.segments[index + 1..]
                            .iter()
                            .find(|s| !s.optional)
                            .map(|s| s.name.clone())
                            .unwrap_or_default()
                    };
                    self.say(
                        Severity::Error,
                        span(self.pos, self.pos),
                        format!("incomplete: the {missing} is missing"),
                    );
                }
                if self.pos == 0 {
                    self.say(Severity::Error, span(0, 0), "empty".to_owned());
                }
                return at;
            }
        }
        if !self.stopped && self.pos < self.text.len() {
            self.say(
                Severity::Error,
                span(self.pos, self.text.len()),
                "unexpected text after the last part".to_owned(),
            );
        }
        at
    }

    /// The sentence's words against the segments; the segment the next word would fill.
    fn sentence(&mut self, words: &[(usize, &'a str)]) -> usize {
        let segments = &self.grammar.segments;
        let mut index = 0;
        let mut w = 0;
        while index < segments.len() && w < words.len() && !self.stopped {
            let segment = &segments[index];
            let (start, word) = words[w];
            self.work += word.len();
            self.pos = start + word.len();
            let table = self.grammar.table(segment);
            let fits = match segment.class {
                Class::Word | Class::Unit => table
                    .and_then(|t| t.get(word).or_else(|| t.get(&word.to_lowercase())))
                    .map(|m| Some(m.clone())),
                Class::Name => self.model.names.contains(word).then_some(None),
                Class::Number => word
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .map(|_| None),
                Class::Letters | Class::Digits => None,
            };
            match (fits, segment.class) {
                (Some(meaning), _) => self.token(start, &segment.name, meaning.as_ref()),
                (None, Class::Unit) => {
                    self.token(start, &segment.name, None);
                    let table_name = segment.from.clone().unwrap_or_default();
                    self.say(
                        Severity::Info,
                        span(start, self.pos),
                        format!("{word:?} is not a unit in {table_name}"),
                    );
                }
                (None, _) if segment.optional => {
                    index += 1;
                    continue;
                }
                (None, Class::Name) => {
                    let near = self.model.names.near(
                        word,
                        self.settings.distance,
                        self.settings.suggestions,
                        self.settings.search_nodes,
                    );
                    self.work += near.visited;
                    self.diagnostics.push(Diagnostic {
                        severity: Severity::Error,
                        span: span(start, self.pos),
                        message: format!("{word:?} is not a name in the model"),
                        did_you_mean: near.names,
                        fix: None,
                    });
                    self.token(start, &segment.name, None);
                }
                (None, class) => {
                    let mut near: Vec<(usize, &String)> = table
                        .map(|t| {
                            t.keys()
                                .map(|k| (distance(&word.to_lowercase(), &k.to_lowercase()), k))
                                .filter(|(d, _)| *d <= self.settings.distance)
                                .collect()
                        })
                        .unwrap_or_default();
                    self.work += table.map_or(0, std::collections::BTreeMap::len);
                    near.sort();
                    let expected = if class == Class::Number {
                        "a number".to_owned()
                    } else {
                        format!("a word of {}", segment.from.clone().unwrap_or_default())
                    };
                    self.diagnostics.push(Diagnostic {
                        severity: Severity::Error,
                        span: span(start, self.pos),
                        message: format!(
                            "{word:?} is not valid here: expected the {} ({expected})",
                            segment.name
                        ),
                        did_you_mean: near
                            .into_iter()
                            .take(self.settings.suggestions)
                            .map(|(_, k)| k.clone())
                            .collect(),
                        fix: None,
                    });
                    self.stopped = true;
                }
            }
            index += 1;
            w += 1;
        }
        if !self.stopped && w < words.len() {
            let (start, _) = words[w];
            let end = words.last().map_or(start, |(s, word)| s + word.len());
            self.say(
                Severity::Error,
                span(start, end),
                "unexpected words after the end of the sentence".to_owned(),
            );
        }
        index
    }
}

/// The words of a sentence with their starts, at most `most` (past it: `None`).
fn words(text: &str, most: usize) -> Option<Vec<(usize, &str)>> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            if let Some(s) = start.take() {
                out.push((s, &text[s..i]));
            }
        } else if start.is_none() {
            start = Some(i);
        }
        if out.len() > most {
            return None;
        }
    }
    if let Some(s) = start {
        out.push((s, &text[s..]));
    }
    (out.len() <= most).then_some(out)
}

/// Check `text` against `grammar` and the `model`, with suggestions for the `cursor` (a byte
/// offset; clamped to the text).
pub fn check(
    grammar: &Grammar,
    model: &Model,
    settings: &Settings,
    text: &str,
    cursor: usize,
) -> Checked {
    if let Some(refused) = too_long(text, settings) {
        return refused;
    }
    let mut cursor = cursor.min(text.len());
    while !text.is_char_boundary(cursor) {
        cursor -= 1;
    }
    let mut run = Run {
        grammar,
        model,
        settings,
        text,
        pos: 0,
        tokens: Vec::new(),
        diagnostics: Vec::new(),
        work: 0,
        stopped: false,
        skip: None,
    };
    if let Some((at, c)) = text.char_indices().find(|(_, c)| c.is_control()) {
        run.say(
            Severity::Error,
            span(at, at + c.len_utf8()),
            format!("a control character ({}) is not text", c.escape_unicode()),
        );
        run.stopped = true;
        run.work += at + c.len_utf8();
    }
    let mut out = Checked::default();
    let mut suggestions = Vec::new();
    match grammar.kind {
        Kind::Scan => run.say(
            Severity::Error,
            span(0, text.len()),
            format!(
                "{} reads free text: check it with its tag grammar",
                grammar.name
            ),
        ),
        Kind::Tag => {
            if !run.stopped {
                run.tag();
                // A greedy reading can take a letter for an optional part that a later part
                // needed (TS-1: S as a modifier leaves no function): read again with each
                // optional part left out, once each, and keep the first that reads whole.
                let failed =
                    |r: &Run<'_>| r.diagnostics.iter().any(|d| d.severity == Severity::Error);
                if failed(&run) {
                    for (index, _) in grammar
                        .segments
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| s.optional)
                    {
                        let mut again = Run {
                            grammar,
                            model,
                            settings,
                            text,
                            pos: 0,
                            tokens: Vec::new(),
                            diagnostics: Vec::new(),
                            work: run.work,
                            stopped: false,
                            skip: Some(index),
                        };
                        again.tag();
                        run.work = again.work;
                        if !failed(&again) {
                            run = again;
                            break;
                        }
                    }
                }
            }
            let errors = run
                .diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error);
            if !text.is_empty() && !model.is_empty() && !model.names.contains(text) {
                let near = model.names.near(
                    text,
                    settings.distance,
                    settings.suggestions,
                    settings.search_nodes,
                );
                run.work += near.visited;
                if errors {
                    if let Some(first) = run
                        .diagnostics
                        .iter_mut()
                        .find(|d| d.severity == Severity::Error)
                    {
                        first.did_you_mean = near.names;
                    }
                } else {
                    run.diagnostics.push(Diagnostic {
                        severity: Severity::Warning,
                        span: span(0, text.len()),
                        message: format!(
                            "a valid {} not in the model yet (a placeholder)",
                            grammar.name
                        ),
                        did_you_mean: near.names,
                        fix: None,
                    });
                }
            }
            // What may come next: the prefix up to the cursor, read again by the same machine.
            let prefix = &text[..cursor];
            let mut partial = Run {
                grammar,
                model,
                settings,
                text: prefix,
                pos: 0,
                tokens: Vec::new(),
                diagnostics: Vec::new(),
                work: 0,
                stopped: false,
                skip: None,
            };
            let at = partial.tag();
            run.work += partial.work;
            if !partial.stopped && !prefix.chars().any(char::is_control) {
                tag_offers(grammar, at, &mut suggestions);
            }
            let names = model
                .names
                .complete(prefix, settings.suggestions, settings.search_nodes);
            run.work += names.visited;
            suggestions.extend(
                names
                    .names
                    .into_iter()
                    .zip(names.labels)
                    .filter(|(n, _)| n != prefix)
                    .map(|(n, label)| Suggestion {
                        offer: Offer::Name,
                        insert: n,
                        label: label.unwrap_or_else(|| "in the model".to_owned()),
                    }),
            );
        }
        Kind::Sentence => {
            match words(text, settings.tokens) {
                None => run.say(
                    Severity::Error,
                    span(0, text.len()),
                    format!("more than {} words; not checked", settings.tokens),
                ),
                Some(all) if !run.stopped => {
                    let next = run.sentence(&all);
                    if !run.stopped
                        && next < grammar.segments.len()
                        && grammar.segments[next..].iter().any(|s| !s.optional)
                    {
                        let missing = grammar.segments[next..]
                            .iter()
                            .find(|s| !s.optional)
                            .map(|s| s.name.clone())
                            .unwrap_or_default();
                        run.say(
                            Severity::Error,
                            span(text.len(), text.len()),
                            format!("incomplete: the {missing} is missing"),
                        );
                    }
                }
                Some(_) => {}
            }
            let prefix = &text[..cursor];
            let ends_in_space = prefix.chars().last().is_none_or(char::is_whitespace);
            if let Some(before) = words(prefix, settings.tokens) {
                let (done, word) = match (ends_in_space, before.split_last()) {
                    (false, Some((last, rest))) => (rest.to_vec(), last.1),
                    _ => (before, ""),
                };
                let mut partial = Run {
                    grammar,
                    model,
                    settings,
                    text: prefix,
                    pos: 0,
                    tokens: Vec::new(),
                    diagnostics: Vec::new(),
                    work: 0,
                    stopped: false,
                    skip: None,
                };
                let next = partial.sentence(&done);
                run.work += partial.work;
                if !partial.stopped {
                    sentence_offers(
                        grammar,
                        model,
                        settings,
                        next,
                        word,
                        &mut suggestions,
                        &mut run.work,
                    );
                }
            }
        }
    }
    // Real names first, then separators, numbers and table tokens.
    suggestions.sort_by_key(|s| match s.offer {
        Offer::Name => 0,
        Offer::Separator => 1,
        Offer::Number => 2,
        Offer::Token => 3,
    });
    out.not_shown = suggestions.len().saturating_sub(settings.suggestions);
    suggestions.truncate(settings.suggestions);
    out.suggestions = suggestions;
    finish(&mut run.diagnostics);
    out.tokens = run.tokens;
    out.diagnostics = run.diagnostics;
    out.work = run.work;
    out
}

fn segment_offers(grammar: &Grammar, segment: &Segment, out: &mut Vec<Suggestion>) {
    match segment.class {
        Class::Digits | Class::Number => out.push(Suggestion {
            offer: Offer::Number,
            insert: String::new(),
            label: segment.name.clone(),
        }),
        Class::Name => {}
        _ => {
            if let Some(table) = grammar.table(segment) {
                out.extend(table.iter().map(|(token, meaning)| Suggestion {
                    offer: Offer::Token,
                    insert: token.clone(),
                    label: meaning.clone(),
                }));
            }
        }
    }
}

fn tag_offers(grammar: &Grammar, at: At, out: &mut Vec<Suggestion>) {
    let Some(segment) = grammar.segments.get(at.index) else {
        return;
    };
    if at.count < segment.max {
        segment_offers(grammar, segment, out);
    }
    if at.count < segment.min {
        return;
    }
    for next in &grammar.segments[at.index + 1..] {
        let mut direct = next.before.is_empty();
        for separator in &next.before {
            if separator.is_empty() {
                direct = true;
            } else {
                out.push(Suggestion {
                    offer: Offer::Separator,
                    insert: separator.clone(),
                    label: format!("before the {}", next.name),
                });
            }
        }
        if direct {
            segment_offers(grammar, next, out);
        }
        if !next.optional {
            break;
        }
    }
}

fn sentence_offers(
    grammar: &Grammar,
    model: &Model,
    settings: &Settings,
    next: usize,
    word: &str,
    out: &mut Vec<Suggestion>,
    work: &mut usize,
) {
    for segment in &grammar.segments[next.min(grammar.segments.len())..] {
        match segment.class {
            Class::Name => {
                let found = model
                    .names
                    .complete(word, settings.suggestions, settings.search_nodes);
                *work += found.visited;
                out.extend(found.names.into_iter().zip(found.labels).map(|(n, label)| {
                    Suggestion {
                        offer: Offer::Name,
                        insert: n,
                        label: label.unwrap_or_else(|| segment.name.clone()),
                    }
                }));
            }
            Class::Number => out.push(Suggestion {
                offer: Offer::Number,
                insert: String::new(),
                label: segment.name.clone(),
            }),
            _ => {
                if let Some(table) = grammar.table(segment) {
                    let lower = word.to_lowercase();
                    *work += table.len();
                    out.extend(
                        table
                            .iter()
                            .filter(|(t, _)| t.to_lowercase().starts_with(&lower))
                            .map(|(t, m)| Suggestion {
                                offer: Offer::Token,
                                insert: t.clone(),
                                label: m.clone(),
                            }),
                    );
                }
            }
        }
        if !segment.optional {
            break;
        }
    }
}

/// Most serious first, then by place; a finding with one close name offers it as the fix.
fn finish(diagnostics: &mut [Diagnostic]) {
    for d in diagnostics.iter_mut() {
        if d.fix.is_none() && d.severity != Severity::Info {
            d.fix = d.did_you_mean.first().cloned();
        }
    }
    diagnostics.sort_by_key(|d| (d.severity, d.span.start));
}

fn too_long(text: &str, settings: &Settings) -> Option<Checked> {
    (text.len() > settings.text_bytes).then(|| Checked {
        diagnostics: vec![Diagnostic {
            severity: Severity::Error,
            span: span(0, text.len()),
            message: format!("longer than {} bytes; not checked", settings.text_bytes),
            did_you_mean: Vec::new(),
            fix: None,
        }],
        ..Checked::default()
    })
}

/// Whether `c` belongs to a word a scan reads (a tag, a path, a unit).
fn word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_' | '/' | '%' | '°' | '³' | '²' | '.')
}

/// Free text read word by word with the `pack`'s scan: every tag-like word (letters and digits)
/// against the `tags` grammar and the model, every unit against the pack's units; with the real
/// names that complete the word at the cursor.
pub fn scan(
    pack: &Grammar,
    tags: &Grammar,
    model: &Model,
    settings: &Settings,
    text: &str,
    cursor: usize,
) -> Checked {
    if let Some(refused) = too_long(text, settings) {
        return refused;
    }
    let mut cursor = cursor.min(text.len());
    while !text.is_char_boundary(cursor) {
        cursor -= 1;
    }
    let mut out = Checked::default();
    let mut say = |severity, at: Span, message: String, did_you_mean: Vec<String>, fix| {
        out.diagnostics.push(Diagnostic {
            severity,
            span: at,
            message,
            did_you_mean,
            fix,
        });
    };
    if let Some((at, c)) = text
        .char_indices()
        .find(|(_, c)| c.is_control() && *c != '\n')
    {
        say(
            Severity::Error,
            span(at, at + c.len_utf8()),
            format!("a control character ({}) is not text", c.escape_unicode()),
            Vec::new(),
            None,
        );
        out.work = at;
        return out;
    }
    let units: std::collections::HashMap<String, &String> = pack
        .units
        .as_ref()
        .and_then(|u| pack.tables.get(u))
        .map(|t| t.keys().map(|k| (k.to_lowercase(), k)).collect())
        .unwrap_or_default();
    let mut words = Vec::new();
    let mut start = None;
    for (i, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (word_char(c), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                // A full stop ends a sentence, not a word.
                let word = text[s..i].trim_end_matches('.');
                if !word.is_empty() {
                    words.push((s, word));
                }
                start = None;
            }
            _ => {}
        }
    }
    out.work += text.len();
    if words.len() > settings.tokens {
        say(
            Severity::Error,
            span(0, text.len()),
            format!("more than {} words; not checked", settings.tokens),
            Vec::new(),
            None,
        );
        return out;
    }
    let mut tokens = Vec::new();
    for &(at, word) in &words {
        let where_ = span(at, at + word.len());
        // One letter is a word as often as a unit (a, s, h): only exact, never case-corrected.
        let unit = units
            .get(&word.to_lowercase())
            .filter(|u| u.as_str() == word || word.chars().count() > 1);
        if let Some(unit) = unit {
            if word != unit.as_str() {
                say(
                    Severity::Info,
                    where_,
                    format!("the site writes this unit as {unit}"),
                    Vec::new(),
                    Some((*unit).clone()),
                );
            }
            tokens.push(Token {
                span: where_,
                segment: "unit".into(),
                text: word.into(),
                meaning: None,
            });
            continue;
        }
        let letters = word.chars().any(char::is_alphabetic);
        let digits = word.chars().any(|c| c.is_ascii_digit());
        if model.names.contains(word) {
            tokens.push(Token {
                span: where_,
                segment: "name".into(),
                text: word.into(),
                meaning: model.names.label(word).map(str::to_owned),
            });
            continue;
        }
        if !(letters && digits) {
            continue;
        }
        // Names match whatever their case; the token carries the name as the site writes it.
        let upper = word.to_uppercase();
        if upper != word && model.names.contains(&upper) {
            tokens.push(Token {
                span: where_,
                segment: "name".into(),
                meaning: model.names.label(&upper).map(str::to_owned),
                text: upper,
            });
            continue;
        }
        let read = check(tags, model, settings, word, 0);
        out.work += read.work;
        let near: Vec<String> = read
            .diagnostics
            .iter()
            .find(|d| !d.did_you_mean.is_empty())
            .map(|d| d.did_you_mean.clone())
            .unwrap_or_default();
        if read
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
        {
            say(
                Severity::Error,
                where_,
                format!("not a tag name in this site's pattern ({})", tags.name),
                near,
                None,
            );
        } else if let Some(typo) = {
            let close = model
                .names
                .near(word, settings.typo, 1, settings.search_nodes);
            out.work += close.visited;
            close.names.into_iter().next()
        } {
            // One edit from a real name: a typo, not a new tag.
            say(
                Severity::Error,
                where_,
                format!("not in this site; did you mean {typo}?"),
                near,
                Some(typo),
            );
        } else if !model.names.contains(word) && !model.is_empty() {
            say(
                Severity::Warning,
                where_,
                "a valid name, not in this site yet: kept as a placeholder".into(),
                Vec::new(),
                None,
            );
        }
    }
    // The word at the cursor, completed from the real names.
    let before = &text[..cursor];
    let from = before.rfind(|c: char| !word_char(c)).map_or(0, |i| {
        i + before[i..].chars().next().map_or(1, char::len_utf8)
    });
    let current = &before[from..];
    if current.chars().next().is_some_and(char::is_alphabetic) {
        let mut seen = std::collections::BTreeSet::new();
        for prefix in [current.to_owned(), current.to_uppercase()] {
            let found = model
                .names
                .complete(&prefix, settings.suggestions, settings.search_nodes);
            out.work += found.visited;
            for (name, label) in found.names.into_iter().zip(found.labels) {
                if name != current && seen.insert(name.clone()) {
                    out.suggestions.push(Suggestion {
                        offer: Offer::Name,
                        insert: name,
                        label: label.unwrap_or_else(|| "in the model".to_owned()),
                    });
                }
            }
        }
    }
    out.not_shown = out.suggestions.len().saturating_sub(settings.suggestions);
    out.suggestions.truncate(settings.suggestions);
    out.tokens = tokens;
    finish(&mut out.diagnostics);
    out
}
