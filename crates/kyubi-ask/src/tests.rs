#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::http::{HttpDrafter, Profile, SliceScope};
use super::*;
use kyubi_core::credentials::{CredentialError, CredentialProvider, SecretValue};
use serde_json::json;
use std::num::NonZeroUsize;
use std::sync::Mutex;

/// A provider that answers from a list and records what it was asked.
struct Recorded {
    name: &'static str,
    replies: Mutex<Vec<Result<&'static str, Failure>>>,
    corrections: Mutex<Vec<Option<String>>>,
}

impl Recorded {
    fn new(name: &'static str, replies: Vec<Result<&'static str, Failure>>) -> Self {
        Self {
            name,
            replies: Mutex::new(replies),
            corrections: Mutex::new(Vec::new()),
        }
    }
    fn asked(&self) -> usize {
        self.corrections.lock().unwrap().len()
    }
}

#[async_trait::async_trait]
impl Drafter for Recorded {
    fn name(&self) -> &str {
        self.name
    }
    async fn draft(&self, request: &Request<'_>, partial: Partial<'_>) -> Result<Drafted, Failure> {
        self.corrections
            .lock()
            .unwrap()
            .push(request.correction.map(str::to_owned));
        let reply = self.replies.lock().unwrap().remove(0)?;
        partial(reply);
        Ok(Drafted {
            text: reply.into(),
            usage: Usage {
                input_tokens: 10,
                cache_read_tokens: 90,
                ..Usage::default()
            },
        })
    }
}

const LIMITS: Limits = Limits {
    request_bytes: 64 * 1024,
    response_bytes: 4096,
    timeout_seconds: 5,
    retries: 1,
};

fn site() -> Value {
    json!({"kinds": ["pump"], "readings": [{"kind": "pump", "measure": "temperature"}]})
}

fn request<'a>(site: &'a Value, schema: &'a Value, sentence: &'a str) -> Request<'a> {
    Request {
        instructions: "Draft a rule.",
        frozen_schema: "{\"type\":\"object\"}",
        site,
        schema,
        output_schema: Some(schema),
        local_output_schema: None,
        sentence,
        examples: &[],
        correction: None,
    }
}

/// The checker of these tests: the answer must be the word "good".
fn check(text: &str) -> Result<&'static str, std::borrow::Cow<'static, str>> {
    if text == "good" {
        Ok("checked")
    } else {
        Err("Say good.".into())
    }
}

fn nothing(_: &str) {}

#[tokio::test]
async fn a_corrected_answer_from_the_first_provider_is_taken() {
    let first = Recorded::new("sonnet", vec![Ok("bad"), Ok("good")]);
    let (site, schema) = (site(), json!({}));
    let asked = ask(
        &[&first],
        &request(&site, &schema, "pump hot"),
        &LIMITS,
        check,
        &nothing,
    )
    .await
    .unwrap();
    assert_eq!(asked.value, "checked");
    assert_eq!(asked.provider, "sonnet");
    assert_eq!(asked.calls.len(), 2);
    // The checker's reason was said back once.
    assert_eq!(
        *first.corrections.lock().unwrap(),
        vec![None, Some("Say good.".to_owned())]
    );
}

#[tokio::test]
async fn when_the_check_still_fails_the_next_provider_gets_it_once() {
    let first = Recorded::new("sonnet", vec![Ok("bad"), Ok("worse")]);
    let second = Recorded::new("opus", vec![Ok("good")]);
    let (site, schema) = (site(), json!({}));
    let asked = ask(
        &[&first, &second],
        &request(&site, &schema, "pump hot"),
        &LIMITS,
        check,
        &nothing,
    )
    .await
    .unwrap();
    assert_eq!(asked.provider, "opus");
    assert_eq!((first.asked(), second.asked()), (2, 1));
    // The next provider starts from the plain request, not the first one's correction.
    assert_eq!(*second.corrections.lock().unwrap(), vec![None]);
    let names: Vec<&str> = asked.calls.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["sonnet", "sonnet", "opus"]);
}

