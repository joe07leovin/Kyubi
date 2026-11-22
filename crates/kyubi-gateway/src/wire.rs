use serde::Deserialize;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub id: String,
    pub target: String,
    /// The value in the point's own terms (its datatype decides what it may be); a device
    /// point needs it, a business point takes none.
    #[serde(default)]
    pub value: Option<f64>,
    /// A business point's fields (a JSON object its profile checks); a device point takes none.
    #[serde(default)]
    pub parameters: Option<serde_json::Map<String, serde_json::Value>>,
    pub issued_at_ms: i64,
    pub expires_at_ms: i64,
    pub policy_digest: String,
    pub reason: String,
    /// Replace the request already waiting for approval on this point (it is cancelled and
    /// this one needs a fresh approval); without it a second request is refused as busy.
    #[serde(default)]
    pub replace: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Approval {
    pub id: String,
    pub policy_digest: String,
}
