//! The Ask test set as a bench: 24 sentences on a sample site (testdata/ask), each scored
//! against what it must produce, per provider, with speed and cache use from the providers' own
//! usage counts. The table goes in tasks/lanes/ask-service.md and picks the default provider.
//!
//! Recorded: `cargo test -p kyubi-role-rules ask_bench` runs the set through a recorded provider,
//! proving the scoring. Live: `KYUBI_ASK_BENCH=opus,sonnet,sonnet-then-opus,local` with
//! `KYUBI_ASK_LIVE_TEST_KEY` (Claude) and a local chat server at `KYUBI_ASK_LOCAL_URL`
//! (default http://127.0.0.1:8080/v1/chat/completions), with `-- --nocapture` to see the table.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::draft::draft;
use super::slice::{Action, Limits, Reading, Thing, select, site};
use kyubi_ask::http::{HttpDrafter, Profile, SliceScope};
use kyubi_ask::{Drafted, Drafter, Failure, Partial, Request, Usage};
use kyubi_rules_lang::pack::Pack;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct SiteFile {
    thing: Vec<ThingFile>,
}

#[derive(Deserialize)]
struct ThingFile {
    names: Vec<String>,
    kind: String,
    readings: Vec<ReadingFile>,
    #[serde(default)]
    relations: Vec<RelationFile>,
}

#[derive(Deserialize)]
struct ReadingFile {
    measure: String,
    unit: String,
}

#[derive(Deserialize)]
struct RelationFile {
    path: Vec<String>,
    to: String,
}

#[derive(Deserialize, Clone)]
pub(super) struct Sentence {
    pub text: String,
    #[serde(default)]
    pub refuse: bool,
    /// The condition must last this long: `held(…, <held>)`.
    #[serde(default)]
    pub held: Option<String>,
    pub kind: Option<String>,
    pub measure: Option<String>,
    pub op: Option<String>,
    pub threshold: Option<f64>,
    pub unit: Option<String>,
}

#[derive(Deserialize)]
struct Sentences {
    sentence: Vec<Sentence>,
}

fn things() -> Vec<Thing> {
    let file: SiteFile = toml::from_str(include_str!("../../testdata/ask/site.toml")).unwrap();
    let index: BTreeMap<String, usize> = file
        .thing
        .iter()
        .enumerate()
        .flat_map(|(at, t)| t.names.iter().map(move |n| (n.clone(), at)))
        .collect();
    file.thing
        .iter()
        .map(|t| Thing {
            names: t.names.clone(),
            kind: t.kind.clone(),
            readings: t
                .readings
                .iter()
                .map(|r| Reading {
                    kind: t.kind.clone(),
                    path: vec![],
                    measure: r.measure.clone(),
                    sort: "reading".into(),
                    unit: r.unit.clone(),
                })
                .collect(),
            relations: t
                .relations
                .iter()
                .map(|r| (r.path.clone(), index[&r.to]))
                .collect(),
        })
        .collect()
}

pub(super) fn sentences() -> Vec<Sentence> {
    let file: Sentences =
        toml::from_str(include_str!("../../testdata/ask/sentences.toml")).unwrap();
    file.sentence
}

fn limits() -> Limits {
    Limits {
        sentence_bytes: 512,
        slice_bytes: 64 * 1024,
        items: 256,
        relation_steps: 2,
        request_bytes: 256 * 1024,
        response_bytes: 64 * 1024,
        document_depth: 32,
        timeout_seconds: 120,
        retries: 1,
        examples: 3,
    }
}

fn pack() -> Pack {
    let bytes = include_bytes!("../../../../rules-packs/default/pack.json");
    Pack::parse(bytes, bytes.len()).unwrap()
}

