//! Ask over the documents: the question retrieves passages through the index search (the same
//! search the Look offers), Ask answers from them only, and the answer is kept only when it
//! quotes one of those passages word for word. The answer always names its source page.
use crate::index::{Hit, Index};
use serde_json::{Value, json};

/// An answer with the passage it quotes.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// The answer.
    pub text: String,
    /// The words it quotes, as the page has them.
    pub quote: String,
    /// The document version quoted.
    pub version: String,
    /// The page quoted.
    pub page: u32,
}

const INSTRUCTIONS: &str = "Answer the question from the numbered passages only. Quote the exact words of the one passage the answer rests on and give its number. If no passage answers it, say so with an empty quote.";

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "answer": {"type": "string"},
            "passage": {"type": "integer"},
            "quote": {"type": "string"}
        },
        "required": ["answer", "passage", "quote"]
    })
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn check(answer: &str, hits: &[Hit]) -> Result<Option<Answer>, String> {
    let value: Value = serde_json::from_str(answer).map_err(|_| "answer is not JSON".to_owned())?;
    let text = value
        .get("answer")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let quote = squash(value.get("quote").and_then(Value::as_str).unwrap_or(""));
    if quote.is_empty() {
        return Ok(None);
    }
    let n = value
        .get("passage")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or("answer names no passage")?;
    let hit = n
        .checked_sub(1)
        .and_then(|i| hits.get(i))
        .ok_or("answer names a passage it was not given")?;
    if !squash(&hit.text).contains(&quote) {
        return Err("the quote is not in the passage".into());
    }
    Ok(Some(Answer {
        text: text.to_owned(),
        quote,
        version: hit.version.clone(),
        page: hit.page,
    }))
}

/// Answer `question` from the `top` passages the index finds; none when no passage answers.
///
/// # Errors
/// No provider gave a checked answer.
pub async fn answer(
    question: &str,
    index: &Index,
    top: usize,
    providers: &[&dyn kyubi_ask_contract::Drafter],
    limits: &kyubi_ask_contract::Limits,
) -> Result<Option<Answer>, kyubi_ask_contract::AskError> {
    let hits = index
        .search(question, top)
        .map_err(|error| kyubi_ask_contract::AskError::NotChecked(error.to_string()))?;
    if hits.is_empty() {
        return Ok(None);
    }
    let passages = hits
        .iter()
        .enumerate()
        .map(|(i, h)| format!("[{}] (page {}) {}", i + 1, h.page, h.text))
        .collect::<Vec<_>>()
        .join("\n\n");
    let site = json!({ "passages": passages });
    let schema = schema();
    let request = kyubi_ask_contract::Request {
        instructions: INSTRUCTIONS,
        frozen_schema: "{answer, passage: number, quote}",
        site: &site,
        schema: &schema,
        output_schema: Some(&schema),
        sentence: question,
        examples: &[],
        correction: None,
    };
    let asked = kyubi_ask_contract::ask(
        providers,
        &request,
        limits,
        |a| check(a, &hits).map_err(std::borrow::Cow::Owned),
        &|_| {},
    )
    .await?;
    Ok(asked.value)
}
