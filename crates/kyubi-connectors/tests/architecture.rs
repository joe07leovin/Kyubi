//! Enforces the hexagonal dependency rule from the project working rules and ADR 0001.
//!
//! Only normal (non-dev, non-build) dependencies count: tests may use tokio
//! and fakes freely.

// Test-only file: a failing metadata call should fail the test loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use cargo_metadata::{DependencyKind, Metadata, MetadataCommand, Package, PackageId};

const CORE: &str = "kyubi-core";

/// Where a crate sits in the core family (docs/designs/core-split.md, Target).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tier {
    /// The contract itself: depends on no workspace crate.
    Contract,
    /// A leaf split out of the core: depends on the core only.
    Leaf,
    /// The adapter contract: the core and leaves; features may use it.
    Adapter,
    /// A feature crate: the core, leaves, and only the declared feature uses.
    Feature,
}

/// The core family: kyubi-core and the crates split out of it, each with its tier. Where a rule
/// here admits kyubi-core, it admits these as well, but only the ones a crate really uses; no
/// other crate is admitted that way. A crate is added here in the commit that moves it out.
const CORE_FAMILY: &[(&str, Tier)] = &[
    (CORE, Tier::Contract),
    ("kyubi-business", Tier::Feature),
    ("kyubi-observation-contract", Tier::Leaf),
    ("kyubi-command-contract", Tier::Feature),
    ("kyubi-rules-contract", Tier::Feature),
    ("kyubi-context-contract", Tier::Feature),
    ("kyubi-history-contract", Tier::Feature),
    ("kyubi-history", Tier::Feature),
    ("kyubi-retry", Tier::Leaf),
    ("kyubi-presentation", Tier::Leaf),
    ("kyubi-credentials", Tier::Leaf),
    ("kyubi-adapter-contract", Tier::Adapter),
];

/// Feature -> feature uses that are allowed, one way (design, Step 2: business -> commands).
/// A pair joins this list in the commit that splits both crates out.
const FEATURE_USES: &[(&str, &str)] = &[
    ("kyubi-business", "kyubi-command-contract"),
    ("kyubi-history", "kyubi-history-contract"),
];

/// Core modules that are the contract and stay (design, Groups: "core (stays)").
const CORE_CONTRACT_MODULES: [&str; 21] = [
    "alarm",
    "chain",
    "channel",
    "encoding",
    "envelope",
    "error",
    "event",
    "gap",
    "id",
    "import",
    "kinds",
    "log",
    "measurement",
    "ports",
    "reading",
    "record",
    "source_lifecycle",
    "source_position",
    "testing",
    "time",
    "translation",
];

/// Contract files that must name no feature (design, Rules 1).
const CONTRACT_FILES: [&str; 3] = ["record.rs", "ports.rs", "envelope.rs"];

/// Words that name a feature group; matched case-insensitively anywhere in a contract file.
const FEATURE_WORDS: [&str; 19] = [
    "access",
    "adapter",
    "alarm",
    "appearance",
    "backfill",
    "business",
    "command",
    "context",
    "credential",
    "import",
    "kokonoe",
    "lifecycle",
    "mapping",
    "operation",
    "presentation",
    "recovery",
    "retry",
    "rule",
    "runtime",
];

/// (file, word) pairs a contract file still names. May only shrink.
const STILL_NAMED: &[(&str, &str)] = &[
    ("record.rs", "access"),
    ("record.rs", "lifecycle"),
    ("record.rs", "mapping"),
    ("record.rs", "rule"),
    ("ports.rs", "access"),
    ("ports.rs", "adapter"),
    ("ports.rs", "alarm"),
    ("ports.rs", "backfill"),
    ("ports.rs", "import"),
    ("ports.rs", "mapping"),
    ("ports.rs", "rule"),
    ("ports.rs", "runtime"),
    ("envelope.rs", "adapter"),
    ("envelope.rs", "backfill"),
];

/// Lines of Rust in kyubi-core/src, sub-folders included, without the test support kit
/// (`testing.rs`, `testing/`: fixtures other crates' tests use, not the contract). Set just
/// above the contract (6,093 lines on 2026-11-22; it was 8,000 with the kit counted); it may only
/// go down. Over it needs a brief.
const CORE_LINES_CAP: usize = 6_100;
const BIN: &str = "kyubi-bin";
/// The base program every profile carries; optional roles join it through its role port.
const BASE: &str = "kyubi-base";
/// The host around the program: the service managers and the self-updater.
const HOST: &str = "kyubi-host";
/// Ask: the shared sentence-to-draft service every role uses.
const ASK: &str = "kyubi-ask";
const FS: &str = "kyubi-fs";
const SECURITY: &str = "kyubi-security";
const CONFIG: &str = "kyubi-config";
const INTEGRATION: &str = "kyubi-integration";
const PROCESS: &str = "kyubi-process";
const CONTEXT: &str = "kyubi-context";
const CLR: &str = "kyubi-clr";
const NAMES: &str = "kyubi-names";
const BENCH: &str = "kyubi-context-bench";
const SINK: &str = "kyubi-sink-process";
const SINK_DATA: &str = "kyubi-sql-sink";
/// The context capability for delivery packages (declaration, versions, context documents).
const SINK_CONTEXT: &str = "kyubi-sink-context";
const PLANT_SOURCE: &str = "kyubi-plant-source";
const PUSH_SOURCE: &str = "kyubi-push-source";
const COMMAND: &str = "kyubi-command";
/// The shared protocol layer: usable by every adapter and installed package.
const PROTOCOL: &str = "kyubi-protocol";
/// The gateway's package pipe (write drivers and command intake as packages).
const WRITE_PROCESS: &str = "kyubi-write-process";
/// Generic crates: core basics, source and destination hosts, the push and
/// poll families, the gateway and its command layer, the base program. They
/// depend on no protocol layer, codec or package; protocols reach them only as
/// installed packages through their ports.
const GENERIC: [&str; 19] = [
    CORE,
    FS,
    SECURITY,
    PROCESS,
    CONFIG,
    CONTEXT,
    CLR,
    NAMES,
    INTEGRATION,
    SINK,
    SINK_DATA,
    "kyubi-source-process",
    PLANT_SOURCE,
    PUSH_SOURCE,
    COMMAND,
    WRITE_PROCESS,
    "kyubi-gateway",
    BIN,
    BASE,
];
/// What the protocol layer and the codec crates may build on.
const INFRASTRUCTURE: [&str; 4] = [CORE, FS, SECURITY, PROCESS];
const NEW: [&str; 34] = [
    "kyubi-register-map",
    "kyubi-promotion",
    // The published layout's spellings (MQTT output, generator); the schema preview writes
    // through the CLR (hole 60).
    "kyubi-payload",
    "kyubi-schema-choices",
    "kyubi-strict",
    "kyubi-context-hub",
    "kyubi-syntax",
    "kyubi-output-mapping",
    "kyubi-formula",
    "kyubi-expr",
    "kyubi-data-sql",
    "kyubi-templates",
    "kyubi-generator",
    // Where things sit and how ties run, for every renderer (docs/designs/drawing-engine.md).
    "kyubi-drawing",
    // One answer to anything Kyubi proposes (docs/designs/decision-engine.md).
    "kyubi-decisions",
    "kyubi-health",
    "kyubi-profiler",
    "kyubi-trend",
    "kyubi-documents",
    "kyubi-screen-reads",
    "kyubi-learning",
    "kyubi-opcua-common",
    "kyubi-opcua-write",
    "kyubi-command-mqtt",
    "kyubi-sandbox",
    "kyubi-command-inbox",
    "kyubi-gateway",
    "kyubi-engine-api",
    "kyubi-front-door",
    "kyubi-rules-lang",
    "kyubi-rules-engine",
    "kyubi-nexo",
    // One writer per site: the lease and its witnesses (audit N02).
    "kyubi-lease",
    // The lease contract a witness package serves (audit N02), with no protocol in it.
    "kyubi-lease-contract",
];
const ADAPTERS: &[&str] = &[
    "kyubi-wal",
    "kyubi-parquet",
    "kyubi-connectors",
    "kyubi-ingest-json",
    "kyubi-source-process",
    "kyubi-mapping-csv",
    "kyubi-mapping-xlsx",
    "kyubi-mqtt",
    "kyubi-tui",
    "kyubi-fins",
    "kyubi-iec104",
    "kyubi-kafka",
];

/// Crates core must never pull in, directly or transitively.
/// Matched as exact names or as a prefix followed by `-`.
const BANNED_IN_CORE: [&str; 14] = [
    "rusqlite",
    "libsqlite3-sys",
    "tokio",
    "anyhow",
    "async-opcua",
    "opcua",
    "tokio-modbus",
    "paho-mqtt",
    "rumqttc",
    "prost",
    "axum",
    "hyper",
    "reqwest",
    "mio",
];

fn metadata() -> Metadata {
    MetadataCommand::new()
        .exec()
        .expect("cargo metadata failed")
}

fn workspace_packages(meta: &Metadata) -> HashMap<String, &Package> {
    meta.workspace_packages()
        .into_iter()
        .map(|p| (p.name.to_string(), p))
        .collect()
}

fn installed_package(package: &Package) -> bool {
    package.metadata["kyubi"]["package"].as_bool() == Some(true)
}

/// An optional role of the program, marked in its own manifest; never listed here.
fn role_package(package: &Package) -> bool {
    package.metadata["kyubi"]["role"].as_bool() == Some(true)
}

/// The protocol family a crate declares as data (`[package.metadata.kyubi] family`).
fn family(package: &Package) -> Option<&str> {
    package.metadata["kyubi"]["family"].as_str()
}

/// A codec crate: a library declaring a family that is not itself an installed package.
fn codec(package: &Package) -> bool {
    family(package).is_some() && !installed_package(package)
}

/// The shared protocol layer and the codecs of `package`'s own family.
fn protocol_tiers(package: &Package, workspace: &HashMap<String, &Package>) -> BTreeSet<String> {
    let mut tiers = BTreeSet::from([PROTOCOL.to_owned()]);
    tiers.extend(
        workspace
            .iter()
            .filter(|(_, other)| codec(other) && family(other) == family(package))
            .filter(|_| family(package).is_some())
            .map(|(name, _)| name.clone()),
    );
    tiers
}

// Optional helpers are excluded only when enabled solely by the explicit
// test-support feature, never by a default or production feature alias.
fn test_support_only(package: &Package, dependency: &cargo_metadata::Dependency) -> bool {
    let name = dependency.rename.as_ref().unwrap_or(&dependency.name);
    let marker = format!("dep:{name}");
    dependency.optional
        && package
            .features
            .get("test-support")
            .is_some_and(|values| values.contains(&marker))
        && !package.features.iter().any(|(feature, values)| {
            feature != "test-support"
                && values.iter().any(|v| {
                    v == &marker || v == "test-support" || v.starts_with(&format!("{name}/"))
                })
        })
}

/// Names of workspace crates that `package` depends on as normal dependencies, with every
/// core-family crate it uses counted as kyubi-core: a rule that admits the core admits the
/// crates split out of it, only those the crate uses, and nothing else.
fn normal_workspace_deps(
    package: &Package,
    workspace: &HashMap<String, &Package>,
) -> BTreeSet<String> {
    fold_core_family(raw_workspace_deps(package, workspace))
}

fn in_core_family(name: &str) -> bool {
    CORE_FAMILY.iter().any(|(member, _)| *member == name)
}

fn fold_core_family(names: BTreeSet<String>) -> BTreeSet<String> {
    names
        .into_iter()
        .map(|name| {
            if in_core_family(&name) {
                CORE.to_owned()
            } else {
                name
            }
        })
        .collect()
}

/// Names of workspace crates that `package` depends on as normal dependencies, as declared.
fn raw_workspace_deps(
    package: &Package,
    workspace: &HashMap<String, &Package>,
) -> BTreeSet<String> {
    package
        .dependencies
        .iter()
        .filter(|d| {
            d.kind == DependencyKind::Normal
                && workspace.contains_key(&d.name)
                && !test_support_only(package, d)
        })
        .map(|d| d.name.clone())
        .collect()
}

/// Every package reachable from `root` through normal dependencies only.
fn normal_closure(meta: &Metadata, root: &PackageId) -> BTreeSet<String> {
    let resolve = meta
        .resolve
        .as_ref()
        .expect("metadata has no resolve graph");
    let nodes: HashMap<&PackageId, _> = resolve.nodes.iter().map(|n| (&n.id, n)).collect();
    let names: HashMap<&PackageId, String> = meta
        .packages
        .iter()
        .map(|p| (&p.id, p.name.to_string()))
        .collect();

    let mut seen = HashSet::new();
    let mut stack = vec![root];
    let mut closure = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        for dep in &nodes[id].deps {
            if dep
                .dep_kinds
                .iter()
                .any(|k| k.kind == DependencyKind::Normal)
            {
                closure.insert(names[&dep.pkg].clone());
                stack.push(&dep.pkg);
            }
        }
    }
    closure
}

fn is_banned(name: &str) -> bool {
    BANNED_IN_CORE
        .iter()
        .any(|b| name == *b || name.starts_with(&format!("{b}-")))
}

#[test]
fn workspace_has_the_expected_crates() {
    let meta = metadata();
    let workspace = workspace_packages(&meta);
    let names: BTreeSet<String> = workspace
        .iter()
        .filter(|(_, package)| {
            !installed_package(package) && !role_package(package) && !codec(package)
        })
        .map(|(name, _)| name.clone())
        .collect();
    let mut expected: BTreeSet<String> = ADAPTERS
        .iter()
        .chain([
            &CORE,
            &BIN,
            &BASE,
            &HOST,
            &ASK,
            &FS,
            &COMMAND,
            &SECURITY,
            &CONFIG,
            &INTEGRATION,
            &PROCESS,
            &CONTEXT,
            &CLR,
            &NAMES,
            &BENCH,
            &SINK,
            &SINK_DATA,
            &SINK_CONTEXT,
            &ENGINE_CORE,
            &COLLECTOR,
            &PLANT_SOURCE,
            &PUSH_SOURCE,
            &PACKAGE,
            &PROTOCOL,
            &WRITE_PROCESS,
        ])
        .chain(NEW.iter())
        .chain(CORE_FAMILY.iter().map(|(member, _)| member))
        .map(|s| s.to_string())
        .collect();
    expected.retain(|name| !installed_package(workspace[name]));
    assert_eq!(
        names, expected,
        "update this test when crates are added or renamed"
    );
}

#[test]
fn core_depends_on_no_workspace_crate() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let deps = raw_workspace_deps(ws[CORE], &ws);
    assert!(deps.is_empty(), "{CORE} must not depend on {deps:?}");
}

#[test]
fn onboarding_application_depends_only_on_core() {
    let meta = metadata();
    let workspace = workspace_packages(&meta);
    assert_eq!(
        normal_workspace_deps(workspace[INTEGRATION], &workspace),
        BTreeSet::from([CORE.to_owned()])
    );
    let closure = normal_closure(&meta, &workspace[INTEGRATION].id);
    assert!(
        !closure.iter().any(|name| is_banned(name)),
        "application cannot own I/O or protocol libraries"
    );
}

#[test]
fn process_lifecycle_utility_has_no_domain_or_adapter_dependency() {
    let meta = metadata();
    let workspace = workspace_packages(&meta);
    assert_eq!(
        normal_workspace_deps(workspace[PROCESS], &workspace),
        BTreeSet::from([FS.to_owned()])
    );
    // The strict loader for files a person edits is a leaf: it depends on no workspace crate,
    // so the context crate taking it adds no domain or adapter dependency.
    assert_eq!(
        normal_workspace_deps(workspace["kyubi-strict"], &workspace),
        BTreeSet::new()
    );
    assert_eq!(
        normal_workspace_deps(workspace[CONTEXT], &workspace),
        BTreeSet::from([CORE.to_owned(), FS.to_owned(), "kyubi-strict".to_owned()])
    );
    assert_eq!(
        normal_workspace_deps(workspace[NAMES], &workspace),
        BTreeSet::from([
            CORE.to_owned(),
            PROCESS.to_owned(),
            "kyubi-source-process".to_owned()
        ])
    );
    assert_eq!(
        normal_workspace_deps(workspace[SINK], &workspace),
        BTreeSet::from([CORE.to_owned(), FS.to_owned(), PROCESS.to_owned(),])
    );
}

#[test]
fn adapters_depend_only_on_core_and_the_leaf_filesystem_utility() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    for &adapter in ADAPTERS {
        let deps = normal_workspace_deps(ws[adapter], &ws);
        // Every reader speaks through the shared translation port (its own ports only).
        let mut allowed = BTreeSet::from([CORE.to_string(), CLR.to_string()]);
        // The two named protocol tiers: the shared layer, and its own family's codecs.
        allowed.extend(protocol_tiers(ws[adapter], &ws));
        // The shared package runtime (start-up, manifest output, exit): a leaf with no feature.
        allowed.insert(PACKAGE.into());
        if matches!(adapter, "kyubi-wal" | "kyubi-mqtt") {
            allowed.insert(FS.to_string());
        }
        if adapter == "kyubi-connectors" {
            // The package executable uses the neutral framing/server mechanism;
            // this does not give it the engine or WAL (task 003/004).
            allowed.insert("kyubi-source-process".into());
            allowed.insert("kyubi-opcua-common".into());
            allowed.insert(FS.into());
            allowed.insert(SECURITY.into());
        }
        if adapter == "kyubi-ingest-json" {
            allowed.insert(SECURITY.into());
            allowed.insert(FS.into());
            allowed.insert(PROCESS.into());
        }
        if adapter == "kyubi-source-process" {
            allowed.insert(PROCESS.into());
        }
        if matches!(
            adapter,
            "kyubi-mapping-csv" | "kyubi-mapping-xlsx" | "kyubi-mqtt" | "kyubi-tui"
        ) {
            allowed.insert(CONTEXT.into());
        }
        if adapter == "kyubi-mqtt" {
            // Broker certificate files go through the shared bounded reader; the message itself
            // has one home, the pure payload crate.
            allowed.extend([
                "kyubi-payload".into(),
                PROCESS.into(),
                SINK.into(),
                SINK_CONTEXT.into(),
                SECURITY.into(),
            ]);
        }
        if matches!(adapter, "kyubi-fins" | "kyubi-iec104") {
            allowed.extend(["kyubi-source-process".into(), FS.into()]);
        }
        if adapter == "kyubi-iec104" {
            allowed.insert(SECURITY.into());
        }
        if adapter == "kyubi-kafka" {
            // A reading goes out as the JSON body its edge schema describes, written by the one
            // readings layout every native destination package writes from (webhook, InfluxDB):
            // SINK_DATA, which every package may use (hole 47).
            allowed.extend([SINK.into(), SINK_CONTEXT.into(), SINK_DATA.into()]);
        }
        if adapter == "kyubi-tui" {
            // The draft is saved through the one safe-save (R2).
            allowed.insert(FS.into());
        }
        assert!(
            deps.is_subset(&allowed),
            "{adapter} may depend only on {CORE}, found {deps:?}"
        );
    }
}

#[test]
fn installed_packages_are_discovered_and_depend_only_on_ports_and_leaf_infrastructure() {
    let metadata = metadata();
    let workspace = workspace_packages(&metadata);
    let mut allowed = BTreeSet::from(
        [
            CORE,
            FS,
            SECURITY,
            PROCESS,
            CONTEXT,
            CLR,
            NAMES,
            // Neutral capability/value ports; this does not admit a central engine or HTTP server.
            "kyubi-engine-api",
            // The published message's pure home (no I/O of its own).
            "kyubi-payload",
            // Shared page delivery/intake framework used by the business starter.
            "kyubi-ingest-json",
            "kyubi-source-process",
            SINK,
            SINK_DATA,
            SINK_CONTEXT,
            PLANT_SOURCE,
            PUSH_SOURCE,
            // The shared package runtime: start-up, manifest output, exit (leaf, no feature).
            PACKAGE,
            // The gateway's package pipe, for write and intake packages; the write port they
            // implement is the command contract's.
            "kyubi-command-contract",
            WRITE_PROCESS,
            // The lease frame contract a witness package serves to the write gateway (audit
            // N02), as the command contract is for write packages.
            "kyubi-lease-contract",
        ]
        .map(str::to_owned),
    );
    let family_ports = BTreeSet::from([
        CORE.to_owned(),
        PROCESS.to_owned(),
        CLR.to_owned(),
        "kyubi-source-process".to_owned(),
    ]);
    for family in [PLANT_SOURCE, PUSH_SOURCE] {
        let dependencies = normal_workspace_deps(workspace[family], &workspace);
        assert!(
            dependencies.is_subset(&family_ports),
            "Source family {family} crosses its ports: {dependencies:?}"
        );
    }
    // A shared package library may itself reuse another shared library. Start at
    // the allowed leaves and admit each layer only after all its dependencies pass.
    let libraries: Vec<_> = workspace
        .iter()
        .filter(|(_, package)| {
            installed_package(package) && !package.targets.iter().any(|target| target.is_bin())
        })
        .map(|(name, package)| (name, normal_workspace_deps(package, &workspace)))
        .collect();
    loop {
        let previous = allowed.len();
        for (name, dependencies) in &libraries {
            if dependencies.is_subset(&allowed) {
                allowed.insert((*name).clone());
            }
        }
        if allowed.len() == previous {
            break;
        }
    }
    for (name, package) in &workspace {
        if installed_package(package) && package.targets.iter().any(|target| target.is_bin()) {
            let dependencies = normal_workspace_deps(package, &workspace);
            let mut allowed = allowed.clone();
            allowed.extend(protocol_tiers(package, &workspace));
            assert!(
                dependencies.is_subset(&allowed),
                "Installed package {name} crosses its ports: {dependencies:?}"
            );
        }
    }
}

#[test]
fn protocol_layer_is_a_library_on_core_infrastructure_only() {
    let metadata = metadata();
    let workspace = workspace_packages(&metadata);
    let protocol = workspace[PROTOCOL];
    let dependencies = normal_workspace_deps(protocol, &workspace);
    let allowed = BTreeSet::from(INFRASTRUCTURE.map(str::to_owned));
    assert!(
        dependencies.is_subset(&allowed),
        "{PROTOCOL} crosses into {dependencies:?}"
    );
    assert!(
        protocol.targets.iter().all(|t| t.is_lib()) && !installed_package(protocol),
        "{PROTOCOL} is a library only"
    );
    assert!(
        family(protocol).is_none(),
        "{PROTOCOL} belongs to no family"
    );
    let closure = normal_closure(&metadata, &protocol.id);
    assert!(
        !closure.iter().any(|name| {
            workspace
                .get(name)
                .is_some_and(|p| codec(p) || installed_package(p))
        }),
        "{PROTOCOL} reaches a codec or package: {closure:?}"
    );
}

#[test]
fn codecs_are_libraries_on_infrastructure_and_protocol_used_only_by_their_family() {
    let metadata = metadata();
    let workspace = workspace_packages(&metadata);
    let mut allowed = BTreeSet::from(INFRASTRUCTURE.map(str::to_owned));
    allowed.insert(PROTOCOL.to_owned());
    let codecs: BTreeSet<&String> = workspace
        .iter()
        .filter(|(_, p)| codec(p))
        .map(|(name, _)| name)
        .collect();
    assert!(
        codecs.contains(&"kyubi-sparkplug".to_owned()),
        "the Sparkplug codec declares its family"
    );
    for name in &codecs {
        let package = workspace[name.as_str()];
        let dependencies = normal_workspace_deps(package, &workspace);
        assert!(
            dependencies.is_subset(&allowed),
            "codec {name} crosses into {dependencies:?}"
        );
        assert!(
            package.targets.iter().all(|t| t.is_lib()),
            "codec {name} is a library only"
        );
    }
    for (user, package) in &workspace {
        for dependency in normal_workspace_deps(package, &workspace) {
            if codecs.contains(&dependency) {
                assert_eq!(
                    family(package),
                    family(workspace[dependency.as_str()]),
                    "{user} uses codec {dependency} outside its family"
                );
                assert!(
                    installed_package(package) || ADAPTERS.contains(&user.as_str()),
                    "only packages and adapters use codec {dependency}, not {user}"
                );
            }
        }
    }
}

#[test]
fn generic_crates_depend_on_no_protocol_codec_or_package() {
    let metadata = metadata();
    let workspace = workspace_packages(&metadata);
    // The program's roles hold code that was inside the generic program; they stay generic.
    let roles = workspace
        .iter()
        .filter(|(_, package)| role_package(package))
        .map(|(name, _)| name.as_str());
    let core_family = CORE_FAMILY.iter().map(|(member, _)| *member);
    for name in GENERIC.into_iter().chain(core_family).chain(roles) {
        let package = workspace[name];
        assert!(
            !installed_package(package) && family(package).is_none(),
            "{name} is generic: it declares no package or family"
        );
        let protocol: BTreeSet<String> = normal_workspace_deps(package, &workspace)
            .into_iter()
            .filter(|dependency| {
                let other = workspace[dependency.as_str()];
                dependency == PROTOCOL
                    || codec(other)
                    || installed_package(other)
                    || family(other).is_some()
            })
            .collect();
        assert!(
            protocol.is_empty(),
            "generic {name} depends on protocol, codec or package crates {protocol:?}"
        );
    }
}

#[test]
fn no_adapter_or_package_depends_on_another_adapter_or_package() {
    let metadata = metadata();
    let workspace = workspace_packages(&metadata);
    // An executable adapter or package; shared code lives in a library both use.
    let executable = |package: &Package| {
        (installed_package(package) || ADAPTERS.contains(&package.name.as_str()))
            && package.targets.iter().any(|target| target.is_bin())
    };
    for (name, package) in &workspace {
        let crossing: BTreeSet<String> = normal_workspace_deps(package, &workspace)
            .into_iter()
            .filter(|dependency| executable(workspace[dependency.as_str()]))
            .collect();
        assert!(
            crossing.is_empty(),
            "{name} depends on adapter or package executables {crossing:?}; move the shared code into a library crate"
        );
    }
}

#[test]
fn translation_core_depends_only_on_existing_ports_context_and_leaf_infrastructure() {
    let metadata = metadata();
    let workspace = workspace_packages(&metadata);
    let dependencies = normal_workspace_deps(workspace[CLR], &workspace);
    let allowed = BTreeSet::from([CORE, CONTEXT, PROCESS, FS].map(str::to_owned));
    assert!(
        dependencies.is_subset(&allowed),
        "Translation core crosses its ports: {dependencies:?}"
    );
}

#[test]
fn core_pulls_in_no_runtime_io_or_protocol_crate() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    for (member, _) in CORE_FAMILY {
        let closure = normal_closure(&meta, &ws[*member].id);
        let banned: Vec<&String> = closure.iter().filter(|n| is_banned(n)).collect();
        assert!(
            banned.is_empty(),
            "{member} transitively depends on {banned:?}"
        );
    }
}

#[test]
fn only_bin_depends_on_anyhow() {
    let meta = metadata();
    for package in meta.workspace_packages() {
        // The program is the base, its roles and the crate that registers them: the code the
        // one composition crate held before the roles moved out of it.
        if matches!(
            package.name.as_str(),
            BIN | BASE | COLLECTOR | HOST | "kyubi-gateway" | BENCH
        ) || role_package(package)
        {
            continue;
        }
        let uses_anyhow = package
            .dependencies
            .iter()
            .any(|d| d.kind == DependencyKind::Normal && d.name == "anyhow");
        assert!(
            !uses_anyhow,
            "{} must use thiserror, not anyhow",
            package.name
        );
    }
}

/// The base depends on no role, a role depends on no other role (only on the base's port and
/// shared libraries), and only the program crate registers roles.
#[test]
fn the_base_names_no_role_and_roles_never_depend_on_each_other() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let roles: BTreeSet<String> = ws
        .iter()
        .filter(|(_, p)| role_package(p))
        .map(|(name, _)| name.clone())
        .collect();
    assert!(!roles.is_empty(), "no package is marked as a role");
    let base = normal_closure(&meta, &ws[BASE].id);
    let leaked: Vec<_> = roles.iter().filter(|r| base.contains(*r)).collect();
    assert!(leaked.is_empty(), "{BASE} depends on role {leaked:?}");
    for role in &roles {
        let closure = normal_closure(&meta, &ws[role.as_str()].id);
        assert!(
            closure.contains(BASE),
            "{role} does not join through {BASE}"
        );
        let others: Vec<_> = roles.iter().filter(|r| closure.contains(*r)).collect();
        assert!(others.is_empty(), "{role} depends on role {others:?}");
    }
    for package in ws.values() {
        if package.name.as_str() == BIN {
            continue;
        }
        let users: Vec<_> = normal_workspace_deps(package, &ws)
            .into_iter()
            .filter(|d| roles.contains(d))
            .collect();
        assert!(
            users.is_empty(),
            "{} depends on role {users:?}",
            package.name
        );
    }
}

