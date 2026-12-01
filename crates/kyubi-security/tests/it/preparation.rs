//! Protocol-neutral review/state/publication properties; live adapters test reuse.
#![allow(clippy::unwrap_used)]
use kyubi_security::*;
use std::{
    num::{NonZeroU32, NonZeroUsize},
    path::{Path, PathBuf},
};
struct ImportProfile {
    root: PathBuf,
    binding: String,
}
impl CertificateProfile for ImportProfile {
    fn binding(&self) -> String {
        self.binding.clone()
    }
    fn directory(&self) -> &Path {
        &self.root
    }
    fn peer_encoding(&self) -> Encoding {
        Encoding::Pem
    }
    fn peer_target(&self, _material: &Material, _now: i64) -> Result<PathBuf, Error> {
        Ok(self.root.join("approved.pem"))
    }
}
fn preparation(root: &Path) -> Preparation {
    Preparation {
        context: Context {
            adapter: "fixture".into(),
            connection: "instance".into(),
            endpoint: "fixture endpoint".into(),
            config_digest: "revision".into(),
            actor: "reviewer".into(),
            now_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis()
                .try_into()
                .unwrap(),
        },
        limits: Limits {
            certificate_bytes: NonZeroUsize::new(4096).unwrap(),
            validity_days: NonZeroU32::new(1).unwrap(),
        },
        receipts: root.join("receipts"),
    }
}
struct IdentityProfile {
    root: PathBuf,
    fail_after_replacement: bool,
}
impl CertificateProfile for IdentityProfile {
    fn binding(&self) -> String {
        "disposable-client".into()
    }
    fn directory(&self) -> &Path {
        &self.root
    }
    fn identity(&self) -> Option<IdentityPaths> {
        Some(IdentityPaths {
            certificate: self.root.join("client.pem"),
            private_key: self.root.join("client.key"),
            encoding: Encoding::Pem,
        })
    }
    fn generate_identity(&self, _days: NonZeroU32) -> Result<(), Error> {
        std::fs::write(
            self.root.join("client.pem"),
            include_bytes!("../../../kyubi-ingest-json/tests/fixtures/tls/ca.pem"),
        )?;
        std::fs::write(
            self.root.join("client.key"),
            b"disposable fixture; not a real key",
        )?;
        Ok(())
    }
    fn replace_identity(&self, _days: NonZeroU32) -> Result<(), Error> {
        std::fs::write(
            self.root.join("client.pem"),
            include_bytes!("../../../kyubi-ingest-json/tests/fixtures/tls/server.pem"),
        )?;
        if self.fail_after_replacement {
            return Err(Error::Profile("injected failure after effect".into()));
        }
        Ok(())
    }
    fn peer_encoding(&self) -> Encoding {
        Encoding::Pem
    }
    fn peer_target(&self, _material: &Material, _now: i64) -> Result<PathBuf, Error> {
        Err(Error::Unsupported)
    }
}

#[test]
fn identity_creation_replacement_stale_review_and_uncertain_effect_remain_distinct() {
    let temp = tempfile::tempdir().unwrap();
    let profile = IdentityProfile {
        root: temp.path().join("identity"),
        fail_after_replacement: true,
    };
    let engine = preparation(temp.path());
    let create = engine
        .review(&profile, Action::CreateIdentity, None)
        .unwrap();
    assert!(!profile.root.exists());
    engine
        .execute(&profile, Action::CreateIdentity, &create.digest, None)
        .unwrap();
    let original = std::fs::read(profile.root.join("client.pem")).unwrap();
    assert!(matches!(
        engine.review(&profile, Action::CreateIdentity, None),
        Err(Error::Existing)
    ));
    let replace = engine
        .review(&profile, Action::ReplaceIdentity, None)
        .unwrap();
    assert_ne!(replace.digest, create.digest);
    assert!(matches!(
        engine.execute(&profile, Action::ReplaceIdentity, &create.digest, None),
        Err(Error::Stale)
    ));
    assert_eq!(
        std::fs::read(profile.root.join("client.pem")).unwrap(),
        original
    );
    assert!(matches!(
        engine.execute(&profile, Action::ReplaceIdentity, &replace.digest, None),
        Err(Error::Uncertain)
    ));
    assert_ne!(
        std::fs::read(profile.root.join("client.pem")).unwrap(),
        original
    );
    assert!(
        matches!(
            engine.execute(&profile, Action::ReplaceIdentity, &replace.digest, None),
            Err(Error::Stale)
        ),
        "an ambiguous effect is reconciled, never blindly replayed"
    );
}
#[test]
fn bounded_inspection_preserves_bytes_and_handles_empty_pem_without_panicking() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("certificate");
    for bytes in [b"".as_slice(), b"\n \t", b"not a certificate"] {
        std::fs::write(&path, bytes).unwrap();
        let material = Material::read(&path, NonZeroUsize::new(4096).unwrap()).unwrap();
        assert!(material.inspect(Encoding::Pem).is_err());
        assert!(material.inspect(Encoding::Der).is_err());
    }
    std::fs::write(&path, vec![0u8; 4097]).unwrap();
    assert!(matches!(
        Material::read(&path, NonZeroUsize::new(4096).unwrap()),
        Err(Error::Budget)
    ));
    assert_eq!(
        fingerprint(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
#[test]
fn reviewed_import_is_bound_does_not_mutate_source_and_never_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("import.pem");
    let bytes = include_bytes!("../../../kyubi-ingest-json/tests/fixtures/tls/ca.pem");
    std::fs::write(&source, bytes).unwrap();
    let profile = ImportProfile {
        root: dir.path().join("identity"),
        binding: "connection-a".into(),
    };
    let engine = preparation(dir.path());
    let observed =
        ObservedMaterial::capture(&profile, &source, engine.limits.certificate_bytes).unwrap();
    let review = engine
        .review(&profile, Action::TrustServer, Some(&observed))
        .unwrap();
    assert!(!profile.root.exists());
    assert!(matches!(
        engine.execute(&profile, Action::TrustServer, "stale", Some(&observed)),
        Err(Error::Stale)
    ));
    assert!(!profile.root.exists());
    let other = ImportProfile {
        root: profile.root.clone(),
        binding: "connection-b".into(),
    };
    assert!(
        engine
            .review(&other, Action::TrustServer, Some(&observed))
            .is_err()
    );
    engine
        .execute(
            &profile,
            Action::TrustServer,
            &review.digest,
            Some(&observed),
        )
        .unwrap();
    let target = profile.root.join("approved.pem");
    assert_eq!(std::fs::read(&target).unwrap(), bytes);
    assert_eq!(std::fs::read(&source).unwrap(), bytes);
    let material =
        Material::read_pinned(&target, observed.sha256(), engine.limits.certificate_bytes).unwrap();
    let info = material.inspect(Encoding::Pem).unwrap();
    assert!(info[0].is_ca);
    assert!(info[0].require_current(info[0].not_after_ms).is_err());
    std::fs::write(&target, b"previous trust").unwrap();
    assert!(matches!(
        engine.review(&profile, Action::TrustServer, Some(&observed)),
        Err(Error::Existing)
    ));
    assert_eq!(std::fs::read(&target).unwrap(), b"previous trust");
    std::fs::write(&source, b"changed input").unwrap();
    assert!(matches!(
        engine.review(&profile, Action::TrustServer, Some(&observed)),
        Err(Error::Stale)
    ));
}