/// Whether a checked rule does what the sentence asked.
pub(super) fn correct(rule: &Value, want: &Sentence) -> bool {
    let scope = rule["scope"]
        .get("for_each")
        .unwrap_or(&rule["scope"]["across"]);
    if scope["kind"].as_str() != want.kind.as_deref() {
        return false;
    }
    let inputs: Vec<&Value> = rule["inputs"]
        .as_object()
        .map(|o| o.values().collect())
        .unwrap_or_default();
    let reads = inputs.iter().any(|input| {
        input["measure"].as_str() == want.measure.as_deref()
            && want
                .unit
                .as_deref()
                .is_none_or(|unit| input["unit"].as_str() == Some(unit))
    });
    // The comparison may sit in a named `let` the condition uses ("hot for 5m", hot =
    // "input_1 > 75"): read the condition with every `let` beside it.
    let condition = std::iter::once(&rule["result"]["condition"])
        .chain(rule["let"].as_object().into_iter().flat_map(|l| l.values()))
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(" ; ");
    let compares = match (want.op.as_deref(), want.threshold) {
        (Some(op), Some(threshold)) => {
            let numbers: Vec<f64> = condition
                .split(|c: char| !(c.is_ascii_digit() || c == '.'))
                .filter_map(|n| n.parse().ok())
                .collect();
            let flipped = if op == ">" { "<" } else { ">" };
            let has_op = condition.contains(op) || condition.contains(flipped);
            has_op && numbers.iter().any(|n| (n - threshold).abs() < 1e-9)
        }
        _ => true,
    };
    let lasts = want.held.as_deref().is_none_or(|duration| {
        let condition = condition.replace(' ', "");
        condition.contains("held(") && condition.contains(&format!(",{duration})"))
    });
    reads && compares && lasts
}

/// What a drafted rule does, in one line, for a sentence scored wrong.
fn drafted(rule: &Value) -> String {
    let scope = rule["scope"]
        .get("for_each")
        .unwrap_or(&rule["scope"]["across"]);
    let inputs: Vec<String> = rule["inputs"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, input)| {
            format!(
                "{name}={} {}",
                input["measure"].as_str().unwrap_or("?"),
                input["unit"].as_str().unwrap_or("?")
            )
        })
        .collect();
    format!(
        "a rule on kind {} reading {} when {} (let {})",
        scope["kind"].as_str().unwrap_or("?"),
        inputs.join(", "),
        rule["result"]["condition"].as_str().unwrap_or("?"),
        rule["let"]
    )
}

/// One provider's (or chain's) row of the table.
#[derive(Default)]
pub(super) struct Row {
    pub name: String,
    pub sentences: usize,
    pub correct: usize,
    pub first_text_ms: Vec<u64>,
    pub total_ms: Vec<u64>,
    pub calls: Vec<Usage>,
}

fn median(values: &mut [u64]) -> u64 {
    values.sort_unstable();
    values.get(values.len() / 2).copied().unwrap_or(0)
}

impl Row {
    pub(super) fn line(&mut self) -> String {
        // Cache use from the second call on: the first call writes the cache.
        let later: Vec<&Usage> = self.calls.iter().skip(1).collect();
        let read: u64 = later.iter().map(|u| u.cache_read_tokens).sum();
        let all: u64 = later
            .iter()
            .map(|u| u.input_tokens + u.cache_read_tokens + u.cache_write_tokens)
            .sum();
        let share = (read * 100).checked_div(all).unwrap_or(0);
        format!(
            "| {} | {}/{} | {} ms | {} ms | {}% | {} |",
            self.name,
            self.correct,
            self.sentences,
            median(&mut self.first_text_ms),
            median(&mut self.total_ms),
            share,
            self.calls.len()
        )
    }
}

pub(super) const HEADER: &str = "| Provider | Correct | First text (median) | Total (median) | Input read from cache (2nd call on) | Calls |\n| --- | ---: | ---: | ---: | ---: | ---: |";

