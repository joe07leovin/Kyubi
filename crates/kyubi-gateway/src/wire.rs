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
