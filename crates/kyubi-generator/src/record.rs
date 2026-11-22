//! The generator's sealed result: a set of files, one pack at one model position, each file
//! by path, digest and size (the files themselves are kept beside the log). A named kind owned
//! here (open record; no row in config/kinds.toml, no change to the core).
use kyubi_core::{DecodeError, Decoder, Encoder, Hash32};

/// One generated file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedFile {
    /// Its path inside the set.
    pub path: String,
    /// SHA-256 of its bytes.
    pub sha256: Hash32,
    /// Its size.
    pub bytes: u64,
}

/// One pack's files at one model position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedSet {
    /// The pack.
    pub pack: String,
    /// The pack's version.
    pub pack_version: String,
    /// The site.
    pub site: String,
    /// The log position the model was read at.
    pub position: u64,
    /// Its files, in the pack's order.
    pub files: Vec<GeneratedFile>,
}

impl GeneratedSet {
    /// Whether two sets hold the same files (same paths and digests): the second is not a new
    /// version.
    pub fn same_files(&self, other: &Self) -> bool {
        self.pack == other.pack
            && self.pack_version == other.pack_version
            && self.files == other.files
    }
}

impl kyubi_core::RecordKind for GeneratedSet {
    const NAMES: &'static [&'static str] = &["GeneratedSet"];
    fn name(&self) -> &'static str {
        "GeneratedSet"
    }
    fn encode_body(&self, enc: &mut Encoder) {
        enc.text(&self.pack)
            .text(&self.pack_version)
            .text(&self.site)
            .u64(self.position)
            .u32(u32::try_from(self.files.len()).unwrap_or(u32::MAX));
        for file in &self.files {
            enc.text(&file.path).hash(&file.sha256).u64(file.bytes);
        }
    }
    fn decode_body(_: &str, _: u32, dec: &mut Decoder<'_>) -> Result<Self, DecodeError> {
        let pack = dec.text()?.to_owned();
        let pack_version = dec.text()?.to_owned();
        let site = dec.text()?.to_owned();
        let position = dec.u64()?;
        let count = dec.u32()?;
        let files = (0..count)
            .map(|_| {
                Ok(GeneratedFile {
                    path: dec.text()?.to_owned(),
                    sha256: dec.hash()?,
                    bytes: dec.u64()?,
                })
            })
            .collect::<Result<_, DecodeError>>()?;
        Ok(Self {
            pack,
            pack_version,
            site,
            position,
            files,
        })
    }
    fn check(&self) -> Result<(), String> {
        if self.pack.is_empty() || self.site.is_empty() || self.files.is_empty() {
            return Err("a generated set names its pack, its site and at least one file".into());
        }
        Ok(())
    }
}

/// The owners of this crate's kinds, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![kyubi_core::kinds::owner::<GeneratedSet>()]
}
