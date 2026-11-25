//! The site's export key: made once, kept private in the state folder; its public half goes into
//! each environment's trust list so the files this site signs are believed there.
use crate::file::SigningKey;
use ring::signature::KeyPair as _;
use std::path::Path;

/// The key at `path`, made (and kept private) the first time.
///
/// # Errors
/// The key cannot be read, made or kept.
pub fn load_or_make(path: &Path) -> std::io::Result<SigningKey> {
    let pkcs8 = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let made =
                ring::signature::Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new())
                    .map_err(|_| std::io::Error::other("no randomness for a new key"))?;
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            kyubi_fs::save_private(path, made.as_ref())?;
            made.as_ref().to_vec()
        }
        Err(e) => return Err(e),
    };
    let public = public_of(&pkcs8)?;
    Ok(SigningKey {
        id: id_of(&public),
        pkcs8,
    })
}

/// The public key (Ed25519, 32 bytes) of a key.
///
/// # Errors
/// Not an Ed25519 key.
pub fn public_of(pkcs8: &[u8]) -> std::io::Result<Vec<u8>> {
    let pair = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8)
        .map_err(|_| std::io::Error::other("the export key is not an Ed25519 key"))?;
    Ok(pair.public_key().as_ref().to_vec())
}

/// A key's id: the first 16 hex digits of its public key's SHA-256.
pub fn id_of(public: &[u8]) -> String {
    use sha2::Digest as _;
    kyubi_fs::hex::encode(&sha2::Sha256::digest(public))[..16].to_owned()
}
