//! Contracts and the edge schemas they were signed on, as sealed records in the site's
//! definitions log (the master copy, like rules: docs/designs/rules-engine.md section 10). Files
//! beside the contracts are only a cache rebuilt from these records.
//!
//! - `EdgeSchemaFrozen` (kind 39): one edge schema exactly as a contract was signed on it, in its
//!   canonical form, named by its fingerprint.
//! - `OutputContractSigned` (kind 40): one signed contract version (canonical JSON), with who,
//!   when, and the digest of the version it replaced.
//!
//! A record stays readable by every later build: the limits of the mapping settings apply when
//! one is written, never when one is read (the log's frame bounds it), and a frozen schema is
//! checked against its fingerprint over the bytes stored, without parsing them. What a record
//! holds is parsed where it is used; one this build cannot read holds only its output.

use crate::{Contract, EdgeSchema};
use kyubi_core::{DecodeError, Decoder, Encoder};

/// The longest text one record carries: the mapping settings' bound on a schema or contract.
fn max_text_bytes() -> usize {
    crate::Settings::shipped().map_or(0, |s| s.max_bytes)
}

/// The longest name of who signed, in bytes: the mapping settings' bound.
fn max_by_bytes() -> usize {
    crate::Settings::shipped().map_or(0, |s| s.max_by_bytes)
}

fn refused(kind: &str, reason: String) -> DecodeError {
    DecodeError::InvalidValue(kyubi_core::ValueError::RefusedByOwner {
        kind: kind.into(),
        reason,
    })
}

fn check_by(by: &str) -> Result<(), String> {
    if by.is_empty() || by.len() > max_by_bytes() {
        return Err("who signed it is empty or too long".into());
    }
    Ok(())
}

/// One edge schema frozen as a contract was signed on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdgeSchemaFrozen {
    /// Its fingerprint ([`EdgeSchema::fingerprint`]).
    pub fingerprint: String,
    /// Its canonical JSON form.
    pub canonical: String,
    /// Who signed the contract that froze it.
    pub by: String,
    /// When, in milliseconds since 1970.
    pub at_ms: i64,
}

impl EdgeSchemaFrozen {
    /// The record for `schema`.
    #[must_use]
    pub fn of(schema: &EdgeSchema, by: &str, at_ms: i64) -> Self {
        Self {
            fingerprint: schema.fingerprint(),
            canonical: String::from_utf8(serde_json::to_vec(schema).unwrap_or_default())
                .unwrap_or_default(),
            by: by.into(),
            at_ms,
        }
    }

    /// The schema it holds (not yet checked against the central schema).
    ///
    /// # Errors
    /// The canonical text is not an edge schema this build reads.
    pub fn schema(&self) -> Result<EdgeSchema, String> {
        serde_json::from_str(&self.canonical).map_err(|e| e.to_string())
    }

    /// Whether the stored bytes are the ones its fingerprint names.
    #[must_use]
    pub fn intact(&self) -> bool {
        crate::edge::sha256_hex(self.canonical.as_bytes()) == self.fingerprint
    }
}

impl kyubi_core::RecordKind for EdgeSchemaFrozen {
    const NAMES: &'static [&'static str] = &["EdgeSchemaFrozen"];
    fn check(&self) -> Result<(), String> {
        check_by(&self.by)?;
        if self.canonical.len() > max_text_bytes() {
            return Err("the frozen schema is over the mapping settings' max_bytes".into());
        }
        let schema = self.schema()?;
        if !self.intact() || schema.fingerprint() != self.fingerprint {
            return Err(format!(
                "the frozen schema {} is not the one its fingerprint names",
                schema.cite()
            ));
        }
        Ok(())
    }
    fn encode_body(&self, enc: &mut Encoder) {
        enc.text(&self.fingerprint)
            .text(&self.canonical)
            .text(&self.by)
            .i64(self.at_ms);
    }
    fn decode_body(_: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        // Read as written, bounded by the log's frame only: a later build's limits never make
        // an earlier record unreadable. Its bytes are checked against its fingerprint.
        let value = Self {
            fingerprint: dec.text()?.to_owned(),
            canonical: dec.text()?.to_owned(),
            by: dec.text()?.to_owned(),
            at_ms: dec.i64()?,
        };
        if !value.intact() {
            return Err(refused(
                "EdgeSchemaFrozen",
                "its bytes are not the ones its fingerprint names".into(),
            ));
        }
        Ok(value)
    }
}