#[test]
fn ban_list_matches_names_and_families() {
    assert!(is_banned("tokio"));
    assert!(is_banned("tokio-util"));
    assert!(is_banned("async-opcua-client"));
    assert!(!is_banned("tokio_like"));
    assert!(!is_banned("sha2"));
}

#[test]
fn filesystem_utility_is_a_leaf() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    assert!(normal_workspace_deps(ws[FS], &ws).is_empty());
}

#[test]
fn configuration_adapter_depends_inward_and_never_on_protocols_or_ui() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    assert_eq!(
        normal_workspace_deps(ws[CONFIG], &ws),
        BTreeSet::from([CORE.into(), FS.into()])
    );
    assert!(!normal_closure(&meta, &ws[CORE].id).contains(CONFIG));
}

#[test]
fn shared_security_has_no_protocol_runtime_or_adapter_dependency() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    assert_eq!(
        normal_workspace_deps(ws[SECURITY], &ws),
        BTreeSet::from([CORE.into(), FS.into()])
    );
    let closure = normal_closure(&meta, &ws[SECURITY].id);
    assert!(closure.iter().all(|name| !is_banned(name)));
    assert!(ADAPTERS.iter().all(|name| !closure.contains(*name)));
    assert!(!normal_closure(&meta, &ws[CORE].id).contains(SECURITY));
}

#[test]
fn command_application_uses_only_core_and_has_no_runtime_or_protocol_dependency() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    assert_eq!(
        normal_workspace_deps(ws[COMMAND], &ws),
        BTreeSet::from([CORE.to_string()])
    );
    let direct: BTreeSet<_> = ws[COMMAND]
        .dependencies
        .iter()
        .filter(|d| d.kind == DependencyKind::Normal)
        .map(|d| {
            if in_core_family(&d.name) {
                CORE
            } else {
                d.name.as_str()
            }
        })
        .collect();
    assert_eq!(
        direct,
        BTreeSet::from([CORE, "thiserror"]),
        "keep protocol/runtime dependencies behind adapters"
    );
    let closure = normal_closure(&meta, &ws[COMMAND].id);
    assert!(
        closure.iter().all(|name| !is_banned(name)),
        "application acquired runtime/protocol I/O: {closure:?}"
    );
    assert!(ADAPTERS.iter().all(|name| !closure.contains(*name)));
}

#[test]
fn existing_read_process_and_adapters_cannot_pull_in_command_write_ports() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    for name in ADAPTERS.iter().copied().chain([BIN]) {
        assert!(
            !normal_closure(&meta, &ws[name].id).contains(COMMAND),
            "{name} gained a dependency on gateway write capability"
        );
    }
}

#[test]
fn new_adapters_are_separate_and_address_types_are_a_leaf() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let common = ws["kyubi-opcua-common"];
    assert_eq!(
        normal_workspace_deps(common, &ws),
        BTreeSet::from([CORE.into()])
    );
    let normal: Vec<_> = common
        .dependencies
        .iter()
        .filter(|d| d.kind == DependencyKind::Normal)
        .collect();
    let required: BTreeSet<_> = normal
        .iter()
        .filter(|d| !d.optional)
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(required, BTreeSet::from(["async-opcua-types", "thiserror"]));
    let optional: BTreeSet<_> = normal
        .iter()
        .filter(|d| d.optional)
        .map(|d| d.name.as_str())
        .collect();
    // The core, and the core-family crate it uses (the adapter contract's setup types).
    assert_eq!(
        optional,
        BTreeSet::from([
            "async-opcua",
            CORE,
            "kyubi-adapter-contract",
            "serde",
            "toml"
        ])
    );
    assert!(common.features.get("default").is_some_and(Vec::is_empty));
    assert_eq!(
        common
            .features
            .keys()
            .map(String::as_str)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["default", "native-sdk"])
    );
    assert_eq!(
        common.features["native-sdk"]
            .iter()
            .map(String::as_str)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([
            "dep:async-opcua",
            "dep:kyubi-core",
            "dep:kyubi-adapter-contract",
            "dep:serde",
            "dep:toml"
        ])
    );
    assert_eq!(
        normal_workspace_deps(ws["kyubi-command-mqtt"], &ws),
        BTreeSet::from([CORE.into(), WRITE_PROCESS.into(), PACKAGE.into()])
    );
    // The template language stands alone: no Kyubi crate, no file or network access.
    assert_eq!(
        normal_workspace_deps(ws["kyubi-templates"], &ws),
        BTreeSet::new()
    );
    // The drawing engine stands alone: no Kyubi crate, so it can name no SCADA, document kind
    // or standard, and every renderer draws the same decision.
    assert_eq!(
        normal_workspace_deps(ws["kyubi-drawing"], &ws),
        BTreeSet::new()
    );
    // The decision engine stands alone: it names no feature, opens no log, and every feature
    // reaches it with its own proposals.
    assert_eq!(
        normal_workspace_deps(ws["kyubi-decisions"], &ws),
        BTreeSet::new()
    );
    // The sandbox is infrastructure: it parses nothing itself and knows no document format.
    assert_eq!(
        normal_workspace_deps(ws["kyubi-sandbox"], &ws),
        BTreeSet::from([PROCESS.into()])
    );
    assert_eq!(
        normal_workspace_deps(ws["kyubi-command-inbox"], &ws),
        BTreeSet::from([CORE.into(), WRITE_PROCESS.into(), PACKAGE.into()])
    );
    assert_eq!(
        normal_workspace_deps(ws["kyubi-opcua-write"], &ws),
        BTreeSet::from([
            CORE.into(),
            "kyubi-opcua-common".into(),
            WRITE_PROCESS.into(),
            PACKAGE.into()
        ])
    );
    for name in ADAPTERS.iter().copied().chain([BIN]) {
        let deps = normal_closure(&meta, &ws[name].id);
        assert!(
            !deps.contains("kyubi-opcua-write")
                && !deps.contains("kyubi-gateway")
                && !deps.contains("kyubi-command-mqtt")
        );
    }
    // Workspace feature unification enables the SDK for real read/write consumers.
    // Inspect the isolated no-default-features tree instead of declaring that tree pure.
    let output =
        std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args([
                "tree",
                "--locked",
                "--offline",
                "-p",
                "kyubi-opcua-common",
                "--no-default-features",
                "--edges",
                "normal",
                "--prefix",
                "none",
                "--format",
                "{p}",
            ])
            .output()
            .expect("address-only cargo tree failed to start");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let names: BTreeSet<_> = std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    for forbidden in [
        CORE,
        "tokio",
        "mio",
        "async-opcua",
        "async-opcua-client",
        CONFIG,
        COMMAND,
        "kyubi-wal",
        "kyubi-gateway",
        "kyubi-mqtt",
        "kyubi-tui",
    ] {
        assert!(
            !names.contains(forbidden),
            "address-only feature acquired {forbidden}"
        );
    }
}

/// The host (service managers, self-update) knows no role and not the base; the program, the
/// composition root, only calls it and holds no service or update code of its own.
#[test]
fn the_host_knows_no_role_or_base_and_the_program_stays_thin() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let host = normal_closure(&meta, &ws[HOST].id);
    assert!(!host.contains(BASE), "{HOST} depends on {BASE}");
    let roles: Vec<_> = ws
        .values()
        .filter(|p| role_package(p) && host.contains(p.name.as_str()))
        .map(|p| p.name.to_string())
        .collect();
    assert!(roles.is_empty(), "{HOST} depends on role {roles:?}");
    assert!(
        normal_workspace_deps(ws[BIN], &ws).contains(HOST),
        "{BIN} does not call {HOST}"
    );
    let source = std::path::Path::new(ws[BIN].manifest_path.as_std_path())
        .parent()
        .expect("the program's folder")
        .join("src");
    for entry in std::fs::read_dir(&source).expect("the program's sources") {
        let path = entry.expect("a source entry").path();
        let name = path
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        assert!(
            !matches!(name, "service" | "update"),
            "{BIN} holds service or update code: {}",
            path.display()
        );
        if path.is_file() {
            let text = std::fs::read_to_string(&path).expect("a source file");
            for word in [
                "windows_service",
                "ServiceControl",
                "release::check",
                "systemctl",
            ] {
                assert!(
                    !text.contains(word),
                    "{BIN} holds service or update code ({word}) in {}",
                    path.display()
                );
            }
        }
    }
}

/// Ask is shared below the roles: it knows no role and not the base, so rules, set-up, model
/// and naming all plug into the same port.
#[test]
fn ask_is_shared_below_the_roles() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let ask = normal_closure(&meta, &ws[ASK].id);
    assert!(!ask.contains(BASE), "{ASK} depends on {BASE}");
    let roles: Vec<_> = ws
        .values()
        .filter(|p| role_package(p) && ask.contains(p.name.as_str()))
        .map(|p| p.name.to_string())
        .collect();
    assert!(roles.is_empty(), "{ASK} depends on role {roles:?}");
}

// ---- Core split (docs/designs/core-split.md, Rules) ----

fn core_src(meta: &Metadata) -> std::path::PathBuf {
    let ws = workspace_packages(meta);
    ws[CORE]
        .manifest_path
        .parent()
        .unwrap()
        .join("src")
        .into_std_path_buf()
}

fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Whether `crate_dir`'s own tests run the shared check `check` (a function of the conformance
/// kit): a test function cargo builds and runs (`#[test]` or `#[tokio::test]`, not
/// `#[ignore]`d), in a file cargo compiles as a test (a test target under `tests/`, or a module a
/// source file declares), awaits a call to it. Read from the parsed code, not its text: a
/// comment, a string, a call left un-awaited or a test that never runs does not count.
fn runs_shared_check(crate_dir: &std::path::Path, check: &str) -> bool {
    use syn::visit::Visit;
    struct Awaits<'a> {
        check: &'a str,
        found: bool,
    }
    impl<'ast> Visit<'ast> for Awaits<'_> {
        fn visit_expr_await(&mut self, node: &'ast syn::ExprAwait) {
            if let syn::Expr::Call(call) = &*node.base
                && let syn::Expr::Path(path) = &*call.func
                && path
                    .path
                    .segments
                    .last()
                    .is_some_and(|s| s.ident == self.check)
            {
                self.found = true;
            }
            syn::visit::visit_expr_await(self, node);
        }
    }
    struct Tests<'a> {
        check: &'a str,
        found: bool,
    }
    impl<'ast> Visit<'ast> for Tests<'_> {
        fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
            let named = |name: &str| {
                node.attrs
                    .iter()
                    .any(|a| a.path().segments.last().is_some_and(|s| s.ident == name))
            };
            if named("test") && !named("ignore") {
                let mut awaits = Awaits {
                    check: self.check,
                    found: false,
                };
                awaits.visit_block(&node.block);
                self.found |= awaits.found;
            }
            syn::visit::visit_item_fn(self, node);
        }
    }
    let parsed = |path: &std::path::Path| {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| syn::parse_file(&text).ok())
    };
    let mut sources = Vec::new();
    if crate_dir.join("src").is_dir() {
        rust_files(&crate_dir.join("src"), &mut sources);
    }
    // A source file is compiled only when a module item declares it.
    let mut declared = BTreeSet::new();
    for file in sources.iter().filter_map(|p| parsed(p)) {
        struct Mods<'a>(&'a mut BTreeSet<String>);
        impl<'ast> Visit<'ast> for Mods<'_> {
            fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
                if node.content.is_none() {
                    self.0.insert(node.ident.to_string());
                }
                syn::visit::visit_item_mod(self, node);
            }
        }
        Mods(&mut declared).visit_file(&file);
    }
    let compiled = sources.into_iter().filter(|p| {
        p.file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|stem| matches!(stem, "lib" | "main") || declared.contains(stem))
    });
    // Test targets: each file directly under tests/, and tests/<name>/main.rs.
    let mut targets = Vec::new();
    if let Ok(entries) = std::fs::read_dir(crate_dir.join("tests")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "rs") {
                targets.push(path);
            } else if path.join("main.rs").is_file() {
                targets.push(path.join("main.rs"));
            }
        }
    }
    compiled.chain(targets).any(|path| {
        parsed(&path).is_some_and(|file| {
            let mut tests = Tests {
                check,
                found: false,
            };
            tests.visit_file(&file);
            tests.found
        })
    })
}

/// The guard above says no to everything that is not a run of the check: fixture crates where
/// the call sits only in a comment, only in a string, is made but not awaited, is awaited in an
/// `#[ignore]`d test or in a plain function, or in a source file no module declares, are all
/// rejected; the same call awaited in a test that runs is accepted, so the guard can say yes.
#[test]
fn the_shared_check_guard_rejects_what_does_not_run_the_check() {
    const CHECK: &str = "describe_claims_only_what_is_written";
    let call = format!("kyubi_sink_process::conformance::{CHECK}(&m, &mut b, line, only)");
    // (name, file under the fixture crate, its text, accepted)
    let cases = [
        (
            "comment",
            "tests/describe.rs",
            format!("#[tokio::test]\nasync fn t() {{\n    // {call}.await;\n}}\n"),
            false,
        ),
        (
            "doc comment",
            "tests/describe.rs",
            format!("/// {call}.await;\n#[tokio::test]\nasync fn t() {{}}\n"),
            false,
        ),
        (
            "string",
            "tests/describe.rs",
            format!(
                "#[tokio::test]\nasync fn t() {{\n    let _ = {:?};\n}}\n",
                format!("{call}.await")
            ),
            false,
        ),
        (
            "not awaited",
            "tests/describe.rs",
            format!("#[tokio::test]\nasync fn t() {{\n    let _ = {call};\n}}\n"),
            false,
        ),
        (
            "ignored test",
            "tests/describe.rs",
            format!("#[tokio::test]\n#[ignore]\nasync fn t() {{\n    {call}.await;\n}}\n"),
            false,
        ),
        (
            "not a test",
            "tests/describe.rs",
            format!("async fn helper() {{\n    {call}.await;\n}}\n"),
            false,
        ),
        (
            "undeclared module",
            "src/describe_tests.rs",
            format!("#[tokio::test]\nasync fn t() {{\n    {call}.await;\n}}\n"),
            false,
        ),
        (
            "awaited in a test target",
            "tests/describe.rs",
            format!("#[tokio::test]\nasync fn t() {{\n    {call}.await;\n}}\n"),
            true,
        ),
        (
            "awaited in a declared test module",
            "src/describe_tests.rs",
            format!("#[test]\nfn t() {{\n    block_on(async {{ {call}.await }});\n}}\n"),
            true,
        ),
    ];
    let base =
        std::env::temp_dir().join(format!("kyubi-shared-check-guard-{}", std::process::id()));
    for (n, (name, file, text, accepted)) in cases.iter().enumerate() {
        let dir = base.join(n.to_string());
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("tests")).unwrap();
        // The library declares its test module only in the case that says it is declared.
        let lib = if name.contains("declared test module") {
            "#[cfg(test)]\nmod describe_tests;\n"
        } else {
            "pub fn nothing() {}\n"
        };
        std::fs::write(dir.join("src/lib.rs"), lib).unwrap();
        std::fs::write(dir.join(file), text).unwrap();
        assert!(
            syn::parse_file(text).is_ok(),
            "fixture {name} is valid Rust, so only the guard's rule decides"
        );
        assert_eq!(
            runs_shared_check(&dir, CHECK),
            *accepted,
            "fixture `{name}`:\n{text}"
        );
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// The protocol words the CLR's output layer must not name: every codec's family (read from
/// the workspace) and the transports and targets it serves, as people name them.
const PROTOCOL_WORDS: [&str; 12] = [
    "kafka",
    "mqtt",
    "sparkplug",
    "webhook",
    "rest_path",
    "restpath",
    "influx",
    "postgres",
    "mysql",
    "sqlserver",
    "parquet",
    "opcua",
];

fn protocol_words(meta: &Metadata) -> BTreeSet<String> {
    let mut words: BTreeSet<String> = PROTOCOL_WORDS.iter().map(|w| (*w).to_owned()).collect();
    words.extend(
        workspace_packages(meta)
            .values()
            .filter_map(|p| family(p))
            .map(str::to_lowercase),
    );
    words
}

/// The protocol words named in `file`'s code: identifiers and text, never comments, and never
/// in an item compiled only for tests or test support.
fn protocol_words_in(file: &syn::File, words: &BTreeSet<String>) -> BTreeSet<String> {
    use syn::visit::Visit;
    struct Named<'a> {
        words: &'a BTreeSet<String>,
        found: BTreeSet<String>,
    }
    impl Named<'_> {
        fn check(&mut self, text: &str) {
            let text = text.to_lowercase();
            for w in self.words {
                if text.contains(w.as_str()) {
                    self.found.insert(format!("{w} in `{text}`"));
                }
            }
        }
    }
    fn test_only(attrs: &[syn::Attribute]) -> bool {
        attrs.iter().any(|a| {
            a.path().is_ident("cfg") && {
                let tokens = a.meta.require_list().map(|l| l.tokens.to_string());
                tokens.is_ok_and(|t| t.contains("test"))
            }
        })
    }
    impl<'ast> Visit<'ast> for Named<'_> {
        // A doc comment is words for people, not code.
        fn visit_attribute(&mut self, attr: &'ast syn::Attribute) {
            if !attr.path().is_ident("doc") {
                syn::visit::visit_attribute(self, attr);
            }
        }
        fn visit_item(&mut self, item: &'ast syn::Item) {
            let attrs = match item {
                syn::Item::Mod(m) => &m.attrs,
                syn::Item::Fn(f) => &f.attrs,
                syn::Item::Impl(i) => &i.attrs,
                syn::Item::Const(c) => &c.attrs,
                syn::Item::Static(s) => &s.attrs,
                syn::Item::Struct(s) => &s.attrs,
                syn::Item::Enum(e) => &e.attrs,
                syn::Item::Use(u) => &u.attrs,
                _ => return syn::visit::visit_item(self, item),
            };
            if !test_only(attrs) {
                syn::visit::visit_item(self, item);
            }
        }
        fn visit_ident(&mut self, ident: &'ast syn::Ident) {
            self.check(&ident.to_string());
        }
        fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
            self.check(&lit.value());
        }
        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            self.check(&mac.tokens.to_string());
            syn::visit::visit_macro(self, mac);
        }
    }
    let mut named = Named {
        words,
        found: BTreeSet::new(),
    };
    named.visit_file(file);
    named.found
}

/// Shared code never knows a protocol (rules.md 8): the CLR's output layer (`output.rs`,
/// `writer.rs`) names no codec family and no transport package in its code. A transport's
/// rules (a topic's legal bytes and bound, how many parts it takes) are its own addressing data,
/// and a metrics codec's datatypes are injected through a neutral port.
#[test]
fn the_clr_output_layer_names_no_protocol() {
    let meta = metadata();
    let words = protocol_words(&meta);
    // The vocabulary is read, not kept: it holds the transports this layer serves today.
    for known in ["kafka", "webhook", "sparkplug", "mqtt"] {
        assert!(words.contains(known), "{known} not in {words:?}");
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../kyubi-clr/src");
    for name in ["output.rs", "writer.rs"] {
        let text = std::fs::read_to_string(src.join(name)).unwrap();
        let file = syn::parse_file(&text).unwrap();
        let found = protocol_words_in(&file, &words);
        assert!(
            found.is_empty(),
            "kyubi-clr/src/{name} names a protocol: {found:?}"
        );
    }
}

/// The guard above reads code, not comments, skips test-only items, and finds a protocol named
/// in an identifier, a text or a macro.
#[test]
fn the_protocol_guard_finds_a_planted_protocol_and_skips_comments_and_tests() {
    let words: BTreeSet<String> = ["kafka".to_owned()].into();
    let found = |text: &str| protocol_words_in(&syn::parse_file(text).unwrap(), &words);
    for planted in [
        "enum E { KafkaTopic }",
        "fn f() -> &'static str { \"a Kafka topic\" }",
        "const KAFKA_MAX: usize = 1;",
        "fn f() { let _ = format!(\"kafka {}\", 1); }",
    ] {
        assert!(!found(planted).is_empty(), "{planted}");
    }
    for clean in [
        "/// A Kafka topic.\nfn f() {}",
        "#[cfg(test)] mod t { fn kafka() {} }",
        "#[cfg(feature = \"test-support\")] pub mod m { const K: &str = \"kafka\"; }",
    ] {
        assert!(found(clean).is_empty(), "{clean}");
    }
}

/// The CLR writer's entry points that build what an output sends: every public method of
/// `kyubi_clr::writer::Writer` that returns a `Batch` (`messages`, `messages_from`, `bodies`,
/// `rows`, `metrics`, `metrics_from` today). Read from the writer's own parsed code, never listed
/// here, so an entry point added to the writer counts the day it is added.
fn writer_entry_points(meta: &Metadata) -> BTreeSet<String> {
    /// Whether a type names `Batch` anywhere (`Result<Batch<T>, Error>`).
    #[derive(Default)]
    struct NamesBatch(bool);
    impl<'ast> syn::visit::Visit<'ast> for NamesBatch {
        fn visit_path_segment(&mut self, segment: &'ast syn::PathSegment) {
            self.0 |= segment.ident == "Batch";
            syn::visit::visit_path_segment(self, segment);
        }
    }
    let path = meta.workspace_root.join("crates/kyubi-clr/src/writer.rs");
    let file = syn::parse_file(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut entries = BTreeSet::new();
    for item in &file.items {
        let syn::Item::Impl(block) = item else {
            continue;
        };
        let writer = matches!(&*block.self_ty, syn::Type::Path(t)
            if t.path.segments.last().is_some_and(|s| s.ident == "Writer"));
        if !writer || block.trait_.is_some() {
            continue;
        }
        for member in &block.items {
            let syn::ImplItem::Fn(method) = member else {
                continue;
            };
            let mut returns = NamesBatch::default();
            if let syn::ReturnType::Type(_, ty) = &method.sig.output {
                syn::visit::Visit::visit_type(&mut returns, ty);
            }
            if matches!(method.vis, syn::Visibility::Public(_)) && returns.0 {
                entries.insert(method.sig.ident.to_string());
            }
        }
    }
    entries
}

/// Whether `attrs` mark code that exists only in tests: `#[test]`, `#[cfg(test)]` or
/// `#[cfg(all(test, ..))]`. `cfg(any(test, ..))` and `cfg(not(test))` are shipped.
fn test_only(attrs: &[syn::Attribute]) -> bool {
    fn only(meta: &syn::Meta) -> bool {
        match meta {
            syn::Meta::Path(path) => path.is_ident("test"),
            syn::Meta::List(list) if list.path.is_ident("all") => list
                .parse_args_with(
                    syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
                )
                .is_ok_and(|inner| inner.iter().any(only)),
            _ => false,
        }
    }
    attrs.iter().any(|a| {
        a.path().is_ident("test")
            || a.path().is_ident("cfg") && a.parse_args::<syn::Meta>().is_ok_and(|m| only(&m))
    })
}

/// The public structs and enums among `items` (inline modules included, test code left out).
fn public_types(items: &[syn::Item], out: &mut BTreeSet<String>) {
    let public = |vis: &syn::Visibility| matches!(vis, syn::Visibility::Public(_));
    for item in items {
        match item {
            syn::Item::Struct(s) if public(&s.vis) => {
                out.insert(s.ident.to_string());
            }
            syn::Item::Enum(e) if public(&e.vis) => {
                out.insert(e.ident.to_string());
            }
            syn::Item::Mod(m) if !test_only(&m.attrs) => {
                if let Some((_, inner)) = &m.content {
                    public_types(inner, out);
                }
            }
            _ => {}
        }
    }
}

/// Every type name a type mentions.
fn type_idents(ty: &syn::Type) -> BTreeSet<String> {
    #[derive(Default)]
    struct Names(BTreeSet<String>);
    impl<'ast> syn::visit::Visit<'ast> for Names {
        fn visit_path_segment(&mut self, segment: &'ast syn::PathSegment) {
            self.0.insert(segment.ident.to_string());
            syn::visit::visit_path_segment(self, segment);
        }
    }
    let mut names = Names::default();
    syn::visit::Visit::visit_type(&mut names, ty);
    names.0
}

/// The types `impl kyubi_core::RecordKind for T` names in `items`: what an envelope opens as.
fn record_kinds(items: &[syn::Item]) -> BTreeSet<String> {
    items
        .iter()
        .filter_map(|item| match item {
            syn::Item::Impl(i) if !test_only(&i.attrs) => {
                let (_, path, _) = i.trait_.as_ref()?;
                if path.segments.last()?.ident != "RecordKind" {
                    return None;
                }
                match &*i.self_ty {
                    syn::Type::Path(t) => t.path.segments.last().map(|s| s.ident.to_string()),
                    _ => None,
                }
            }
            _ => None,
        })
        .collect()
}

/// The types that are model data: what an output may only send through the CLR writer. A JSON or
/// body built from code naming one is a body built from the model. Read from the workspace, never
/// listed. The CLR's record (`OutputRecord`, the type with `from_envelope`) is what every output
/// is given; the model is what it holds, and the file that defines each of those types:
/// - every workspace type its fields name (the sealed envelope, the context set, a gap, a typed
///   value) and every public type of the file defining one (a context set's rows);
/// - the sample reading's types and the CLR's typed values (`seal.rs`);
/// - the CLR's own forms: what its writer returns in a `Batch`;
/// - an output's own record that carries one of those (`kyubi_sql_sink::Row`).
fn model_types() -> &'static BTreeSet<String> {
    static TYPES: std::sync::OnceLock<BTreeSet<String>> = std::sync::OnceLock::new();
    TYPES.get_or_init(|| {
        let meta = metadata();
        let ws = workspace_packages(&meta);
        let mut found = BTreeSet::new();
        // Public types by name, with the file that defines each (the model's and the CLR's crates).
        let mut defined: BTreeMap<String, Vec<(&str, BTreeSet<String>)>> = BTreeMap::new();
        let mut clr_types = BTreeSet::new();
        for package in ws.values() {
            let model_crate = matches!(
                package.name.as_str(),
                CORE | "kyubi-observation-contract" | "kyubi-context-contract" | CLR
            );
            for (file, text) in package_sources(package) {
                let Ok(parsed) = syn::parse_file(&text) else {
                    continue;
                };
                let name = file
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default();
                let mut here = BTreeSet::new();
                public_types(&parsed.items, &mut here);
                if package.name.as_str() == CLR {
                    clr_types.extend(here.iter().cloned());
                }
                if (package.name.as_str() == "kyubi-adapter-contract"
                    && name == "sample_reading.rs")
                    || (package.name.as_str() == CLR && name == "seal.rs")
                {
                    found.extend(here.iter().cloned());
                }
                if model_crate {
                    for type_name in &here {
                        defined
                            .entry(type_name.clone())
                            .or_default()
                            .push((package.name.as_str(), here.clone()));
                    }
                }
            }
        }
        // What the CLR's record holds: the workspace types its fields name.
        for (_, text) in package_sources(ws[CLR]) {
            let Ok(parsed) = syn::parse_file(&text) else {
                continue;
            };
            let record: BTreeSet<String> = parsed
                .items
                .iter()
                .filter_map(|item| match item {
                    syn::Item::Impl(block)
                        if block.items.iter().any(
                            |m| matches!(m, syn::ImplItem::Fn(f) if f.sig.ident == "from_envelope"),
                        ) =>
                    {
                        type_idents(&block.self_ty).into_iter().next_back()
                    }
                    _ => None,
                })
                .collect();
            for item in &parsed.items {
                let syn::Item::Struct(s) = item else {
                    continue;
                };
                if !record.contains(&s.ident.to_string()) {
                    continue;
                }
                found.insert(s.ident.to_string());
                for field in &s.fields {
                    for held in type_idents(&field.ty) {
                        if let Some(files) = defined.get(&held) {
                            found.insert(held);
                            // The model's own files hold its rows; the CLR's hold its machinery.
                            for (_, siblings) in files.iter().filter(|(krate, _)| *krate != CLR) {
                                found.extend(siblings.iter().cloned());
                            }
                        }
                    }
                }
            }
        }
        // What the sample reading's value holds (a scalar): the core's types its types name.
        for (_, text) in package_sources(ws["kyubi-adapter-contract"])
            .into_iter()
            .filter(|(file, _)| file.file_name().is_some_and(|n| n == "sample_reading.rs"))
        {
            let Ok(parsed) = syn::parse_file(&text) else {
                continue;
            };
            for item in &parsed.items {
                let held: Vec<&syn::Field> = match item {
                    syn::Item::Struct(s) => s.fields.iter().collect(),
                    syn::Item::Enum(e) => e.variants.iter().flat_map(|v| &v.fields).collect(),
                    _ => continue,
                };
                for field in held {
                    for name in type_idents(&field.ty) {
                        if defined.contains_key(&name) {
                            found.insert(name);
                        }
                    }
                }
            }
        }
        // The CLR's forms: the `T` of every `Batch<T>` the writer returns.
        let mut forms = BTreeSet::new();
        for (_, text) in package_sources(ws[CLR]) {
            let Ok(parsed) = syn::parse_file(&text) else {
                continue;
            };
            for item in &parsed.items {
                let syn::Item::Impl(block) = item else {
                    continue;
                };
                let writer = matches!(&*block.self_ty, syn::Type::Path(t)
                    if t.path.segments.last().is_some_and(|s| s.ident == "Writer"));
                if !writer || block.trait_.is_some() {
                    continue;
                }
                for member in &block.items {
                    if let syn::ImplItem::Fn(method) = member
                        && matches!(method.vis, syn::Visibility::Public(_))
                        && let syn::ReturnType::Type(_, ty) = &method.sig.output
                    {
                        let names = type_idents(ty);
                        if names.contains("Batch") {
                            forms.extend(names.into_iter().filter(|n| clr_types.contains(n)));
                        }
                    }
                }
            }
        }
        // An output's own record carrying one of the CLR's forms.
        let carried = forms.clone();
        found.extend(forms);
        for package in outputs(ws.values().copied()) {
            for (_, text) in package_sources(package) {
                let Ok(parsed) = syn::parse_file(&text) else {
                    continue;
                };
                for item in &parsed.items {
                    if let syn::Item::Struct(s) = item
                        && matches!(s.vis, syn::Visibility::Public(_))
                        && s.fields
                            .iter()
                            .any(|f| type_idents(&f.ty).iter().any(|n| carried.contains(n)))
                    {
                        found.insert(s.ident.to_string());
                    }
                }
            }
        }
        // An error says what went wrong; it holds no model data. `Value` is the sample reading's
        // value or JSON's: told by its path ([`NamesModel`]), never by its name.
        found.retain(|name| !name.ends_with("Error") && name != "Value");
        found
    })
}

/// [`model_types`] without the core's own types (the sealed log's envelope and gap): the readings
/// and context sets and the forms the CLR writes them in, which is what no package but the
/// writer may turn into bytes. The log layer's own records are shown and forwarded by many.
fn data_types() -> &'static BTreeSet<String> {
    static TYPES: std::sync::OnceLock<BTreeSet<String>> = std::sync::OnceLock::new();
    TYPES.get_or_init(|| {
        let meta = metadata();
        let ws = workspace_packages(&meta);
        let mut core = BTreeSet::new();
        for (_, text) in package_sources(ws[CORE]) {
            if let Ok(parsed) = syn::parse_file(&text) {
                public_types(&parsed.items, &mut core);
            }
        }
        model_types().difference(&core).cloned().collect()
    })
}

