//! One entry of the mapping history: who stored which mapping file, when, and what it changed
//! (ADR 0009, decision 4). Sealed in the edge's mapping log like any other record, so the history
//! is append only and tamper evident.

use crate::encoding::{Decoder, Encoder};
use crate::error::DecodeError;
use crate::record::ActorId;
use crate::time::TimestampMs;

/// How the Yes rows this import added or changed were approved. Every row counts once, under the
/// first of these that applies: equipment summary, pattern rule, own answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ApprovedBy {
    /// The engineer answered Yes on the tag's own row.
    pub row: u32,
    /// The machine's Yes on the Equipment summary sheet approved it.
    pub equipment_summary: u32,
    /// A Yes pattern rule matches the tag.
    pub site_rule: u32,
}

/// Which exact bundle an import activated (review W06). Entries sealed before this existed have none.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Provenance {
    /// The import's own id, unique per import (a re-import of old content gets a new one).
    pub transaction: String,
    /// The activated bundle's name.
    pub bundle: String,
    /// Hex SHA-256 of mapping bytes for legacy imports, or the framed complete
    /// mapping/rules/collection revision for workspace bundles (ADR 0020).
    pub digest: String,
}

/// A mapping import that stored a new mapping.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MappingChange {
    /// Who imported it: the operating system user, or `--by`.
    pub by: ActorId,
    /// When it was stored (wall time).
    pub at: TimestampMs,
    /// The file as named on the command line (its last part only).
    pub file: String,
    /// Tags newly mapped.
    pub added: u32,
    /// Tags mapped before, with a different meaning now.
    pub changed: u32,
    /// Tags that are no longer mapped.
    pub removed: u32,
    /// How the added and changed tags were approved.
    pub approved: ApprovedBy,
    /// The activated bundle. `Some` is sealed as record type 7; `None` as the original type 5.
    pub provenance: Option<Provenance>,
}

impl MappingChange {
    pub(crate) fn encode(&self, enc: &mut Encoder) {
        enc.text(self.by.as_str())
            .i64(self.at.get())
            .text(&self.file)
            .u32(self.added)
            .u32(self.changed)
            .u32(self.removed)
            .u32(self.approved.row)
            .u32(self.approved.equipment_summary)
            .u32(self.approved.site_rule);
        if let Some(p) = &self.provenance {
            enc.text(&p.transaction).text(&p.bundle).text(&p.digest);
        }
    }

    /// Decodes the body; `with_provenance` is true for record type 7.
    pub(crate) fn decode(
        dec: &mut Decoder<'_>,
        with_provenance: bool,
    ) -> Result<Self, DecodeError> {
        Ok(Self {
            by: ActorId::new(dec.text()?)?,
            at: TimestampMs::new(dec.i64()?),
            file: dec.text()?.to_owned(),
            added: dec.u32()?,
            changed: dec.u32()?,
            removed: dec.u32()?,
            approved: ApprovedBy {
                row: dec.u32()?,
                equipment_summary: dec.u32()?,
                site_rule: dec.u32()?,
            },
            provenance: if with_provenance {
                Some(Provenance {
                    transaction: dec.text()?.to_owned(),
                    bundle: dec.text()?.to_owned(),
                    digest: dec.text()?.to_owned(),
                })
            } else {
                None
            },
        })
    }
}

impl crate::RecordKind for MappingChange {
    const NAMES: &'static [&'static str] = &["MappingChange", "MappingChangeProvenance"];
    fn name(&self) -> &'static str {
        Self::NAMES[usize::from(self.provenance.is_some())]
    }
    fn encode_body(&self, enc: &mut Encoder) {
        self.encode(enc);
    }
    fn decode_body(name: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        Self::decode(dec, name == Self::NAMES[1])
    }
}
