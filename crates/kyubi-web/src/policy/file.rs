use super::Policy;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

/// Revision-bound file interface shared by browser review and direct TOML edits.
pub struct FilePolicy {
    path: PathBuf,
    limit: NonZeroUsize,
}
impl FilePolicy {
    /// Capture the policy destination, without creating or overriding it.
    pub fn new(path: &Path, limit: NonZeroUsize) -> Self {
        Self {
            path: path.to_owned(),
            limit,
        }
    }
    fn bytes(&self) -> Result<Option<Vec<u8>>, String> {
        match kyubi_fs::read_bounded(&self.path, self.limit) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err("Cannot read web policy; no fallback or replacement was used".into()),
        }
    }
    fn digest(bytes: Option<&[u8]>) -> String {
        bytes
            .map(|v| kyubi_core::Hash32::from_bytes(Sha256::digest(v).into()).to_string())
            .unwrap_or_else(|| "none".into())
    }
    /// Return current desired policy and exact base, explicitly distinguishing new-file defaults.
    pub fn view(&self) -> Result<Value, String> {
        let bytes = self.bytes()?;
        let text = bytes
            .as_ref()
            .map(|b| std::str::from_utf8(b).map_err(|_| "Web policy is not UTF-8"))
            .transpose()?
            .unwrap_or(super::DEFAULTS);
        let policy = Policy::parse(text)?;
        Ok(
            json!({"policy":policy,"base":Self::digest(bytes.as_deref()),"source":if bytes.is_some(){"workspace web.toml"}else{"bundled defaults; no workspace web.toml exists"},"activation":"Restart web to activate server budgets and preferences. This does not restart collection."}),
        )
    }
    /// Validate a complete typed candidate and bind it to exact current bytes.
    pub fn review(&self, candidate: &Value, base: &str) -> Result<Value, String> {
        let policy: Policy =
            serde_json::from_value(candidate.clone()).map_err(|_| "Invalid complete web policy")?;
        let document = toml::to_string_pretty(&policy).map_err(|e| e.to_string())?;
        Policy::parse(&document)?;
        if document.len() > self.limit.get() {
            return Err("Web policy exceeds file admission budget".into());
        }
        let current = self.view()?;
        if current["base"].as_str() != Some(base) {
            return Err("Web settings changed; reload before reviewing".into());
        }
        let digest =
            kyubi_core::Hash32::from_bytes(Sha256::digest(format!("{base}\n{document}")).into())
                .to_string();
        let after = serde_json::to_value(&policy).map_err(|_| "Cannot describe web settings")?;
        let changes = after
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, value)| current["policy"][*key] != **value)
            .map(|(key, value)| json!({"field":key,"before":current["policy"][key],"after":value}))
            .collect::<Vec<_>>();
        Ok(
            json!({"digest":digest,"policy":policy,"changes":changes,"activation":"Save desired web settings; restart web to activate. Collector configuration is unchanged."}),
        )
    }
    /// Recheck the exact reviewed candidate/base under the existing filesystem lease.
    pub fn confirm(&self, candidate: &Value, base: &str, digest: &str) -> Result<Value, String> {
        let _lease = kyubi_fs::FileLease::acquire(&self.path)
            .map_err(|_| "Web settings are owned by another editor")?;
        let reviewed = self.review(candidate, base)?;
        if reviewed["digest"].as_str() != Some(digest) {
            return Err("Web settings review is stale; no file was changed".into());
        }
        let policy: Policy =
            serde_json::from_value(candidate.clone()).map_err(|_| "Invalid policy")?;
        let document = toml::to_string_pretty(&policy).map_err(|e| e.to_string())?;
        let temporary = self.path.with_extension(format!("{digest}.pending"));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(
                |_| "Cannot create web settings candidate; inspect any retained pending file",
            )?;
        let result = (|| {
            kyubi_fs::owner_only(&temporary)?;
            file.write_all(document.as_bytes())?;
            file.sync_all()?;
            drop(file);
            if Self::digest(self.bytes().map_err(std::io::Error::other)?.as_deref()) != base {
                return Err(std::io::Error::other("Settings changed before replacement"));
            }
            kyubi_fs::rename(&temporary, &self.path)?;
            kyubi_fs::sync_dir(self.path.parent().unwrap_or(Path::new(".")))
        })()
        .map_err(|_: std::io::Error| {
            "Web settings save failed; inspect file state before retrying".to_owned()
        });
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result?;
        self.view()
    }
}
