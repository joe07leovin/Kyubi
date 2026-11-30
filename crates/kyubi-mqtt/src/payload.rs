//! The MQTT output's session messages: the retained `_status` birth and will (ADR 0018). Record
//! messages are never built here: their bodies are the CLR writer's (hole 60).

impl crate::layout::Layout {
    /// How a session message is spelled under this layout.
    pub fn spelling(&self) -> kyubi_payload::Spelling<'_> {
        kyubi_payload::Spelling {
            keys: &self.keys,
            quality: &self.quality,
            point_identity: self.point_identity_key(),
        }
    }
}

/// The retained `kokonoe-meta/<edge>/_status` message (ADR 0018, Birth):
/// `{"schemaVersion":1,"status":"online"}` at birth, `"offline"` as the will.
pub fn status_json(online: bool) -> String {
    status_json_with_layout(online, &crate::layout::Layout::default())
}

/// Status under the same admitted layout as the topics.
pub fn status_json_with_layout(online: bool, layout: &crate::layout::Layout) -> String {
    kyubi_payload::status_json(online, &layout.spelling())
}