/// One signed version of one output's contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputContractSigned {
    /// The contract, canonical JSON.
    pub canonical: String,
    /// The digest of the version it replaced; none for the first.
    pub before: Option<String>,
    /// Who signed it.
    pub by: String,
    /// When, in milliseconds since 1970.
    pub at_ms: i64,
    /// Why this version is signed over versions that did not replay (the output was held):
    /// it follows the last version that did, and the output runs again from it.
    pub recovers: Option<String>,
}

impl OutputContractSigned {
    /// The record for `contract`.
    #[must_use]
    pub fn of(contract: &Contract, before: Option<String>, by: &str, at_ms: i64) -> Self {
        Self {
            canonical: String::from_utf8(serde_json::to_vec(contract).unwrap_or_default())
                .unwrap_or_default(),
            before,
            by: by.into(),
            at_ms,
            recovers: None,
        }
    }

    /// The contract it holds.
    ///
    /// # Errors
    /// The canonical text is not a contract.
    pub fn contract(&self) -> Result<Contract, String> {
        serde_json::from_str(&self.canonical).map_err(|e| e.to_string())
    }
}

impl kyubi_core::RecordKind for OutputContractSigned {
    const NAMES: &'static [&'static str] = &["OutputContractSigned"];
    fn check(&self) -> Result<(), String> {
        check_by(&self.by)?;
        if self.canonical.len() > max_text_bytes() {
            return Err("the contract is over the mapping settings' max_bytes".into());
        }
        let contract = self.contract()?;
        if contract.version == 0 || contract.output.is_empty() {
            return Err("a signed contract names its output and a version from 1".into());
        }
        crate::Cited::parse(&contract.base).map_err(|e| e.to_string())?;
        Ok(())
    }
    fn encode_body(&self, enc: &mut Encoder) {
        enc.text(&self.canonical);
        match &self.before {
            Some(before) => enc.option_tag(true).text(before),
            None => enc.option_tag(false),
        };
        enc.text(&self.by).i64(self.at_ms);
        match &self.recovers {
            Some(why) => enc.option_tag(true).text(why),
            None => enc.option_tag(false),
        };
    }
    fn decode_body(_: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        // Read as written (see the module note); what it holds is checked where it is used.
        let canonical = dec.text()?.to_owned();
        let before = if dec.option_tag()? {
            Some(dec.text()?.to_owned())
        } else {
            None
        };
        let by = dec.text()?.to_owned();
        let at_ms = dec.i64()?;
        let recovers = if dec.option_tag()? {
            Some(dec.text()?.to_owned())
        } else {
            None
        };
        Ok(Self {
            canonical,
            before,
            by,
            at_ms,
            recovers,
        })
    }
}

/// The owners of this crate's kinds, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![
        kyubi_core::kinds::owner::<EdgeSchemaFrozen>(),
        kyubi_core::kinds::owner::<OutputContractSigned>(),
    ]
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_frozen_schema_and_a_signed_contract_seal_and_read_back_and_a_forged_one_is_refused() {
        let central = crate::Central::shipped().unwrap();
        let settings = crate::Settings::shipped().unwrap();
        let schema = EdgeSchema::parse(
            include_str!("../../../context/edge/sql-context.toml"),
            &central,
            &settings,
        )
        .unwrap();
        let frozen = EdgeSchemaFrozen::of(&schema, "owner", 1);
        let record = kyubi_core::Record::of(&frozen).unwrap();
        let back = record.open::<EdgeSchemaFrozen>().unwrap().unwrap();
        assert_eq!(back, frozen);
        assert_eq!(back.schema().unwrap(), schema);
        // A schema whose content does not match its fingerprint is refused before sealing.
        let mut forged = frozen.clone();
        forged.canonical = forged.canonical.replace("\"version\":2", "\"version\":9");
        assert!(kyubi_core::Record::of(&forged).is_err());

        let mut contract = Contract::propose("db", &schema, &central, None);
        contract.version = 1;
        let signed = OutputContractSigned::of(&contract, None, "owner", 2);
        let back = kyubi_core::Record::of(&signed)
            .unwrap()
            .open::<OutputContractSigned>()
            .unwrap()
            .unwrap();
        assert_eq!(back.contract().unwrap(), contract);
        // Version 0 is never a signed contract.
        contract.version = 0;
        assert!(
            kyubi_core::Record::of(&OutputContractSigned::of(&contract, None, "o", 3)).is_err()
        );
    }
}
