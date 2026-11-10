//! Bounded adapter descriptors and editable drafts; neither is activation authority.
use kyubi_core::{Hash32, connection_setup::*};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Fixed diagnostic, without parser excerpts or setting values.
#[derive(Debug, PartialEq, Eq)]
pub enum SetupDocumentError {
    /// Resource admission refused the document before parsing.
    Budget,
    /// Schema/version/binding/value checks failed; no activation was attempted.
    Invalid(String),
}
impl std::fmt::Display for SetupDocumentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Budget => f.write_str("adapter document exceeds its configured byte budget"),
            Self::Invalid(reason) => write!(f, "invalid adapter document: {reason}"),
        }
    }
}
impl std::error::Error for SetupDocumentError {}

/// Validated descriptor with portable line endings; every other byte stays bound.
#[derive(Debug, Clone)]
pub struct Declaration {
    model: SetupDeclaration,
    digest: Hash32,
    legacy_bindings: [Hash32; 2],
}
impl Declaration {
    /// Form model shared by CLI and TUI.
    pub fn adapter(&self) -> &SetupAdapter {
        &self.model.adapter
    }
    /// Line-ending-normalized identity; does not authenticate a package.
    pub fn digest(&self) -> Hash32 {
        self.digest
    }
    fn accepts_binding(&self, binding: &str) -> bool {
        std::iter::once(self.digest)
            .chain(self.legacy_bindings)
            .any(|digest| binding == digest.to_string())
    }
}
/// Unique implementation identities for already-authorized setup registrations.
/// Registering metadata alone never installs an executable or supplies a runtime.
pub struct DeclarationRegistry {
    entries: std::collections::BTreeMap<String, Declaration>,
}
impl DeclarationRegistry {
    /// Reject identity collisions rather than select an implementation by file order.
    pub fn new(
        declarations: impl IntoIterator<Item = Declaration>,
    ) -> Result<Self, SetupDocumentError> {
        let mut entries = std::collections::BTreeMap::new();
        for declaration in declarations {
            if entries
                .insert(declaration.adapter().id.clone(), declaration)
                .is_some()
            {
                return Err(SetupDocumentError::Invalid(
                    "duplicate adapter implementation identity".into(),
                ));
            }
        }
        Ok(Self { entries })
    }
    /// Pure form models for the common UI.
    pub fn adapters(&self) -> Vec<SetupAdapter> {
        self.entries
            .values()
            .map(|entry| entry.adapter().clone())
            .collect()
    }
    /// Resolve an independent implementation identity, never a protocol enum.
    pub fn get(&self, id: &str) -> Option<&Declaration> {
        self.entries.get(id)
    }
    /// Load a candidate only against a registered exact descriptor.
    pub fn parse_draft(
        &self,
        bytes: &[u8],
        limit: std::num::NonZeroUsize,
    ) -> Result<SetupDraft, SetupDocumentError> {
        let document: DraftDocument = toml::from_str(text(bytes, limit)?)
            .map_err(|_| SetupDocumentError::Invalid("draft schema is invalid".into()))?;
        let declaration = self.entries.get(&document.draft.adapter).ok_or_else(|| {
            SetupDocumentError::Invalid("adapter is not registered for connection setup".into())
        })?;
        document.validate(declaration)?;
        Ok(document.draft)
    }
}
fn admitted(
    model: SetupDeclaration,
    bytes: &[u8],
    limit: std::num::NonZeroUsize,
) -> Result<Declaration, SetupDocumentError> {
    model
        .validate()
        .map_err(|reason| SetupDocumentError::Invalid(reason.into()))?;
    // The sum of field maxima bounds the entire form before it opens.
    let total = model
        .adapter
        .fields
        .iter()
        .try_fold(0usize, |sum, field| sum.checked_add(field.max_bytes.get()));
    if total.is_none_or(|total| total > limit.get()) {
        return Err(SetupDocumentError::Budget);
    }
    Ok(Declaration {
        model,
        digest: declaration_digest(bytes),
        legacy_bindings: [
            declaration_hash(bytes, None),
            declaration_hash(bytes, Some(b"\r\n")),
        ],
    })
}
fn text(bytes: &[u8], max_bytes: std::num::NonZeroUsize) -> Result<&str, SetupDocumentError> {
    if bytes.len() > max_bytes.get() {
        return Err(SetupDocumentError::Budget);
    }
    std::str::from_utf8(bytes).map_err(|_| SetupDocumentError::Invalid("UTF-8 is required".into()))
}
/// Choose a descriptor codec by document syntax, with no parsing fallback after failure.
pub fn declaration(
    bytes: &[u8],
    max_bytes: std::num::NonZeroUsize,
) -> Result<Declaration, SetupDocumentError> {
    let source = text(bytes, max_bytes)?;
    if source.trim_start().starts_with('{') {
        declaration_json(bytes, max_bytes)
    } else {
        declaration_toml(bytes, max_bytes)
    }
}
/// Parse an adapter-owned descriptor, using the same domain validation as the form.
pub fn declaration_toml(
    bytes: &[u8],
    max_bytes: std::num::NonZeroUsize,
) -> Result<Declaration, SetupDocumentError> {
    let declaration: SetupDeclaration = toml::from_str(text(bytes, max_bytes)?)
        .map_err(|_| SetupDocumentError::Invalid("descriptor schema is invalid".into()))?;
    admitted(declaration, bytes, max_bytes)
}
/// The same descriptor shape can cross a language-neutral metadata boundary.
/// This does not launch a process or extend the business plugin lifecycle ABI.
pub fn declaration_json(
    bytes: &[u8],
    max_bytes: std::num::NonZeroUsize,
) -> Result<Declaration, SetupDocumentError> {
    text(bytes, max_bytes)?;
    let declaration: SetupDeclaration = serde_json::from_slice(bytes)
        .map_err(|_| SetupDocumentError::Invalid("descriptor schema is invalid".into()))?;
    admitted(declaration, bytes, max_bytes)
}

