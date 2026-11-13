//! One unchanged names-reader contract. Packages supply only their own example
//! bytes and parser; installation, Browse lifecycle and proposal assertions reuse
//! the same implementation for every reader.
#![allow(clippy::unwrap_used)]
use crate::{Extract, Limits};
use kyubi_context::source_names::{Book, Capture, hash};
use kyubi_core::{
    adapter::AdapterManifest,
    adapter_capabilities::{BrowseFactory, SourceDefinition},
    connection_setup::SetupDraft,
    installed_sources::InstalledConnection,
};
use std::path::Path;
/// A package's synthetic, original fixture, not a vendor sample project.
pub struct Fixture<'a> {
    /// Compiled executable under test.
    pub executable: &'static str,
    /// Standard package inventory constructor.
    pub manifest: fn(String, String, u64) -> Result<AdapterManifest, String>,
    /// Source-owned parser, for boundary checks without bypassing Browse proof.
    pub extract: Extract,
    /// Captured package policy.
    pub limits: Limits,
    /// Original complete example export.
    pub original: &'a str,
    /// Source-authored name present in that export.
    pub name: &'static str,
    /// Complete export with all declarations removed.
    pub vanished: &'a str,
}
/// Exercise installed code, literal metadata, malformed/oversize refusal,
/// idempotence, disagreement, changed/vanished names and explicit review only.
pub fn contract(fixture: Fixture<'_>) -> Result<(), String> {
    contract_with_data(fixture, &[])
}
/// Run the unchanged installed-reader contract with reviewed profile replacements.
pub fn contract_with_data(fixture: Fixture<'_>, documents: &[(&str, &str)]) -> Result<(), String> {
    use kyubi_core::adapter_source::SourceFailure;
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let candidate = root.path().join("candidate");
    kyubi_config::packages::qualification::native_candidate_with_data(
        &candidate,
        Path::new(fixture.executable),
        |path, hash, bytes| {
            let mut manifest = (fixture.manifest)(path, hash, bytes)?;
            if !documents.is_empty() {
                manifest.implementation_version = Some(manifest.version.clone());
                manifest.version.push_str("-site-profile");
            }
            Ok(manifest)
        },
        documents,
    )?;
    let installed = kyubi_config::packages::qualification::install_candidate(
        &root.path().join("state"),
        &candidate,
    )?;
    let policy = kyubi_config::bootstrap_policy().map_err(|e| e.to_string())?;
    let source_policy = kyubi_config::input::parse_toml(kyubi_config::installed_sources::DEFAULTS)
        .map_err(|e| e.to_string())?;
    let manifest = &installed.package.manifest;
    let settings = SetupDraft {
        adapter: manifest.id.clone(),
        values: manifest
            .setup
            .fields
            .iter()
            .map(|f| (f.id.clone(), f.default.clone().unwrap_or_default()))
            .collect(),
    };
    let mut definition = SourceDefinition {
        connection: InstalledConnection {
            resource: manifest.resources,
            id: "file-reader".into(),
            adapter: manifest.id.clone(),
            version: manifest.version.clone(),
            digest: installed.package.digest,
            runtime: None,
            enabled: true,
            settings,
            channels: vec![],
            policy: source_policy,
        },
        runtime_profile: None,
        security: policy.security,
    };
    let factory = kyubi_source_process::conformance::installed_factory(
        installed.state,
        kyubi_core::EdgeId::new("names-fixture").map_err(|e| e.to_string())?,
        policy,
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let mut observe =
        |text: &str| -> Result<Vec<kyubi_core::adapter_capabilities::DiscoveredChannel>, String> {
            definition.connection.settings.values.insert(
                "document".into(),
                serde_json::to_string(text).map_err(|e| e.to_string())?,
            );
            runtime.block_on(async {
                let mut session = factory
                    .browse(&definition)
                    .await
                    .map_err(|e| format!("Opening installed reader: {e:?}"))?;
                let mut points = Vec::new();
                let mut next = None;
                loop {
                    let page = session
                        .page(next)
                        .await
                        .map_err(|e| format!("Browsing installed reader: {e:?}"))?;
                    points.extend(page.channels.into_iter().map(|(_, p)| p));
                    next = page.next;
                    if next.is_none() {
                        break;
                    }
                }
                session.close().await.map_err(|e| e.to_string())?;
                Ok(points)
            })
        };
    let original = observe(fixture.original)?;
    if original.first().is_none_or(|p| p.name != fixture.name) {
        return Err("Installed Browse lost the original source name".into());
    }
    if original
        .first()
        .and_then(|p| p.hints.names.as_ref())
        .and_then(|m| m.comment.as_deref())
        != Some("Feed flow")
    {
        return Err("Literal source comment did not survive Browse".into());
    }
    let renamed = fixture.original.replace(fixture.name, "ChangedSourceName");
    let changed = observe(&renamed)?;
    let disagreement_text = fixture
        .original
        .replace("Feed flow", "Other source comment");
    let disagreement = observe(&disagreement_text)?;
    let vanished = observe(fixture.vanished)?;
    if !vanished.is_empty() {
        return Err("Vanished source still declares points".into());
    }
    let mut book = Book::default();
    let capture = |source: &str, text: &str, points| Capture {
        source: source.into(),
        device: "plc".into(),
        digest: hash(text.as_bytes()).to_string(),
        points,
        complete: true,
    };
    assert!(book.add(capture("a", fixture.original, original.clone())));
    assert!(
        !book.add(capture("a", fixture.original, original.clone())),
        "Repeated evidence changed proposals"
    );
    book.add(capture("b", &disagreement_text, disagreement.clone()));
    assert_eq!(
        original[0].channel.address, disagreement[0].channel.address,
        "Disagreement must refer to the same address"
    );
    assert_eq!(
        book.proposals().len(),
        original.len() + disagreement.len(),
        "One source won a disagreement"
    );
    book.add(capture("a", &renamed, changed.clone()));
    assert!(
        book.proposals().iter().any(|p| p.changed || p.vanished),
        "Rename was not a new proposal"
    );
    book.add(capture("a", fixture.vanished, vanished));
    assert!(
        book.proposals().iter().any(|p| p.vanished),
        "Vanished source name was dropped"
    );
    let roundtrip: Book =
        serde_json::from_slice(&serde_json::to_vec(&book).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    assert_eq!(
        roundtrip.proposals().len(),
        book.proposals().len(),
        "Old evidence became unreadable"
    );
    assert!(
        !book.candidates().is_empty(),
        "Name/comment candidate pairs disappeared"
    );
    let tiny = Limits {
        document_bytes: std::num::NonZeroUsize::new(1).unwrap(),
        ..fixture.limits
    };
    assert!(
        matches!(
            (fixture.extract)(fixture.original, tiny),
            Err(SourceFailure::Budget)
        ),
        "Oversized document not refused with budget cause"
    );
    assert!(
        (fixture.extract)("<broken", fixture.limits).is_err(),
        "Malformed layout accepted"
    );
    // The reader never receives a filesystem write capability. The shared host
    // delivers exact UTF-8; native parsing refuses unsupported layouts/encodings.
    assert!((fixture.extract)("\0\u{feff}not a document", fixture.limits).is_err());
    Ok(())
}