/// Whether code names the model: a [`model_types`] type, or the model's `Value` (the sample
/// reading's value, by its path or by a `use` of a workspace crate's `Value`), in a signature, a
/// body or a macro's tokens. `serde_json::Value` is JSON, not the model.
#[derive(Default)]
struct NamesModel {
    types: Option<&'static BTreeSet<String>>,
    value_is_model: bool,
    found: bool,
}

impl NamesModel {
    fn in_code(
        types: &'static BTreeSet<String>,
        value_is_model: bool,
        visit: impl FnOnce(&mut Self),
    ) -> bool {
        let mut names = Self {
            types: Some(types),
            value_is_model,
            found: false,
        };
        visit(&mut names);
        names.found
    }
}

impl<'ast> syn::visit::Visit<'ast> for NamesModel {
    fn visit_ident(&mut self, ident: &'ast syn::Ident) {
        self.found |= self.types.is_some_and(|t| t.contains(&ident.to_string()));
    }
    fn visit_path(&mut self, path: &'ast syn::Path) {
        let names: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        if names.last().is_some_and(|n| n == "Value") {
            let own = names.len() > 1
                && (names[names.len() - 2] == "sample_reading" || names[0].starts_with("kyubi_"));
            self.found |= own || names.len() == 1 && self.value_is_model;
        }
        syn::visit::visit_path(self, path);
    }
    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        let tokens = node.tokens.to_string();
        self.found |= tokens
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .any(|word| self.types.is_some_and(|t| t.contains(word)));
        syn::visit::visit_macro(self, node);
    }
}

/// Whether the file brings a workspace crate's `Value` in by a `use` (so a bare `Value` is the
/// model's, not JSON).
fn imports_model_value(file: &syn::File) -> bool {
    fn walk(tree: &syn::UseTree, from_workspace: bool) -> bool {
        match tree {
            syn::UseTree::Path(p) => walk(
                &p.tree,
                from_workspace || p.ident.to_string().starts_with("kyubi_"),
            ),
            syn::UseTree::Name(n) => from_workspace && n.ident == "Value",
            syn::UseTree::Rename(r) => from_workspace && r.ident == "Value",
            syn::UseTree::Group(g) => g.items.iter().any(|i| walk(i, from_workspace)),
            syn::UseTree::Glob(_) => false,
        }
    }
    fn any_use(list: &[syn::Item]) -> bool {
        list.iter().any(|item| match item {
            syn::Item::Use(u) => walk(&u.tree, false),
            syn::Item::Mod(m) => m.content.as_ref().is_some_and(|(_, inner)| any_use(inner)),
            _ => false,
        })
    }
    any_use(&file.items)
}

/// What one shipped source file of an output calls or names, read from the parsed code (so a
/// comment naming them does not count): the CLR writer's entry points ([`writer_entry_points`]),
/// any model encoder it runs itself (a readings layout's `reading_body`, `Row::from_envelope`,
/// `kyubi_payload::encode`), any JSON body it writes (`serde_json::to_*`, `json!`), the model's
/// value type (`Typed`), and a sealed record handed on whole (`Envelope::to_bytes`, `to_wire`).
///
/// Nothing is exempt by name: a function of the package's own that is called `from_envelope` is
/// still a model encoder. A JSON writer counts in any function that names the model
/// ([`NamesModel`]: in its signature, its body or a macro), so saving a setting or a request file
/// is not a body on the wire, and a body built from an opened reading is, wherever its signature
/// stops naming it. Test code is not read: a `#[cfg(test)]` or `#[test]` module, function or
/// impl.
struct MessageCalls<'a> {
    entries: &'a BTreeSet<String>,
    /// The types whose use in a JSON-building function makes it a model body.
    types: &'static BTreeSet<String>,
    value_is_model: bool,
    in_model_fn: bool,
    shared: bool,
    own: Vec<String>,
    json: Vec<String>,
    model: bool,
    sealed: bool,
}

impl MessageCalls<'_> {
    fn enter(&mut self, names_model: bool) -> bool {
        std::mem::replace(&mut self.in_model_fn, names_model)
    }
}

impl<'ast> syn::visit::Visit<'ast> for MessageCalls<'_> {
    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if !test_only(&node.attrs) {
            syn::visit::visit_item_mod(self, node);
        }
    }
    fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
        if !test_only(&node.attrs) {
            syn::visit::visit_item_impl(self, node);
        }
    }
    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        if test_only(&node.attrs) {
            return;
        }
        let names = NamesModel::in_code(self.types, self.value_is_model, |n| {
            syn::visit::Visit::visit_signature(n, &node.sig);
            syn::visit::Visit::visit_block(n, &node.block);
        });
        let before = self.enter(names);
        syn::visit::visit_item_fn(self, node);
        self.in_model_fn = before;
    }
    fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
        if test_only(&node.attrs) {
            return;
        }
        let names = NamesModel::in_code(self.types, self.value_is_model, |n| {
            syn::visit::Visit::visit_signature(n, &node.sig);
            syn::visit::Visit::visit_block(n, &node.block);
        });
        let before = self.enter(names);
        syn::visit::visit_impl_item_fn(self, node);
        self.in_model_fn = before;
    }
    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        let method = node.method.to_string();
        match method.as_str() {
            "reading_body" | "reading_body_of" => {
                self.own.push(format!(".{method}(..)"));
            }
            "to_bytes" | "to_wire" => self.sealed = true,
            _ if self.entries.contains(&method) => self.shared = true,
            _ => {}
        }
        syn::visit::visit_expr_method_call(self, node);
    }
    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        if let syn::Expr::Path(path) = &*node.func {
            let names: Vec<String> = path
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect();
            let last = names.last().map_or("", String::as_str);
            let first = names.first().map_or("", String::as_str);
            if last == "from_envelope" && names.iter().any(|n| n == "Row")
                || first == "kyubi_payload" && last.starts_with("encode")
            {
                self.own.push(names.join("::"));
            } else if first == "serde_json" && last.starts_with("to_") {
                if self.in_model_fn {
                    self.json.push(names.join("::"));
                }
            } else if names.len() > 1 && self.entries.contains(last) {
                // `Writer::messages(&w, ..)`: the same entry point called as a path.
                self.shared = true;
            }
        }
        syn::visit::visit_expr_call(self, node);
    }
    fn visit_path(&mut self, path: &'ast syn::Path) {
        if path
            .segments
            .last()
            .is_some_and(|s| s.ident == "to_wire" || s.ident == "to_bytes")
        {
            self.sealed = true;
        }
        syn::visit::visit_path(self, path);
    }
    fn visit_ident(&mut self, ident: &'ast syn::Ident) {
        self.model |= ident == "Typed";
    }
    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        if node.path.segments.last().is_some_and(|s| s.ident == "json") && self.in_model_fn {
            self.json.push("json!".to_owned());
        }
        // A sealed record handed on inside a macro's body (`json!({"evidence": e.to_bytes()})`).
        let body = node.tokens.to_string();
        self.sealed |= body.contains("to_bytes") || body.contains("to_wire");
        // A call inside `vec![..]`, `format!(..)` and the like is a call.
        if let Ok(args) = node.parse_body_with(
            syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated,
        ) {
            for arg in &args {
                syn::visit::Visit::visit_expr(self, arg);
            }
        }
        syn::visit::visit_macro(self, node);
    }
}

impl<'a> MessageCalls<'a> {
    fn read(text: &str, entries: &'a BTreeSet<String>) -> Result<Self, syn::Error> {
        Self::read_as(text, entries, model_types())
    }

    fn read_as(
        text: &str,
        entries: &'a BTreeSet<String>,
        types: &'static BTreeSet<String>,
    ) -> Result<Self, syn::Error> {
        let file = syn::parse_file(text)?;
        let mut calls = Self {
            entries,
            types,
            value_is_model: imports_model_value(&file),
            in_model_fn: false,
            shared: false,
            own: Vec::new(),
            json: Vec::new(),
            model: false,
            sealed: false,
        };
        syn::visit::Visit::visit_file(&mut calls, &file);
        Ok(calls)
    }
}

/// Whether `package`'s shipped code depends on `crate_name` (optional included; dev and build
/// dependencies are not shipped).
fn depends_on(package: &Package, crate_name: &str) -> bool {
    package
        .dependencies
        .iter()
        .any(|d| d.name == crate_name && d.kind == DependencyKind::Normal)
}

/// Whether `package`'s own shipped code implements the output host's backend
/// (`kyubi_sink_process::server::Backend`): what makes it an output, read from its parsed code.
fn implements_output_backend(package: &Package) -> bool {
    let backend = |item: &syn::Item| {
        matches!(item, syn::Item::Impl(i) if i.trait_.as_ref().is_some_and(|(_, path, _)| {
            path.segments.last().is_some_and(|s| s.ident == "Backend")
        }))
    };
    depends_on(package, "kyubi-sink-process")
        && package_sources(package)
            .iter()
            .any(|(_, text)| syn::parse_file(text).is_ok_and(|file| file.items.iter().any(backend)))
}

/// Every output of the workspace: each package whose shipped code implements the output host's
/// backend, whether or not it is on the CLR yet. Found from the workspace, never listed, so an
/// output added later is held to the rule the day it is added.
fn outputs<'a>(packages: impl IntoIterator<Item = &'a Package>) -> Vec<&'a Package> {
    packages
        .into_iter()
        .filter(|p| implements_output_backend(p))
        .collect()
}

/// What an output that is not on the CLR carries instead, declared in its own manifest
/// (`[package.metadata.kyubi] carries`): `sealed-records` (the log layer's records, forwarded
/// whole) or `no-model-data` (it sends no model data: a command, a notice). Each reason is
/// checked against the code by [`clr_output_faults`].
fn carries(package: &Package) -> Option<&str> {
    package.metadata["kyubi"]["carries"].as_str()
}

/// Outputs whose CLR port is on another branch that merges later (`tests/clr_pending.toml`,
/// package -> branch). Data, not code. An entry whose output has since reached the CLR is a fault,
/// so the file empties as the branches merge.
fn clr_pending() -> BTreeMap<String, String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/clr_pending.toml");
    let table: toml::Table = std::fs::read_to_string(path).unwrap().parse().unwrap();
    table
        .get("pending")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .map(|entry| {
            let text = |key: &str| {
                entry[key]
                    .as_str()
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| panic!("clr_pending.toml entry without a {key}: {entry}"))
                    .to_owned()
            };
            (text("package"), text("branch"))
        })
        .collect()
}

/// What `package` (an output) breaks of the rule that every output builds its wire bodies through
/// the CLR writer. Every shipped source file of the output is read, none picked by the package:
/// none builds a body or row itself, and at least one calls a writer entry point
/// ([`writer_entry_points`]). An output that sends no model data says so (`carries`) and the code
/// has to bear it out; one pending on another branch is named in `pending`.
fn clr_output_faults(
    package: &Package,
    entries: &BTreeSet<String>,
    pending: &BTreeMap<String, String>,
) -> Vec<String> {
    let name = &package.name;
    let mut faults = Vec::new();
    let mut files = Vec::new();
    let sources = package_sources(package);
    for (file, text) in &sources {
        match MessageCalls::read(text, entries) {
            Ok(calls) => files.push((file.clone(), calls)),
            Err(e) => faults.push(format!("{name} {} does not parse: {e}", file.display())),
        }
    }
    let shared = files.iter().any(|(_, c)| c.shared);
    let sealed = files.iter().any(|(_, c)| c.sealed);
    let model = files.iter().any(|(_, c)| c.model);
    // What the files build themselves: model encoders, and every JSON body built from the model
    // (a package that carries sealed records or no model data included).
    let built = || -> Vec<String> {
        let mut found = Vec::new();
        for (file, calls) in &files {
            let found_here = calls.own.iter().chain(&calls.json);
            found.extend(found_here.map(|f| format!("{} {f}", file.display())));
        }
        found
    };
    let declared = carries(package);
    if let Some(branch) = pending.get(name.as_str()) {
        if declared.is_some() {
            faults.push(format!(
                "{name} is pending on {branch} and declares carries"
            ));
        }
        if shared {
            faults.push(format!(
                "{name} sends through the CLR writer now: remove it from clr_pending.toml \
                 ({branch} has merged)"
            ));
        }
        return faults;
    }
    match declared {
        None => {
            if !depends_on(package, "kyubi-clr") {
                faults.push(format!(
                    "{name} is an output and builds no wire body through kyubi_clr::writer \
                     (it does not depend on kyubi-clr, declares no `carries`, and is not pending)"
                ));
            } else if !shared {
                faults.push(format!(
                    "{name} is an output and calls no CLR writer entry point {entries:?}"
                ));
            }
            let own = built();
            if !own.is_empty() {
                faults.push(format!("{name} builds a body itself: {own:?}"));
            }
        }
        Some(reason @ ("sealed-records" | "no-model-data")) => {
            let own = built();
            if !own.is_empty() {
                faults.push(format!(
                    "{name} declares carries = \"{reason}\" and builds a model body itself: {own:?}"
                ));
            }
            if model {
                faults.push(format!(
                    "{name} declares carries = \"{reason}\" and names the model's value type"
                ));
            }
            if reason == "sealed-records" && !sealed {
                faults.push(format!(
                    "{name} declares carries = \"sealed-records\" and forwards no sealed record \
                     (Envelope::to_bytes or to_wire)"
                ));
            }
            if reason == "no-model-data" && sealed {
                faults.push(format!(
                    "{name} declares carries = \"no-model-data\" and forwards sealed records"
                ));
            }
        }
        Some(other) => faults.push(format!("{name} declares an unknown carries = \"{other}\"")),
    }
    faults
}

/// Every output of the workspace (found from its code, not listed) builds its wire bodies
/// through the CLR writer (`kyubi_clr::writer::Writer`, hole 60): all its shipped files are read,
/// none builds a body or row itself, and one calls a writer entry point. The exceptions are data:
/// an output whose CLR port is on another branch (`tests/clr_pending.toml`), and one that forwards
/// sealed records whole or sends no model data (`carries` in its manifest), which the guard checks
/// against the code. A pending or `carries` entry on a package that is no output is a fault.
#[test]
fn message_outputs_send_only_what_the_clr_writer_builds() {
    let meta = metadata();
    let found = outputs(meta.workspace_packages());
    assert!(
        found.len() >= 10,
        "the outputs are found from the workspace: {:?}",
        found.iter().map(|p| &p.name).collect::<Vec<_>>()
    );
    let (entries, pending) = (writer_entry_points(&meta), clr_pending());
    for entry in [
        "messages",
        "messages_from",
        "rows",
        "metrics",
        "metrics_from",
    ] {
        assert!(entries.contains(entry), "{entry} not in {entries:?}");
    }
    let mut faults: Vec<String> = found
        .iter()
        .flat_map(|p| clr_output_faults(p, &entries, &pending))
        .collect();
    for name in pending.keys() {
        if !found.iter().any(|p| p.name == name) {
            faults.push(format!("clr_pending.toml names {name}, which is no output"));
        }
    }
    for package in meta.workspace_packages() {
        if carries(package).is_some() && !found.iter().any(|p| p.name == package.name) {
            faults.push(format!(
                "{} declares carries and is no output",
                package.name
            ));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// Whether `package` defines the model: the packages whose own records are the sealed form
/// (they serialise them to seal them), and the CLR writer, the one place the model becomes
/// anything else. Read from the code: an `impl RecordKind`, the core's `Record`, the CLR.
fn defines_model(package: &Package) -> bool {
    matches!(package.name.as_str(), CORE | CLR)
        || package_sources(package).iter().any(|(_, text)| {
            syn::parse_file(text).is_ok_and(|f| !record_kinds(&f.items).is_empty())
        })
}

/// What `package`'s shipped code builds from the model outside the CLR writer, split in what is
/// a model encoder it runs itself (`.0`), JSON built in a function that names a model type
/// ([`model_types`]; `.1`), and a file that does not parse (`.2`).
fn model_byte_calls(
    package: &Package,
    entries: &BTreeSet<String>,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let (mut own, mut json, mut broken) = (Vec::new(), Vec::new(), Vec::new());
    for (file, text) in package_sources(package) {
        match MessageCalls::read_as(&text, entries, data_types()) {
            Ok(calls) => {
                own.extend(calls.own.iter().map(|f| format!("{} {f}", file.display())));
                json.extend(calls.json.iter().map(|f| format!("{} {f}", file.display())));
            }
            Err(e) => broken.push(format!("{} does not parse: {e}", file.display())),
        }
        if let Ok(parsed) = syn::parse_file(&text) {
            own.extend(
                codec_builds(package, &parsed)
                    .into_iter()
                    .map(|f| format!("{} {f}", file.display())),
            );
        }
    }
    (own, json, broken)
}

/// The public types of the CLR: its record, its forms and their parts (`TypedRow`, `Cell`,
/// `MetricList`, ...). A function that names one converts what the writer built.
fn clr_types() -> &'static BTreeSet<String> {
    static TYPES: std::sync::OnceLock<BTreeSet<String>> = std::sync::OnceLock::new();
    TYPES.get_or_init(|| {
        let meta = metadata();
        let ws = workspace_packages(&meta);
        let mut out = BTreeSet::new();
        for (_, text) in package_sources(ws[CLR]) {
            if let Ok(parsed) = syn::parse_file(&text) {
                public_types(&parsed.items, &mut out);
            }
        }
        out
    })
}

/// [`model_types`] without the CLR's own types: the model as it is read (the log's records, the
/// readings, the context sets), which only the writer turns into anything for the wire.
fn read_model_types() -> &'static BTreeSet<String> {
    static TYPES: std::sync::OnceLock<BTreeSet<String>> = std::sync::OnceLock::new();
    TYPES.get_or_init(|| model_types().difference(clr_types()).cloned().collect())
}

/// [`data_types`] without the CLR's own types: the readings and context sets themselves.
fn read_data_types() -> &'static BTreeSet<String> {
    static TYPES: std::sync::OnceLock<BTreeSet<String>> = std::sync::OnceLock::new();
    TYPES.get_or_init(|| data_types().difference(clr_types()).cloned().collect())
}

/// The Sparkplug codec, read from the workspace: the package whose code defines the
/// specification's template and property values (`TemplateValue`, `PropertyValue`), and the types
/// a metric holds in it (its `Metric` and every type its fields and variants name, closed over),
/// without a name another workspace package defines too (`Metric`, `Property` and `Value` are also
/// the CLR's or a contract's): the names that are the codec's alone.
fn sparkplug_codec() -> &'static (String, BTreeSet<String>) {
    static CODEC: std::sync::OnceLock<(String, BTreeSet<String>)> = std::sync::OnceLock::new();
    CODEC.get_or_init(|| {
        let meta = metadata();
        let mut codec = Vec::new();
        let mut elsewhere = BTreeSet::new();
        for package in meta.workspace_packages() {
            let mut types = BTreeSet::new();
            let mut holds: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
            for (_, text) in package_sources(package) {
                let Ok(parsed) = syn::parse_file(&text) else {
                    continue;
                };
                public_types(&parsed.items, &mut types);
                type_fields(&parsed.items, &mut holds);
            }
            if types.contains("TemplateValue") && types.contains("PropertyValue") {
                codec.push((package.name.to_string(), types, holds));
            } else {
                elsewhere.extend(types);
            }
        }
        assert_eq!(codec.len(), 1, "exactly one package is the Sparkplug codec");
        let (name, types, holds) = codec.remove(0);
        let mut content = BTreeSet::from(["Metric".to_owned()]);
        loop {
            let more: BTreeSet<String> = content
                .iter()
                .flat_map(|t| holds.get(t).into_iter().flatten())
                .filter(|t| types.contains(*t))
                .cloned()
                .collect();
            if more.is_subset(&content) {
                break;
            }
            content.extend(more);
        }
        content.retain(|t| !elsewhere.contains(t));
        (name, content)
    })
}

/// Every public struct's and enum's name with the type names its fields and variants hold.
fn type_fields(items: &[syn::Item], out: &mut BTreeMap<String, BTreeSet<String>>) {
    for item in items {
        let (name, fields): (String, Vec<&syn::Field>) = match item {
            syn::Item::Struct(s) => (s.ident.to_string(), s.fields.iter().collect()),
            syn::Item::Enum(e) => (
                e.ident.to_string(),
                e.variants.iter().flat_map(|v| &v.fields).collect(),
            ),
            syn::Item::Mod(m) if !test_only(&m.attrs) => {
                if let Some((_, inner)) = &m.content {
                    type_fields(inner, out);
                }
                continue;
            }
            _ => continue,
        };
        let held = out.entry(name).or_default();
        for field in fields {
            held.extend(type_idents(&field.ty));
        }
    }
}

/// The names `file` brings in from the CLR by a `use` (`use kyubi_clr::output::{Cell, ..}`).
fn clr_names(file: &syn::File) -> BTreeSet<String> {
    fn walk(tree: &syn::UseTree, from_clr: bool, out: &mut BTreeSet<String>) {
        match tree {
            syn::UseTree::Path(p) => walk(&p.tree, from_clr || p.ident == "kyubi_clr", out),
            syn::UseTree::Name(n) if from_clr => {
                out.insert(n.ident.to_string());
            }
            syn::UseTree::Rename(r) if from_clr => {
                out.insert(r.rename.to_string());
            }
            syn::UseTree::Group(g) => {
                for item in &g.items {
                    walk(item, from_clr, out);
                }
            }
            _ => {}
        }
    }
    struct Uses(BTreeSet<String>);
    impl<'ast> syn::visit::Visit<'ast> for Uses {
        fn visit_item_use(&mut self, node: &'ast syn::ItemUse) {
            walk(&node.tree, false, &mut self.0);
        }
    }
    let mut uses = Uses(BTreeSet::new());
    syn::visit::Visit::visit_file(&mut uses, file);
    uses.0
}

/// Whether code spells a path through the CLR (`kyubi_clr::output::Property`).
fn spells_clr(sig: &syn::Signature, block: &syn::Block) -> bool {
    struct Spells(bool);
    impl<'ast> syn::visit::Visit<'ast> for Spells {
        fn visit_path(&mut self, path: &'ast syn::Path) {
            self.0 |= path
                .segments
                .first()
                .is_some_and(|s| s.ident == "kyubi_clr");
            syn::visit::visit_path(self, path);
        }
    }
    let mut spells = Spells(false);
    syn::visit::Visit::visit_signature(&mut spells, sig);
    syn::visit::Visit::visit_block(&mut spells, block);
    spells.0
}

/// Whether code names one of `types`: an identifier or a macro's token.
fn names_any(types: &BTreeSet<String>, sig: &syn::Signature, block: &syn::Block) -> bool {
    struct Names<'a>(&'a BTreeSet<String>, bool);
    impl<'ast> syn::visit::Visit<'ast> for Names<'_> {
        fn visit_ident(&mut self, ident: &'ast syn::Ident) {
            self.1 |= self.0.contains(&ident.to_string());
        }
        fn visit_macro(&mut self, node: &'ast syn::Macro) {
            let tokens = node.tokens.to_string();
            self.1 |= tokens
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|word| self.0.contains(word));
            syn::visit::visit_macro(self, node);
        }
    }
    let mut names = Names(types, false);
    syn::visit::Visit::visit_signature(&mut names, sig);
    syn::visit::Visit::visit_block(&mut names, block);
    names.1
}

/// What one function builds for a codec: Sparkplug properties or templates (a `Property` or
/// `TemplateValue` struct literal, a `PropertyValue::<V>(..)`) and Arrow record building
/// (`RecordBatch`, `ArrowWriter`, an Arrow array or builder) in a file that uses an Arrow or
/// Parquet crate.
struct CodecBuilds {
    /// The types a metric holds in the Sparkplug codec ([`sparkplug_codec`]).
    content: &'static BTreeSet<String>,
    arrow_file: bool,
    properties: bool,
    /// A value of one of `content` built: a struct literal of one, or a path through one
    /// (`DataType::of(..)`, `MetricValue::Int64(..)`, `DataType::Double`); a pattern is not.
    sparkplug: bool,
    arrow: bool,
}