/// Admit setup metadata from a verified installed manifest through the same
/// bounded codec and validation as independently supplied declarations.
/// This does not authorize executing the package or activating a connection.
pub fn installed_declaration(
    adapter: SetupAdapter,
    max_bytes: std::num::NonZeroUsize,
) -> Result<Declaration, SetupDocumentError> {
    let model = SetupDeclaration {
        format_version: DECLARATION_VERSION,
        adapter,
    };
    let bytes = serde_json::to_vec(&model)
        .map_err(|_| SetupDocumentError::Invalid("descriptor cannot be encoded".into()))?;
    declaration_json(&bytes, max_bytes)
}
/// Normalize CRLF to LF for portable metadata identity. All other bytes remain
/// significant. This is not a package signature or execution permission.
pub fn declaration_digest(bytes: &[u8]) -> Hash32 {
    declaration_hash(bytes, Some(b"\n"))
}
fn declaration_hash(bytes: &[u8], newline: Option<&[u8]>) -> Hash32 {
    let mut hash = Sha256::new();
    hash.update(b"kyubi/setup-declaration/v1\0");
    if let Some(newline) = newline {
        for line in bytes.split_inclusive(|byte| *byte == b'\n') {
            if let Some(body) = line.strip_suffix(b"\n") {
                hash.update(body.strip_suffix(b"\r").unwrap_or(body));
                hash.update(newline);
            } else {
                hash.update(line);
            }
        }
    } else {
        hash.update(bytes);
    }
    Hash32::from_bytes(hash.finalize().into())
}
/// A candidate bound to declaration content, with portable line endings. No live authority.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftDocument {
    format_version: u32,
    declaration_digest: String,
    /// Optional workspace revision for an existing-component update, not activation authority.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_revision: Option<String>,
    /// Exact adapter identity and machine-keyed values, never secret values.
    pub draft: SetupDraft,
}
impl std::fmt::Debug for DraftDocument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DraftDocument")
            .field("adapter", &self.draft.adapter)
            .finish_non_exhaustive()
    }
}
impl DraftDocument {
    /// Create an inactive form candidate; required fields without defaults stay blank.
    pub fn new(declaration: &Declaration) -> Result<Self, SetupDocumentError> {
        Ok(Self {
            format_version: DECLARATION_VERSION,
            declaration_digest: declaration.digest.to_string(),
            expected_revision: None,
            draft: declaration
                .adapter()
                .initial_draft()
                .map_err(|e| SetupDocumentError::Invalid(e.into()))?,
        })
    }
    /// Write an editable TOML draft. Incomplete required values are allowed in a template.
    pub fn encode(&self, max_bytes: std::num::NonZeroUsize) -> Result<String, SetupDocumentError> {
        let encoded = toml::to_string_pretty(self)
            .map_err(|_| SetupDocumentError::Invalid("draft cannot be encoded".into()))?;
        if encoded.len() > max_bytes.get() {
            return Err(SetupDocumentError::Budget);
        }
        Ok(encoded)
    }
    /// Validate edited values and their exact descriptor binding; changes nothing.
    pub fn parse(
        bytes: &[u8],
        declaration: &Declaration,
        max_bytes: std::num::NonZeroUsize,
    ) -> Result<Self, SetupDocumentError> {
        let document: Self = toml::from_str(text(bytes, max_bytes)?)
            .map_err(|_| SetupDocumentError::Invalid("draft schema is invalid".into()))?;
        document.validate(declaration)?;
        Ok(document)
    }
    fn validate(&self, declaration: &Declaration) -> Result<(), SetupDocumentError> {
        if self.format_version != DECLARATION_VERSION
            || !declaration.accepts_binding(&self.declaration_digest)
        {
            return Err(SetupDocumentError::Invalid(
                "declaration changed; reload and review the settings".into(),
            ));
        }
        declaration
            .adapter()
            .validate_draft_details(&self.draft)
            .map_err(SetupDocumentError::Invalid)?;
        Ok(())
    }
}
