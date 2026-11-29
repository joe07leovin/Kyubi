//! One definition as a strict-YAML file: its canonical text, the hash of that text, where it was
//! sealed and a signature by the exporting site's key over all of them.
use serde::Deserialize;
use sha2::Digest as _;

/// What a definition file defines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A rule.
    Rule,
    /// A pack (schema, naming, units).
    Pack,
    /// A formula.
    Formula,
    /// A grammar.
    Grammar,
    /// An output's signed mapping contract.
    Contract,
    /// An edge schema a contract was signed on (frozen, as signed).
    Schema,
}

impl Kind {
    /// The kind as written in the file and in its path.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rule => "rule",
            Self::Pack => "pack",
            Self::Formula => "formula",
            Self::Grammar => "grammar",
            Self::Contract => "contract",
            Self::Schema => "schema",
        }
    }
}

/// Where the definition was sealed on the exporting site.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sealed {
    /// The log (`<edge>/<kind>`).
    pub log: String,
    /// The record's sequence number.
    pub record: u64,
    /// The chain hash at that record (hex).
    pub chain: String,
}

/// A definition file, as read and checked.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    /// The file format.
    pub format: u32,
    /// What it defines.
    pub kind: Kind,
    /// Its id: a plain name, also its file name.
    pub id: String,
    /// Its version.
    pub version: u32,
    /// The SHA-256 of `canonical` (hex).
    pub hash: String,
    /// Where it was sealed.
    pub sealed: Sealed,
    /// The id of the key that signed it.
    pub key: String,
    /// The signature (hex) over [`signed_bytes`].
    pub signature: String,
    /// The definition's canonical text.
    pub canonical: String,
}

/// The one format this reads and writes.
pub const FORMAT: u32 = 1;

/// Why a file is refused.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Refused {
    /// Larger than the budget.
    #[error("the file is larger than {0} bytes")]
    TooLarge(usize),
    /// Not strict YAML of this format (anchors, aliases, tags, duplicate or unknown keys).
    #[error("not a definition file: {0}")]
    Unreadable(String),
    /// Another format.
    #[error("format {0} is not one this reads")]
    Format(u32),
    /// An id that is not a plain name.
    #[error("{0:?} is not a plain definition name")]
    Id(String),
    /// The hash does not match the text.
    #[error("the text does not match its hash")]
    Hash,
    /// No trusted key, or a signature that does not verify.
    #[error("the signature does not verify with a trusted key")]
    Signature,
}

/// A key that signs exports: its id and its Ed25519 key (PKCS#8).
pub struct SigningKey {
    /// The key's id, written in each file.
    pub id: String,
    /// The private key.
    pub pkcs8: Vec<u8>,
}

/// The keys whose signatures an environment accepts: (id, Ed25519 public key).
pub struct Trust(pub Vec<(String, Vec<u8>)>);

/// A plain name: letters, digits, `-`, `_`, `.`; not starting with `.`; at most 128 bytes.
pub fn plain_name(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('.')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// The SHA-256 of `text`, hex.
pub fn hash_of(text: &str) -> String {
    kyubi_fs::hex::encode(&sha2::Sha256::digest(text.as_bytes()))
}

/// The bytes a signature covers: every field but the signature, in a fixed order.
pub fn signed_bytes(d: &Definition) -> Vec<u8> {
    format!(
        "kyubi-definition-v{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
        d.format,
        d.kind.as_str(),
        d.id,
        d.version,
        d.hash,
        d.sealed.log,
        d.sealed.record,
        d.sealed.chain,
        d.key,
        d.canonical
    )
    .into_bytes()
}

/// The file for `kind` `id` `version` with `canonical` text sealed at `sealed`, signed by `key`.
///
/// # Errors
/// The id is not a plain name, or the key cannot sign.
pub fn write(
    kind: Kind,
    id: &str,
    version: u32,
    canonical: &str,
    sealed: Sealed,
    key: &SigningKey,
) -> Result<String, Refused> {
    if !plain_name(id) {
        return Err(Refused::Id(id.into()));
    }
    let mut d = Definition {
        format: FORMAT,
        kind,
        id: id.into(),
        version,
        hash: hash_of(canonical),
        sealed,
        key: key.id.clone(),
        signature: String::new(),
        canonical: canonical.into(),
    };
    let pair =
        ring::signature::Ed25519KeyPair::from_pkcs8(&key.pkcs8).map_err(|_| Refused::Signature)?;
    d.signature = kyubi_fs::hex::encode(pair.sign(&signed_bytes(&d)).as_ref());
    Ok(render(&d))
}

/// A YAML string that reads back as exactly `text` (double-quoted, escaped).
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn render(d: &Definition) -> String {
    // The canonical text as a literal block (readable in a diff) when that keeps it exactly,
    // else as an escaped string.
    let block = !d.canonical.is_empty()
        && d.canonical.ends_with('\n')
        && !d.canonical.ends_with("\n\n")
        && d.canonical
            .lines()
            .all(|l| !l.starts_with(' ') && !l.contains('\t') && !l.contains('\r'));
    let canonical = if block {
        let body: String = d.canonical.lines().map(|l| format!("  {l}\n")).collect();
        format!("|\n{body}")
    } else {
        format!("{}\n", quoted(&d.canonical))
    };
    format!(
        "format: {}\nkind: {}\nid: {}\nversion: {}\nhash: {}\nsealed:\n  log: {}\n  record: {}\n  chain: {}\nkey: {}\nsignature: {}\ncanonical: {canonical}",
        d.format,
        d.kind.as_str(),
        quoted(&d.id),
        d.version,
        d.hash,
        quoted(&d.sealed.log),
        d.sealed.record,
        d.sealed.chain,
        quoted(&d.key),
        d.signature,
    )
}

/// Read and check a definition file: strict YAML of this format within `limits` (the one
/// loader for files a person edits), a plain id, its text matching its hash, and a signature
/// by a key in `trust`.
///
/// # Errors
/// The first check the file fails.
pub fn read(
    text: &str,
    limits: kyubi_strict::Limits,
    trust: &Trust,
) -> Result<Definition, Refused> {
    if text.len() > limits.bytes {
        return Err(Refused::TooLarge(limits.bytes));
    }
    let d: Definition = kyubi_strict::load(text, kyubi_strict::Format::Yaml, limits)
        .map_err(|e| Refused::Unreadable(e.to_string()))?;
    if d.format != FORMAT {
        return Err(Refused::Format(d.format));
    }
    if !plain_name(&d.id) {
        return Err(Refused::Id(d.id));
    }
    if hash_of(&d.canonical) != d.hash {
        return Err(Refused::Hash);
    }
    let signature = kyubi_fs::hex::decode(&d.signature).ok_or(Refused::Signature)?;
    let bytes = signed_bytes(&d);
    let verified = trust.0.iter().any(|(id, key)| {
        *id == d.key
            && ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
                .verify(&bytes, &signature)
                .is_ok()
    });
    if !verified {
        return Err(Refused::Signature);
    }
    Ok(d)
}
