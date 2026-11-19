use super::draft::{Drafter, Failure, Request};
use kyubi_core::credentials::{CredentialProvider, SecretValue};
use kyubi_rules_lang::document::Kind;
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::{Value, json};
use std::num::NonZeroUsize;

#[derive(Deserialize)]
#[serde(tag = "protocol", rename_all = "snake_case", deny_unknown_fields)]
pub enum Profile {
    Messages {
        url: String,
        api_version: String,
        #[serde(default)]
        beta: Vec<String>,
        model: String,
        credential: String,
        credential_bytes: NonZeroUsize,
        max_tokens: u32,
    },
    Chat {
        url: String,
        model: String,
        constrained: bool,
        max_tokens: u32,
    },
}

pub struct HttpDrafter {
    client: Client,
    profile: Profile,
    key: Option<SecretValue>,
    request_bytes: usize,
    response_bytes: usize,
}

impl HttpDrafter {
    pub fn new(
        profile: Profile,
        credentials: &dyn CredentialProvider,
        request_bytes: usize,
        response_bytes: usize,
    ) -> Result<Self, Failure> {
        let key = match &profile {
            Profile::Messages {
                credential,
                credential_bytes,
                ..
            } => Some(
                credentials
                    .resolve(credential, *credential_bytes)
                    .map_err(|_| Failure::Unavailable)?,
            ),
            Profile::Chat { url, .. } => {
                let url = Url::parse(url).map_err(|_| Failure::Unavailable)?;
                let loopback = match url.host() {
                    Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
                    Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
                    Some(url::Host::Domain("localhost")) => true,
                    _ => false,
                };
                if !loopback
                    || !matches!(url.scheme(), "http" | "https")
                    || !url.username().is_empty()
                    || url.password().is_some()
                {
                    return Err(Failure::Unavailable);
                }
                None
            }
        };
        let client = Client::builder()
            .resolve("localhost", std::net::SocketAddr::from(([127, 0, 0, 1], 0)))
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| Failure::Unavailable)?;
        Ok(Self {
            client,
            profile,
            key,
            request_bytes,
            response_bytes,
        })
    }
}

#[async_trait::async_trait]
impl Drafter for HttpDrafter {
    async fn draft(&self, request: &Request<'_>) -> Result<String, Failure> {
        let data = json!({
            "sentence": request.sentence,
            "site_context": request.context,
            "correction": request.correction
        });
        let static_text = format!(
            "{}\nFrozen rule schema: {}",
            request.instructions,
            Kind::Rule.schema()
        );
        let output_schema = constrained_schema(request);
        let (builder, body, messages_api) = match &self.profile {
            Profile::Messages {
                url,
                api_version,
                beta,
                model,
                max_tokens,
                ..
            } => {
                let key = self.key.as_ref().ok_or(Failure::Unavailable)?;
                let mut header = reqwest::header::HeaderValue::from_str(key.expose())
                    .map_err(|_| Failure::Unavailable)?;
                header.set_sensitive(true);
                // Address, API version and beta flags come from the provider file; nothing about
                // a provider is fixed in Kyubi's code (owner 2026-11-18).
                let mut builder = self
                    .client
                    .post(url.as_str())
                    .header("x-api-key", header)
                    .header("anthropic-version", api_version.as_str());
                if !beta.is_empty() {
                    builder = builder.header("anthropic-beta", beta.join(","));
                }
                let body = json!({
                    "model":model,"max_tokens":max_tokens,"fallbacks":"default",
                    "system":[{"type":"text","text":static_text,"cache_control":{"type":"ephemeral"}}],
                    "messages":[{"role":"user","content":data.to_string()}],
                    "output_config":{"effort":"high","format":{"type":"json_schema","schema":output_schema}}
                });
                (builder, body, true)
            }
            Profile::Chat {
                url,
                model,
                constrained,
                max_tokens,
            } => {
                let mut body = json!({
                    "model":model,"max_tokens":max_tokens,
                    "messages":[{"role":"system","content":static_text},{"role":"user","content":data.to_string()}]
                });
                if *constrained {
                    body["response_format"] = json!({"type":"json_schema","json_schema":{
                        "name":"kyubi_draft","strict":true,"schema":output_schema
                    }});
                }
                (self.client.post(url), body, false)
            }
        };
        let body = serde_json::to_vec(&body).map_err(|_| Failure::Invalid)?;
        if body.len() > self.request_bytes {
            return Err(Failure::Invalid);
        }
        tracing::info!(bytes = body.len(), "Sending rule draft request");
        let mut response = builder
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .map_err(|_| Failure::Unavailable)?
            .error_for_status()
            .map_err(|_| Failure::Unavailable)?;
        let mut buffer = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Failure::Unavailable)? {
            if chunk.len() > self.response_bytes.saturating_sub(buffer.len()) {
                return Err(Failure::CutOff);
            }
            buffer.extend_from_slice(&chunk);
        }
        let response: Value = serde_json::from_slice(&buffer).map_err(|_| Failure::Invalid)?;
        let answer = if messages_api {
            match response["stop_reason"].as_str() {
                Some("refusal") => return Err(Failure::Refused),
                Some("max_tokens") => return Err(Failure::CutOff),
                Some("end_turn") => {}
                _ => return Err(Failure::Invalid),
            }
            response["content"].as_array().and_then(|blocks| {
                let mut text = blocks.iter().filter(|block| block["type"] == "text");
                let only = text.next()?;
                if text.next().is_some() {
                    return None;
                }
                only["text"].as_str()
            })
        } else {
            let choice = &response["choices"][0];
            if choice["message"]["refusal"].is_string()
                || choice["finish_reason"] == "content_filter"
            {
                return Err(Failure::Refused);
            }
            match choice["finish_reason"].as_str() {
                Some("length") => return Err(Failure::CutOff),
                Some("stop") => {}
                _ => return Err(Failure::Invalid),
            }
            choice["message"]["content"].as_str()
        }
        .ok_or(Failure::Invalid)?;
        if self
            .key
            .as_ref()
            .is_some_and(|key| contains_key(answer, key.expose()))
        {
            return Err(Failure::Invalid);
        }
        Ok(answer.to_owned())
    }
}

