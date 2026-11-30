//! A removal's hold is signed: who started it and their signature over what it does. Writers
//! stay held while any hold is set; a hold that does not verify is said in words (a planted
//! hold costs writing, never data), and a removal runs only under one that does.
use crate::{Result, manifest::Hold};

/// Who may sign a removal, as the signed setup names them.
pub(crate) trait Trust: Send + Sync {
    /// Whether `hold` is signed by one of them, over `log`; why not, in words.
    fn verify(&self, log: &str, hold: &Hold) -> Result<(), String>;
}

fn lp(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// The bytes a hold's signature covers.
pub(crate) fn signed_bytes(log: &str, hold: &Hold) -> Vec<u8> {
    let mut out = Vec::new();
    lp(&mut out, b"kyubi.parquet.hold.v1");
    lp(&mut out, log.as_bytes());
    lp(&mut out, hold.removal.as_bytes());
    lp(&mut out, hold.signed_by.as_bytes());
    out.extend_from_slice(&hold.at.to_le_bytes());
    out.push(u8::from(hold.merge));
    out
}

/// Ed25519 public keys by signer name: the setup's `removal_signers` (`name:hex,name:hex`).
pub(crate) struct Signers(Vec<(String, Vec<u8>)>);

impl Signers {
    pub fn parse(text: &str) -> Result<Self> {
        let mut out = Vec::new();
        for entry in text.split(',').map(str::trim).filter(|e| !e.is_empty()) {
            let (name, key) = entry
                .split_once(':')
                .ok_or("A removal signer is not name:key")?;
            let key =
                kyubi_fs::hex::decode(key.trim()).ok_or("A removal signer's key is not hex")?;
            ensure!(
                !name.trim().is_empty() && key.len() == 32,
                "A removal signer's key is not an Ed25519 public key"
            );
            out.push((name.trim().to_owned(), key));
        }
        Ok(Self(out))
    }
}

impl Trust for Signers {
    fn verify(&self, log: &str, hold: &Hold) -> Result<(), String> {
        let (_, key) = self
            .0
            .iter()
            .find(|(name, _)| *name == hold.signed_by)
            .ok_or_else(|| format!("{} may not sign a removal here", hold.signed_by))?;
        let signature = kyubi_fs::hex::decode(&hold.signature)
            .ok_or_else(|| "the removal's signature does not read".to_owned())?;
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
            .verify(&signed_bytes(log, hold), &signature)
            .map_err(|_| {
                format!(
                    "the removal's signature by {} does not verify",
                    hold.signed_by
                )
            })
    }
}