/// Run the set through `providers` (asked in order, as a site's provider and fallback).
pub(super) async fn run(name: &str, providers: &[&dyn Drafter], scope: SliceScope) -> Row {
    let (things, limits, pack) = (things(), limits(), pack());
    let actions: BTreeSet<Action> = BTreeSet::new();
    let mut row = Row {
        name: name.into(),
        ..Row::default()
    };
    let held_out = name == "Local model (CPU)" && std::env::var_os("KYUBI_ASK_HELD_OUT").is_some();
    let cases = if held_out {
        toml::from_str::<Sentences>(include_str!("../../testdata/ask/held-out.toml"))
            .unwrap()
            .sentence
    } else {
        sentences()
    };
    for want in cases {
        row.sentences += 1;
        let context = match scope {
            SliceScope::Site => site(
                &want.text,
                &things,
                &BTreeMap::new(),
                BTreeSet::new(),
                actions.clone(),
                &limits,
            ),
            SliceScope::Sentence => select(
                &want.text,
                &things,
                &BTreeMap::new(),
                BTreeSet::new(),
                actions.clone(),
                &limits,
            ),
        };
        let selected = if name == "Local model (CPU)" && !held_out {
            let mut limits = self::limits();
            limits.examples =
                std::env::var("KYUBI_ASK_BENCH_EXAMPLES").map_or(0, |s| s.parse().unwrap());
            super::examples(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")),
                std::path::Path::new("testdata/ask/examples"),
                limits.response_bytes.try_into().unwrap(),
                &limits,
                &pack,
                &want.text,
            )
            .unwrap()
        } else {
            Vec::new()
        };
        let started = std::time::Instant::now();
        let first_text = std::sync::OnceLock::new();
        let outcome = match context {
            Ok(context) => {
                draft(
                    providers,
                    &context,
                    &want.text,
                    &limits,
                    &pack,
                    &selected,
                    &|text: &str| {
                        if !text.is_empty() {
                            first_text.get_or_init(|| started.elapsed().as_millis());
                        }
                    },
                )
                .await
            }
            Err(error) => Err(error),
        };
        let total = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let (ok, got) = match &outcome {
            Ok(asked) => {
                row.calls.extend(asked.calls.iter().map(|(_, u)| *u));
                if let Some(first) = asked.calls.first().and_then(|(_, u)| u.first_text_ms) {
                    row.first_text_ms.push(first);
                }
                let rule = asked.value.rule.value();
                (!want.refuse && correct(rule, &want), drafted(rule))
            }
            Err(error) => (want.refuse, format!("refused: {error}")),
        };
        if name == "Local model (CPU)" {
            eprintln!(
                "LOCAL_SENTENCE {} total_ms={} correct={} examples={} first_ms={:?}",
                row.sentences,
                total,
                ok,
                selected.len(),
                first_text.get()
            );
        }
        row.total_ms.push(total);
        if ok {
            row.correct += 1;
        } else {
            eprintln!("{name}: not right: {}\n    got {got}", want.text);
        }
    }
    row
}

/// A provider that answers each sentence from the test set itself: right for every sentence
/// that has an answer, a rule from another site for the rest. It proves the bench's scoring.
pub(super) struct Recorded;

fn answer_for(want: &Sentence) -> Value {
    let op = want.op.clone().unwrap_or_else(|| ">".into());
    let threshold = want.threshold.unwrap_or(0.0);
    let (kind, measure, unit) = if want.refuse {
        (
            "another-site".to_owned(),
            "temperature".to_owned(),
            "Cel".to_owned(),
        )
    } else {
        (
            want.kind.clone().unwrap(),
            want.measure.clone().unwrap(),
            want.unit.clone().unwrap(),
        )
    };
    let path: Vec<&str> = if kind == "pump" && measure == "temperature" {
        vec!["part", "Seal S-1"]
    } else {
        vec![]
    };
    json!({
        "rule": {
            "schema": "kyubi.rule/v1", "id": "bench-rule", "version": 1, "about": want.text,
            "owner": "role:operator", "scope": {"for_each": {"kind": kind}},
            "inputs": {"input_1": {"of": "this", "path": path, "measure": measure, "unit": unit, "sort": "reading", "quality": "good", "hold_up_to": "10s"}},
            "when": [{"on_change": ["input_1"]}],
            "result": {"name": "bench", "kind": "flag", "condition": match &want.held {
                Some(duration) => format!("held(input_1 {op} {threshold}, {duration})"),
                None => format!("input_1 {op} {threshold}"),
            }},
            "tests": "rules/bench-rule.test.yaml"
        },
        "assumptions": [],
        "tests": [{"name": "fires", "inputs": {"input_1": [if op == ">" { threshold + 1.0 } else { threshold - 1.0 }]}, "expected": true}]
    })
}

#[async_trait::async_trait]
impl Drafter for Recorded {
    fn name(&self) -> &str {
        "recorded"
    }
    async fn draft(&self, request: &Request<'_>, partial: Partial<'_>) -> Result<Drafted, Failure> {
        let want = sentences()
            .into_iter()
            .find(|s| s.text == request.sentence)
            .ok_or(Failure::Invalid)?;
        let text = answer_for(&want).to_string();
        partial(&text);
        Ok(Drafted {
            text,
            usage: Usage {
                input_tokens: 40,
                cache_read_tokens: 3000,
                first_text_ms: Some(1),
                total_ms: 1,
                ..Usage::default()
            },
        })
    }
}

fn live(file: &str, name: &str, url: Option<String>) -> (HttpDrafter, SliceScope) {
    let mut text = file.replace("env:ANTHROPIC_API_KEY", "env:KYUBI_ASK_LIVE_TEST_KEY");
    if let Some(url) = url {
        text = text.replace("http://127.0.0.1:8080/v1/chat/completions", &url);
    }
    let profile: Profile = toml::from_str(&text).unwrap();
    let scope = profile.slice();
    let limits = limits();
    let drafter = HttpDrafter::new(
        name,
        profile,
        &kyubi_security::credentials::Resolver::environment(),
        limits.request_bytes,
        limits.response_bytes,
    )
    .unwrap();
    (drafter, scope)
}