/// Strict-output APIs need closed objects. Allocate bounded aliases before passing
/// the frozen fields to the API. Kyubi still checks against the original contract.
fn constrained_schema(request: &Request<'_>) -> Value {
    let mut schema = request.schema.clone();
    let slots = request.context.readings.len();
    let mut definitions = serde_json::Map::new();
    let rule = &mut schema["properties"]["rule"]["properties"];
    for (field, prefix) in [("inputs", "input"), ("let", "let"), ("windows", "window")] {
        close_named_object(&mut rule[field], field, prefix, slots, &mut definitions);
    }
    if let Some(triggers) = rule["when"]["items"]["properties"].as_object_mut() {
        for field in [
            "at",
            "deadband",
            "hysteresis",
            "on_fall",
            "on_rise",
            "sequence",
        ] {
            triggers.remove(field);
        }
    }
    if let Some(actions) = rule["actions"]["items"]["properties"].as_object_mut() {
        actions.remove("escalate");
    }
    if request.context.actions.is_empty()
        && let Some(fields) = rule.as_object_mut()
    {
        fields.remove("actions");
    }
    let sample = json!({"type":["number","string","boolean","null"]});
    let tests = &mut schema["properties"]["tests"]["items"]["properties"];
    tests["inputs"]["additionalProperties"] = json!({"type":"array","items":sample});
    close_named_object(
        &mut tests["inputs"],
        "samples",
        "input",
        slots,
        &mut definitions,
    );
    tests["expected"] = sample;
    schema["$defs"] = Value::Object(definitions);
    schema
}

fn close_named_object(
    schema: &mut Value,
    definition: &str,
    prefix: &str,
    slots: usize,
    definitions: &mut serde_json::Map<String, Value>,
) {
    definitions.insert(definition.into(), schema["additionalProperties"].take());
    let entry = json!({"$ref":format!("#/$defs/{definition}")});
    schema["properties"] = Value::Object(
        (1..=slots)
            .map(|index| (format!("{prefix}_{index}"), entry.clone()))
            .collect(),
    );
    schema["additionalProperties"] = Value::Bool(false);
}

fn contains_key(answer: &str, key: &str) -> bool {
    fn in_value(value: &Value, key: &str) -> bool {
        match value {
            Value::String(text) => text.contains(key),
            Value::Array(items) => items.iter().any(|value| in_value(value, key)),
            Value::Object(fields) => fields
                .iter()
                .any(|(name, value)| name.contains(key) || in_value(value, key)),
            _ => false,
        }
    }
    answer.contains(key) || serde_json::from_str(answer).is_ok_and(|value| in_value(&value, key))
}

pub struct PackageDrafter {
    pub spec: kyubi_process::ProcessSpec,
    pub admission: kyubi_process::Admission,
    pub request_bytes: usize,
    pub response_bytes: usize,
}

#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum PackageReply {
    Draft { answer: String },
    Refused,
    CutOff,
    Unavailable,
}

#[async_trait::async_trait]
impl Drafter for PackageDrafter {
    async fn draft(&self, request: &Request<'_>) -> Result<String, Failure> {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let request = kyubi_process::encode_bounded(request, self.request_bytes)
            .map_err(|_| Failure::Invalid)?;
        tracing::info!(bytes = request.len(), "Sending rule draft request");
        let permit = self.admission.acquire().map_err(|_| Failure::Unavailable)?;
        let mut managed = kyubi_process::ManagedChild::spawn(&self.spec, permit)
            .map_err(|_| Failure::Unavailable)?;
        let child = managed.get().map_err(|_| Failure::Unavailable)?;
        let mut stdin = child.stdin.take().ok_or(Failure::Unavailable)?;
        let stdout = child.stdout.take().ok_or(Failure::Unavailable)?;
        let output = async {
            let mut bytes = Vec::new();
            stdout
                .take((self.response_bytes as u64).saturating_add(1))
                .read_to_end(&mut bytes)
                .await
                .map_err(|_| Failure::Unavailable)?;
            if bytes.len() > self.response_bytes {
                return Err(Failure::CutOff);
            }
            Ok(bytes)
        };
        let input = async move {
            stdin
                .write_all(&request)
                .await
                .map_err(|_| Failure::Unavailable)?;
            stdin.shutdown().await.map_err(|_| Failure::Unavailable)
        };
        let (_, bytes) = tokio::try_join!(input, output)?;
        if !child
            .wait()
            .await
            .map_err(|_| Failure::Unavailable)?
            .success()
        {
            return Err(Failure::Unavailable);
        }
        match serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)? {
            PackageReply::Draft { answer } => Ok(answer),
            PackageReply::Refused => Err(Failure::Refused),
            PackageReply::CutOff => Err(Failure::CutOff),
            PackageReply::Unavailable => Err(Failure::Unavailable),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::contains_key;

    #[test]
    fn echoed_credential_is_refused_even_inside_escaped_json() {
        let fixture = "fixture-token-only";
        assert!(contains_key(
            r#"{"assumptions":["fixture-token-only"]}"#,
            fixture
        ));
        assert!(contains_key(
            r#"{"assumptions":["\u0066ixture-token-only"]}"#,
            fixture
        ));
        assert!(!contains_key(
            r#"{"assumptions":["ordinary text"]}"#,
            fixture
        ));
    }
}