impl<'ast> syn::visit::Visit<'ast> for CodecBuilds {
    fn visit_expr_struct(&mut self, node: &'ast syn::ExprStruct) {
        if let Some(last) = node.path.segments.last().map(|s| s.ident.to_string()) {
            self.properties |= last == "Property" || last == "TemplateValue";
            self.sparkplug |= self.content.contains(&last);
        }
        syn::visit::visit_expr_struct(self, node);
    }
    fn visit_expr_path(&mut self, node: &'ast syn::ExprPath) {
        let segments = &node.path.segments;
        self.sparkplug |= segments
            .iter()
            .take(segments.len().saturating_sub(1))
            .any(|s| self.content.contains(&s.ident.to_string()));
        syn::visit::visit_expr_path(self, node);
    }
    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        if let syn::Expr::Path(path) = &*node.func {
            let names: Vec<String> = path
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect();
            if names.len() > 1 {
                self.properties |= names[names.len() - 2] == "PropertyValue";
            }
        }
        syn::visit::visit_expr_call(self, node);
    }
    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        // What `vec![..]`, `vec![x; n]`, `format!(..)` and the like build is built.
        let listed = node
            .parse_body_with(
                syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated,
            )
            .map(|args| args.into_iter().collect::<Vec<_>>());
        let repeated = || {
            node.parse_body_with(|input: syn::parse::ParseStream<'_>| {
                let value: syn::Expr = input.parse()?;
                input.parse::<syn::Token![;]>()?;
                let count: syn::Expr = input.parse()?;
                Ok(vec![value, count])
            })
        };
        if let Ok(args) = listed.or_else(|_| repeated()) {
            for arg in &args {
                syn::visit::Visit::visit_expr(self, arg);
            }
        }
        syn::visit::visit_macro(self, node);
    }
    fn visit_ident(&mut self, ident: &'ast syn::Ident) {
        let name = ident.to_string();
        self.arrow |= self.arrow_file
            && (name == "RecordBatch"
                || name == "ArrowWriter"
                || name.ends_with("Array")
                || name.ends_with("ArrayRef")
                || name.ends_with("Builder"));
    }
}

/// Whether a file uses an Arrow or Parquet crate (a path that starts with one).
fn uses_arrow(file: &syn::File) -> bool {
    struct Uses(bool);
    impl<'ast> syn::visit::Visit<'ast> for Uses {
        fn visit_path(&mut self, path: &'ast syn::Path) {
            if let Some(first) = path.segments.first() {
                let name = first.ident.to_string();
                self.0 |= name.starts_with("arrow") || name == "parquet";
            }
            syn::visit::visit_path(self, path);
        }
        fn visit_use_path(&mut self, path: &'ast syn::UsePath) {
            let name = path.ident.to_string();
            self.0 |= name.starts_with("arrow") || name == "parquet";
            syn::visit::visit_use_path(self, path);
        }
    }
    let mut uses = Uses(false);
    syn::visit::Visit::visit_file(&mut uses, file);
    uses.0
}

/// Each function of `file` (shipped code only) that builds a codec's form from the model outside
/// the CLR writer (hole 60: B8, B9 and B11):
/// - Sparkplug properties or templates built in a function that does not convert the writer's
///   form (names no type of the CLR's own) or that names the read model (a log record, a reading,
///   a context set): the engineering properties, the point identity, template definitions and
///   instances;
/// - in a package that depends on the Sparkplug codec, a function that names a reading or a
///   context set and builds a value of a type a metric holds in the codec (`DataType::of(..)`,
///   `MetricValue::..`; reading one in a pattern, as a decoder does, is not): the template model
///   built from the sealed set;
/// - Arrow records built in a function that names the read model (a Parquet file of readings).
///
/// The CLR and the codec itself (its own conversions between its forms) are not read.
fn codec_builds(package: &Package, file: &syn::File) -> Vec<String> {
    fn walk(items: &[syn::Item], judge: &mut dyn FnMut(&syn::Ident, &syn::Signature, &syn::Block)) {
        for item in items {
            match item {
                syn::Item::Fn(f) if !test_only(&f.attrs) => judge(&f.sig.ident, &f.sig, &f.block),
                syn::Item::Impl(i) if !test_only(&i.attrs) => {
                    for member in &i.items {
                        if let syn::ImplItem::Fn(f) = member
                            && !test_only(&f.attrs)
                        {
                            judge(&f.sig.ident, &f.sig, &f.block);
                        }
                    }
                }
                syn::Item::Mod(m) if !test_only(&m.attrs) => {
                    if let Some((_, inner)) = &m.content {
                        walk(inner, judge);
                    }
                }
                _ => {}
            }
        }
    }
    let (codec_package, content) = sparkplug_codec();
    if package.name.as_str() == CLR || package.name.as_str() == codec_package.as_str() {
        return Vec::new();
    }
    // The CLR's types as this file names them: brought in from the CLR by a `use`, or spelt by a
    // path through it. Naming one is converting the writer's form.
    let converts = clr_names(file);
    let sparkplug = depends_on(package, codec_package);
    let arrow_file = uses_arrow(file);
    let value_is_model = imports_model_value(file);
    let mut found = Vec::new();
    let mut judge = |name: &syn::Ident, sig: &syn::Signature, block: &syn::Block| {
        let mut builds = CodecBuilds {
            content,
            arrow_file,
            properties: false,
            sparkplug: false,
            arrow: false,
        };
        syn::visit::Visit::visit_signature(&mut builds, sig);
        syn::visit::Visit::visit_block(&mut builds, block);
        let names = |types: &'static BTreeSet<String>| {
            NamesModel::in_code(types, value_is_model, |n| {
                syn::visit::Visit::visit_signature(n, sig);
                syn::visit::Visit::visit_block(n, block);
            })
        };
        if builds.properties
            && (!(names_any(&converts, sig, block) || spells_clr(sig, block))
                || names(read_model_types()))
        {
            found.push(format!(
                "fn {name} builds Sparkplug properties or templates outside the writer"
            ));
        }
        if sparkplug && builds.sparkplug && names(read_data_types()) {
            found.push(format!(
                "fn {name} builds Sparkplug metrics from a reading or a context set"
            ));
        }
        if builds.arrow && names(read_model_types()) {
            found.push(format!("fn {name} builds Arrow records from the model"));
        }
    };
    walk(&file.items, &mut judge);
    found
}

/// What `package`'s shipped code builds from the model outside the CLR writer: a model encoder
/// it runs itself, or JSON built in a function that names a model type ([`model_types`]).
fn model_byte_faults(package: &Package, entries: &BTreeSet<String>) -> Vec<String> {
    let (own, json, broken) = model_byte_calls(package, entries);
    own.into_iter().chain(json).chain(broken).collect()
}

/// A package that builds bytes from the model and is not an output, and the one reason it keeps
/// them inside Kyubi, declared in its own manifest (`[package.metadata.kyubi] model-bytes`):
/// each reason is data (`tests/model_bytes_reasons.toml`: the dependencies the code must have
/// and must not have) and is checked against the code by [`model_bytes_reason_faults`].
fn model_bytes_reason(package: &Package) -> Option<&str> {
    package.metadata["kyubi"]["model-bytes"].as_str()
}

/// One reason a package may keep model bytes inside Kyubi: what its dependencies must and must
/// not name.
struct ModelBytesReason {
    needs: Vec<String>,
    never: Vec<String>,
}

fn model_bytes_reasons() -> BTreeMap<String, ModelBytesReason> {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/model_bytes_reasons.toml");
    let table: toml::Table = std::fs::read_to_string(path).unwrap().parse().unwrap();
    let names = |entry: &toml::Value, key: &str| -> Vec<String> {
        entry
            .get(key)
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .map(|n| n.as_str().expect("a crate name").to_owned())
            .collect()
    };
    table
        .get("reason")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .map(|(name, entry)| {
            assert!(
                entry["meaning"]
                    .as_str()
                    .is_some_and(|m| !m.trim().is_empty()),
                "model_bytes_reasons.toml: {name} has no meaning"
            );
            (
                name.clone(),
                ModelBytesReason {
                    needs: names(entry, "needs"),
                    never: names(entry, "never"),
                },
            )
        })
        .collect()
}

/// What breaks of `package`'s declared reason for building bytes from the model inside Kyubi,
/// read from its code and its dependencies, never trusted: it is a known reason, it is no output
/// (an output's bytes are the writer's), it runs no wire encoder itself (those are the writer's
/// for every reason), it does build such bytes (a reason nothing needs is a fault), and its
/// dependencies are the reason's: all it needs, none it must not have.
fn model_bytes_reason_faults(
    package: &Package,
    reason: &str,
    reasons: &BTreeMap<String, ModelBytesReason>,
    entries: &BTreeSet<String>,
) -> Vec<String> {
    let name = &package.name;
    let Some(rule) = reasons.get(reason) else {
        return vec![format!(
            "{name} declares an unknown model-bytes = \"{reason}\""
        )];
    };
    let mut faults = Vec::new();
    let (own, json, broken) = model_byte_calls(package, entries);
    faults.extend(broken);
    if implements_output_backend(package) {
        faults.push(format!(
            "{name} declares model-bytes = \"{reason}\" and is an output: its bytes are the writer's"
        ));
    }
    if !own.is_empty() {
        faults.push(format!(
            "{name} declares model-bytes = \"{reason}\" and runs a wire encoder itself: {own:?}"
        ));
    }
    if own.is_empty() && json.is_empty() {
        faults.push(format!(
            "{name} declares model-bytes = \"{reason}\" and builds no bytes from the model: remove it"
        ));
    }
    for needed in rule.needs.iter().filter(|n| !depends_on(package, n)) {
        faults.push(format!(
            "{name} declares model-bytes = \"{reason}\" and does not depend on {needed}"
        ));
    }
    for never in rule.never.iter().filter(|n| depends_on(package, n)) {
        faults.push(format!(
            "{name} declares model-bytes = \"{reason}\" and depends on {never}"
        ));
    }
    faults
}

/// What a package's `found` faults mean: any byte it builds from the model itself is a fault.
/// Nothing is pending: a package moves its bytes behind the CLR writer or, when they stay
/// inside Kyubi, declares why in its own data ([`model_bytes_reason`]).
fn model_bytes_verdict(package: &Package, found: &[String]) -> Option<String> {
    (!found.is_empty()).then(|| {
        format!(
            "{} builds bytes from the model itself: {found:?}",
            package.name
        )
    })
}

/// Every workspace package that writes the model out (found from its code, never listed: an
/// output, the context publication, the Sparkplug templates, the export command, whatever a later
/// hole adds) builds no bytes from it; the CLR writer does: no JSON, no model encoder, no
/// Sparkplug metric or property, no Arrow record. A package whose model bytes stay inside Kyubi
/// says why in its own data, and the guard checks that reason against its code. Nothing is
/// pending: there is no list of exceptions (`tests/model_bytes_pending.toml` is gone for good).
#[test]
fn nothing_but_the_clr_writer_builds_bytes_from_the_model() {
    let meta = metadata();
    let entries = writer_entry_points(&meta);
    let reasons = model_bytes_reasons();
    // An output whose CLR port is on another branch is held to the rule when that merges.
    let waiting = clr_pending();
    let mut faults = Vec::new();
    for package in meta.workspace_packages() {
        if let Some(reason) = model_bytes_reason(package) {
            faults.extend(model_bytes_reason_faults(
                package, reason, &reasons, &entries,
            ));
            continue;
        }
        if defines_model(package) || waiting.contains_key(package.name.as_str()) {
            continue;
        }
        let found = model_byte_faults(package, &entries);
        faults.extend(model_bytes_verdict(package, &found));
    }
    let pending =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/model_bytes_pending.toml");
    if pending.exists() {
        faults.push("tests/model_bytes_pending.toml is back: nothing is pending".to_owned());
    }
    assert!(faults.is_empty(), "{faults:#?}");
}

/// The widened guard is red on each shape of a planted violation, in a package that is no output:
/// a context set's JSON body, a row's JSON, a model encoder run directly, and the same code in
/// test code or in a function that names no model is not.
#[test]
fn the_model_bytes_guard_catches_a_violation_in_any_package() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let entries = writer_entry_points(&meta);
    let dir = tempfile::tempdir().unwrap();
    let count = std::cell::Cell::new(0);
    // A package that is no output: the one a library of the workspace is.
    let on = |code: &str| {
        count.set(count.get() + 1);
        let at = dir.path().join(format!("m{}", count.get()));
        planted(
            ws["native-webhook"],
            &at,
            serde_json::json!({"kyubi": {"package": true}}),
            code,
        )
    };
    for code in [
        "fn f(s: &Snapshot) -> Vec<u8> { serde_json::to_vec(s).unwrap() }",
        "fn f(p: &Projection) -> String { serde_json::to_string(&p.fields).unwrap() }",
        "fn f(p: &Projection) -> serde_json::Value { serde_json::json!({\"id\": p.id}) }",
        "fn f(e: &E) -> serde_json::Value { let s = e.open::<Snapshot>(); serde_json::json!({\"s\": s}) }",
        "fn f(t: &Thing) -> Vec<u8> { serde_json::to_vec(t).unwrap() }",
        "fn f(l: &L, e: &E) -> B { l.reading_body(e) }",
    ] {
        let package = on(code);
        assert!(
            !model_byte_faults(&package, &entries).is_empty(),
            "not caught: {code}"
        );
    }
    for code in [
        "fn f(s: &Snapshot) -> usize { s.things.len() }",
        "fn f(m: &str) -> serde_json::Value { serde_json::json!({\"text\": m}) }",
        "#[cfg(test)] fn f(s: &Snapshot) -> Vec<u8> { serde_json::to_vec(s).unwrap() }",
        "fn f(w: &W, e: &[E]) { w.model(e); }",
    ] {
        let package = on(code);
        assert!(
            model_byte_faults(&package, &entries).is_empty(),
            "wrongly caught: {code}"
        );
    }
    let bad = on("fn f(s: &Snapshot) -> Vec<u8> { serde_json::to_vec(s).unwrap() }");
    let clean = on("fn f() {}");
    let found = model_byte_faults(&bad, &entries);
    assert!(model_bytes_verdict(&bad, &found).is_some());
    assert!(model_bytes_verdict(&clean, &model_byte_faults(&clean, &entries)).is_none());
}

/// The codec kinds of the guard (hole 60: B8, B9, B11) are red on each planted violation and quiet
/// on the conversions the writer's forms need: Sparkplug engineering properties and the point
/// identity built from a point's facts, template definitions and instances, a template model built
/// from the sealed context set, Arrow records built from the log's readings; and not the session's
/// own metrics (bdSeq), a metric list or typed rows the writer built, a file that uses no Arrow
/// crate, or test code.
#[test]
fn the_model_bytes_guard_catches_sparkplug_and_arrow_built_from_the_model() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let entries = writer_entry_points(&meta);
    let dir = tempfile::tempdir().unwrap();
    let count = std::cell::Cell::new(0);
    // A planted package that, as a Sparkplug output does, depends on the codec.
    let (codec, _) = sparkplug_codec();
    let codec_dependency = meta
        .workspace_packages()
        .iter()
        .flat_map(|p| p.dependencies.iter())
        .find(|d| d.name == *codec && d.kind == DependencyKind::Normal)
        .cloned()
        .unwrap();
    let on = |code: &str| {
        count.set(count.get() + 1);
        let at = dir.path().join(format!("c{}", count.get()));
        let mut package = planted(
            ws["native-webhook"],
            &at,
            serde_json::json!({"kyubi": {"package": true}}),
            code,
        );
        package.dependencies.push(codec_dependency.clone());
        package
    };
    let arrow = "use arrow_array::{ArrayRef, Float64Array, RecordBatch};\n";
    for (code, kind) in [
        // B9: the engineering properties of a point's facts.
        (
            "fn engineering(k: &Keys, f: &Engineering) -> Vec<Property> { vec![Property { key: k.unit.clone(), value: PropertyValue::String(f.unit.clone()) }] }"
                .to_owned(),
            "properties",
        ),
        // B9: the point identity.
        (
            "fn identify(m: &mut Metric, c: ChannelId) { m.properties.push(prop(\"pointId\", PropertyValue::String(Some(c.to_string())))) }"
                .to_owned(),
            "properties",
        ),
        // B8: a template definition in a birth.
        (
            "fn births(model: &Model) -> MetricValue { MetricValue::Template(TemplateValue { version: None, template_ref: None, is_definition: true, metrics: Vec::new() }) }"
                .to_owned(),
            "properties",
        ),
        // A type spelt as a CLR form is but brought in from elsewhere (another crate's
        // `TemplateKind`) converts nothing.
        (
            "use kyubi_engine_api::views::TemplateKind;
fn definition(k: &TemplateKind) -> TemplateValue { TemplateValue { version: None, template_ref: None, is_definition: true, metrics: Vec::new() } }"
                .to_owned(),
            "properties",
        ),
        // A property built from the read model, even beside a CLR type.
        (
            "fn f(c: &Cell, s: &Snapshot) -> PropertyValue { PropertyValue::String(Some(s.version.clone())) }"
                .to_owned(),
            "properties",
        ),
        // B8: the template model built from the sealed set, in a `vec![x; n]` too.
        (
            "fn build(s: &Snapshot) -> Vec<DataType> { vec![DataType::Double; s.things.len()] }"
                .to_owned(),
            "Sparkplug metrics",
        ),
        (
            "fn build(s: &Snapshot, e: PayloadEncoding) -> Vec<DataType> { s.things.iter().map(|_| DataType::of(e)).collect() }"
                .to_owned(),
            "Sparkplug metrics",
        ),
        (
            "fn kinds(t: &Thing) -> MetricValue { MetricValue::String(t.id.clone()) }".to_owned(),
            "Sparkplug metrics",
        ),
        // B11: Arrow records of the log's readings.
        (
            format!("{arrow}fn batch(e: &[Envelope]) -> RecordBatch {{ RecordBatch::try_from_iter(e.iter().map(column)).unwrap() }}"),
            "Arrow",
        ),
        (
            format!("{arrow}fn column(e: &Envelope) -> ArrayRef {{ std::sync::Arc::new(Float64Array::from(vec![e.id().get() as f64])) }}"),
            "Arrow",
        ),
        (
            format!("{arrow}fn values(v: ScalarValue) -> Float64Array {{ Float64Array::from(vec![v.as_f64()]) }}"),
            "Arrow",
        ),
    ] {
        let found = model_byte_faults(&on(&code), &entries);
        assert!(
            found.iter().any(|f| f.contains(kind)),
            "not caught as {kind}: {code}: {found:?}"
        );
    }
    for code in [
        // The codec half of the writer's metric list.
        "use kyubi_clr::output::MetricList;
fn metric(list: &MetricList) -> Metric { Metric { properties: vec![Property { key: list.name(), value: PropertyValue::Int32(Some(1)) }], ..base() } }".to_owned(),
        "use kyubi_clr::output::{Cell, TemplateKind};
fn property(cell: &Cell) -> PropertyValue { PropertyValue::String(cell.text()) }
fn definition(k: &TemplateKind) -> TemplateValue { TemplateValue { version: Some(k.version().to_owned()), template_ref: None, is_definition: true, metrics: Vec::new() } }".to_owned(),
        "fn properties(p: &[kyubi_clr::output::Property]) -> Vec<Property> { p.iter().map(|p| Property { key: p.name().to_owned(), value: PropertyValue::Boolean(None) }).collect() }".to_owned(),
        // The session's own metric.
        "fn bd_seq(b: u64) -> Metric { Metric { value: Some(MetricValue::UInt64(b)), ..base() } }".to_owned(),
        // Arrow of the writer's typed rows.
        format!("{arrow}fn batch(rows: &[TypedRow]) -> RecordBatch {{ RecordBatch::try_from_iter(rows.iter().map(column)).unwrap() }}"),
        // No Arrow crate in the file: a type of its own.
        "fn f(e: &Envelope) -> LocalArray { LocalArray::new(e.id()) }".to_owned(),
        // A decoder reads the codec's values in patterns, beside the readings it makes.
        "fn read(p: &Payload, s: &Snapshot) -> Option<String> { match &p.value { Some(MetricValue::Template(t)) => t.template_ref.clone(), _ => None } }".to_owned(),
        // The codec's datatypes handed to the writer's loader name no reading or context set.
        "fn load(m: Model) -> Formats { Formats::new().with_metric_datatypes(DataType::value_kinds()) }".to_owned(),
        // Test code.
        "#[cfg(test)] fn identify(m: &mut Metric, c: ChannelId) { m.properties.push(prop(\"pointId\", PropertyValue::String(Some(c.to_string())))) }".to_owned(),
    ] {
        let found = model_byte_faults(&on(&code), &entries);
        assert!(found.is_empty(), "wrongly caught: {code}: {found:?}");
    }
}

/// A declared reason is checked against the code, not trusted: each rule is red on its planted
/// violation (an output, a wire encoder, a reason nothing needs, a missing or a forbidden
/// dependency, an unknown reason) and quiet on a package that keeps the reason.
#[test]
fn a_declared_model_bytes_reason_has_to_hold() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let entries = writer_entry_points(&meta);
    let reasons = model_bytes_reasons();
    assert!(reasons.len() >= 3, "the reasons are read from the file");
    let dir = tempfile::tempdir().unwrap();
    let count = std::cell::Cell::new(0);
    let json = "fn f(s: &Snapshot) -> Vec<u8> { serde_json::to_vec(s).unwrap() }";
    // A planted package that depends on exactly `deps` of the workspace's crates.
    let on = |reason: &str, deps: &[&str], code: &str| {
        count.set(count.get() + 1);
        let at = dir.path().join(format!("r{}", count.get()));
        let metadata = serde_json::json!({"kyubi": {"package": true, "model-bytes": reason}});
        let mut package = planted(ws["native-webhook"], &at, metadata, code);
        let known = |name: &str| {
            meta.workspace_packages()
                .iter()
                .flat_map(|p| p.dependencies.iter())
                .find(|d| d.name == name && d.kind == DependencyKind::Normal)
                .cloned()
                .unwrap_or_else(|| panic!("no workspace package depends on {name}"))
        };
        package.dependencies.clear();
        package.dependencies.extend(deps.iter().map(|d| known(d)));
        package
    };
    let faults =
        |p: &Package, reason: &str| model_bytes_reason_faults(p, reason, &reasons, &entries);
    let has = |found: Vec<String>, word: &str| found.iter().any(|f| f.contains(word));

    for (reason, rule) in &reasons {
        let needs: Vec<&str> = rule.needs.iter().map(String::as_str).collect();
        let held = on(reason, &needs, json);
        assert!(
            faults(&held, reason).is_empty(),
            "{reason}: {:?}",
            faults(&held, reason)
        );
        // Builds nothing from the model: the reason is not needed.
        let idle = on(reason, &needs, "fn f() {}");
        assert!(has(faults(&idle, reason), "builds no bytes"), "{reason}");
        // Runs a wire encoder itself.
        let encodes = on(
            reason,
            &needs,
            "fn f(l: &L, e: &E) -> B { l.reading_body(e) }",
        );
        assert!(has(faults(&encodes, reason), "wire encoder"), "{reason}");
        // Without a dependency it needs.
        for missing in &needs {
            let other: Vec<&str> = needs.iter().copied().filter(|n| n != missing).collect();
            let lacking = on(reason, &other, json);
            assert!(
                has(faults(&lacking, reason), "does not depend on"),
                "{reason}"
            );
        }
        // With one it must not have.
        for never in &rule.never {
            let mut all = needs.clone();
            all.push(never);
            let forbidden = on(reason, &all, json);
            assert!(
                has(faults(&forbidden, reason), "and depends on"),
                "{reason}"
            );
        }
    }
    // An output is never "inside Kyubi".
    let backend = format!(
        "struct P; impl kyubi_sink_process::server::Backend for P {{}}
{json}"
    );
    let output = on(
        "input-adapter",
        &["kyubi-adapter-contract", "kyubi-sink-process"],
        &backend,
    );
    assert!(has(faults(&output, "input-adapter"), "is an output"));
    // A reason the file does not have.
    let unknown = on("whatever", &[], json);
    assert!(has(faults(&unknown, "whatever"), "unknown model-bytes"));
}

/// A package planted in the workspace as `like` is, its manifest at `dir` with `metadata` as its
/// `[package.metadata]` and `code` as its `src/lib.rs`: what a new package looks like to a guard.
fn planted(
    like: &Package,
    dir: &std::path::Path,
    metadata: serde_json::Value,
    code: &str,
) -> Package {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/lib.rs"), code).unwrap();
    let mut package = serde_json::to_value(like).unwrap();
    package["name"] = serde_json::json!("planted-package");
    package["id"] = serde_json::json!("planted-package 0.1.0 (path+file:///planted)");
    package["manifest_path"] = serde_json::json!(dir.join("Cargo.toml"));
    package["metadata"] = metadata;
    // The package's own shipped code is the planted tree: its library target alone.
    let lib = package["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"].as_array().unwrap().iter().any(|k| k == "lib"))
        .cloned()
        .unwrap();
    package["targets"] = serde_json::json!([lib]);
    package["targets"][0]["src_path"] = serde_json::json!(dir.join("src/lib.rs"));
    serde_json::from_value(package).unwrap()
}

