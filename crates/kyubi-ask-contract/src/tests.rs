#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use serde_json::json;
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
    cannot_chars: 240,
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
