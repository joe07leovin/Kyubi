//! A Kyubi release, checked before anything of it is used: a manifest (version, platform,
//! program file, its SHA-256 and size), an Ed25519 signature over the manifest's exact bytes,
//! and the program file. A release is accepted only when the signature verifies against a key
//! the settings trust, the program's bytes match the manifest, it is for this platform, and it
//! is not older than the running version unless a downgrade is asked for. Every read is capped.
//! Nothing here writes; staging is the caller's.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    cmp::Ordering,
    fmt,
    io::Read,
    path::{Path, PathBuf},
};

/// The manifest's file name in a release folder.
pub const MANIFEST: &str = "release.json";
/// The signature's file name: the 64 raw bytes of an Ed25519 signature over the manifest.
pub const SIGNATURE: &str = "release.sig";
const SIGNATURE_BYTES: usize = 64;
const KEY_BYTES: usize = 32;

/// Why a release is refused. Each says what was found, never a key or a file's contents.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// No signature file beside the manifest.
    #[error("the release has no signature ({SIGNATURE})")]
    Unsigned,
    /// The signature does not verify against any trusted key.
    #[error("the release's signature does not verify against a trusted key")]
    BadSignature,
    /// The settings trust no key, so nothing can be accepted.
    #[error("no update key is trusted in the settings")]
    NoTrustedKey,
    /// The program file is not the one the signed manifest describes.
    #[error("the program file does not match the release: {0}")]
    Tampered(String),
    /// The release is built for another platform.
    #[error("the release is for {found}, this Kyubi runs on {here}")]
    OtherPlatform {
        /// The release's platform.
        found: String,
        /// This machine's platform.
        here: String,
    },
    /// The release is older than the running version and no downgrade was asked for.
    #[error("{found} is older than the running {running}; ask for a downgrade to install it")]
    Downgrade {
        /// The release's version.
        found: Version,
        /// The running version.
        running: Version,
    },
    /// A file is larger than the settings allow; nothing more of it is read.
    #[error("{0} is larger than the settings allow")]
    TooBig(&'static str),
    /// A file is missing, cannot be read, or says something malformed.
    #[error("the release is not readable: {0}")]
    Unreadable(String),
}

/// A release version, MAJOR.MINOR.PATCH in digits only, so it is also a safe folder name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Version([u32; 3]);

impl Version {
    /// Parse "1.4.0"; anything else (letters, signs, missing parts, `..`) is refused.
    pub fn parse(text: &str) -> Result<Self, Refused> {
        let bad = || Refused::Unreadable(format!("version {text:?} is not MAJOR.MINOR.PATCH"));
        let mut parts = [0_u32; 3];
        let mut found = text.split('.');
        for part in &mut parts {
            let word = found.next().ok_or_else(bad)?;
            if word.is_empty() || word.len() > 9 || !word.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad());
            }
            *part = word.parse().map_err(|_| bad())?;
        }
        if found.next().is_some() {
            return Err(bad());
        }
        Ok(Self(parts))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.cmp(&other.0)
    }
}
impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0[0], self.0[1], self.0[2])
    }
}
impl TryFrom<String> for Version {
    type Error = Refused;
    fn try_from(text: String) -> Result<Self, Refused> {
        Self::parse(&text)
    }
}
impl From<Version> for String {
    fn from(version: Version) -> Self {
        version.to_string()
    }
}

/// What a release says about itself, signed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// The release's version.
    pub version: Version,
    /// The platform it runs on, as `std::env::consts` names it: "linux-x86_64", "windows-x86_64".
    pub platform: String,
    /// The program's file name in the release folder: a plain name, no folder.
    pub program: String,
    /// The program's SHA-256, lower-case hex.
    pub sha256: String,
    /// The program's size in bytes.
    pub size: u64,
}

/// This machine's platform name, as a release names it.
pub fn this_platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// The keys a release may be signed with, and how much of a release is read at most.
#[derive(Debug, Clone)]
pub struct Trust {
    keys: Vec<[u8; KEY_BYTES]>,
    /// The largest manifest read.
    pub manifest_bytes: u64,
    /// The largest program read.
    pub program_bytes: u64,
}