/// A new output, never listed anywhere, is found and held to the rule. An output with no CLR, one
/// that builds a body in a file nothing names, one pending on a branch that has merged, and one
/// that declares a reason its code does not bear out are all faults; the same output sending what
/// the writer builds (through `metrics_from` as through `messages`) is not.
#[test]
fn a_new_output_is_found_and_held_to_the_rule() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let entries = writer_entry_points(&meta);
    let none = BTreeMap::new();
    let dir = tempfile::tempdir().unwrap();
    let backend = "struct P; impl kyubi_sink_process::server::Backend for P {}\n";
    let count = std::cell::Cell::new(0);
    let on = |metadata: serde_json::Value, code: &str| {
        count.set(count.get() + 1);
        let code = format!("{backend}{code}");
        let at = dir.path().join(format!("p{}", count.get()));
        planted(ws["native-webhook"], &at, metadata, &code)
    };
    let faults = |p: &Package| clr_output_faults(p, &entries, &none);
    let plain = || serde_json::json!({"kyubi": {"package": true}});

    // An output with no CLR: no dependency, no entry point called.
    let mut no_clr = on(plain(), "fn send(e: &E) -> Vec<u8> { e.bytes() }");
    no_clr.dependencies.retain(|d| d.name != "kyubi-clr");
    assert_eq!(outputs([&no_clr]).len(), 1, "a new output is found");
    assert!(
        faults(&no_clr)
            .iter()
            .any(|f| f.contains("builds no wire body"))
    );
    // On the CLR but never calling it.
    let idle = on(plain(), "fn send(e: &E) -> Vec<u8> { e.bytes() }");
    assert!(
        faults(&idle)
            .iter()
            .any(|f| f.contains("calls no CLR writer entry point"))
    );

    // A body built in a file the package's module tree reaches, whatever its name.
    let clean = on(
        plain(),
        "mod extra; fn send(w: &W, e: &[E]) { w.messages(e); }",
    );
    let src = clean.manifest_path.parent().unwrap().join("src");
    let extra = src.join("extra.rs").into_std_path_buf();
    std::fs::write(&extra, "fn side() {}").unwrap();
    assert!(faults(&clean).is_empty(), "{:?}", faults(&clean));
    std::fs::write(
        &extra,
        "fn side(e: &Envelope) -> Vec<u8> { serde_json::to_vec(&e).unwrap() }",
    )
    .unwrap();
    assert!(
        faults(&clean)
            .iter()
            .any(|f| f.contains("extra.rs") && f.contains("builds a body"))
    );
    std::fs::write(&extra, "fn side(e: &Envelope) { let _ = json!({}); }").unwrap();
    assert!(faults(&clean).iter().any(|f| f.contains("json!")));
    std::fs::remove_file(&extra).unwrap();

    // Which files are shipped comes from the module tree, never from a file's name: a file named
    // like a test but declared without `cfg(test)` is read; one nothing declares, or one only a
    // test declares, is not.
    let body = "fn side(e: &Envelope) -> Vec<u8> { serde_json::to_vec(e).unwrap() }";
    let tree = on(
        plain(),
        "mod testing; mod tests; mod made_tests; mod nested; #[path = \"elsewhere.rs\"] mod moved; \
         #[cfg(test)] mod hidden; #[cfg(all(test, unix))] mod also_hidden; \
         fn send(w: &W, e: &[E]) { w.messages(e); }",
    );
    let src = tree.manifest_path.parent().unwrap().join("src");
    std::fs::create_dir_all(src.join("nested")).unwrap();
    for (name, text) in [
        ("testing.rs", body),
        ("tests.rs", body),
        ("made_tests.rs", body),
        ("nested.rs", "mod deeper;"),
        ("nested/deeper.rs", body),
        ("elsewhere.rs", body),
        ("hidden.rs", body),
        ("also_hidden.rs", body),
        ("orphan.rs", body),
    ] {
        std::fs::write(src.join(name), text).unwrap();
    }
    let read: Vec<String> = package_sources(&tree)
        .into_iter()
        .map(|(file, _)| file.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    for shipped in [
        "lib.rs",
        "testing.rs",
        "tests.rs",
        "made_tests.rs",
        "nested.rs",
        "deeper.rs",
        "elsewhere.rs",
    ] {
        assert!(read.iter().any(|f| f == shipped), "{shipped} in {read:?}");
    }
    for not_shipped in ["hidden.rs", "also_hidden.rs", "orphan.rs"] {
        assert!(!read.iter().any(|f| f == not_shipped), "{not_shipped}");
    }
    let found = faults(&tree);
    for file in [
        "testing.rs",
        "tests.rs",
        "made_tests.rs",
        "deeper.rs",
        "elsewhere.rs",
    ] {
        assert!(
            found
                .iter()
                .any(|f| f.contains(file) && f.contains("builds a body")),
            "{file}: {found:?}"
        );
    }
    assert!(
        !found
            .iter()
            .any(|f| f.contains("hidden.rs") || f.contains("orphan.rs"))
    );
    // The same names declared only in test code are test code.
    let gated = on(
        plain(),
        "#[cfg(test)] mod testing; #[cfg(test)] mod tests; \
         fn send(w: &W, e: &[E]) { w.messages(e); }",
    );
    let src = gated.manifest_path.parent().unwrap().join("src");
    std::fs::write(src.join("testing.rs"), body).unwrap();
    std::fs::write(src.join("tests.rs"), body).unwrap();
    assert!(faults(&gated).is_empty(), "{:?}", faults(&gated));

    // Every writer entry point counts, `metrics_from` among them.
    for call in [
        "w.metrics_from(r, e)",
        "w.rows(e)",
        "w.metrics(e)",
        "w.messages_from(r, e)",
    ] {
        let output = on(
            plain(),
            &format!("fn send(w: &W, r: R, e: &[E]) {{ {call}; }}"),
        );
        assert!(faults(&output).is_empty(), "{call}: {:?}", faults(&output));
    }
    let output = on(
        plain(),
        "fn send(w: &W, e: &[E]) { w.reading_body(e); w.metrics_from(e); }",
    );
    assert!(faults(&output).iter().any(|f| f.contains("reading_body")));

    // A pending output is skipped until the branch merges.
    let pending = BTreeMap::from([("planted-package".to_owned(), "other".to_owned())]);
    let waiting = on(plain(), "fn send(e: &E) -> Vec<u8> { e.bytes() }");
    assert!(clr_output_faults(&waiting, &entries, &pending).is_empty());
    assert!(
        clr_output_faults(&clean, &entries, &pending)
            .iter()
            .any(|f| f.contains("has merged"))
    );

    // A declared reason has to hold.
    let sealed = serde_json::json!({"kyubi": {"package": true, "carries": "sealed-records"}});
    let held = on(sealed.clone(), "fn send(e: &E) { e.to_bytes(); }");
    assert!(faults(&held).is_empty(), "{:?}", faults(&held));
    let forwards_nothing = on(sealed.clone(), "fn send(e: &E) {}");
    assert!(
        faults(&forwards_nothing)
            .iter()
            .any(|f| f.contains("forwards no sealed record"))
    );
    let encodes = on(
        sealed,
        "fn send(e: &E) { e.to_bytes(); kyubi_payload::encode(e); }",
    );
    assert!(
        faults(&encodes)
            .iter()
            .any(|f| f.contains("builds a model body"))
    );
    let silent = serde_json::json!({"kyubi": {"package": true, "carries": "no-model-data"}});
    let notice = on(
        silent.clone(),
        "fn send(m: &str) { let _ = serde_json::json!({\"text\": m}); }",
    );
    assert!(faults(&notice).is_empty(), "{:?}", faults(&notice));
    let typed = on(silent.clone(), "fn send(v: &Typed) {}");
    assert!(faults(&typed).iter().any(|f| f.contains("value type")));
    // A notice that serializes an opened reading is not "no model data": JSON is looked for in
    // an output that carries something instead of the CLR as in any other.
    for serializes in [
        "fn send(r: &Reading) { let _ = serde_json::to_vec(r); }",
        "fn send(e: &E) { let r: Reading = e.open(); let _ = serde_json::to_vec(&r); }",
        "fn send(e: &E) { let _ = serde_json::json!({ \"reading\": OutputRecord::of(e) }); }",
        "fn send(e: &Envelope) { let _ = serde_json::to_string(e); }",
    ] {
        let leaks = on(silent.clone(), serializes);
        assert!(
            faults(&leaks)
                .iter()
                .any(|f| f.contains("builds a model body")),
            "{serializes}: {:?}",
            faults(&leaks)
        );
    }
    let relays = on(
        serde_json::json!({"kyubi": {"package": true, "carries": "sealed-records"}}),
        "fn send(e: &Envelope) { e.to_bytes(); let _ = serde_json::to_vec(e); }",
    );
    assert!(
        faults(&relays)
            .iter()
            .any(|f| f.contains("builds a model body"))
    );
    let forwarding = on(silent, "fn send(e: &E) { e.to_wire(); }");
    assert!(
        faults(&forwarding)
            .iter()
            .any(|f| f.contains("forwards sealed records"))
    );
    let unknown = on(
        serde_json::json!({"kyubi": {"package": true, "carries": "whatever"}}),
        "fn f() {}",
    );
    assert!(
        faults(&unknown)
            .iter()
            .any(|f| f.contains("unknown carries"))
    );

    // A package that is no output is not an output.
    let library = planted(
        ws["native-webhook"],
        dir.path(),
        serde_json::json!({}),
        "fn f() {}",
    );
    assert!(outputs([&library]).is_empty());
}

/// The message-output guard is red on a planted encoder and green on the writer's call. Each
/// rule is shown to fail: a violation planted in code the rule reads is caught, and the same code
/// in test code, or in a function that names no model, is not.
#[test]
fn the_message_output_guard_catches_a_planted_encoder() {
    let meta = metadata();
    let entries = writer_entry_points(&meta);
    let read = |text: &str| MessageCalls::read(text, &entries).unwrap();
    for planted in [
        "fn f(e: &E) -> M { kyubi_payload::encode(&l, e, &i, &s) }",
        "fn f(e: &E) -> R { kyubi_sql_sink::Row::from_envelope(e) }",
        "fn f(l: &L, e: &E) -> B { l.reading_body(e) }",
    ] {
        assert!(!read(planted).own.is_empty(), "{planted}");
    }
    // JSON built from the model is caught wherever the code names the model: in the signature,
    // in the body, in a macro, or as the model's `Value`.
    for planted in [
        "fn f(e: &Envelope) -> Vec<u8> { serde_json::to_vec(&body(e)).unwrap() }",
        "fn f(e: &Envelope) -> serde_json::Value { serde_json::json!({\"a\": 1}) }",
        "fn f(r: &Reading) -> Vec<u8> { serde_json::to_vec(r).unwrap() }",
        "fn f(r: &OutputRecord) -> String { serde_json::to_string(r).unwrap() }",
        "fn f(r: &Row) -> Vec<u8> { serde_json::to_vec(&r.cells).unwrap() }",
        "fn f(r: &TypedRow) -> Vec<u8> { serde_json::to_vec(r).unwrap() }",
        "fn f(e: &E) -> Vec<u8> { let r: Reading = e.open(); serde_json::to_vec(&r).unwrap() }",
        "fn f(e: &E) -> Vec<u8> { let r = e.open::<Snapshot>(); serde_json::to_vec(&r).unwrap() }",
        "fn f(e: &E) -> serde_json::Value { let r = OutputRecord::of(e); json!({ \"p\": r.point }) }",
        "fn f(e: &E) -> serde_json::Value { json!({ \"v\": Envelope::of(e) }) }",
        "fn f(v: kyubi_adapter_contract::sample_reading::Value) -> Vec<u8> { serde_json::to_vec(&v).unwrap() }",
        "fn f(v: sample_reading::Value) -> Vec<u8> { serde_json::to_vec(&v).unwrap() }",
        "use kyubi_adapter_contract::sample_reading::Value; fn f(v: Value) -> Vec<u8> { serde_json::to_vec(&v).unwrap() }",
        "fn f(v: ScalarValue) -> Vec<u8> { serde_json::to_vec(&v).unwrap() }",
        "struct S; impl S { fn f(&self, e: &Envelope) -> Vec<u8> { serde_json::to_vec(e).unwrap() } }",
    ] {
        assert!(!read(planted).json.is_empty(), "{planted}");
    }
    for call in [
        "w.messages_from(r, e)",
        "w.metrics_from(r, e)",
        "w.rows(e)",
        "vec![w.bodies(e)]",
    ] {
        let clean = read(&format!(
            "fn f(w: &W, r: R, e: &[E]) {{ {call}; }} \
             #[cfg(test)] mod t {{ fn g() {{ serde_json::to_vec(&1).unwrap(); }} }}"
        ));
        assert!(
            clean.shared && clean.own.is_empty() && clean.json.is_empty(),
            "{call}"
        );
    }
    // Nothing is exempt by name: a function the package defines called `from_envelope` or
    // `reading_body` is still a model encoder, and so is one defined only in test code.
    for planted in [
        "fn from_envelope(e: &E) {} fn f(e: &E) { Row::from_envelope(e); }",
        "fn reading_body(e: &E) {} fn f(l: &L, e: &E) { l.reading_body(e); }",
        "#[cfg(test)] mod t { pub fn from_envelope() {} } fn f(e: &E) { Row::from_envelope(e); }",
        "#[cfg(test)] fn from_envelope() {} fn f(e: &E) { kyubi_sql_sink::Row::from_envelope(e); }",
    ] {
        assert!(!read(planted).own.is_empty(), "{planted}");
    }
    // The same writers in a function that names no model are not a body on the wire (a setting, a
    // request file); `serde_json::Value` is JSON, not the model.
    for clean in [
        "fn f(s: &S) -> Vec<u8> { serde_json::to_vec(s).unwrap() }",
        "fn f(v: &serde_json::Value) -> Vec<u8> { serde_json::to_vec(v).unwrap() }",
        "use serde_json::Value; fn f(v: &Value) -> Vec<u8> { serde_json::to_vec(v).unwrap() }",
        "fn f(m: &str) -> serde_json::Value { serde_json::json!({\"text\": m}) }",
    ] {
        let found = read(clean);
        assert!(found.json.is_empty() && found.own.is_empty(), "{clean}");
    }
    // Test code is not read, whichever way it is marked; code that only might be test code is.
    for test in [
        "#[cfg(test)] fn f(e: &Envelope) { serde_json::to_vec(e).unwrap(); }",
        "#[test] fn f(e: &Envelope) { serde_json::to_vec(e).unwrap(); }",
        "#[cfg(test)] mod t { fn f(e: &Envelope) { serde_json::to_vec(e).unwrap(); } }",
        "#[cfg(all(test, unix))] mod t { fn f(e: &Envelope) { serde_json::to_vec(e).unwrap(); } }",
        "struct S; #[cfg(test)] impl S { fn f(e: &Envelope) { serde_json::to_vec(e).unwrap(); } }",
        "struct S; impl S { #[cfg(test)] fn f(e: &Envelope) { serde_json::to_vec(e).unwrap(); } }",
    ] {
        assert!(read(test).json.is_empty(), "{test}");
    }
    for shipped in [
        "#[cfg(any(test, unix))] fn f(e: &Envelope) { serde_json::to_vec(e).unwrap(); }",
        "#[cfg(not(test))] fn f(e: &Envelope) { serde_json::to_vec(e).unwrap(); }",
        "#[cfg(unix)] mod t { fn f(e: &Envelope) { serde_json::to_vec(e).unwrap(); } }",
        "mod tests { fn f(e: &Envelope) { serde_json::to_vec(e).unwrap(); } }",
    ] {
        assert!(!read(shipped).json.is_empty(), "{shipped}");
    }
    // A comment naming them is not a call.
    let comment = read("/// serde_json::to_vec and w.messages()\nfn f() {}");
    assert!(comment.own.is_empty() && comment.json.is_empty() && !comment.shared);
}

/// The SQL target's own table drawing (`kyubi_sql_sink::layout`, `kyubi_sql_sink::mapped`) and
/// record row builder (`kyubi_sql_sink::Row::new`) that a file names, read from its
/// parsed code (test code included: a test that builds a row itself proves another encoder). The
/// `Row` type alone may be named (a database port's signature takes it). A comment or a string
/// naming them does not count.
#[derive(Default)]
struct SqlInternals {
    named: Vec<String>,
    /// `kyubi_sql_sink::Row` is brought in by a `use`.
    row: bool,
}

impl SqlInternals {
    const SQL_CRATE: &'static str = "kyubi_sql_sink";
    const INTERNALS: [&'static str; 2] = ["layout", "mapped"];

    fn read(text: &str) -> Self {
        let mut found = Self::default();
        syn::visit::Visit::visit_file(&mut found, &syn::parse_file(text).unwrap());
        found
    }

    fn check(&mut self, segments: &[String]) {
        if segments.first().map(String::as_str) == Some(Self::SQL_CRATE)
            && segments
                .get(1)
                .is_some_and(|s| Self::INTERNALS.contains(&s.as_str()))
        {
            self.named.push(segments.join("::"));
        }
    }

    fn use_tree(&mut self, prefix: &mut Vec<String>, tree: &syn::UseTree) {
        match tree {
            syn::UseTree::Path(p) => {
                prefix.push(p.ident.to_string());
                self.use_tree(prefix, &p.tree);
                prefix.pop();
            }
            syn::UseTree::Name(n) => {
                prefix.push(n.ident.to_string());
                self.check(prefix);
                self.row |= prefix.as_slice() == [Self::SQL_CRATE, "Row"];
                prefix.pop();
            }
            syn::UseTree::Rename(r) => {
                prefix.push(r.ident.to_string());
                self.check(prefix);
                if prefix.as_slice() == [Self::SQL_CRATE, "Row"] {
                    self.named
                        .push(format!("{}::Row as {}", Self::SQL_CRATE, r.rename));
                }
                prefix.pop();
            }
            syn::UseTree::Glob(_) => {
                // `use kyubi_sql_sink::*` brings every internal in.
                if prefix.len() == 1 && prefix[0] == Self::SQL_CRATE {
                    self.named.push(format!("{}::*", Self::SQL_CRATE));
                } else {
                    self.check(prefix);
                }
            }
            syn::UseTree::Group(g) => {
                for item in &g.items {
                    self.use_tree(prefix, item);
                }
            }
        }
    }
}

impl<'ast> syn::visit::Visit<'ast> for SqlInternals {
    fn visit_item_use(&mut self, node: &'ast syn::ItemUse) {
        self.use_tree(&mut Vec::new(), &node.tree);
    }
    fn visit_path(&mut self, node: &'ast syn::Path) {
        let segments: Vec<String> = node.segments.iter().map(|s| s.ident.to_string()).collect();
        self.check(&segments);
        if let [.., row, build] = segments.as_slice()
            && row == "Row"
            && (build == "from_envelope" || build == "new")
            && (segments[0] == Self::SQL_CRATE || self.row)
        {
            self.named.push(segments.join("::"));
        }
        syn::visit::visit_path(self, node);
    }
}

/// Only the SQL target crate draws SQL tables or builds a record's row (hole 60, rule F): no
/// other package, in its code or its tests, names `kyubi_sql_sink::layout`,
/// `kyubi_sql_sink::mapped` or `kyubi_sql_sink::Row` (and so never `Row::new`). Every
/// other output sends what the CLR writer builds.
#[test]
fn only_the_sql_target_names_its_layout_or_its_record_row() {
    let meta = metadata();
    let mut offenders = Vec::new();
    for package in workspace_packages(&meta).values() {
        if package.name.as_str() == "kyubi-sql-sink" {
            continue;
        }
        let root = package.manifest_path.parent().unwrap().as_std_path();
        let mut files = Vec::new();
        for dir in ["src", "tests", "examples", "benches"] {
            if root.join(dir).is_dir() {
                rust_files(&root.join(dir), &mut files);
            }
        }
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            // The planted fixtures below are this guard's own test data.
            if file.ends_with("kyubi-connectors/tests/architecture.rs") {
                continue;
            }
            let found = SqlInternals::read(&text);
            if !found.named.is_empty() {
                offenders.push(format!("{}: {:?}", file.display(), found.named));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "only the SQL target crate may name its layout or record row:\n{}",
        offenders.join("\n")
    );
}

/// The guard is red on each planted import or call, and green on the SQL target's public
/// session and the CLR writer.
#[test]
fn the_sql_internals_guard_catches_a_planted_import_or_row() {
    for planted in [
        "use kyubi_sql_sink::layout::Layout;",
        "use kyubi_sql_sink::{credential, layout};",
        "use kyubi_sql_sink::mapped as m;",
        "use kyubi_sql_sink::*;",
        "fn f(e: &E) { let _ = kyubi_sql_sink::Row::from_envelope(&l, e); }",
        "use kyubi_sql_sink::Row; fn f(e: &E) { let _ = Row::from_envelope(&l, e); }",
        "use kyubi_sql_sink::Row; fn f(i: I) { let _ = Row::new(i); }",
        "fn f(i: I) { let _ = kyubi_sql_sink::Row::new(i); }",
        "fn f() -> kyubi_sql_sink::layout::Layout { todo!() }",
    ] {
        assert!(!SqlInternals::read(planted).named.is_empty(), "{planted}");
    }
    for clean in [
        "use kyubi_sql_sink::{credential, failure, Documents};",
        "fn f(w: &W, e: &[E]) { w.rows(e); }",
        "async fn put(&mut self, row: &kyubi_sql_sink::Row) {}",
        "/// kyubi_sql_sink::layout\nfn f() { let _ = \"kyubi_sql_sink::Row\"; }",
    ] {
        assert!(SqlInternals::read(clean).named.is_empty(), "{clean}");
    }
}

/// The two answers to what a written body holds (docs/designs/output-map-gate.md), as
/// (package, module, function): a write profile's own fields (every output that writes through
/// the CLR writer, the line protocol's rows included) and a payload's own keys.
const BODY_ANSWERS: [(&str, &str, &str); 2] = [
    ("kyubi-clr", "output", "emitted"),
    ("kyubi-payload", "wire", "emitted"),
];

/// What one source file says about what a written body holds, read from its parsed code
/// outside test code (by [`what_a_body_holds_has_exactly_two_answers`]).
#[derive(Default)]
struct BodyHolds {
    /// Functions and methods (in an impl block or a trait) named `emitted` or `*_emitted`.
    defined: Vec<String>,
    /// Which of [`BODY_ANSWERS`] the code names, as `module::function`: a called function's
    /// path, or a path passed as an argument that has 2+ segments or is brought in by a `use`
    /// of one of them. Never a method name, a local variable or another module's function.
    called: BTreeSet<String>,
    /// Whether `DescribedField::self_made` is named, called or passed by path.
    self_made: bool,
    /// Whether `enable_mapped` is named, called or passed by path.
    mapped: bool,
    /// The file's module (its stem): a bare call to a free function the file defines is
    /// `module::function`.
    module: String,
    /// What each `use` brings in: local name to full path.
    uses: HashMap<String, Vec<String>>,
    /// The prefixes of `use prefix::*`.
    globs: Vec<Vec<String>>,
    /// Free functions the file defines outside test code.
    free_fns: HashSet<String>,
    /// Each path named: its segments, and whether it is a call's function.
    named: Vec<(Vec<String>, bool)>,
}

impl BodyHolds {
    fn read(file: &syn::File, module: &str) -> Self {
        use syn::visit::Visit;
        let mut code = Self {
            module: module.to_owned(),
            ..Self::default()
        };
        code.visit_file(file);
        for (path, call) in std::mem::take(&mut code.named) {
            if let Some(answer) = code.answer(&path, call) {
                code.called.insert(answer);
            }
        }
        code
    }

    fn test_only(attrs: &[syn::Attribute]) -> bool {
        attrs.iter().any(|a| {
            a.path().is_ident("test")
                || a.path().is_ident("cfg")
                    && a.parse_args::<syn::Ident>().is_ok_and(|i| i == "test")
        })
    }

    /// A function or method named `name`: its definition, then what its body names.
    fn function(&mut self, name: &syn::Ident, walk: impl FnOnce(&mut Self)) {
        let name = name.to_string();
        if name == "emitted" || name.ends_with("_emitted") {
            self.defined.push(name);
        }
        walk(self);
    }

    fn used(&mut self, tree: &syn::UseTree, mut prefix: Vec<String>) {
        match tree {
            syn::UseTree::Path(p) => {
                prefix.push(p.ident.to_string());
                self.used(&p.tree, prefix);
            }
            syn::UseTree::Name(n) if n.ident == "self" => {
                if let Some(last) = prefix.last().cloned() {
                    self.uses.insert(last, prefix);
                }
            }
            syn::UseTree::Name(n) => {
                prefix.push(n.ident.to_string());
                self.uses.insert(n.ident.to_string(), prefix);
            }
            syn::UseTree::Rename(r) => {
                if r.ident != "self" {
                    prefix.push(r.ident.to_string());
                }
                self.uses.insert(r.rename.to_string(), prefix);
            }
            syn::UseTree::Glob(_) => self.globs.push(prefix),
            syn::UseTree::Group(g) => {
                for item in &g.items {
                    self.used(item, prefix.clone());
                }
            }
        }
    }

    fn name(&mut self, path: &syn::Path, call: bool) {
        let segments = path.segments.iter().map(|s| s.ident.to_string()).collect();
        self.named.push((segments, call));
    }

    fn arguments<'a>(&mut self, args: impl IntoIterator<Item = &'a syn::Expr>) {
        for arg in args {
            if let syn::Expr::Path(p) = arg {
                self.name(&p.path, false);
            }
        }
    }

    /// Which of [`BODY_ANSWERS`] a named path is, once its `use` is resolved.
    fn answer(&self, path: &[String], call: bool) -> Option<String> {
        let full: Vec<String> = match path {
            [] => return None,
            [only] => {
                if let Some(used) = self.uses.get(only) {
                    used.clone()
                } else if let Some(glob) = self
                    .globs
                    .iter()
                    .find(|g| Self::is_answer(&[g.as_slice(), path].concat()).is_some())
                {
                    [glob.as_slice(), path].concat()
                } else if call && self.free_fns.contains(only) {
                    vec![self.module.clone(), only.clone()]
                } else {
                    return None;
                }
            }
            [first, rest @ ..] => match self.uses.get(first) {
                Some(used) => [used.as_slice(), rest].concat(),
                None => path.to_vec(),
            },
        };
        Self::is_answer(&full)
    }

    fn is_answer(full: &[String]) -> Option<String> {
        let full: Vec<&str> = full
            .iter()
            .map(String::as_str)
            .skip_while(|s| matches!(*s, "crate" | "self" | "super"))
            .collect();
        BODY_ANSWERS
            .iter()
            .find(|(package, module, function)| {
                let krate = package.replace('-', "_");
                full == [*module, *function] || full == [krate.as_str(), module, function]
            })
            .map(|(_, module, function)| format!("{module}::{function}"))
    }
}

impl<'ast> syn::visit::Visit<'ast> for BodyHolds {
    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if !Self::test_only(&node.attrs) {
            syn::visit::visit_item_mod(self, node);
        }
    }
    fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
        if !Self::test_only(&node.attrs) {
            syn::visit::visit_item_impl(self, node);
        }
    }
    fn visit_item_use(&mut self, node: &'ast syn::ItemUse) {
        if !Self::test_only(&node.attrs) {
            self.used(&node.tree, Vec::new());
        }
    }
    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        if !Self::test_only(&node.attrs) {
            self.free_fns.insert(node.sig.ident.to_string());
            self.function(&node.sig.ident, |me| syn::visit::visit_item_fn(me, node));
        }
    }
    fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
        if !Self::test_only(&node.attrs) {
            self.function(&node.sig.ident, |me| {
                syn::visit::visit_impl_item_fn(me, node);
            });
        }
    }
    fn visit_trait_item_fn(&mut self, node: &'ast syn::TraitItemFn) {
        if !Self::test_only(&node.attrs) {
            self.function(&node.sig.ident, |me| {
                syn::visit::visit_trait_item_fn(me, node);
            });
        }
    }
    /// A called function's path, and each path passed as an argument.
    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        if let syn::Expr::Path(f) = &*node.func {
            self.name(&f.path, true);
        }
        self.arguments(&node.args);
        syn::visit::visit_expr_call(self, node);
    }
    /// Each path passed as an argument (`.map(mapped::emitted)`); the method's own name is
    /// never one of the two.
    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        if node.method == "enable_mapped" {
            self.mapped = true;
        }
        self.arguments(&node.args);
        syn::visit::visit_expr_method_call(self, node);
    }
    /// Every path expression: `DescribedField::self_made` and `enable_mapped`, called or
    /// passed by path.
    fn visit_expr_path(&mut self, node: &'ast syn::ExprPath) {
        let names: Vec<String> = node
            .path
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect();
        if names.ends_with(&["DescribedField".into(), "self_made".into()]) {
            self.self_made = true;
        }
        if names.last().is_some_and(|last| last == "enable_mapped") {
            self.mapped = true;
        }
        syn::visit::visit_expr_path(self, node);
    }
}

/// The guard below reads what it claims: a function passed by path, a method in an impl block
/// or a trait, and a call to one of the two all count; test code never does. Each fixture is
/// valid Rust.
#[test]
fn what_a_body_holds_guard_reads_path_forms_methods_and_skips_tests() {
    let read = |text: &str| BodyHolds::read(&syn::parse_file(text).unwrap(), "lib");
    let passed = read(
        "fn d(l: &[String]) -> Vec<F> { l.iter().cloned().map(DescribedField::self_made).collect() }",
    );
    assert!(
        passed.self_made,
        "a path-form DescribedField::self_made is missed"
    );
    for (text, answer) in [
        (
            "fn d(l: &[L]) { l.iter().map(output::emitted); }",
            "output::emitted",
        ),
        (
            "fn d(k: &K) { kyubi_payload::wire::emitted(k); }",
            "wire::emitted",
        ),
        (
            "use kyubi_clr::output::emitted; fn d(l: &[L]) { l.iter().map(emitted); }",
            "output::emitted",
        ),
        (
            "use kyubi_payload::wire::{emitted as held}; fn d(k: &K) { held(k); }",
            "wire::emitted",
        ),
    ] {
        let code = read(text);
        assert_eq!(
            code.called,
            BTreeSet::from([answer.to_owned()]),
            "missed in {text}"
        );
    }
    let method = read("impl Layout { pub fn own_emitted(&self) -> u8 { 0 } }");
    assert_eq!(method.defined, ["own_emitted"], "an impl method is missed");
    let default = read("trait T { fn own_emitted(&self) -> u8 { 0 } }");
    assert_eq!(default.defined, ["own_emitted"], "a trait method is missed");
    let own = BodyHolds::read(
        &syn::parse_file("fn emitted(k: &K) {} fn d(k: &K) { emitted(k); }").unwrap(),
        "wire",
    );
    assert_eq!(
        own.called,
        BTreeSet::from(["wire::emitted".to_owned()]),
        "a call to the module's own emitted is missed"
    );
    let mapped = read("fn m(x: Option<M>) { x.map(package::enable_mapped); }");
    assert!(mapped.mapped, "a path-form enable_mapped is missed");
    let tests = read(concat!(
        "#[cfg(test)] mod t { fn a_emitted() {} }\n",
        "#[cfg(test)] impl L { fn b_emitted(&self) {} }\n",
        "impl L { #[cfg(test)] fn c_emitted(&self) { DescribedField::self_made(1); } }",
    ));
    assert!(
        tests.defined.is_empty() && !tests.self_made,
        "test code counted: {:?}",
        tests.defined
    );
}

