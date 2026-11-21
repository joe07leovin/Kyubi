//! Providers are data (providers.toml, replaceable by the package's own data): how one
//! message is carried. A body template is JSON whose string values may hold placeholders;
//! values are substituted inside parsed strings, so a notification text can never change the
//! JSON's shape.
use serde::Deserialize;
use serde_json::Value;

/// How a provider carries a message.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Transport {
    /// One HTTP POST of a JSON body.
    HttpJson,
    /// One e-mail.
    Smtp,
}

/// One provider.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provider {
    /// Its id, as a connection names it.
    pub id: String,
    /// How it carries a message.
    pub transport: Transport,
    /// JSON body template (http-json).
    #[serde(default)]
    pub body: Option<String>,
    /// Subject template (smtp).
    #[serde(default)]
    pub subject: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    providers: Vec<Provider>,
}

/// The values a template may use.
#[derive(Debug, Clone, Default)]
pub struct Fields {
    /// The notification text.
    pub text: String,
    /// The rule that asked (its principal).
    pub rule: String,
    /// The site.
    pub site: String,
    /// The notify target.
    pub target: String,
    /// The action id, hex.
    pub action_id: String,
}

impl Fields {
    /// Replace the placeholders in one string.
    pub fn fill(&self, template: &str) -> String {
        template
            .replace("{text}", &self.text)
            .replace("{rule}", &self.rule)
            .replace("{site}", &self.site)
            .replace("{target}", &self.target)
            .replace("{action_id}", &self.action_id)
    }
}

/// The shipped providers, or the package data's own.
///
/// # Errors
/// The data is not a providers file, or a provider lacks what its transport needs.
pub fn load() -> Result<Vec<Provider>, String> {
    let file: File = kyubi_process::data::toml(
        "providers.toml",
        include_str!("../../../connectors/native-notify/providers.toml"),
    )?;
    for p in &file.providers {
        let ok = match p.transport {
            Transport::HttpJson => p
                .body
                .as_deref()
                .is_some_and(|b| serde_json::from_str::<Value>(b).is_ok_and(|v| v.is_object())),
            Transport::Smtp => p.subject.is_some(),
        };
        if p.id.is_empty() || !ok {
            return Err(format!(
                "provider {} is not complete for its transport",
                p.id
            ));
        }
    }
    Ok(file.providers)
}

/// Fill a JSON body template: placeholders only inside string values.
///
/// # Errors
/// The template is not a JSON object.
pub fn body(template: &str, fields: &Fields) -> Result<Value, String> {
    fn walk(value: &mut Value, fields: &Fields) {
        match value {
            Value::String(s) => *s = fields.fill(s),
            Value::Array(items) => items.iter_mut().for_each(|v| walk(v, fields)),
            Value::Object(map) => map.values_mut().for_each(|v| walk(v, fields)),
            _ => {}
        }
    }
    let mut value: Value =
        serde_json::from_str(template).map_err(|_| "the body template is not JSON".to_owned())?;
    walk(&mut value, fields);
    Ok(value)
}