#[tokio::test]
async fn a_declined_cut_off_or_unreachable_provider_hands_over_at_once() {
    for failure in [Failure::Refused, Failure::CutOff, Failure::Unavailable] {
        let first = Recorded::new("sonnet", vec![Err(failure)]);
        let second = Recorded::new("opus", vec![Ok("good")]);
        let (site, schema) = (site(), json!({}));
        let asked = ask(
            &[&first, &second],
            &request(&site, &schema, "pump hot"),
            &LIMITS,
            check,
            &nothing,
        )
        .await
        .unwrap();
        assert_eq!(asked.provider, "opus", "{failure:?}");
        assert_eq!(first.asked(), 1, "{failure:?} was retried");
    }
}

#[tokio::test]
async fn no_checked_answer_from_any_provider_is_a_plain_failure() {
    let first = Recorded::new("sonnet", vec![Ok("bad"), Err(Failure::Invalid)]);
    let second = Recorded::new("opus", vec![Err(Failure::Unavailable)]);
    let (site, schema) = (site(), json!({}));
    let error = ask(
        &[&first, &second],
        &request(&site, &schema, "pump hot"),
        &LIMITS,
        check,
        &nothing,
    )
    .await
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Could not draft a checked answer. The drafting provider is unavailable"
    );
    assert!(matches!(
        ask(&[], &request(&site, &schema, "x"), &LIMITS, check, &nothing).await,
        Err(AskError::NoProvider)
    ));
}

#[tokio::test]
async fn an_oversized_request_or_answer_is_refused() {
    let first = Recorded::new("sonnet", vec![Ok("good")]);
    let (site, schema) = (site(), json!({}));
    let long = "pump ".repeat(20_000);
    let tight = Limits {
        request_bytes: 1024,
        ..LIMITS
    };
    assert_eq!(
        ask(
            &[&first],
            &request(&site, &schema, &long),
            &tight,
            check,
            &nothing
        )
        .await
        .unwrap_err(),
        AskError::TooLarge
    );
    assert_eq!(first.asked(), 0, "an oversized request was sent");
    let big: &'static str = Box::leak("x".repeat(5000).into_boxed_str());
    let wordy = Recorded::new("sonnet", vec![Ok(big), Ok("good")]);
    let asked = ask(
        &[&wordy],
        &request(&site, &schema, "pump"),
        &LIMITS,
        check,
        &nothing,
    )
    .await
    .unwrap();
    assert_eq!(
        wordy.corrections.lock().unwrap()[1].as_deref(),
        Some("Return one bounded JSON answer.")
    );
    assert_eq!(asked.value, "checked");
}

#[tokio::test]
async fn a_hanging_provider_is_bounded_and_handed_over() {
    struct Hanging;
    #[async_trait::async_trait]
    impl Drafter for Hanging {
        fn name(&self) -> &str {
            "hanging"
        }
        async fn draft(&self, _: &Request<'_>, _: Partial<'_>) -> Result<Drafted, Failure> {
            std::future::pending().await
        }
    }
    let second = Recorded::new("opus", vec![Ok("good")]);
    let (site, schema) = (site(), json!({}));
    let quick = Limits {
        timeout_seconds: 1,
        ..LIMITS
    };
    let started = std::time::Instant::now();
    let asked = ask(
        &[&Hanging, &second],
        &request(&site, &schema, "pump"),
        &quick,
        check,
        &nothing,
    )
    .await
    .unwrap();
    assert_eq!(asked.provider, "opus");
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
}

struct Key;
impl CredentialProvider for Key {
    fn resolve(&self, _: &str, limit: NonZeroUsize) -> Result<SecretValue, CredentialError> {
        SecretValue::new("fixture-key-not-real".into(), limit)
    }
}

fn messages(text: &str) -> Profile {
    toml::from_str(text).unwrap()
}

const MESSAGES: &str = r#"
protocol = "messages"
url = "https://api.anthropic.com/v1/messages"
api_version = "2026-10-21"
model = "claude-sonnet-5-5"
effort = "low"
cache_ttl = "1h"
stream = true
credential = "env:ANTHROPIC_API_KEY"
credential_bytes = 4096
max_tokens = 4000
"#;

