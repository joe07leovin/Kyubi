//! Enforces the hexagonal dependency rule from the project working rules and ADR 0001.
//!
//! Only normal (non-dev, non-build) dependencies count: tests may use tokio
//! and fakes freely.

// Test-only file: a failing metadata call should fail the test loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeSet, HashMap, HashSet};

use cargo_metadata::{DependencyKind, Metadata, MetadataCommand, Package, PackageId};

const CORE: &str = "kyubi-core";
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
const NEW: [&str; 12] = [
    "kyubi-profiler",
    "kyubi-trend",
    "kyubi-screen-reads",
    "kyubi-opcua-common",
    "kyubi-opcua-write",
    "kyubi-command-mqtt",
    "kyubi-gateway",
    "kyubi-engine-api",
    "kyubi-front-door",
    "kyubi-rules-lang",
    "kyubi-rules-engine",
    "kyubi-nexo",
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

/// Names of workspace crates that `package` depends on as normal dependencies.
fn normal_workspace_deps(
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
            &PLANT_SOURCE,
            &PUSH_SOURCE,
            &PROTOCOL,
            &WRITE_PROCESS,
        ])
        .chain(NEW.iter())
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
    let deps = normal_workspace_deps(ws[CORE], &ws);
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
    assert_eq!(
        normal_workspace_deps(workspace[CONTEXT], &workspace),
        BTreeSet::from([CORE.to_owned(), FS.to_owned()])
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
            // Broker certificate files go through the shared bounded reader.
            allowed.extend([PROCESS.into(), SINK.into(), SECURITY.into()]);
        }
        if matches!(adapter, "kyubi-fins" | "kyubi-iec104") {
            allowed.extend(["kyubi-source-process".into(), FS.into()]);
        }
        if adapter == "kyubi-iec104" {
            allowed.insert(SECURITY.into());
        }
        if adapter == "kyubi-kafka" {
            allowed.insert(SINK.into());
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
            // Shared page delivery/intake framework used by the business starter.
            "kyubi-ingest-json",
            "kyubi-source-process",
            SINK,
            SINK_DATA,
            PLANT_SOURCE,
            PUSH_SOURCE,
            // The gateway's write port and package pipe, for write and intake packages.
            COMMAND,
            WRITE_PROCESS,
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
    let infrastructure = allowed.clone();
    for (name, package) in &workspace {
        if installed_package(package) && !package.targets.iter().any(|target| target.is_bin()) {
            let dependencies = normal_workspace_deps(package, &workspace);
            if dependencies.is_subset(&infrastructure) {
                allowed.insert(name.clone());
            }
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
    for name in GENERIC.into_iter().chain(roles) {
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
    let closure = normal_closure(&meta, &ws[CORE].id);
    let banned: Vec<&String> = closure.iter().filter(|n| is_banned(n)).collect();
    assert!(
        banned.is_empty(),
        "{CORE} transitively depends on {banned:?}"
    );
}

#[test]
fn only_bin_depends_on_anyhow() {
    let meta = metadata();
    for package in meta.workspace_packages() {
        // The program is the base, its roles and the crate that registers them: the code the
        // one composition crate held before the roles moved out of it.
        if matches!(
            package.name.as_str(),
            BIN | BASE | HOST | "kyubi-gateway" | BENCH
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
        .map(|d| d.name.as_str())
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
    assert_eq!(
        optional,
        BTreeSet::from(["async-opcua", CORE, "serde", "toml"])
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
        BTreeSet::from(["dep:async-opcua", "dep:kyubi-core", "dep:serde", "dep:toml"])
    );
    assert_eq!(
        normal_workspace_deps(ws["kyubi-command-mqtt"], &ws),
        BTreeSet::from([CORE.into(), WRITE_PROCESS.into()])
    );
    assert_eq!(
        normal_workspace_deps(ws["kyubi-opcua-write"], &ws),
        BTreeSet::from([
            CORE.into(),
            COMMAND.into(),
            "kyubi-opcua-common".into(),
            WRITE_PROCESS.into()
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
