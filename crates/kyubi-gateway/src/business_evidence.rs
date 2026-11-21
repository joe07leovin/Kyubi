//! Exact normal-source WAL resolution for business approval and confirmation.
use anyhow::{Result, anyhow, ensure};
use kyubi_business::business_action::{BusinessActionObservation, BusinessTarget};
use kyubi_core::{Hash32, LogKind, RecordRef, SeqId};
use kyubi_wal::WalReader;

/// One configured resource/profile binding over the existing verified reader.
/// No observation supplied by an action adapter or command caller is trusted.
/// This retains no payload cache and uses the WAL reader's existing seek path.
pub struct BusinessEvidenceReader {
    reader: WalReader,
    target: BusinessTarget,
    profile: Hash32,
}
impl BusinessEvidenceReader {
    /// Binds trusted deployment configuration to its normal-source raw reader.
    pub fn new(reader: WalReader, target: BusinessTarget, profile: Hash32) -> Result<Self> {
        ensure!(
            reader.log().kind == LogKind::Raw,
            "business evidence requires a raw WAL"
        );
        Ok(Self {
            reader,
            target,
            profile,
        })
    }
    /// Resolves exactly one durable record through CRC/hash/chain verification.
    /// Blocking file work: the runtime must call this on its bounded file worker,
    /// outside the audit mutex. Policy still checks age, revision and deletion.
    /// This does not assert that a reference is the newest vendor revision.
    pub fn resolve(&self, reference: &RecordRef) -> Result<BusinessActionObservation> {
        ensure!(
            &reference.log == self.reader.log(),
            "foreign business evidence log"
        );
        let previous = if reference.seq == SeqId::FIRST {
            None
        } else {
            Some(SeqId::new(reference.seq.get() - 1)?)
        };
        let mut found = None;
        self.reader.visit_since_blocking(previous, |row| {
            found = Some(row);
            false
        })?;
        let row = found.ok_or_else(|| anyhow!("business evidence is not durably visible"))?;
        ensure!(
            row.id() == reference.seq,
            "business evidence sequence mismatch"
        );
        let Some(value) = row.open::<kyubi_business::business::BusinessObservation>() else {
            return Err(anyhow!("record is not a business observation"));
        };
        let value = value.map_err(|e| anyhow!("business observation cannot be read: {e}"))?;
        let identity = &value.identity;
        ensure!(
            identity.scope == self.target.scope
                && identity.instance == self.target.instance
                && identity.entity_kind == self.target.entity_kind
                && identity.external_id == self.target.external_id,
            "business evidence resource mismatch"
        );
        ensure!(
            value.config_digest == self.profile,
            "business evidence profile mismatch"
        );
        value.validate()?;
        Ok(BusinessActionObservation {
            record: reference.clone(),
            observation: value.clone(),
        })
    }
}