#[test]
fn the_request_is_laid_out_for_caching_with_every_knob_from_the_file() {
    let drafter = HttpDrafter::new("sonnet", messages(MESSAGES), &Key, 1 << 20, 1 << 16).unwrap();
    let (schema, site_a, site_b) = (
        json!({"site": "schema"}),
        site(),
        json!({"kinds": ["valve"]}),
    );
    let body = |site: &Value, sentence: &str| {
        drafter.messages_body_for_test(&request(site, &schema, sentence))
    };
    let first = body(&site_a, "pump too hot");
    let second = body(&site_a, "pump too cold for five minutes");
    let other_site = body(&site_b, "pump too hot");
    assert_eq!(first["output_config"]["effort"], "low");
    assert_eq!(first["stream"], true);
    assert_eq!(first["model"], "claude-sonnet-5-5");
    assert_eq!(
        first["system"][0]["cache_control"],
        json!({"type": "ephemeral", "ttl": "1h"})
    );
    assert_eq!(
        first["system"][1]["cache_control"],
        json!({"type": "ephemeral", "ttl": "1h"})
    );
    // The fixed block is the same for every site and sentence; the site block the same for
    // every sentence of one site and different for another site; only the sentence changes.
    assert_eq!(first["system"][0], second["system"][0]);
    assert_eq!(first["system"][0], other_site["system"][0]);
    assert_eq!(first["system"][1], second["system"][1]);
    assert_ne!(first["system"][1], other_site["system"][1]);
    assert_ne!(first["messages"], second["messages"]);
    assert!(!first.to_string().contains("fixture-key-not-real"));
    // Nothing the file does not set is sent.
    let plain = MESSAGES
        .replace("effort = \"low\"\n", "")
        .replace("cache_ttl = \"1h\"\n", "");
    let drafter = HttpDrafter::new("sonnet", messages(&plain), &Key, 1 << 20, 1 << 16).unwrap();
    let body = drafter.messages_body_for_test(&request(&site_a, &schema, "pump"));
    assert!(body.get("output_config").is_none(), "{body}");
    assert!(body["system"][0].get("cache_control").is_none());
    assert!(body.get("thinking").is_none() && body.get("fallbacks").is_none());
}

#[test]
fn the_slice_scope_is_the_files_choice() {
    assert_eq!(messages(MESSAGES).slice(), SliceScope::Site);
    let local: Profile = toml::from_str(
        "protocol = \"chat\"\nurl = \"http://127.0.0.1:8080/v1/chat/completions\"\nmodel = \"local\"\nconstrained = true\nmax_tokens = 2000\nslice = \"sentence\"\n",
    )
    .unwrap();
    assert_eq!(local.slice(), SliceScope::Sentence);
    assert!(toml::from_str::<Profile>("protocol = \"messages\"\nwhatever = 1\n").is_err());
}

#[test]
fn an_unsafe_address_is_refused_before_the_key_is_read() {
    struct MustNotResolve;
    impl CredentialProvider for MustNotResolve {
        fn resolve(&self, _: &str, _: NonZeroUsize) -> Result<SecretValue, CredentialError> {
            panic!("the key was read");
        }
    }
    for url in [
        "http://api.anthropic.com/v1/messages",
        "https://user:pass@api.anthropic.com/v1/messages",
        "not a url",
    ] {
        let profile = messages(&MESSAGES.replace("https://api.anthropic.com/v1/messages", url));
        assert!(
            HttpDrafter::new("x", profile, &MustNotResolve, 1024, 1024).is_err(),
            "{url}"
        );
    }
    for url in [
        "http://example.com:8080/v1/chat/completions",
        "http://10.0.0.5/v1/chat",
    ] {
        let profile: Profile = toml::from_str(&format!(
            "protocol = \"chat\"\nurl = \"{url}\"\nmodel = \"m\"\nconstrained = true\nmax_tokens = 10\n"
        ))
        .unwrap();
        assert!(
            HttpDrafter::new("x", profile, &MustNotResolve, 1024, 1024).is_err(),
            "{url}"
        );
    }
}