#[test]
fn sample_examples_are_checked_and_held_out() {
    let limits = limits();
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let folder = std::path::Path::new("testdata/ask/examples");
    let scored = sentences();
    let pack = pack();
    let files = std::fs::read_dir(base.join(folder))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(files.len(), 6);
    for file in files {
        let rule: Value = serde_json::from_slice(&std::fs::read(file.path()).unwrap()).unwrap();
        let description = rule["about"].as_str().unwrap();
        assert!(scored.iter().all(|s| s.text != description));
        let picked = super::examples(
            base,
            folder,
            limits.response_bytes.try_into().unwrap(),
            &limits,
            &pack,
            description,
        )
        .unwrap();
        assert!(picked.iter().any(|r| r["id"] == rule["id"]));
    }
}

#[tokio::test]
async fn ask_bench() {
    let mut rows = vec![run("recorded", &[&Recorded], SliceScope::Site).await];
    assert_eq!(
        rows[0].correct, rows[0].sentences,
        "the recorded provider scores itself wrong"
    );
    assert!(rows[0].sentences >= 20);
    // The small model's slice (the sentence's things only) keeps every named thing it asks
    // about, so the unknown-name refusal holds there too.
    let mut small = run(
        "recorded, sentence slice",
        &[&Recorded],
        SliceScope::Sentence,
    )
    .await;
    let (correct, sentences) = (small.correct, small.sentences);
    assert_eq!(correct, sentences, "{}", small.line());
    let wanted = std::env::var("KYUBI_ASK_BENCH").unwrap_or_default();
    let has_key = std::env::var_os("KYUBI_ASK_LIVE_TEST_KEY").is_some();
    let opus = include_str!("../../../../connectors/ask-claude/provider.toml");
    let sonnet = include_str!("../../../../connectors/ask-claude-sonnet/provider.toml");
    let local = include_str!("../../../../connectors/ask-local/provider.toml");
    for entry in wanted.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        match entry {
            "opus" | "sonnet" | "sonnet-then-opus" if !has_key => {
                eprintln!("{entry}: skipped, KYUBI_ASK_LIVE_TEST_KEY is unset");
            }
            "opus" => {
                let (p, scope) = live(opus, "claude-opus", None);
                rows.push(run("Claude Opus (file effort)", &[&p], scope).await);
            }
            "sonnet" => {
                let (p, scope) = live(sonnet, "claude-sonnet", None);
                rows.push(run("Claude Sonnet low", &[&p], scope).await);
            }
            "sonnet-then-opus" => {
                let (first, scope) = live(sonnet, "claude-sonnet", None);
                let (second, _) = live(opus, "claude-opus", None);
                rows.push(run("Sonnet low, then Opus once", &[&first, &second], scope).await);
            }
            "local" => {
                let (p, scope) = live(local, "local", std::env::var("KYUBI_ASK_LOCAL_URL").ok());
                rows.push(run("Local model (CPU)", &[&p], scope).await);
            }
            other => panic!("{other}: not a bench entry (opus, sonnet, sonnet-then-opus, local)"),
        }
    }
    println!("{HEADER}");
    for row in &mut rows {
        println!("{}", row.line());
    }
}

#[test]
fn the_scoring_refuses_a_wrong_kind_measure_unit_or_threshold() {
    let want = &sentences()[0];
    let right = answer_for(want)["rule"].clone();
    assert!(correct(&right, want));
    for (pointer, value) in [
        ("/scope/for_each/kind", json!("reactor")),
        ("/inputs/input_1/measure", json!("level")),
        ("/inputs/input_1/unit", json!("K")),
        ("/result/condition", json!("input_1 > 81")),
        ("/result/condition", json!("input_1 == 80")),
    ] {
        let mut wrong = right.clone();
        *wrong.pointer_mut(pointer).unwrap() = value;
        assert!(!correct(&wrong, want), "{pointer}");
    }
}

#[test]
fn the_set_has_twenty_or_more_sentences_with_answers_and_some_to_refuse() {
    let set = sentences();
    assert!(set.len() >= 20);
    assert!(set.iter().filter(|s| s.refuse).count() >= 3);
    for s in set.iter().filter(|s| !s.refuse) {
        assert!(
            s.kind.is_some() && s.measure.is_some() && s.op.is_some() && s.threshold.is_some(),
            "{}",
            s.text
        );
    }
}