/// Names that are not one of the two are refused: a local variable named `emitted`, an
/// `.emitted()` method, and an unrelated `emitted` function from another module.
#[test]
fn what_a_body_holds_guard_refuses_look_alikes() {
    for (text, module) in [
        (
            "fn d(l: &L) { let emitted = l.keys(); f(emitted); l.check(emitted); }",
            "lib",
        ),
        ("fn d() { let emitted = |x: u8| x; emitted(1); }", "lib"),
        (
            "fn d(l: &L) { l.emitted(); l.influx_emitted(); l.iter().map(L::own); }",
            "lib",
        ),
        (
            "impl L { fn influx_keys(&self) { self.influx_emitted(); } }",
            "lib",
        ),
        // The line protocol's old answer is one no more: its rows are a write profile's.
        (
            "use kyubi_sql_sink::mapped; fn d(l: &L) { mapped::influx_emitted(l); }",
            "lib",
        ),
        (
            "use other::emitted; fn d(k: &K) { emitted(k); k.iter().map(emitted); }",
            "lib",
        ),
        (
            "fn d(k: &K) { other::emitted(k); elsewhere::output::emitted(k); other::wire::emitted(k); }",
            "lib",
        ),
        ("fn emitted(k: &K) {} fn d(k: &K) { emitted(k); }", "other"),
        (
            "use other::output; fn d(k: &K) { output::emitted(k); }",
            "lib",
        ),
    ] {
        let code = BodyHolds::read(&syn::parse_file(text).unwrap(), module);
        assert!(
            code.called.is_empty(),
            "counted {:?} in {text}",
            code.called
        );
    }
}

/// What a written body holds has exactly two answers in the workspace (docs/designs/
/// output-map-gate.md): `kyubi_clr::output::Compiled::emitted` (a write profile's own fields,
/// InfluxDB's line protocol rows included) and `kyubi_payload::wire::emitted` (a payload's own
/// keys). No other function or method is named so; a package that takes the contract's lines
/// (`enable_mapped`) and answers a field `self_made` names one of them (called or passed by
/// path). Read from the parsed code ([`BodyHolds`]).
#[test]
fn what_a_body_holds_has_exactly_two_answers() {
    let meta = metadata();
    let mut defined = BTreeSet::new();
    let mut unbacked = Vec::new();
    for package in meta.workspace_packages() {
        let src = package
            .manifest_path
            .parent()
            .unwrap()
            .join("src")
            .into_std_path_buf();
        if !src.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        let mut all = BodyHolds::default();
        for path in files {
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            if stem.ends_with("tests") || stem == "testing" {
                continue;
            }
            let Some(file) = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| syn::parse_file(&text).ok())
            else {
                continue;
            };
            let code = BodyHolds::read(&file, &stem);
            for name in code.defined {
                defined.insert((package.name.to_string(), stem.clone(), name));
            }
            all.called.extend(code.called);
            all.self_made |= code.self_made;
            all.mapped |= code.mapped;
        }
        if all.mapped && all.self_made && all.called.is_empty() {
            unbacked.push(package.name.to_string());
        }
    }
    let two: BTreeSet<(String, String, String)> = BODY_ANSWERS
        .iter()
        .map(|(p, m, f)| ((*p).to_owned(), (*m).to_owned(), (*f).to_owned()))
        .collect();
    assert_eq!(
        defined, two,
        "what a body holds is answered by these two only"
    );
    assert!(
        unbacked.is_empty(),
        "packages answering self_made from lines without one of the two: {unbacked:?}"
    );
}

/// Top-level modules of kyubi-core: `src/<name>.rs` files and `src/<name>/` folders.
fn core_modules(meta: &Metadata) -> BTreeSet<String> {
    std::fs::read_dir(core_src(meta))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter_map(|path| {
            let stem = path.file_stem()?.to_str()?.to_owned();
            (path.is_dir() || path.extension().is_some_and(|e| e == "rs")).then_some(stem)
        })
        .filter(|stem| stem != "lib")
        .collect()
}

/// Rules 1: kyubi-core holds only the contract modules; no feature module joins it.
#[test]
fn core_holds_only_the_contract() {
    // Locked (3e): every feature left the core; the contract modules are all it holds.
    let meta = metadata();
    let modules = core_modules(&meta);
    let contract = BTreeSet::from(CORE_CONTRACT_MODULES.map(str::to_owned));
    let unknown: Vec<_> = modules.iter().filter(|m| !contract.contains(*m)).collect();
    assert!(
        unknown.is_empty(),
        "modules {unknown:?} joined {CORE}; a feature lives in its own crate"
    );
}

/// Rules 1: record.rs, ports.rs and envelope.rs name no feature, except the listed pairs that
/// may only shrink.
#[test]
fn contract_files_name_no_feature_beyond_the_shrinking_list() {
    let meta = metadata();
    let src = core_src(&meta);
    let mut named = BTreeSet::new();
    for file in CONTRACT_FILES {
        let text = std::fs::read_to_string(src.join(file))
            .unwrap()
            .to_lowercase();
        for word in FEATURE_WORDS {
            if text.contains(word) {
                named.insert((file, word));
            }
        }
    }
    let still: BTreeSet<(&str, &str)> = STILL_NAMED.iter().copied().collect();
    let new: Vec<_> = named.difference(&still).collect();
    assert!(
        new.is_empty(),
        "contract files newly name features: {new:?}"
    );
    let stale: Vec<_> = still.difference(&named).collect();
    assert!(
        stale.is_empty(),
        "{stale:?} no longer named: remove them from STILL_NAMED in the same commit"
    );
}

/// Rules 2: the core stays under its size cap; over it needs a brief.
#[test]
fn core_stays_under_its_size_cap() {
    let meta = metadata();
    let mut files = Vec::new();
    rust_files(&core_src(&meta), &mut files);
    let lines: usize = files
        .iter()
        .filter(|f| {
            !f.components()
                .any(|c| c.as_os_str() == "testing" || c.as_os_str() == "testing.rs")
        })
        .map(|f| std::fs::read_to_string(f).unwrap().lines().count())
        .sum();
    assert!(
        lines <= CORE_LINES_CAP,
        "{CORE} has {lines} lines of Rust, over its cap of {CORE_LINES_CAP}"
    );
}

/// Rules 3: the contract depends on nothing, a leaf on the core only, the adapter contract on the
/// core and leaves, a feature on the core, leaves, the adapter contract and only its declared
/// feature uses.
#[test]
fn core_family_tiers_depend_only_downward() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let tier = |name: &str| {
        CORE_FAMILY
            .iter()
            .find(|(m, _)| *m == name)
            .map(|(_, t)| *t)
    };
    assert_eq!(
        CORE_FAMILY
            .iter()
            .filter(|(_, t)| *t == Tier::Contract)
            .map(|(m, _)| *m)
            .collect::<Vec<_>>(),
        vec![CORE],
        "the contract is the core alone"
    );
    for (member, member_tier) in CORE_FAMILY {
        for dep in raw_workspace_deps(ws[*member], &ws) {
            let allowed = match (member_tier, tier(&dep)) {
                (Tier::Contract, _) => false,
                (_, Some(Tier::Contract)) => true,
                (Tier::Adapter | Tier::Feature, Some(Tier::Leaf)) => true,
                (Tier::Feature, Some(Tier::Adapter)) => true,
                (Tier::Feature, Some(Tier::Feature)) => {
                    FEATURE_USES.contains(&(*member, dep.as_str()))
                }
                _ => false,
            };
            assert!(allowed, "{member} may not depend on {dep}");
        }
    }
    for (user, used) in FEATURE_USES {
        assert_eq!(tier(user), Some(Tier::Feature), "{user} is not a feature");
        assert_eq!(tier(used), Some(Tier::Feature), "{used} is not a feature");
    }
}

/// Rules 4: no cycle between workspace crates, counting every dependency kind.
#[test]
fn workspace_has_no_dependency_cycle() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let edges: HashMap<&str, BTreeSet<&str>> = ws
        .iter()
        .map(|(name, package)| {
            let deps = package
                .dependencies
                .iter()
                .filter(|d| ws.contains_key(&d.name) && d.name != *name)
                .map(|d| d.name.as_str())
                .collect();
            (name.as_str(), deps)
        })
        .collect();
    // Depth-first search; a crate met again while still on the path closes a cycle.
    fn visit<'a>(
        node: &'a str,
        edges: &HashMap<&'a str, BTreeSet<&'a str>>,
        path: &mut Vec<&'a str>,
        done: &mut HashSet<&'a str>,
    ) {
        if done.contains(node) {
            return;
        }
        if let Some(at) = path.iter().position(|n| *n == node) {
            panic!("dependency cycle: {:?} -> {node}", &path[at..]);
        }
        path.push(node);
        for next in &edges[node] {
            visit(next, edges, path, done);
        }
        path.pop();
        done.insert(node);
    }
    let mut done = HashSet::new();
    for name in edges.keys() {
        visit(name, &edges, &mut Vec::new(), &mut done);
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct KindTable {
    frame: Frame,
    kind: Vec<KindRow>,
    /// Gap causes; checked against `GapCause` by kyubi-core's own tests.
    #[serde(rename = "gap_cause")]
    _gap_cause: Vec<toml::Value>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    site: u8,
    named: u8,
    #[serde(rename = "named_max_bytes")]
    _named_max_bytes: usize,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct KindRow {
    code: u8,
    name: String,
    owner: String,
    #[serde(default)]
    logs: Vec<String>,
}

fn kind_table(meta: &Metadata) -> KindTable {
    let path = meta.workspace_root.join("config/kinds.toml");
    toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Every `RecordKind` registration in the workspace: (crate, kind name). A registration is
/// `record_kind!(Type, "Name")` or a `NAMES` list in an `impl RecordKind`.
fn registered_kinds(meta: &Metadata) -> BTreeSet<(String, String)> {
    let ws = workspace_packages(meta);
    let mut found = BTreeSet::new();
    for (crate_name, package) in &ws {
        let mut files = Vec::new();
        rust_files(
            package
                .manifest_path
                .parent()
                .unwrap()
                .join("src")
                .as_std_path(),
            &mut files,
        );
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let mut lists = Vec::new();
            for (at, _) in text.match_indices("record_kind!(") {
                let call = &text[at..at + text[at..].find(')').unwrap()];
                if let Some((_, name)) = call.split_once(", \"") {
                    lists.push(name.trim_end_matches('"').to_owned());
                }
            }
            for (at, _) in text.match_indices("const NAMES: &'static [&'static str] = &[") {
                let list = &text[at..at + text[at..].find("];").unwrap()];
                let list = list.split_once("= &[").unwrap().1;
                lists.extend(
                    list.split(',')
                        .map(|n| n.trim().trim_matches('"').to_owned()),
                );
            }
            found.extend(
                lists
                    .into_iter()
                    .filter(|n| !n.is_empty() && !n.starts_with('$'))
                    .map(|n| (crate_name.clone(), n)),
            );
        }
    }
    found
}

/// Rules 6: codes in kinds.toml are unique, the frame codes are no kind, and every owner is a
/// workspace crate that registers that kind, and is the only crate that does.
#[test]
fn kind_table_codes_are_unique_and_owned_by_the_registering_crate() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let table = kind_table(&meta);
    let mut codes = HashSet::new();
    let mut names = HashSet::new();
    for row in &table.kind {
        assert!(codes.insert(row.code), "code {} is used twice", row.code);
        assert!(names.insert(&row.name), "kind {} is listed twice", row.name);
        assert!(
            ![table.frame.site, table.frame.named].contains(&row.code),
            "code {} is a frame code, never a listed kind",
            row.code
        );
        assert!(
            ws.contains_key(&row.owner),
            "owner {} is no workspace crate",
            row.owner
        );
        for log in &row.logs {
            assert!(
                log == kyubi_core::kinds::ANY || kyubi_core::LogKind::from_name(log).is_some(),
                "kind {} names an unknown log {log}",
                row.name
            );
        }
    }
    let registered = registered_kinds(&meta);
    for row in &table.kind {
        let by: Vec<_> = registered.iter().filter(|(_, n)| *n == row.name).collect();
        assert_eq!(
            by,
            vec![&(row.owner.clone(), row.name.clone())],
            "kind {} must be registered once, by its owner {}",
            row.name,
            row.owner
        );
    }
}

/// Rules 5: a record kind is decoded only by its owning crate: no crate but the owner turns a
/// kind code into that kind.
#[test]
fn record_kinds_are_decoded_only_by_their_owner() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let owners: BTreeSet<String> = kind_table(&meta)
        .kind
        .into_iter()
        .map(|r| r.owner)
        .collect();
    let decoder = format!("RecordType::{}", "from_code");
    for (name, package) in &ws {
        if owners.contains(name) {
            continue;
        }
        let mut files = Vec::new();
        let dir = package.manifest_path.parent().unwrap();
        for sub in ["src", "tests", "benches", "examples"] {
            let path = dir.join(sub);
            if path.exists() {
                rust_files(path.as_std_path(), &mut files);
            }
        }
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            assert!(
                !text.contains(&decoder),
                "{} decodes record kinds it does not own",
                file.display()
            );
        }
    }
}

/// Infrastructure sits below the features: fs, wal, process and config depend on no feature
/// crate in any way (normal, build or dev). A test that needs a feature lives in a crate above.
#[test]
fn infrastructure_depends_on_no_feature_crate_even_in_tests() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let features: BTreeSet<&str> = CORE_FAMILY
        .iter()
        .filter(|(_, tier)| *tier == Tier::Feature)
        .map(|(name, _)| *name)
        .collect();
    for name in [FS, "kyubi-wal", PROCESS, CONFIG] {
        let crossing: Vec<_> = ws[name]
            .dependencies
            .iter()
            .filter(|d| features.contains(d.name.as_str()))
            .map(|d| d.name.as_str())
            .collect();
        assert!(
            crossing.is_empty(),
            "{name} depends on feature crates {crossing:?}; move the test above both"
        );
    }
}

/// `pub use` of another workspace crate that predates the core split and is not part of it:
/// (crate, file under its `src/`, re-exported crate). May only shrink; a new entry is refused.
const KNOWN_REEXPORTS: &[(&str, &str, &str)] = &[
    ("kyubi-connectors", "opcua/node.rs", "kyubi_opcua_common"),
    (
        "kyubi-connectors",
        "opcua/sdk_limits.rs",
        "kyubi_opcua_common",
    ),
    ("kyubi-ingest-json", "plugin_host.rs", "kyubi_process"),
    ("kyubi-mapping-xlsx", "lib.rs", "kyubi_context"),
    ("kyubi-mapping-xlsx", "workspace.rs", "kyubi_context"),
    ("kyubi-mqtt", "builder.rs", "kyubi_protocol"),
    ("kyubi-mqtt", "kokonoe_sparkplug.rs", "kyubi_sparkplug"),
    ("kyubi-mqtt", "lib.rs", "kyubi_sparkplug"),
    ("kyubi-names", "lib.rs", "kyubi_process"),
    ("kyubi-sink-process", "conformance.rs", "kyubi_config"),
    ("kyubi-sink-process", "lib.rs", "kyubi_process"),
    ("kyubi-source-process", "conformance.rs", "kyubi_config"),
    ("kyubi-source-process", "lib.rs", "kyubi_process"),
    ("native-webhook", "lib.rs", "kyubi_http_sink"),
];

/// No crate re-exports another workspace crate (a forwarding `pub use` lets importers keep
/// naming a crate after its types moved, which undoes the split). Re-exports of a core-family
/// crate are never allowed; the unrelated ones above may only shrink.
#[test]
fn no_crate_re_exports_another_workspace_crate() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let crate_names: BTreeSet<String> = ws.keys().map(|name| name.replace('-', "_")).collect();
    let mut found = BTreeSet::new();
    for (name, package) in &ws {
        let src = package
            .manifest_path
            .parent()
            .unwrap()
            .join("src")
            .into_std_path_buf();
        if !src.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        let own = name.replace('-', "_");
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            for line in text.lines() {
                let Some(rest) = line.trim_start().strip_prefix("pub use ") else {
                    continue;
                };
                let target = rest
                    .trim_start_matches("::")
                    .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .next()
                    .unwrap_or_default();
                if target != own && crate_names.contains(target) {
                    let relative = file
                        .strip_prefix(&src)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    found.insert((name.clone(), relative, target.to_owned()));
                }
            }
        }
    }
    let family: Vec<_> = found
        .iter()
        .filter(|(_, _, target)| in_core_family(&target.replace('_', "-")))
        .collect();
    assert!(
        family.is_empty(),
        "re-exports of a core-family crate (fix the importers instead): {family:?}"
    );
    let known: BTreeSet<(String, String, String)> = KNOWN_REEXPORTS
        .iter()
        .map(|(a, b, c)| ((*a).to_owned(), (*b).to_owned(), (*c).to_owned()))
        .collect();
    let new: Vec<_> = found.difference(&known).collect();
    assert!(
        new.is_empty(),
        "re-exports of another workspace crate (fix the importers instead): {new:?}"
    );
    let gone: Vec<_> = known.difference(&found).collect();
    assert!(
        gone.is_empty(),
        "{gone:?} no longer re-exported: remove them from KNOWN_REEXPORTS in the same commit"
    );
}

/// Infrastructure: the hosts and leaf utilities every feature runs on. They name no feature:
/// no feature crate in their normal dependencies (test-support-only ones count as tests).
const INFRASTRUCTURE_HOSTS: [&str; 11] = [
    FS,
    "kyubi-wal",
    PROCESS,
    CONFIG,
    SECURITY,
    PROTOCOL,
    SINK,
    "kyubi-source-process",
    PLANT_SOURCE,
    PUSH_SOURCE,
    "kyubi-http-sink",
];

/// Adapter-side crates that speak a feature's contract as their output format or input: (crate,
/// contract). Nothing else on the adapter side names a feature crate. May only shrink.
const SPOKEN_CONTRACTS: &[(&str, &str)] = &[
    // Outputs render sealed context and gap recovery records (reviewer: their contract).
    ("kyubi-kafka", "kyubi-context-contract"),
    ("kyubi-mqtt", "kyubi-context-contract"),
    ("kyubi-mqtt", "kyubi-history-contract"),
    ("kyubi-sql-sink", "kyubi-context-contract"),
    ("kyubi-sink-context", "kyubi-context-contract"),
    // The OPC UA source recovers gaps by the history contract's planning rules.
    ("kyubi-connectors", "kyubi-history-contract"),
    // A write package executes commands: the command contract is its input.
    ("kyubi-opcua-write", "kyubi-command-contract"),
    ("kyubi-sparkplug-write", "kyubi-command-contract"),
    ("native-modbus-write", "kyubi-command-contract"),
    ("native-http-json-write", "kyubi-command-contract"),
    // The mapping screens show resolved context.
    ("kyubi-tui", "kyubi-context-contract"),
    // The notify output sends a rule's sealed action requests: the rules records are its input.
    ("native-notify", "kyubi-rules-contract"),
    // The write-suggest output hands a rule's sealed suggest_write requests to the gateway.
    ("native-write-suggest", "kyubi-rules-contract"),
    // Business packages: the submission wire builds the business observation record through the
    // business ingest port, and the business template declares its business presentation
    // section. kyubi-business holds only business types and record kinds (its runtime is in
    // kyubi-base and kyubi-command); the generic submission primitives are the core's.
    ("kyubi-ingest-json", "kyubi-business"),
    ("template-business", "kyubi-business"),
];

/// The adapter side: native packages, installed packages and the adapter crates.
fn adapter_side(name: &str, package: &Package) -> bool {
    name.starts_with("native-")
        || installed_package(package)
        || (ADAPTERS.contains(&name) && name != "kyubi-wal")
        || matches!(name, SINK_DATA | SINK_CONTEXT)
}

fn feature_crates() -> BTreeSet<&'static str> {
    CORE_FAMILY
        .iter()
        .filter(|(_, tier)| *tier == Tier::Feature)
        .map(|(name, _)| *name)
        // The command runtime is a feature too: adapters speak its contract, never the runtime.
        .chain([COMMAND])
        .collect()
}

/// Adapters depend only on the core (and its contract tier), never on a feature crate, except
/// the contracts listed as spoken; infrastructure depends on no feature crate at all.
#[test]
fn adapters_and_infrastructure_depend_on_no_feature_crate() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let features = feature_crates();
    let mut faults = Vec::new();
    for (name, package) in &ws {
        let infrastructure = INFRASTRUCTURE_HOSTS.contains(&name.as_str());
        if !infrastructure && !adapter_side(name, package) {
            continue;
        }
        for dependency in raw_workspace_deps(package, &ws) {
            if !features.contains(dependency.as_str()) {
                continue;
            }
            let spoken = SPOKEN_CONTRACTS
                .iter()
                .any(|(user, contract)| user == name && *contract == dependency);
            if infrastructure || !spoken {
                faults.push(format!("{name} -> {dependency}"));
            }
        }
    }
    assert!(
        faults.is_empty(),
        "adapter or infrastructure crates depend on feature crates: {faults:?}"
    );
    for (user, contract) in SPOKEN_CONTRACTS {
        assert!(
            raw_workspace_deps(ws[*user], &ws).contains(*contract),
            "{user} no longer depends on {contract}: remove it from SPOKEN_CONTRACTS"
        );
    }
}

// ---- R1: the engine is a library (tasks/done/refactor-r1.md) ----

/// Engine modules still inside the command crate (kyubi-base). Locked empty: the engine moved to
/// its library (kyubi-collector), and no engine module joins the command crate.
const ENGINE_IN_COMMANDS: [&str; 0] = [];

/// The engine library: the collector run loop and its workers, with the readers they use.
const COLLECTOR: &str = "kyubi-collector";

/// The run loop and its workers, the modules the engine rules read (in the engine library).
const ENGINE_MODULES: [&str; 12] = [
    "operations",
    "ops_metrics",
    "run",
    "run_alarms",
    "run_backfill",
    "run_business",
    "run_history",
    "run_kokonoe",
    "run_recovery",
    "run_reload",
    "run_sources",
    "state",
];

/// Text of a source file without its trailing `#[cfg(test)] mod`.
fn without_test_module(text: &str) -> std::borrow::Cow<'_, str> {
    // An inline `#[cfg(test)] mod name { .. }` is removed; a `#[cfg(test)] mod name;`
    // declaration (its file is read as test code by name) is left alone, and the rest of the
    // file after it is still production code.
    let mut out = String::new();
    let mut from = 0;
    let mut scan = 0;
    while let Some(at) = text[scan..].find("#[cfg(test)]") {
        let start = scan + at;
        let mut rest = text[start + "#[cfg(test)]".len()..].trim_start();
        while rest.starts_with("#[") {
            rest = rest[rest.find(']').map_or(rest.len(), |i| i + 1)..].trim_start();
        }
        let item = rest.strip_prefix("pub(crate) ").unwrap_or(rest);
        if let Some(name_on) = item.strip_prefix("mod ") {
            let head_end = name_on.find(['{', ';']).unwrap_or(name_on.len());
            if name_on[head_end..].starts_with('{') {
                let open = text.len() - name_on.len() + head_end;
                let mut depth = 0usize;
                let mut end = text.len();
                for (i, c) in text[open..].char_indices() {
                    match c {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                end = open + i + 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                out.push_str(&text[from..start]);
                from = end;
                scan = end;
                continue;
            }
        }
        scan = start + 1;
    }
    if from == 0 {
        return std::borrow::Cow::Borrowed(text);
    }
    out.push_str(&text[from..]);
    std::borrow::Cow::Owned(out)
}

/// Top-level modules of a crate: `src/<name>.rs` files and `src/<name>/` folders.
fn crate_modules(package: &Package) -> BTreeSet<String> {
    let src = package.manifest_path.parent().unwrap().join("src");
    std::fs::read_dir(src.as_std_path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter_map(|path| {
            let stem = path.file_stem()?.to_str()?.to_owned();
            (path.is_dir() || path.extension().is_some_and(|e| e == "rs")).then_some(stem)
        })
        .filter(|stem| !matches!(stem.as_str(), "lib" | "main"))
        .collect()
}

/// The program wires; it runs nothing itself: no log, no source or delivery host, no engine
/// module, and the command crate's engine modules only shrink.
#[test]
fn the_program_and_the_commands_hold_no_engine_logic() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let bin = raw_workspace_deps(ws[BIN], &ws);
    for engine_part in [
        "kyubi-wal",
        "kyubi-source-process",
        "kyubi-sink-process",
        PROCESS,
    ] {
        assert!(
            !bin.contains(engine_part),
            "{BIN} depends on {engine_part}: the engine runs in its library, the program wires it"
        );
    }
    let bin_modules = crate_modules(ws[BIN]);
    let engine_named: Vec<_> = bin_modules
        .iter()
        .filter(|m| m.starts_with("run") || ENGINE_IN_COMMANDS.contains(&m.as_str()))
        .collect();
    assert!(
        engine_named.is_empty(),
        "{BIN} holds engine modules {engine_named:?}"
    );
    let base = crate_modules(ws[BASE]);
    let listed = BTreeSet::from(ENGINE_IN_COMMANDS.map(str::to_owned));
    let joined: Vec<_> = base
        .iter()
        .filter(|m| m.starts_with("run") && !listed.contains(*m))
        .collect();
    assert!(
        joined.is_empty(),
        "engine modules {joined:?} joined {BASE}; they belong in the engine library"
    );
    let stale: Vec<_> = listed.iter().filter(|m| !base.contains(*m)).collect();
    assert!(
        stale.is_empty(),
        "{stale:?} left {BASE}: remove them from ENGINE_IN_COMMANDS in the same commit"
    );
}

/// The engine stamps with the clock the program passes in; reads in place only shrink.
#[test]
fn the_engine_takes_its_clock_from_outside() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let src = ws[COLLECTOR].manifest_path.parent().unwrap().join("src");
    let mut found = BTreeMap::new();
    for module in ENGINE_MODULES {
        let mut files = Vec::new();
        let file = src.join(format!("{module}.rs"));
        if file.exists() {
            files.push(file.into_std_path_buf());
        }
        let folder = src.join(module);
        if folder.exists() {
            rust_files(folder.as_std_path(), &mut files);
        }
        let reads: usize = files
            .iter()
            .filter(|f| {
                !f.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.contains("test"))
            })
            .map(|f| {
                let text = std::fs::read_to_string(f).unwrap();
                let code = without_test_module(&text);
                code.matches("log_view::now").count() + code.matches("SystemTime::now").count()
            })
            .sum();
        if reads > 0 {
            found.insert(module.to_owned(), reads);
        }
    }
    // Locked: every engine path stamps with the clock the program passes in.
    assert!(
        found.is_empty(),
        "clock reads in place in the engine (use the injected engine_ports::Clock): {found:?}"
    );
}

/// The engine opens its logs on the storage the program passes in: no engine module opens a
/// log on the disk by itself (`log_view::open`, `open_with_policy`), and every log it builds
/// names its storage.
#[test]
fn the_engine_opens_its_logs_on_the_storage_it_is_given() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let src = ws[COLLECTOR].manifest_path.parent().unwrap().join("src");
    let mut faults = Vec::new();
    for module in ENGINE_MODULES {
        let mut files = Vec::new();
        let file = src.join(format!("{module}.rs"));
        if file.exists() {
            files.push(file.into_std_path_buf());
        }
        let folder = src.join(module);
        if folder.exists() {
            rust_files(folder.as_std_path(), &mut files);
        }
        for file in files {
            let name = file
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if name.contains("test") {
                continue;
            }
            let text = std::fs::read_to_string(&file).unwrap();
            let code = without_test_module(&text);
            for opener in [
                "log_view::open(",
                "log_view::open_with_policy(",
                // The writer and readers open through the log opener the program passes in.
                ">::open(",
                ">::open_blocking(",
                "WalWriter::open(",
                "WalReader::open_detached(",
            ] {
                if code.contains(opener) {
                    faults.push(format!("{module}: {opener}"));
                }
            }
            let mut rest: &str = &code;
            while let Some(at) = rest.find("WalConfig::builder(") {
                let built = &rest[at..];
                let end = built.find(".build()").unwrap_or(built.len());
                if !built[..end].contains(".storage(") {
                    faults.push(format!("{module}: a log built without its storage"));
                }
                rest = &rest[at + 1..];
            }
        }
    }
    assert!(
        faults.is_empty(),
        "the engine opens logs on its own (use the log opener, engine_ports::Logs): {faults:?}"
    );
}