#[test]
fn streamed_messages_events_give_the_text_the_usage_and_the_stop() {
    let events = [
        json!({"type":"message_start","message":{"usage":{"input_tokens":40,"cache_read_input_tokens":3000,"cache_creation_input_tokens":0}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}),
        json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"{\"rule\":"}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"1}"}}),
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":120}}),
    ];
    let mut stream = super::http::TestStream::default();
    for event in &events {
        super::http::messages_event_for_test(event, &mut stream).unwrap();
    }
    assert_eq!(stream.text(), "{\"rule\":1}");
    let usage = stream.usage();
    assert_eq!(
        (
            usage.input_tokens,
            usage.cache_read_tokens,
            usage.output_tokens
        ),
        (40, 3000, 120)
    );
    assert!(usage.cache_read_share() > 0.98);
    assert_eq!(stream.stop(), Some("end_turn"));
    // A server-side fallback that takes over drops what came before it.
    let mut stream = super::http::TestStream::default();
    for event in [
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"half"}}),
        json!({"type":"content_block_start","index":1,"content_block":{"type":"fallback"}}),
        json!({"type":"content_block_start","index":2,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":2,"delta":{"type":"text_delta","text":"whole"}}),
    ] {
        super::http::messages_event_for_test(&event, &mut stream).unwrap();
    }
    assert_eq!(stream.text(), "whole");
    assert!(super::http::messages_event_for_test(&json!({"type":"error"}), &mut stream).is_err());
}

/// A local chat server on a loopback port, answering one request with `reply`.
async fn chat_server(reply: String) -> (String, tokio::task::JoinHandle<String>) {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/v1/chat/completions",
        listener.local_addr().unwrap()
    );
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut seen = Vec::new();
        let mut buffer = [0_u8; 8192];
        loop {
            let read = socket.read(&mut buffer).await.unwrap();
            seen.extend_from_slice(&buffer[..read]);
            let text = String::from_utf8_lossy(&seen).to_string();
            if let Some((head, body)) = text.split_once("\r\n\r\n") {
                let length: usize = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse().unwrap())
                    })
                    .unwrap_or(0);
                if body.len() >= length {
                    break;
                }
            }
        }
        let answer = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
            reply.len()
        );
        socket.write_all(answer.as_bytes()).await.unwrap();
        String::from_utf8_lossy(&seen).to_string()
    });
    (url, server)
}

fn chat(url: &str, stream: bool) -> Profile {
    toml::from_str(&format!(
        "protocol = \"chat\"\nurl = \"{url}\"\nmodel = \"local\"\nconstrained = true\nmax_tokens = 2000\ncache_prompt = true\nstream = {stream}\n"
    ))
    .unwrap()
}

#[test]
fn local_cold_timeout_applies_once_across_provider_instances() {
    let url = "http://127.0.0.1:18372/v1/chat/completions";
    let make = || {
        let mut profile = chat(url, true);
        if let Profile::Chat {
            cold_timeout_seconds,
            ..
        } = &mut profile
        {
            *cold_timeout_seconds = std::num::NonZeroU64::new(300);
        }
        HttpDrafter::new("local", profile, &Key, 1 << 20, 1 << 16).unwrap()
    };
    assert_eq!(make().next_timeout_seconds(120), 300);
    assert_eq!(make().next_timeout_seconds(120), 120);
}

