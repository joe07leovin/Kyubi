use super::*;
use crate::keys::StoreKeys;
use std::num::NonZeroU32;

fn limit() -> NonZeroUsize {
    NonZeroUsize::new(1 << 20).unwrap()
}

fn site() -> (tempfile::TempDir, StoreKeys, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let keys = StoreKeys::with_rounds(dir.path().join("store"), NonZeroU32::MIN);
    let ring = dir.path().join("keyring.json");
    (dir, keys, ring)
}

#[test]
fn a_record_is_encrypted_with_the_current_key_and_old_keys_still_open_old_records() {
    let (_dir, keys, path) = site();
    assert!(matches!(
        KeyRing::open_or_create(&path, &keys, limit(), 1),
        Err(KeyError::NoMaster)
    ));
    keys.issue_recovery().unwrap();
    let ring = KeyRing::open_or_create(&path, &keys, limit(), 1).unwrap();
    let old = ring.encrypt(b"edge-a/raw", b"reading 41").unwrap();
    assert_eq!(old.key, 1);
    assert_ne!(old.ciphertext[..10], *b"reading 41");
    assert_eq!(KeyRing::rotate(&path, &keys, limit(), 2).unwrap(), 2);
    let ring = KeyRing::existing(&path, &keys, limit()).unwrap();
    assert_eq!((ring.current(), ring.current_since_ms()), (2, 2));
    let new = ring.encrypt(b"edge-a/raw", b"reading 42").unwrap();
    assert_eq!(new.key, 2);
    assert_eq!(
        &ring.decrypt(b"edge-a/raw", &old).unwrap()[..],
        b"reading 41"
    );
    assert_eq!(
        &ring.decrypt(b"edge-a/raw", &new).unwrap()[..],
        b"reading 42"
    );
    // Two encryptions of one record never share a nonce.
    assert_ne!(
        ring.encrypt(b"x", b"y").unwrap().nonce,
        ring.encrypt(b"x", b"y").unwrap().nonce
    );
}

#[test]
fn changed_bytes_another_place_or_a_missing_key_are_refused_never_guessed() {
    let (_dir, keys, path) = site();
    keys.issue_recovery().unwrap();
    let ring = KeyRing::open_or_create(&path, &keys, limit(), 1).unwrap();
    let sealed = ring.encrypt(b"edge-a/raw", b"reading").unwrap();
    let mut flipped = sealed.clone();
    flipped.ciphertext[0] ^= 1;
    assert!(matches!(
        ring.decrypt(b"edge-a/raw", &flipped),
        Err(KeyError::WrongKey)
    ));
    assert!(matches!(
        ring.decrypt(b"edge-b/raw", &sealed),
        Err(KeyError::WrongKey)
    ));
    let other = Sealed {
        algorithm: if sealed.algorithm == Algorithm::Aes256Gcm {
            Algorithm::Chacha20Poly1305
        } else {
            Algorithm::Aes256Gcm
        },
        ..sealed.clone()
    };
    assert!(matches!(
        ring.decrypt(b"edge-a/raw", &other),
        Err(KeyError::WrongKey)
    ));
    assert!(matches!(
        ring.decrypt(b"edge-a/raw", &Sealed { key: 9, ..sealed }),
        Err(KeyError::MissingKey(9))
    ));
    // Another site's master key does not open this ring.
    let (_other_dir, other_keys, _) = site();
    other_keys.issue_recovery().unwrap();
    assert!(matches!(
        KeyRing::existing(&path, &other_keys, limit()),
        Err(KeyError::WrongKey)
    ));
}

#[test]
fn the_recovery_key_opens_the_data_on_another_machine_and_nothing_else_does() {
    let (dir, keys, path) = site();
    let recovery = keys.issue_recovery().unwrap();
    let ring = KeyRing::open_or_create(&path, &keys, limit(), 1).unwrap();
    let sealed = ring.encrypt(b"edge-a/raw", b"reading").unwrap();
    // A new machine: the ring file came with the data, the master key did not.
    let replacement = StoreKeys::with_rounds(dir.path().join("new-store"), NonZeroU32::MIN);
    assert!(matches!(
        KeyRing::existing(&path, &replacement, limit()),
        Err(KeyError::NoMaster)
    ));
    assert!(matches!(
        KeyRing::restore(&path, &replacement, "0000-0000-0000-0000-0000", limit()),
        Err(KeyError::WrongKey)
    ));
    assert!(matches!(
        KeyRing::restore(&path, &replacement, "not a key", limit()),
        Err(KeyError::Shape)
    ));
    KeyRing::restore(&path, &replacement, &recovery.grouped(), limit()).unwrap();
    let reopened = KeyRing::existing(&path, &replacement, limit()).unwrap();
    assert_eq!(
        &reopened.decrypt(b"edge-a/raw", &sealed).unwrap()[..],
        b"reading"
    );
    // A machine that already holds another master key keeps it.
    let (_o, other, _) = site();
    other.issue_recovery().unwrap();
    assert!(matches!(
        KeyRing::restore(&path, &other, &recovery.grouped(), limit()),
        Err(KeyError::WrongKey)
    ));
}

#[test]
fn the_algorithm_codes_round_trip() {
    for a in [Algorithm::Aes256Gcm, Algorithm::Chacha20Poly1305] {
        assert_eq!(Algorithm::of(a.code()), Some(a));
    }
    assert_eq!(Algorithm::of(0), None);
}