/// The engine names no command: not the command line, the roles, the run command or the status
/// command. The program composes them around the engine.
#[test]
fn the_engine_names_no_command() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let src = ws[COLLECTOR].manifest_path.parent().unwrap().join("src");
    let mut faults = Vec::new();
    for module in ENGINE_MODULES {
        let mut files = Vec::new();
        let file = src.join(format!("{module}.rs"));
        if file.exists() {
            files.push(file.into_std_path_buf());
        }
        let folder = src.join(module);
        if folder.exists() {
            rust_files(folder.as_std_path(), &mut files);
        }
        for file in files {
            let name = file
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if name.contains("test") {
                continue;
            }
            let text = std::fs::read_to_string(&file).unwrap();
            let code = without_test_module(&text);
            for command in [
                "crate::cli",
                "crate::role",
                "crate::launch",
                "crate::status",
            ] {
                if code.contains(command) {
                    faults.push(format!("{module}: {command}"));
                }
            }
        }
    }
    assert!(faults.is_empty(), "the engine names commands: {faults:?}");
}

/// Production text of one kyubi-base module (its file and folder, without test modules).
fn module_code(src: &cargo_metadata::camino::Utf8Path, module: &str) -> Vec<String> {
    let mut files = Vec::new();
    let file = src.join(format!("{module}.rs"));
    if file.exists() {
        files.push(file.into_std_path_buf());
    }
    let folder = src.join(module);
    if folder.exists() {
        rust_files(folder.as_std_path(), &mut files);
    }
    let mut code = Vec::new();
    while let Some(file) = files.pop() {
        if file
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.contains("test"))
        {
            continue;
        }
        let text = without_test_module(&std::fs::read_to_string(&file).unwrap()).into_owned();
        // A file the module includes by `#[path]` is part of the module.
        let mut rest = text.as_str();
        while let Some(at) = rest.find("#[path = \"") {
            rest = &rest[at + "#[path = \"".len()..];
            let included = &rest[..rest.find('"').unwrap_or(0)];
            files.push(file.parent().unwrap().join(included));
        }
        code.push(text);
    }
    code
}

/// The engine library reaches no command: it depends on no command crate (kyubi-base, a role,
/// the terminal screen) and on no terminal or argument library, so nothing it reaches can name a
/// command handler or the terminal's styling; it reports through `engine_ports::Report`.
#[test]
fn the_engine_library_depends_on_no_command_crate() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let closure = normal_closure(&meta, &ws[COLLECTOR].id);
    let banned: Vec<&String> = closure
        .iter()
        .filter(|n| {
            matches!(
                n.as_str(),
                BASE | BIN
                    | "kyubi-tui"
                    | "clap"
                    | "comfy-table"
                    | "indicatif"
                    | "termtree"
                    | "crossterm"
                    | "tracing-subscriber"
            ) || n.starts_with("kyubi-role-")
        })
        .collect();
    assert!(
        banned.is_empty(),
        "{COLLECTOR} reaches {banned:?}: the engine library holds no command and no terminal"
    );
}

/// Where the engine library still prints by itself (`println!`, `eprintln!`, its own stdout or
/// stderr) instead of reporting through `engine_ports::Report`. May only shrink.
const PRINTS_IN_ENGINE: [(&str, usize); 5] = [
    ("log_view", 2),
    ("names", 2),
    ("run", 1),
    ("state", 2),
    ("workspace", 1),
];

/// The engine library prints nothing beyond the shrinking list.
#[test]
fn the_engine_library_prints_only_what_is_listed() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let src = ws[COLLECTOR].manifest_path.parent().unwrap().join("src");
    let mut found = BTreeMap::new();
    for module in crate_modules(ws[COLLECTOR]) {
        // `println!` also counts `eprintln!`, `print!(` also `eprint!(`.
        let prints: usize = module_code(&src, &module)
            .iter()
            .map(|code| {
                ["println!", "print!(", "io::stdout()", "io::stderr()"]
                    .iter()
                    .map(|p| code.matches(p).count())
                    .sum::<usize>()
            })
            .sum();
        if prints > 0 {
            found.insert(module, prints);
        }
    }
    let listed: BTreeMap<String, usize> = PRINTS_IN_ENGINE
        .iter()
        .map(|(m, n)| ((*m).to_owned(), *n))
        .collect();
    assert_eq!(
        found, listed,
        "prints in the engine library: report through engine_ports::Report instead; a module \
         that prints less lowers PRINTS_IN_ENGINE in the same commit"
    );
}

/// A line on standard error that must never panic is said through the one `kyubi_fs::say!`
/// (hole 57): no crate writes its own copy. The package runtime is a leaf adapters reach
/// without the file utility, so it keeps its own one function.
#[test]
fn a_line_on_standard_error_is_said_through_the_one_say() {
    let mut copies = BTreeSet::new();
    for (path, code) in production_files() {
        let code: String = code.split_whitespace().collect();
        if (code.contains("writeln!(std::io::stderr()") || code.contains("writeln!(io::stderr()"))
            && path != "kyubi-package/src/lib.rs"
        {
            copies.insert(path);
        }
    }
    assert!(
        copies.is_empty(),
        "own copies of a stderr line; use kyubi_fs::say! (or kyubi_process::say): {copies:?}"
    );
}

/// The engine core: the contract and the bus every engine plugs into.
const ENGINE_CORE: &str = "kyubi-engine";

/// An engine, marked in its own manifest (`[package.metadata.kyubi] engine = true`); no list.
fn engine_package(package: &Package) -> bool {
    package.metadata["kyubi"]["engine"].as_bool() == Some(true)
}

/// Engines talk only through the bus: an engine depends on the engine core and never on another
/// engine (normal or test dependencies); the core knows no engine.
#[test]
fn engines_talk_only_through_the_bus() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let engines: BTreeSet<&str> = ws
        .iter()
        .filter(|(_, p)| engine_package(p))
        .map(|(name, _)| name.as_str())
        .collect();
    for name in &engines {
        let package = ws[*name];
        let deps: BTreeSet<&str> = package
            .dependencies
            .iter()
            .filter(|d| ws.contains_key(&d.name) && d.name != **name)
            .map(|d| d.name.as_str())
            .collect();
        assert!(
            deps.contains(ENGINE_CORE),
            "engine {name} does not plug into {ENGINE_CORE}"
        );
        let others: Vec<_> = deps.intersection(&engines).collect();
        assert!(
            others.is_empty(),
            "engine {name} depends on engines {others:?}; engines meet only through the bus"
        );
    }
    let core_deps = raw_workspace_deps(ws[ENGINE_CORE], &ws);
    let known: Vec<_> = core_deps
        .iter()
        .filter(|d| engines.contains(d.as_str()))
        .collect();
    assert!(known.is_empty(), "{ENGINE_CORE} names engines {known:?}");
}
/// Any engine crate, on the bus or not yet (`engine = "library"`, a library the composition
/// drives): marked in its own manifest.
fn engine_crate(package: &Package) -> bool {
    engine_package(package) || package.metadata["kyubi"]["engine"].as_str() == Some("library")
}

/// No engine crate depends on another engine crate, on the bus or not (normal, dev or build
/// dependencies): what two engines share lives in a library both depend on (kyubi-expr).
#[test]
fn no_engine_crate_depends_on_another() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let engines: BTreeSet<&str> = ws
        .iter()
        .filter(|(_, p)| engine_crate(p))
        .map(|(name, _)| name.as_str())
        .collect();
    assert!(engines.contains("kyubi-formula") && engines.contains("kyubi-rules-engine"));
    let mut found = Vec::new();
    for name in &engines {
        for dep in &ws[*name].dependencies {
            if dep.name != **name && engines.contains(dep.name.as_str()) {
                found.push(format!("{name} -> {}", dep.name));
            }
        }
    }
    assert!(found.is_empty(), "engines depend on engines: {found:?}");
}
// ---- Typed readings (tasks/done/clr-typed.md) ----

/// Production source text of a crate: `src/` without test modules, test files or fixtures.
fn production_text(package: &Package) -> Vec<String> {
    package_files(package)
        .into_iter()
        .map(|(_, text)| text)
        .collect()
}

/// [`production_text`], each with its file.
fn package_files(package: &Package) -> Vec<(std::path::PathBuf, String)> {
    package_sources(package)
        .into_iter()
        .map(|(f, text)| {
            // A trailing `#[cfg(test)]` module is test code.
            let text = match text.find("#[cfg(test)]") {
                Some(at) => text[..at].to_owned(),
                None => text,
            };
            (f, text)
        })
        .collect()
}

/// Every shipped source file of `package`, whole, found from its module tree: each library,
/// binary and proc-macro target's root file, then every `mod x;` a shipped file declares that is
/// not test-only (`#[cfg(test)]`, `#[cfg(all(test, ..))]`), by the file the compiler would read
/// (`x.rs`, `x/mod.rs` or a `#[path]`). A file is shipped because the module tree reaches it, not
/// because of its name: `tests.rs`, `testing.rs` and `*_tests.rs` are read when a shipped module
/// declares them without `cfg(test)`, and a file nothing declares is not compiled and not read.
/// Test modules inside a file are left to the reader to skip by their `#[cfg(test)]`, so code
/// after one is still read.
fn package_sources(package: &Package) -> Vec<(std::path::PathBuf, String)> {
    let mut found = Vec::new();
    for target in &package.targets {
        let shipped = target.kind.iter().any(|k| {
            matches!(
                k.to_string().as_str(),
                "lib" | "rlib" | "proc-macro" | "bin"
            )
        });
        if shipped {
            shipped_module(target.src_path.as_std_path(), true, &mut found);
        }
    }
    found
}

/// `file` and, below it, the shipped modules it declares (see [`package_sources`]).
fn shipped_module(file: &std::path::Path, root: bool, out: &mut Vec<(std::path::PathBuf, String)>) {
    if out.iter().any(|(seen, _)| seen == file) {
        return;
    }
    let text = std::fs::read_to_string(file).unwrap();
    out.push((file.to_path_buf(), text.clone()));
    // A file that does not parse is reported by its reader; nothing below it can be followed.
    let Ok(parsed) = syn::parse_file(&text) else {
        return;
    };
    let name = file
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let dir = file.parent().unwrap();
    // A crate root and `mod.rs` hold their modules beside them; `a.rs` holds them in `a/`.
    let below = if root || name == "mod" {
        dir.to_path_buf()
    } else {
        dir.join(name)
    };
    declared_modules(&parsed.items, dir, &below, out);
}

/// The shipped `mod x;` declarations among `items`: declared in a file of directory `dir`, whose
/// modules sit below `below`.
fn declared_modules(
    items: &[syn::Item],
    dir: &std::path::Path,
    below: &std::path::Path,
    out: &mut Vec<(std::path::PathBuf, String)>,
) {
    for item in items {
        let syn::Item::Mod(module) = item else {
            continue;
        };
        if test_only(&module.attrs) {
            continue;
        }
        let name = module.ident.to_string();
        match &module.content {
            // An inline module's own `mod x;` declarations sit below its name.
            Some((_, inner)) => declared_modules(inner, dir, &below.join(&name), out),
            None => {
                let path_attr = module.attrs.iter().find_map(|a| {
                    let syn::Meta::NameValue(nv) = &a.meta else {
                        return None;
                    };
                    let syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(path),
                        ..
                    }) = &nv.value
                    else {
                        return None;
                    };
                    a.path().is_ident("path").then(|| path.value())
                });
                let file = match path_attr {
                    Some(path) => dir.join(path),
                    None => {
                        let plain = below.join(format!("{name}.rs"));
                        if plain.is_file() {
                            plain
                        } else {
                            below.join(&name).join("mod.rs")
                        }
                    }
                };
                if file.is_file() {
                    shipped_module(&file, false, out);
                }
            }
        }
    }
}

/// A source adapter hands bytes and a language name to the CLR; only the CLR forms the sealed
/// reading. Crates on the source side (sources, source families, native readers, installed
/// packages) are scanned for the two ways a reading is formed.
#[test]
fn only_the_clr_forms_the_sealed_reading() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    // rustfmt spells both forms this way.
    let wire = |text: &str| text.matches("WireSample {").count();
    let payload = |text: &str| text.matches("Payload::from(").count();
    let exempt = [CORE, "kyubi-clr", "kyubi-adapter-contract"];
    let mut found = BTreeMap::new();
    for (name, package) in &ws {
        if exempt.contains(&name.as_str()) {
            continue;
        }
        let source_side = name.starts_with("native-")
            || installed_package(package)
            || matches!(
                name.as_str(),
                "kyubi-connectors" | "kyubi-fins" | "kyubi-iec104" | PLANT_SOURCE | PUSH_SOURCE
            );
        let count: usize = production_text(package)
            .iter()
            .map(|text| wire(text) + if source_side { payload(text) } else { 0 })
            .sum();
        if count > 0 {
            found.insert(name.clone(), count);
        }
    }
    // Locked: only kyubi-clr forms a sealed reading (`kyubi_clr::seal`).
    assert!(
        found.is_empty(),
        "crates forming the sealed reading themselves (use kyubi_clr::seal): {found:?}"
    );
}

// ---- R3: one shared package runtime (tasks/done/refactor-r3.md) ----

/// The shared package runtime.
const PACKAGE: &str = "kyubi-package";

/// Packages whose `main.rs` still builds its own runtime or reads `--package-manifest` itself.
/// May only shrink: a package that moves onto the shared package runtime leaves the list in
/// the same commit, and no new package joins it.
const OWN_START_UP: [&str; 6] = [
    "kyubi-mqtt",
    "native-http-json",
    "native-mqtt-in",
    "native-sql-in",
    "sealed-link",
    "template-business",
];

/// A package's start-up (the manifest flag, its runtime, its exit) is the shared runtime's;
/// the packages that still copy it are listed and only shrink.
#[test]
fn packages_start_through_the_shared_runtime() {
    let meta = metadata();
    let mut copying = BTreeSet::new();
    for package in meta.workspace_packages() {
        let main = package.manifest_path.parent().unwrap().join("src/main.rs");
        let Ok(text) = std::fs::read_to_string(&main) else {
            continue;
        };
        if [
            "new_multi_thread",
            "new_current_thread",
            "\"--package-manifest\"",
        ]
        .iter()
        .any(|own| text.contains(own))
        {
            copying.insert(package.name.to_string());
        }
    }
    let listed = BTreeSet::from(OWN_START_UP.map(str::to_owned));
    assert_eq!(
        copying, listed,
        "package start-up copied in main.rs: use the shared package runtime; a package that \
         moves onto it leaves OWN_START_UP in the same commit"
    );
}

/// R2 + R5 (tasks/done/refactor-r2-r5.md): one safe-save, one calendar, one hex. A new
/// hand-written copy in any crate's source fails here; use `kyubi_fs::{save, save_private,
/// replace}`, `kyubi_fs::calendar` and `kyubi_fs::hex` instead.
#[test]
fn file_saves_dates_and_hex_have_one_home() {
    // Files whose temporary-then-rename is not a plain file save, with why.
    const SAVE_EXCEPTIONS: [&str; 7] = [
        // the one safe-save itself
        "kyubi-fs/src/lib.rs",
        // log-format code: segments, the acknowledged head and recovery go through the WAL's
        // own fault-injectable storage
        "kyubi-wal/src/segment.rs",
        "kyubi-wal/src/acked.rs",
        "kyubi-wal/src/storage.rs",
        "kyubi-wal/src/recovery.rs",
        // a check between write and rename, and a create_new refusal kept as recovery evidence
        "kyubi-config/src/appearance.rs",
        "kyubi-config/src/packages.rs",
    ];
    // Files that still write a file plainly, with why; the list may only shrink.
    const PLAIN_WRITES: [&str; 6] = [
        // the OPC UA client's lock file (created, never holding data)
        "kyubi-connectors/src/opcua/insecure.rs",
        // the conformance harnesses' control files for the process they drive
        "kyubi-sink-process/src/conformance.rs",
        "kyubi-sql-sink/src/lib.rs",
        // the context bench (never shipped) writes its generated worlds
        "kyubi-context-bench/src/generate.rs",
        "kyubi-context-bench/src/main.rs",
        "kyubi-context-bench/src/source_files.rs",
    ];
    let mut plain_writers = BTreeSet::new();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                // Source only: tests, fixtures and benches may hold their own helpers.
                if !matches!(
                    name.as_str(),
                    "tests" | "target" | "benches" | "fixtures" | "examples"
                ) {
                    stack.push(path);
                }
                continue;
            }
            let relative = path
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if !name.ends_with(".rs")
                || !relative.contains("/src/")
                || name == "tests.rs"
                || name.ends_with("_tests.rs")
                || name == "testing.rs"
            {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            // Code before the first test module only.
            let code = text.split("#[cfg(test)]").next().unwrap_or("");
            if relative != "kyubi-fs/src/calendar.rs"
                && ["719_468", "719468", "146_097", "146097"]
                    .iter()
                    .any(|n| code.contains(n))
            {
                found.push(format!(
                    "{relative}: calendar arithmetic outside kyubi_fs::calendar"
                ));
            }
            if relative != "kyubi-fs/src/hex.rs"
                && [
                    "fn hex(",
                    "fn unhex(",
                    "fn to_hex(",
                    "fn from_hex(",
                    "fn encode_hex(",
                    "fn decode_hex(",
                ]
                .iter()
                .any(|f| code.contains(f))
            {
                found.push(format!("{relative}: a hex helper outside kyubi_fs::hex"));
            }
            // Hex text of bytes: kyubi_fs::hex only (kyubi-core's Hash32 display, below the
            // file crate, is the one exception).
            if !relative.starts_with("kyubi-fs/")
                && relative != "kyubi-core/src/id.rs"
                && code.contains(":02x}")
            {
                found.push(format!(
                    "{relative}: hex text written by hand (use kyubi_fs::hex)"
                ));
            }
            // A plain file write: kyubi_fs::save; the list of files still doing it may only shrink.
            if !relative.starts_with("kyubi-fs/")
                && !relative.starts_with("kyubi-wal/")
                && (code.contains("fs::write(") || code.contains("File::create("))
            {
                if PLAIN_WRITES.contains(&relative.as_str()) {
                    plain_writers.insert(relative.clone());
                } else {
                    found.push(format!(
                        "{relative}: a plain file write (use kyubi_fs::save, or kyubi_fs::replace for a rebuilt file)"
                    ));
                }
            }
            let renames_a_file = code.contains("rename(")
                && (code.contains("sync_all")
                    || code.contains(".tmp")
                    || code.contains("temporary"));
            let directory_move = relative.starts_with("kyubi-host/src/update/")
                || relative == "kyubi-host/src/service/logs.rs"
                || relative == "kyubi-base/src/state.rs";
            if renames_a_file && !directory_move && !SAVE_EXCEPTIONS.contains(&relative.as_str()) {
                found.push(format!(
                    "{relative}: a hand-written safe-save (use kyubi_fs::save)"
                ));
            }
        }
    }
    for gone in PLAIN_WRITES.iter().filter(|f| !plain_writers.contains(**f)) {
        found.push(format!(
            "{gone}: writes no file plainly any more; take it off PLAIN_WRITES"
        ));
    }
    found.sort();
    assert!(
        found.is_empty(),
        "one home each (R2, R5):\n{}",
        found.join("\n")
    );
}

/// A numeric const in source code is a limit unless it is a unit, a format or crypto fact, or a
/// protocol code. Limits belong in settings with today's value as the default, so a new numeric
/// const fails here unless `numeric_consts.toml` (beside this file) accepts it, by a name
/// pattern or by name and file, each with its reason. An accepted const that is gone fails too,
/// so the list stays true.
#[test]
fn numeric_consts_are_units_formats_or_accepted() {
    const NUMERIC: [&str; 15] = [
        "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize",
        "f32", "f64", "Duration",
    ];
    fn glob(pattern: &str, name: &str) -> bool {
        match pattern.split_once('*') {
            None => pattern == name,
            Some((head, rest)) => {
                name.starts_with(head)
                    && (0..=name.len() - head.len()).any(|at| glob(rest, &name[head.len() + at..]))
            }
        }
    }
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/numeric_consts.toml");
    let list: toml::Table = std::fs::read_to_string(&here).unwrap().parse().unwrap();
    let entries = |key: &str| -> Vec<toml::Table> {
        list.get(key)
            .and_then(toml::Value::as_array)
            .unwrap_or_else(|| panic!("numeric_consts.toml has no [[{key}]]"))
            .iter()
            .map(|entry| {
                let entry = entry.as_table().unwrap().clone();
                let reason = entry
                    .get("reason")
                    .and_then(toml::Value::as_str)
                    .unwrap_or("");
                assert!(
                    !reason.trim().is_empty(),
                    "{key} entry without a reason: {entry}"
                );
                entry
            })
            .collect()
    };
    let text = |entry: &toml::Table, key: &str| entry[key].as_str().unwrap().to_owned();
    let patterns: Vec<String> = entries("pattern").iter().map(|e| text(e, "name")).collect();
    let mut accepted: BTreeSet<(String, String)> = entries("accepted")
        .iter()
        .map(|e| (text(e, "file"), text(e, "name")))
        .collect();

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                // Source only: tests, fixtures and benches may size their own cases.
                if !matches!(
                    name.as_str(),
                    "tests" | "target" | "benches" | "fixtures" | "examples"
                ) {
                    stack.push(path);
                }
                continue;
            }
            let relative = path
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if !name.ends_with(".rs")
                || !relative.contains("/src/")
                || matches!(name.as_str(), "tests.rs" | "testing.rs" | "bench.rs")
                || name.ends_with("_tests.rs")
            {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            // Code before the first test module only.
            let code = text.split("#[cfg(test)]").next().unwrap_or("");
            for line in code.lines() {
                let mut rest = line.trim_start();
                for visibility in ["pub(crate) ", "pub(super) ", "pub "] {
                    rest = rest.strip_prefix(visibility).unwrap_or(rest);
                }
                let Some(rest) = rest.strip_prefix("const ") else {
                    continue;
                };
                let Some((ident, rest)) = rest.split_once(':') else {
                    continue;
                };
                let ident = ident.trim();
                let ty = rest.split('=').next().unwrap_or("").trim();
                let ty = ty.rsplit("::").next().unwrap_or(ty);
                if ident.is_empty()
                    || !ident
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                    || !NUMERIC.contains(&ty)
                    || patterns.iter().any(|p| glob(p, ident))
                {
                    continue;
                }
                if !accepted.remove(&(relative.clone(), ident.to_owned())) {
                    found.push(format!(
                        "[[accepted]]\nname = \"{ident}\"\nfile = \"{relative}\"\nreason = \"\""
                    ));
                }
            }
        }
    }
    found.sort();
    for (file, name) in &accepted {
        found.push(format!("accepted but gone: {name} in {file}"));
    }
    assert!(
        found.is_empty(),
        "numeric consts that are neither units nor formats nor accepted; move each limit into \
         settings with today's value as the default, or accept it with a reason in {}:\n{}",
        here.display(),
        found.join("\n")
    );
}

// ---- Rust audit (reviewer 2026-11-22): globals, sleep loops, copies, detached tasks ----

/// Production source files of the workspace: (path from `crates/`, text without test modules).
fn production_files() -> Vec<(String, String)> {
    let meta = metadata();
    let mut out = Vec::new();
    for package in meta.workspace_packages() {
        let root = package.manifest_path.parent().unwrap();
        let src = root.join("src");
        if !src.exists() {
            continue;
        }
        let mut files = Vec::new();
        rust_files(src.as_std_path(), &mut files);
        for file in files {
            let name = file
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if name.contains("test") || name == "testing.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&file).unwrap();
            let path = file
                .strip_prefix(root.parent().unwrap().as_std_path())
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.push((path, without_test_module(&text).into_owned()));
        }
    }
    out.sort();
    out
}

/// Process-wide state: `static`s holding a lock, a once-cell or an atomic. May only shrink;
/// state is built at the composition root and passed in.
const PROCESS_STATICS: [&str; 23] = [
    // Hidden from the first count by the test-module scan (fixed with it); the fail-closed
    // cipher step removes it.
    "kyubi-collector/src/at_rest.rs LIVE",
    "kyubi-base/src/role.rs HEALTH_LOCK",
    "kyubi-base/src/style.rs ENABLED",
    "kyubi-collector/src/state.rs OVERRIDE",
    "kyubi-connectors/src/opcua/source_setup.rs DECLARATION",
    "kyubi-connectors/src/opcua/certificate_subject.rs SCHEMA",
    "kyubi-documents/src/logbook.rs DATED",
    "kyubi-documents/src/datasheet.rs RANGE",
    "kyubi-documents/src/datasheet.rs ALARM",
    "kyubi-documents/src/datasheet.rs TYPE",
    "kyubi-documents/src/datasheet.rs TAG",
    "kyubi-fins/src/profile.rs PROFILE",
    "kyubi-host/src/service/windows.rs PLAN",
    "kyubi-iec104/src/profile.rs PROFILE",
    "kyubi-ingest-json/src/server_settings.rs SCHEMA",
    "kyubi-mqtt/src/settings.rs SCHEMA",
    "kyubi-opcua-common/src/native_sdk.rs SCHEMA",
    "kyubi-opcua-common/src/write_settings.rs SCHEMA",
    "kyubi-role-deploy/src/limits.rs LIMITS",
    "kyubi-role-rules/src/runtime/live.rs REMEMBERED",
    "kyubi-role-screen/src/front_door_writes.rs LEAVING",
    "kyubi-tui/src/theme.rs ASSET",
    "native-mqtt-in/src/package.rs COUNTER",
];

/// Process-wide state in infrastructure crates: none may be added, and these go first.
const INFRASTRUCTURE_STATICS: [&str; 2] = [
    "kyubi-config/src/packages.rs VERIFIED",
    "kyubi-fs/src/lib.rs COUNTER",
];

/// The process-wide statics, as `"<file> <NAME>"`.
fn process_statics() -> BTreeSet<String> {
    let kinds = [
        "Mutex", "OnceLock", "LazyLock", "Lazy<", "Atomic", "RwLock", "OnceCell",
    ];
    let mut found = BTreeSet::new();
    for (path, text) in production_files() {
        for line in text.lines() {
            let line = line.trim_start();
            let line = line
                .strip_prefix("pub(crate) ")
                .or_else(|| line.strip_prefix("pub(super) "))
                .or_else(|| line.strip_prefix("pub "))
                .unwrap_or(line);
            let Some(rest) = line.strip_prefix("static ") else {
                continue;
            };
            // `NAME: Type` (the first colon not part of a `::` path).
            let Some((name, ty)) = rest.split_once(": ") else {
                continue;
            };
            if kinds.iter().any(|k| ty.contains(k)) {
                found.insert(format!("{path} {}", name.trim()));
            }
        }
    }
    found
}

/// Statics holding process-wide state only shrink, and infrastructure gains none.
#[test]
fn process_wide_state_only_shrinks() {
    let found = process_statics();
    let listed: BTreeSet<String> = PROCESS_STATICS
        .iter()
        .chain(INFRASTRUCTURE_STATICS.iter())
        .map(|s| (*s).to_owned())
        .collect();
    assert_eq!(
        found, listed,
        "process-wide statics: build the state at the composition root and pass it in; one that \
         goes leaves PROCESS_STATICS (or INFRASTRUCTURE_STATICS) in the same commit"
    );
}

/// Files with a `for _ in 0..N` loop that sleeps (a retry by waiting). May only shrink: wait on
/// the event itself (a join, a channel, a notify), never a count of sleeps.
const SLEEP_LOOPS: [&str; 0] = [];