#[tokio::test]
async fn a_local_chat_server_streams_a_grammar_forced_answer() {
    let events = [
        json!({"choices":[{"delta":{"content":"{\"rule\""},"finish_reason":null}]}),
        json!({"choices":[{"delta":{"content":":1}"},"finish_reason":null}]}),
        json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":900,"completion_tokens":30,"prompt_tokens_details":{"cached_tokens":800}}}),
    ];
    let reply: String = events
        .iter()
        .map(|e| format!("data: {e}\n\n"))
        .collect::<String>()
        + "data: [DONE]\n\n";
    let (url, server) = chat_server(reply).await;
    let drafter = HttpDrafter::new("local", chat(&url, true), &Key, 1 << 20, 1 << 16).unwrap();
    let (site, schema) = (site(), json!({"type": "object"}));
    let seen = Mutex::new(Vec::new());
    let record = |text: &str| seen.lock().unwrap().push(text.to_owned());
    let drafted = drafter
        .draft(&request(&site, &schema, "pump hot"), &record)
        .await
        .unwrap();
    assert_eq!(drafted.text, "{\"rule\":1}");
    assert_eq!(*seen.lock().unwrap(), ["{\"rule\"", "{\"rule\":1}"]);
    assert_eq!(
        (drafted.usage.input_tokens, drafted.usage.cache_read_tokens),
        (100, 800)
    );
    assert!(drafted.usage.first_text_ms.is_some());
    // The caller's schema went to the server's grammar, and the prompt cache was asked for.
    let sent = server.await.unwrap();
    let body: Value = serde_json::from_str(sent.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(body["response_format"]["json_schema"]["schema"], schema);
    assert_eq!(body["cache_prompt"], true);
    assert_eq!(body["stream"], true);
}

#[tokio::test]
async fn a_local_chat_server_answer_that_is_cut_or_refused_is_not_an_answer() {
    for (finish, expected) in [
        ("length", Failure::CutOff),
        ("content_filter", Failure::Refused),
    ] {
        let reply =
            json!({"choices":[{"message":{"content":"{}"},"finish_reason":finish}]}).to_string();
        let (url, _server) = chat_server(reply).await;
        let drafter = HttpDrafter::new("local", chat(&url, false), &Key, 1 << 20, 1 << 16).unwrap();
        let (site, schema) = (site(), json!({}));
        assert_eq!(
            drafter
                .draft(&request(&site, &schema, "pump"), &nothing)
                .await
                .unwrap_err(),
            expected
        );
    }
}

#[test]
fn an_echoed_key_is_found_even_inside_escapes() {
    use super::http::contains_key;
    let key = "fixture-token-only";
    assert!(contains_key(
        r#"{"assumptions":["fixture-token-only"]}"#,
        key
    ));
    assert!(contains_key(
        r#"{"assumptions":["fixture-token-only"]}"#,
        key
    ));
    assert!(!contains_key(r#"{"assumptions":["ordinary text"]}"#, key));
}

#[test]
fn examples_are_the_most_alike_approved_drafts_of_the_site() {
    use super::examples::{Example, pick};
    let examples = [
        Example {
            words: "pump temperature too high".into(),
            draft: json!("hot"),
        },
        Example {
            words: "valve stuck open".into(),
            draft: json!("stuck"),
        },
        Example {
            words: "pump pressure too low".into(),
            draft: json!("low"),
        },
    ];
    assert_eq!(
        pick("Pump temperature above 80", &examples, 2),
        [json!("hot"), json!("low")]
    );
    assert_eq!(pick("conveyor belt", &examples, 3), Vec::<Value>::new());
    assert_eq!(pick("valve", &examples, 0), Vec::<Value>::new());
}

#[test]
fn the_constrained_copy_drops_limits_but_keeps_the_shape() {
    let mut schema = json!({
        "type": "object", "maxProperties": 3, "required": ["a"],
        "properties": {"a": {"type": "string", "pattern": "^x", "maxLength": 5}},
        "oneOf": [{"properties": {"b": {"type": "number", "minimum": 0}}}]
    });
    super::schema::for_constrained_decoding(&mut schema);
    let text = schema.to_string();
    for word in ["maxProperties", "pattern", "maxLength", "minimum", "oneOf"] {
        assert!(!text.contains(word), "{word} in {text}");
    }
    assert_eq!(schema["anyOf"][0]["required"], json!(["a"]));
    assert_eq!(schema["anyOf"][0]["properties"]["a"]["type"], "string");
}

#[test]
fn a_cannot_answer_is_a_bounded_one_line_refusal() {
    assert_eq!(
        crate::cannot(r#"{"cannot":"Rules\nonly   flag."}"#).as_deref(),
        Some("Rules only flag.")
    );
    assert_eq!(
        crate::cannot(r#"{"rule":{},"cannot":""}"#).as_deref(),
        Some("no reason given")
    );
    let long = format!(r#"{{"cannot":"{}"}}"#, "x".repeat(5000));
    assert_eq!(crate::cannot(&long).map(|r| r.len()), Some(240));
    for not_a_refusal in [
        r#"{"rule":{}}"#,
        r#"{"cannot":7}"#,
        "cannot",
        r#"["cannot"]"#,
    ] {
        assert_eq!(crate::cannot(not_a_refusal), None, "{not_a_refusal}");
    }
}
