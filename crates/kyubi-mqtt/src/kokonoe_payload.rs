//! Kokonoe's JSON payloads (ADR 0018, M6 step 3), for a topic of [`crate::kokonoe_topic`]. The
//! message itself has one home, `kyubi-payload`; this module gives it the MQTT output's point and
//! admitted layout.

use crate::kokonoe_topic::PointPath;
use kyubi_core::{Envelope, LogId};

use kyubi_payload::{KokonoeMessage, MappingVersion};

/// What a payload says about a record that the record itself does not hold.
#[derive(Debug, Clone, Copy)]
pub struct PayloadContext<'a> {
    /// The point the record is published to; `mapped` comes from it.
    pub point: &'a PointPath,
    /// The bundle that named the topic; `None` before any bundle exists.
    pub mapping_version: Option<MappingVersion>,
    /// The ontology kind of the equipment (ADR 0017), if known.
    pub kind: Option<&'a str>,
}

impl PayloadContext<'_> {
    fn identity(&self) -> kyubi_payload::Identity<'_> {
        kyubi_payload::Identity {
            mapped: self.point.is_mapped(),
            mapping_version: self.mapping_version,
            kind: self.kind,
        }
    }
}

impl crate::layout::Layout {
    /// How a message is spelled under this layout.
    pub fn spelling(&self) -> kyubi_payload::Spelling<'_> {
        kyubi_payload::Spelling {
            keys: &self.keys,
            quality: &self.quality,
            point_identity: self.point_identity_key(),
        }
    }
}

/// Encodes the sealed `envelope` of `log` as a message under the shipped layout. `None` for a
/// record that is not published (see [`kyubi_payload::encode`]).
pub fn encode(
    log: &LogId,
    envelope: &Envelope,
    ctx: &PayloadContext<'_>,
) -> Option<KokonoeMessage> {
    encode_with_layout(log, envelope, ctx, &crate::layout::Layout::default())
}

/// Encode with an admitted, caller-owned publication layout.
pub fn encode_with_layout(
    log: &LogId,
    envelope: &Envelope,
    ctx: &PayloadContext<'_>,
    layout: &crate::layout::Layout,
) -> Option<KokonoeMessage> {
    kyubi_payload::encode(log, envelope, &ctx.identity(), &layout.spelling())
}

/// The retained `kokonoe-meta/<edge>/_status` message (ADR 0018, Birth):
/// `{"schemaVersion":1,"status":"online"}` at birth, `"offline"` as the will.
pub fn status_json(online: bool) -> String {
    status_json_with_layout(online, &crate::layout::Layout::default())
}

/// Status under the same admitted layout as the data messages.
pub fn status_json_with_layout(online: bool, layout: &crate::layout::Layout) -> String {
    kyubi_payload::status_json(online, &layout.spelling())
}