impl Trust {
    /// Trusted Ed25519 public keys as 64 lower-case hex characters each.
    pub fn new(
        keys_hex: &[String],
        manifest_bytes: u64,
        program_bytes: u64,
    ) -> Result<Self, Refused> {
        let keys = keys_hex
            .iter()
            .map(|hex| {
                let bytes = from_hex(hex).ok_or_else(|| {
                    Refused::Unreadable("a trusted key is not 64 hex characters".into())
                })?;
                <[u8; KEY_BYTES]>::try_from(bytes.as_slice())
                    .map_err(|_| Refused::Unreadable("a trusted key is not 32 bytes".into()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            keys,
            manifest_bytes,
            program_bytes,
        })
    }
}

/// A release that passed every check: its manifest and where its program file is.
#[derive(Debug, Clone)]
pub struct Checked {
    /// The verified manifest.
    pub manifest: Manifest,
    /// The program file, checked against it.
    pub program: PathBuf,
}

/// The manifest in `folder`, once its signature verifies against a trusted key. Nothing in it
/// is believed before that, so a download may use it to fetch the program it names.
pub fn signed_manifest(folder: &Path, trust: &Trust) -> Result<Manifest, Refused> {
    if trust.keys.is_empty() {
        return Err(Refused::NoTrustedKey);
    }
    let manifest_bytes = read_capped(&folder.join(MANIFEST), trust.manifest_bytes, "the manifest")?;
    if !folder.join(SIGNATURE).exists() {
        return Err(Refused::Unsigned);
    }
    let signature = read_capped(
        &folder.join(SIGNATURE),
        SIGNATURE_BYTES as u64,
        "the signature",
    )
    .map_err(|_| Refused::BadSignature)?;
    if signature.len() != SIGNATURE_BYTES {
        return Err(Refused::BadSignature);
    }
    // The signature is checked over the exact bytes before any of them is believed.
    let verified = trust.keys.iter().any(|key| {
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
            .verify(&manifest_bytes, &signature)
            .is_ok()
    });
    if !verified {
        return Err(Refused::BadSignature);
    }
    let manifest: Manifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| Refused::Unreadable(format!("the manifest: {e}")))?;
    if !plain_name(&manifest.program) {
        return Err(Refused::Unreadable(format!(
            "program {:?} is not a plain file name",
            manifest.program
        )));
    }
    if manifest.size > trust.program_bytes {
        return Err(Refused::TooBig("the program"));
    }
    Ok(manifest)
}

/// Check the release in `folder` for this machine, against the running version.
pub fn check(
    folder: &Path,
    trust: &Trust,
    platform: &str,
    running: Version,
    allow_downgrade: bool,
) -> Result<Checked, Refused> {
    let manifest = signed_manifest(folder, trust)?;
    if manifest.platform != platform {
        return Err(Refused::OtherPlatform {
            found: manifest.platform,
            here: platform.to_owned(),
        });
    }
    if manifest.version < running && !allow_downgrade {
        return Err(Refused::Downgrade {
            found: manifest.version,
            running,
        });
    }
    let program = folder.join(&manifest.program);
    let (size, digest) = hash_capped(&program, trust.program_bytes)?;
    if size != manifest.size {
        return Err(Refused::Tampered(format!(
            "{size} bytes, the release says {}",
            manifest.size
        )));
    }
    if digest != manifest.sha256 {
        return Err(Refused::Tampered("its SHA-256 differs".into()));
    }
    Ok(Checked { manifest, program })
}

/// Sign a manifest's bytes with an Ed25519 key (PKCS#8): the release tool's step, and the tests'.
pub fn sign(manifest: &[u8], pkcs8: &[u8]) -> Result<Vec<u8>, Refused> {
    let pair = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8)
        .map_err(|_| Refused::Unreadable("the signing key".into()))?;
    Ok(pair.sign(manifest).as_ref().to_vec())
}

/// A new Ed25519 signing key (PKCS#8) and its public key in hex, for the release key ceremony.
pub fn new_key() -> Result<(Vec<u8>, String), Refused> {
    let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new())
        .map_err(|_| Refused::Unreadable("no random source".into()))?;
    let pair = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref())
        .map_err(|_| Refused::Unreadable("the new key".into()))?;
    use ring::signature::KeyPair as _;
    Ok((pkcs8.as_ref().to_vec(), to_hex(pair.public_key().as_ref())))
}

