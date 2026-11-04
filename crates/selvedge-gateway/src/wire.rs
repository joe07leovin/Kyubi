use serde::Deserialize;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub id: String,
    pub target: String,
    pub value: i16,
    pub issued_at_ms: i64,
    pub expires_at_ms: i64,
    pub policy_digest: String,
    pub reason: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Approval {
    pub id: String,
    pub policy_digest: String,
}