/// No retry by counted sleeps beyond the shrinking list.
#[test]
fn no_retry_by_counted_sleeps() {
    let mut found = BTreeSet::new();
    for (path, text) in production_files() {
        let mut rest = text.as_str();
        while let Some(at) = rest.find("for _") {
            rest = &rest[at..];
            let head = &rest[..rest.find('{').unwrap_or(rest.len())];
            if head.contains(" in 0..") {
                let body = &rest[head.len()..];
                let mut depth = 0usize;
                let mut end = body.len();
                for (i, c) in body.char_indices() {
                    match c {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                end = i;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if body[..end].contains("sleep") {
                    found.insert(path.clone());
                }
            }
            rest = &rest[1..];
        }
    }
    let listed = BTreeSet::from(SLEEP_LOOPS.map(str::to_owned));
    assert_eq!(
        found, listed,
        "retry by counted sleeps: wait on the event; a file that stops leaves SLEEP_LOOPS"
    );
}

/// Pairs of production files sharing more than half of their lines (at least 30 shared lines
/// of 20 characters or more). May only shrink: one copy, used by both.
const COPIED_FILES: [(&str, &str); 3] = [
    (
        "kyubi-collector/src/run_recovery.rs",
        "kyubi-connectors/src/opcua/backfill.rs",
    ),
    ("kyubi-fins/src/package.rs", "kyubi-iec104/src/package.rs"),
    (
        "native-http-json/src/main.rs",
        "template-business/src/main.rs",
    ),
];

/// No two production files are mostly copies of each other beyond the shrinking list.
#[test]
fn no_file_is_mostly_a_copy_of_another() {
    let files: Vec<(String, BTreeSet<String>)> = production_files()
        .into_iter()
        .map(|(path, text)| {
            let lines = text
                .lines()
                .map(str::trim)
                .filter(|l| l.len() >= 20 && !l.starts_with("//"))
                .map(str::to_owned)
                .collect();
            (path, lines)
        })
        .collect();
    let mut found = BTreeSet::new();
    for (i, (a, left)) in files.iter().enumerate() {
        for (b, right) in &files[i + 1..] {
            let shared = left.intersection(right).count();
            let smaller = left.len().min(right.len());
            if shared >= 30 && shared * 2 > smaller {
                found.insert((a.clone(), b.clone()));
            }
        }
    }
    let listed: BTreeSet<(String, String)> = COPIED_FILES
        .iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect();
    assert_eq!(
        found, listed,
        "files that are mostly copies: keep one, used by both; a pair that stops leaves \
         COPIED_FILES"
    );
}

/// Detached tasks and threads in the roles, the engine and the base: a spawn whose handle is
/// dropped (nobody joins it, so it can outlive its owner). Per file, may only shrink.
const DETACHED_SPAWNS: [(&str, usize); 8] = [
    ("kyubi-base/src/commands/workspace_ui.rs", 2),
    ("kyubi-collector/src/operations/storage.rs", 1),
    ("kyubi-collector/src/run.rs", 1),
    ("kyubi-role-screen/src/ask_drafts.rs", 1),
    ("kyubi-role-screen/src/front_door.rs", 1),
    ("kyubi-role-screen/src/front_door_ask.rs", 1),
    ("kyubi-role-screen/src/front_door_reads.rs", 1),
    ("kyubi-role-screen/src/front_door_trend.rs", 1),
];

/// Spawns in roles, the engine and the base keep their handle beyond the shrinking list.
#[test]
fn no_detached_tasks_in_roles_engine_or_base() {
    let starts = [
        "tokio::spawn(",
        "tokio::task::spawn(",
        "std::thread::spawn(",
        "thread::spawn(",
        "std::thread::Builder::new()",
    ];
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    for (path, text) in production_files() {
        let owner = path.split('/').next().unwrap_or_default();
        if !(owner.starts_with("kyubi-role-")
            || matches!(owner, "kyubi-base" | COLLECTOR | ENGINE_CORE))
        {
            continue;
        }
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let line = line.trim();
            let statement = line
                .strip_prefix("let _ = ")
                .map(|s| (s, true))
                .unwrap_or((line, false));
            if !starts.iter().any(|s| statement.0.starts_with(s)) {
                continue;
            }
            let previous = lines[..i]
                .iter()
                .rev()
                .map(|l| l.trim())
                .find(|l| !l.is_empty() && !l.starts_with("//"))
                .unwrap_or("");
            // A statement of its own (not a value returned, bound or passed): its handle drops.
            if statement.1 || previous.ends_with([';', '{', '}']) {
                *found.entry(path.clone()).or_default() += 1;
            }
        }
    }
    let listed: BTreeMap<String, usize> = DETACHED_SPAWNS
        .iter()
        .map(|(p, n)| ((*p).to_owned(), *n))
        .collect();
    assert_eq!(
        found, listed,
        "detached tasks: keep the handle and join it (or hand it to the bus); a file with fewer \
         lowers DETACHED_SPAWNS"
    );
}

/// Every crate takes lints: the workspace's (`[lints] workspace = true`) or its own tables
/// (`[lints.rust]`, `[lints.clippy]`, for the few crates allowed an isolated `unsafe`).
#[test]
fn every_crate_has_lints() {
    let meta = metadata();
    let mut missing = Vec::new();
    for package in meta.workspace_packages() {
        let text = std::fs::read_to_string(package.manifest_path.as_std_path()).unwrap();
        let manifest: toml::Table = toml::from_str(&text).unwrap();
        let lints = manifest.get("lints").and_then(toml::Value::as_table);
        let has = lints.is_some_and(|l| {
            l.get("workspace").and_then(toml::Value::as_bool) == Some(true)
                || (l.contains_key("rust") && l.contains_key("clippy"))
        });
        if !has {
            missing.push(package.name.to_string());
        }
    }
    missing.sort();
    assert!(missing.is_empty(), "crates without lints: {missing:?}");
}

// ---- Formula engine (tasks/done/formula-engine.md) ----

/// Every KPI is a formula in a pack: no crate's production code names one of the shipped
/// formulas (as an identifier or a word, in any case), so a new KPI never needs code.
#[test]
fn no_kpi_is_named_in_code() {
    let meta = metadata();
    let folder = meta.workspace_root.join("config/formulas");
    let mut ids = BTreeSet::new();
    for entry in std::fs::read_dir(&folder).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "toml") {
            continue;
        }
        let pack: toml::Table = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for formula in pack
            .get("formula")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
        {
            ids.insert(formula["id"].as_str().unwrap().to_ascii_lowercase());
        }
    }
    assert!(ids.len() >= 4, "the shipped packs hold the example KPIs");
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut found = BTreeSet::new();
    for (name, package) in workspace_packages(&meta) {
        for text in production_text(package) {
            let lower = text.to_ascii_lowercase();
            for token in lower.split(|c: char| !word(c)) {
                if ids.contains(token) {
                    found.insert(format!("{name}: {token}"));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "KPIs named in code (put them in a formula pack): {found:?}"
    );
}

/// Every production log configuration names how its records are kept at rest: through the
/// site's choice (`at_rest::chosen`, a log opener's `at_rest`), or by its own `.cipher(..)`,
/// `.plaintext(why)` or `.sealed()`. kyubi-wal refuses to build one without (fails closed);
/// this finds a missing choice before it runs.
#[test]
fn every_production_log_names_its_at_rest_choice() {
    let mut missing = Vec::new();
    for (path, text) in production_files() {
        let mut from = 0;
        while let Some(at) = text[from..].find("WalConfig::builder(") {
            let start = from + at;
            let before = &text[start.saturating_sub(48)..start];
            let wrapped = before.contains("chosen(") || before.contains("at_rest(");
            let end = text[start..]
                .find(".build()")
                .map_or(text.len(), |i| start + i);
            let chain = &text[start..end];
            let named = [".cipher(", ".plaintext(", ".sealed()"]
                .iter()
                .any(|c| chain.contains(c));
            if !wrapped && !named {
                let line = text[..start].matches('\n').count() + 1;
                missing.push(format!("{path}:{line}"));
            }
            from = start + 1;
        }
    }
    assert!(
        missing.is_empty(),
        "log configurations with no at-rest choice: {missing:?}"
    );
}

// ---- R6: one command tree (tasks/done/refactor-r6.md) ----

/// The base's top-level commands (variants of `cli::Command`). May only shrink, to the six
/// groups of the front door (look, run, setup, context, act, data).
const TOP_LEVEL_COMMANDS: [&str; 23] = [
    "Names",
    "Kokonoe",
    "Connections",
    "Adapters",
    "Settings",
    "AdapterSettings",
    "Status",
    "Open",
    "Export",
    "Import",
    "Check",
    "Workspace",
    "Browse",
    "Cert",
    "Run",
    "Read",
    "Verify",
    "Mapping",
    "Ontology",
    "State",
    "Keys",
    "Demo",
    "Model",
];

/// Command modules that reach the engine library directly (`kyubi_collector::` paths in
/// production code), with how often. May only shrink: a command moves onto the engine API.
/// `launch.rs` composes the engine for `kyubi run` and is not counted.
const COMMANDS_REACHING_THE_ENGINE: [(&str, usize); 38] = [
    ("adapters.rs", 4),
    ("browse.rs", 2),
    ("business_preview.rs", 8),
    ("cert.rs", 12),
    ("cli.rs", 1),
    ("commands/adapter_settings.rs", 2),
    ("commands/keys.rs", 3),
    ("commands/kokonoe.rs", 8),
    ("commands/log_view.rs", 5),
    ("commands/mapping_export.rs", 19),
    ("commands/mapping_import.rs", 21),
    ("commands/mapping_review.rs", 5),
    ("commands/names.rs", 9),
    ("commands/ontology_proposals.rs", 3),
    ("commands/settings.rs", 1),
    ("commands/workspace.rs", 25),
    ("commands/workspace_discovery.rs", 6),
    ("commands/workspace_package_new.rs", 9),
    ("commands/workspace_package_setup.rs", 10),
    ("commands/workspace_ui.rs", 43),
    ("connections.rs", 40),
    ("demo_reset.rs", 2),
    ("equipment_templates.rs", 2),
    ("inspect.rs", 12),
    ("lib.rs", 12),
    ("mapping_export.rs", 3),
    ("mapping_import.rs", 2),
    ("mapping_review.rs", 3),
    ("mapping_view.rs", 3),
    ("model_show.rs", 3),
    ("ontology_proposals.rs", 1),
    ("ontology_show.rs", 6),
    ("role.rs", 7),
    ("scan.rs", 5),
    ("secrets.rs", 4),
    ("status.rs", 9),
    ("style.rs", 3),
    ("workspace_context.rs", 10),
];

/// The command tree only shrinks to its six groups.
#[test]
fn the_command_tree_only_shrinks() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let cli = ws[BASE].manifest_path.parent().unwrap().join("src/cli.rs");
    let text = std::fs::read_to_string(cli).unwrap();
    let start = text.find("pub enum Command {").unwrap();
    let body = &text[start..start + text[start..].find("\n}").unwrap()];
    let found: BTreeSet<String> = body
        .lines()
        .filter(|l| l.starts_with("    ") && !l.starts_with("     "))
        .filter_map(|l| {
            let name: String = l
                .trim_start()
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect();
            name.starts_with(|c: char| c.is_ascii_uppercase())
                .then_some(name)
        })
        .collect();
    let listed = BTreeSet::from(TOP_LEVEL_COMMANDS.map(str::to_owned));
    assert_eq!(
        found, listed,
        "top-level commands: a new one goes inside one of the six groups; one that leaves \
         leaves TOP_LEVEL_COMMANDS in the same commit"
    );
}

/// Commands reach the engine through the engine API; direct reach only shrinks.
#[test]
fn commands_reach_the_engine_only_as_listed() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let src = ws[BASE].manifest_path.parent().unwrap().join("src");
    let mut files = Vec::new();
    rust_files(src.as_std_path(), &mut files);
    let mut found = BTreeMap::new();
    for file in files {
        let name = file
            .strip_prefix(src.as_std_path())
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if name.contains("test") || name == "launch.rs" {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        let count = without_test_module(&text)
            .matches("kyubi_collector::")
            .count();
        if count > 0 {
            found.insert(name, count);
        }
    }
    let listed: BTreeMap<String, usize> = COMMANDS_REACHING_THE_ENGINE
        .iter()
        .map(|(m, n)| ((*m).to_owned(), *n))
        .collect();
    assert_eq!(
        found, listed,
        "commands reaching the engine library directly: go through the engine API; a module \
         that reaches less lowers COMMANDS_REACHING_THE_ENGINE in the same commit"
    );
}

// ---- Promotion (tasks/done/promotion.md) ----

/// The files outside kyubi-promotion that read a definition file from a repo. May only shrink.
const READS_DEFINITION_FILES: [&str; 1] = ["kyubi-role-rules/src/book.rs"];

/// Git is the exchange, never the source of truth: kyubi-promotion reaches no log (it depends on
/// the strict loader and the file utility only), and a function that reads a repo file as a
/// definition seals nothing itself; it may only propose a waiting version, which runs once a
/// person on the site approves it through the rule book.
#[test]
fn nothing_runs_from_a_repo_file_without_a_local_approval() {
    let meta = metadata();
    let workspace = workspace_packages(&meta);
    let promotion = workspace["kyubi-promotion"];
    let deps: BTreeSet<String> = promotion
        .dependencies
        .iter()
        .filter(|d| d.kind == cargo_metadata::DependencyKind::Normal)
        .filter(|d| workspace.contains_key(&d.name))
        .map(|d| d.name.clone())
        .collect();
    let allowed: BTreeSet<String> = ["kyubi-strict", "kyubi-fs"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    assert!(
        deps.is_subset(&allowed),
        "kyubi-promotion reaches beyond the loader and the file utility: {deps:?}"
    );
    let mut readers = BTreeSet::new();
    let mut sealing = Vec::new();
    for (path, text) in production_files() {
        if path.starts_with("kyubi-promotion/") {
            continue;
        }
        let mut chunks: Vec<String> = vec![String::new()];
        for line in text.lines() {
            let t = line.trim_start();
            if t.starts_with("fn ") || t.starts_with("pub fn ") || t.starts_with("pub(crate) fn ") {
                chunks.push(String::new());
            }
            let last = chunks.last_mut().expect("one chunk");
            last.push_str(line);
            last.push('\n');
        }
        for chunk in chunks {
            if !chunk.contains("kyubi_promotion::file::read(") {
                continue;
            }
            readers.insert(path.clone());
            let seals = [
                "seal(",
                "seal_if(",
                "RuleDefinition",
                "BindingDefinition",
                "RuleDecision",
            ]
            .iter()
            .any(|w| chunk.contains(w));
            if seals {
                let name = chunk.lines().next().unwrap_or("").trim().to_owned();
                sealing.push(format!("{path}: {name}"));
            }
        }
    }
    assert!(
        sealing.is_empty(),
        "functions that read a repo file and seal it themselves: {sealing:?}"
    );
    let listed: BTreeSet<String> = READS_DEFINITION_FILES
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    assert!(
        readers.is_subset(&listed),
        "new readers of repo definition files (may only shrink): {:?}",
        readers.difference(&listed).collect::<Vec<_>>()
    );
    assert_eq!(
        readers, listed,
        "a reader left: shrink READS_DEFINITION_FILES"
    );
}

/// Text that was UTF-8 read as Windows-1252 and saved again (an ellipsis shown as three odd characters) reaches people's
/// logs and screens as gibberish. No source, settings or package file may hold it.
#[test]
fn no_text_is_double_encoded() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(root.join("crates")).unwrap() {
        let crate_dir = entry.unwrap().path();
        for part in ["src", "tests"] {
            if crate_dir.join(part).is_dir() {
                rust_files(&crate_dir.join(part), &mut files);
            }
        }
    }
    for dir in ["config", "connectors"] {
        let mut pending = vec![root.join(dir)];
        while let Some(next) = pending.pop() {
            for entry in std::fs::read_dir(&next).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                } else if path.extension().is_some_and(|e| e == "toml") {
                    files.push(path);
                }
            }
        }
    }
    let broken = '\u{e2}'.to_string() + "\u{20ac}";
    let found: Vec<String> = files
        .iter()
        .filter(|path| {
            std::fs::read_to_string(path).is_ok_and(|text| text.contains(broken.as_str()))
        })
        .map(|path| path.display().to_string())
        .collect();
    assert!(found.is_empty(), "double-encoded text in: {found:?}");
}

/// Every refusal a person meets on the review and apply paths of mapping edits (place, confirm,
/// correct), set-up edits and rules says why (owner 2026-11-25): a stated `Reason`, its code and
/// one plain sentence. A bare `InvalidRequest` is left only for a request the screens never send
/// (a malformed shape), and says so with a `shape:` comment on its line or the two before it.
#[test]
fn review_and_apply_refusals_carry_a_reason() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let files = [
        "kyubi-role-screen/src/front_door.rs",
        "kyubi-role-screen/src/front_door_tags.rs",
        "kyubi-role-screen/src/front_door_setup.rs",
        "kyubi-role-screen/src/front_door_rules.rs",
        "kyubi-collector/src/behaviour.rs",
        "kyubi-front-door/src/tag_pattern.rs",
        "kyubi-engine-api/src/views.rs",
        "kyubi-role-rules/src/book.rs",
        "kyubi-role-rules/src/runtime/trial.rs",
    ];
    let mut bare = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(root.join(file)).unwrap();
        let code = without_test_module(&text);
        let lines: Vec<&str> = code.lines().collect();
        for (at, line) in lines.iter().enumerate() {
            if line.contains("InvalidRequest")
                && !lines[at.saturating_sub(2)..=at]
                    .iter()
                    .any(|l| l.contains("shape:"))
            {
                bare.push(format!("{file}:{}: {}", at + 1, line.trim()));
            }
        }
    }
    assert!(
        bare.is_empty(),
        "refusals without a reason (use api::Reason, or mark a malformed request `shape:`): {bare:#?}"
    );
}

/// Placing is generic (owner 2026-11-25): the required levels, the site's own levels and the
/// proposed chain come only from the active schema pack's data. No level id a shipped pack
/// declares appears as a string literal in the code that asks, proposes and places them.
#[test]
fn placing_names_no_schema_level_in_code() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut ids = std::collections::BTreeSet::new();
    for entry in std::fs::read_dir(root.join("../context/schema")).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        let pack: toml::Table = toml::from_str(&text).unwrap();
        for level in pack
            .get("levels")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(id) = level.get("id").and_then(toml::Value::as_str) {
                ids.insert(id.to_owned());
            }
        }
    }
    assert!(!ids.is_empty(), "the shipped packs declare levels");
    let files = [
        "kyubi-front-door/src/tag_pattern.rs",
        "kyubi-role-screen/src/front_door_tags.rs",
        "kyubi-role-screen/src/front_door_setup.rs",
        "kyubi-collector/src/schema_settings.rs",
        "kyubi-schema-choices/src/lib.rs",
    ];
    let mut found = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(root.join(file)).unwrap();
        let code = without_test_module(&text);
        for (at, line) in code.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            for id in &ids {
                if line.contains(&format!("\"{id}\"")) {
                    found.push(format!("{file}:{}: \"{id}\"", at + 1));
                }
            }
        }
    }
    assert!(found.is_empty(), "level ids in placing code: {found:#?}");
}

/// Vendors are profiles only (rules.md 13): the generic HTTP family names no vendor. The
/// vendors are read from the data, not listed here: every `connectors/<name>/card.toml` with
/// a `[profile] of = ...` is a vendor profile, and its folder name (without `native-`) is
/// the word the generic code must not hold, in code, strings or comments.
#[test]
fn the_generic_http_family_names_no_vendor_profile() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut vendors = BTreeSet::new();
    let mut generic = BTreeSet::from(["native-http-json-write".to_owned()]);
    for entry in std::fs::read_dir(root.join("connectors")).unwrap() {
        let folder = entry.unwrap().path();
        let Ok(card) = std::fs::read_to_string(folder.join("card.toml")) else {
            continue;
        };
        let card: toml::Table = toml::from_str(&card).unwrap();
        if let Some(of) = card
            .get("profile")
            .and_then(|p| p.get("of"))
            .and_then(|o| o.as_str())
        {
            let name = folder.file_name().unwrap().to_string_lossy().to_string();
            vendors.insert(name.trim_start_matches("native-").to_lowercase());
            generic.insert(of.to_owned());
        }
    }
    assert!(
        vendors.contains("openmaint"),
        "the profiles are read: {vendors:?}"
    );
    for entry in std::fs::read_dir(root.join("crates")).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().to_string();
        if name.starts_with("kyubi-http") {
            generic.insert(name);
        }
    }
    let word = |text: &str, vendor: &str| {
        text.match_indices(vendor).any(|(at, _)| {
            let before = text[..at].chars().next_back();
            let after = text[at + vendor.len()..].chars().next();
            !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
        })
    };
    let mut found = Vec::new();
    for crate_name in &generic {
        let mut files = Vec::new();
        rust_files(
            &root.join("crates").join(crate_name).join("src"),
            &mut files,
        );
        assert!(!files.is_empty(), "{crate_name} has sources");
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap().to_lowercase();
            for vendor in &vendors {
                if word(&text, vendor) {
                    found.push(format!("{}: {vendor}", file.display()));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "vendor names in generic HTTP code: {found:#?}"
    );
}

/// The model is built from what sources declare, and it never asks what kind of source that
/// was: a drawing, a program export and a list declare the same way. The document engine's
/// kinds are read from its own source (their names and the words they are stored as); the
/// code that holds, places, merges and draws declared items names none of them. A new kind of
/// document is then a reader, with no edit here.
#[test]
fn the_model_code_names_no_document_kind() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let documents = std::fs::read_to_string(root.join("kyubi-documents/src/lib.rs")).unwrap();
    let kinds = documents
        .split_once("pub enum Kind {")
        .and_then(|(_, rest)| rest.split_once("\n}"))
        .map(|(body, _)| body)
        .expect("the document engine declares its kinds");
    let names: Vec<&str> = kinds
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("//"))
        .filter_map(|line| line.strip_suffix(','))
        .collect();
    let words: Vec<&str> = documents
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Self::")?.split_once(" => \""))
        .filter(|(name, _)| names.contains(name))
        .filter_map(|(_, rest)| rest.strip_suffix("\","))
        .collect();
    assert!(
        names.len() >= 2 && words.len() == names.len(),
        "the kinds are read: {names:?} {words:?}"
    );
    let model = [
        "kyubi-base/src/model_show.rs",
        "kyubi-context/src/schema_pack.rs",
        "kyubi-documents/src/declared.rs",
        "kyubi-generator/src/views.rs",
        "kyubi-role-generate/src/drawing_positions.rs",
        "kyubi-role-generate/src/lib.rs",
        "kyubi-role-screen/src/front_door_declared.rs",
        "kyubi-role-screen/src/front_door_links.rs",
    ];
    let mut found = Vec::new();
    for file in model {
        let text = std::fs::read_to_string(root.join(file)).unwrap();
        let text = without_test_module(&text);
        for name in &names {
            if text.contains(&format!("Kind::{name}")) {
                found.push(format!("{file}: Kind::{name}"));
            }
        }
        for word in &words {
            if text.contains(&format!("\"{word}\"")) {
                found.push(format!("{file}: \"{word}\""));
            }
        }
    }
    assert!(
        found.is_empty(),
        "the model asks what kind of document declared a thing: {found:#?}"
    );
}

/// Every output whose card says what it carries (`[target]`) answers "describe yourself", so
/// a signed contract is checked before each batch and never holds the output for want of an
/// answer (docs/designs/output-map-gate.md, decision 4; hole 49). The outputs are read from
/// the cards, not listed here. A package declares it in its own code, or, on the shared SQL
/// runner, by the catalog question in the SQL data its crate builds from.
#[test]
fn every_output_with_a_contract_describes_its_target() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut outputs = 0;
    let mut silent = Vec::new();
    let mut unproven = Vec::new();
    for entry in std::fs::read_dir(root.join("connectors")).unwrap() {
        let folder = entry.unwrap().path();
        let Ok(card) = std::fs::read_to_string(folder.join("card.toml")) else {
            continue;
        };
        let card: toml::Table = toml::from_str(&card).unwrap();
        if card.get("target").is_none() {
            continue;
        }
        let packages = card
            .get("packages")
            .and_then(|p| p.as_array())
            .cloned()
            .unwrap_or_default();
        for package in packages {
            let Some(crate_name) = package.get("crate").and_then(|c| c.as_str()) else {
                continue;
            };
            outputs += 1;
            let mut files = Vec::new();
            rust_files(
                &root.join("crates").join(crate_name).join("src"),
                &mut files,
            );
            let source: String = files
                .iter()
                .map(|f| std::fs::read_to_string(f).unwrap())
                .collect();
            let own = source.contains("enable_describe(");
            // The shared SQL runner declares describe when the package's SQL data asks the
            // database for its catalog.
            let sql_catalog = (source.contains("kyubi_sql_sink::profile::run_cli")
                || source.contains("kyubi_sql_sink::profile::declare("))
                && source
                    .match_indices("connectors/")
                    .filter_map(|(at, _)| {
                        let rest = &source[at..];
                        rest.find("sql.toml\"")
                            .map(|end| &rest[..end + "sql.toml".len()])
                    })
                    .any(|path| {
                        std::fs::read_to_string(root.join(path))
                            .is_ok_and(|sql| sql.contains("catalog_columns"))
                    });
            if !own && !sql_catalog {
                silent.push(format!(
                    "{} (crate {crate_name})",
                    folder.file_name().unwrap().to_string_lossy()
                ));
            }
            // Declaring is not doing: a package whose own code answers describe runs the
            // shared behaviour check in its tests (conformance::describe_claims_only_what_is_
            // written: the written line answered; of two lines for one part, only the field the
            // body really holds: the last line's for a package that takes the contract's lines,
            // the written one for a package that does not). A shared-SQL-runner package answers
            // from its database catalog, proven against a real server by its walks.
            if own {
                let checked = runs_shared_check(
                    &root.join("crates").join(crate_name),
                    "describe_claims_only_what_is_written",
                );
                if !checked {
                    unproven.push(format!(
                        "{} (crate {crate_name})",
                        folder.file_name().unwrap().to_string_lossy()
                    ));
                }
            }
        }
    }
    assert!(outputs > 0, "the output cards are read");
    assert!(
        silent.is_empty(),
        "outputs with a contract that do not describe their target: {silent:#?}"
    );
    assert!(
        unproven.is_empty(),
        "outputs whose describe no test holds to what they write: {unproven:#?}"
    );
}

/// Plain text goes only to a loopback address, and that rule lives once
/// (`kyubi_adapter_contract::adapter_write::is_loopback_host`, an address and never a name): the
/// plain-text write drivers and the shared HTTP client call it and keep no copy of their own.
#[test]
fn the_plain_text_loopback_rule_lives_once() {
    let meta = metadata();
    let drivers = write_drivers(meta.workspace_packages());
    assert!(
        drivers.len() >= 4,
        "the write drivers are found from the workspace: {:?}",
        drivers.iter().map(|p| &p.name).collect::<Vec<_>>()
    );
    let copies: BTreeMap<_, _> = drivers
        .into_iter()
        .filter_map(|p| {
            let own = loopback_copies(p);
            (!own.is_empty()).then(|| (p.name.to_string(), own))
        })
        .collect();
    assert!(
        copies.is_empty(),
        "own copies of the loopback rule (call adapter_write::is_loopback_host): {copies:?}"
    );
}

/// The packages that connect on a person's behalf to write: every package whose shipped code
/// depends on the write host (`kyubi-write-process`; the write drivers, the shared HTTP client,
/// the command intakes). Found from the workspace, never listed.
fn write_drivers<'a>(packages: impl IntoIterator<Item = &'a Package>) -> Vec<&'a Package> {
    packages
        .into_iter()
        .filter(|p| depends_on(p, "kyubi-write-process"))
        .collect()
}

/// The marks of a loopback rule of `package`'s own in its shipped code.
fn loopback_copies(package: &Package) -> Vec<&'static str> {
    let text = production_text(package).concat();
    ["is_loopback()", "\"localhost\"", "IpAddr"]
        .into_iter()
        .filter(|marker| text.contains(marker))
        .collect()
}

/// A new write driver, never listed anywhere, is found, and a loopback rule of its own is caught;
/// one that calls the shared rule is not. (The guard listed its drivers by hand; a planted one
/// went past it.)
#[test]
fn a_new_write_driver_is_found_and_its_own_loopback_rule_caught() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    let dir = tempfile::tempdir().unwrap();
    let copy = planted(
        ws["native-modbus-write"],
        dir.path(),
        serde_json::json!({"kyubi": {"package": true}}),
        "fn plain(host: &str) -> bool { matches!(host, \"127.0.0.1\" | \"localhost\") }",
    );
    assert_eq!(write_drivers([&copy]).len(), 1, "a new driver is found");
    assert_eq!(loopback_copies(&copy), ["\"localhost\""]);
    let shared = planted(
        ws["native-modbus-write"],
        dir.path(),
        serde_json::json!({"kyubi": {"package": true}}),
        "fn plain(host: &str) -> bool { kyubi_adapter_contract::adapter_write::is_loopback_host(host) }",
    );
    assert!(loopback_copies(&shared).is_empty());
}