/// The SHA-256 of a file in lower-case hex and its size, reading at most `cap` bytes.
pub fn hash_capped(path: &Path, cap: u64) -> Result<(u64, String), Refused> {
    let file = std::fs::File::open(path)
        .map_err(|e| Refused::Unreadable(format!("{}: {e}", file_name(path))))?;
    let mut reader = file.take(cap.saturating_add(1));
    let mut hasher = Sha256::new();
    let mut size = 0_u64;
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|e| Refused::Unreadable(format!("{}: {e}", file_name(path))))?;
        if read == 0 {
            break;
        }
        size += read as u64;
        if size > cap {
            return Err(Refused::TooBig("the program"));
        }
        hasher.update(&buffer[..read]);
    }
    Ok((size, to_hex(&hasher.finalize())))
}

fn read_capped(path: &Path, cap: u64, what: &'static str) -> Result<Vec<u8>, Refused> {
    let file =
        std::fs::File::open(path).map_err(|e| Refused::Unreadable(format!("{what}: {e}")))?;
    let mut bytes = Vec::new();
    file.take(cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| Refused::Unreadable(format!("{what}: {e}")))?;
    if bytes.len() as u64 > cap {
        return Err(Refused::TooBig(what));
    }
    Ok(bytes)
}

/// A file name with no folder in it, no `..`, no control character.
pub fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLATFORM: &str = "linux-x86_64";

    struct Release {
        dir: tempfile::TempDir,
        pkcs8: Vec<u8>,
        public: String,
    }

    /// A signed release of `version` holding `program`.
    fn release(version: &str, program: &[u8]) -> Release {
        let (pkcs8, public) = new_key().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("kyubi"), program).unwrap();
        let manifest = Manifest {
            version: Version::parse(version).unwrap(),
            platform: PLATFORM.into(),
            program: "kyubi".into(),
            sha256: to_hex(&Sha256::digest(program)),
            size: program.len() as u64,
        };
        let bytes = serde_json::to_vec(&manifest).unwrap();
        std::fs::write(dir.path().join(MANIFEST), &bytes).unwrap();
        std::fs::write(dir.path().join(SIGNATURE), sign(&bytes, &pkcs8).unwrap()).unwrap();
        Release { dir, pkcs8, public }
    }

    fn trust(r: &Release) -> Trust {
        Trust::new(std::slice::from_ref(&r.public), 4096, 1 << 20).unwrap()
    }

    fn running() -> Version {
        Version::parse("1.2.0").unwrap()
    }

    #[test]
    fn a_signed_matching_release_is_accepted() {
        let r = release("1.3.0", b"new program");
        let checked = check(r.dir.path(), &trust(&r), PLATFORM, running(), false).unwrap();
        assert_eq!(checked.manifest.version, Version::parse("1.3.0").unwrap());
        assert_eq!(checked.program, r.dir.path().join("kyubi"));
    }

    #[test]
    fn a_tampered_program_or_manifest_is_refused() {
        let r = release("1.3.0", b"new program");
        std::fs::write(r.dir.path().join("kyubi"), b"new pr0gram").unwrap();
        assert!(matches!(
            check(r.dir.path(), &trust(&r), PLATFORM, running(), false),
            Err(Refused::Tampered(_))
        ));
        let r = release("1.3.0", b"new program");
        std::fs::write(r.dir.path().join("kyubi"), b"new program and more").unwrap();
        assert!(matches!(
            check(r.dir.path(), &trust(&r), PLATFORM, running(), false),
            Err(Refused::Tampered(_))
        ));
        // A manifest changed after signing (here: a bigger version) no longer verifies.
        let r = release("1.3.0", b"new program");
        let text = std::fs::read_to_string(r.dir.path().join(MANIFEST))
            .unwrap()
            .replace("1.3.0", "9.3.0");
        std::fs::write(r.dir.path().join(MANIFEST), text).unwrap();
        assert_eq!(
            check(r.dir.path(), &trust(&r), PLATFORM, running(), false).unwrap_err(),
            Refused::BadSignature
        );
    }

    #[test]
    fn an_unsigned_or_wrongly_signed_release_is_refused() {
        let r = release("1.3.0", b"new program");
        std::fs::remove_file(r.dir.path().join(SIGNATURE)).unwrap();
        assert_eq!(
            check(r.dir.path(), &trust(&r), PLATFORM, running(), false).unwrap_err(),
            Refused::Unsigned
        );
        // Signed with a key the settings do not trust.
        let r = release("1.3.0", b"new program");
        let other = release("1.3.0", b"x");
        assert_eq!(
            check(r.dir.path(), &trust(&other), PLATFORM, running(), false).unwrap_err(),
            Refused::BadSignature
        );
        // A short signature file.
        std::fs::write(r.dir.path().join(SIGNATURE), [0_u8; 10]).unwrap();
        assert_eq!(
            check(r.dir.path(), &trust(&r), PLATFORM, running(), false).unwrap_err(),
            Refused::BadSignature
        );
        // No trusted key at all: nothing is accepted.
        let none = Trust::new(&[], 4096, 1 << 20).unwrap();
        assert_eq!(
            check(r.dir.path(), &none, PLATFORM, running(), false).unwrap_err(),
            Refused::NoTrustedKey
        );
        assert!(Trust::new(&["zz".into()], 4096, 1 << 20).is_err());
        let _ = r.pkcs8;
    }

    #[test]
    fn another_platform_and_a_downgrade_are_refused_unless_asked() {
        let r = release("1.3.0", b"new program");
        assert!(matches!(
            check(r.dir.path(), &trust(&r), "windows-x86_64", running(), false),
            Err(Refused::OtherPlatform { .. })
        ));
        let old = release("1.1.9", b"old program");
        assert!(matches!(
            check(old.dir.path(), &trust(&old), PLATFORM, running(), false),
            Err(Refused::Downgrade { .. })
        ));
        assert!(check(old.dir.path(), &trust(&old), PLATFORM, running(), true).is_ok());
        // The same version again is not a downgrade.
        let same = release("1.2.0", b"same");
        assert!(check(same.dir.path(), &trust(&same), PLATFORM, running(), false).is_ok());
    }

    #[test]
    fn oversized_files_and_hostile_names_are_refused_before_use() {
        let r = release("1.3.0", &vec![7_u8; 4096]);
        let tight = Trust::new(std::slice::from_ref(&r.public), 4096, 1000).unwrap();
        assert_eq!(
            check(r.dir.path(), &tight, PLATFORM, running(), false).unwrap_err(),
            Refused::TooBig("the program")
        );
        let small = Trust::new(std::slice::from_ref(&r.public), 10, 1 << 20).unwrap();
        assert_eq!(
            check(r.dir.path(), &small, PLATFORM, running(), false).unwrap_err(),
            Refused::TooBig("the manifest")
        );
        for bad in ["../kyubi", "a/b", "a\\b", "..", "", "c:kyubi", "ky\nubi"] {
            assert!(!plain_name(bad), "{bad:?}");
        }
        for bad in [
            "1.2",
            "1.2.3.4",
            "1.x.0",
            "-1.0.0",
            "1..0",
            "../1.0.0",
            "1.0.0 ",
            "1234567890.0.0",
        ] {
            assert!(Version::parse(bad).is_err(), "{bad:?}");
        }
        // A signed manifest naming a program outside the folder is refused.
        let (pkcs8, public) = new_key().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let manifest = serde_json::to_vec(&Manifest {
            version: Version::parse("1.3.0").unwrap(),
            platform: PLATFORM.into(),
            program: "../kyubi".into(),
            sha256: String::new(),
            size: 1,
        })
        .unwrap();
        std::fs::write(dir.path().join(MANIFEST), &manifest).unwrap();
        std::fs::write(dir.path().join(SIGNATURE), sign(&manifest, &pkcs8).unwrap()).unwrap();
        let t = Trust::new(&[public], 4096, 1 << 20).unwrap();
        assert!(matches!(
            check(dir.path(), &t, PLATFORM, running(), false),
            Err(Refused::Unreadable(_))
        ));
    }

    #[test]
    fn versions_order_by_number_not_text() {
        assert!(Version::parse("1.10.0").unwrap() > Version::parse("1.9.9").unwrap());
        assert_eq!(Version::parse("2.0.0").unwrap().to_string(), "2.0.0");
    }
}
