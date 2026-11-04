//! Enforces the hexagonal dependency rule from the project working rules and ADR 0001.
//!
//! Only normal (non-dev, non-build) dependencies count: tests may use tokio
//! and fakes freely.

// Test-only file: a failing metadata call should fail the test loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeSet, HashMap, HashSet};

use cargo_metadata::{DependencyKind, Metadata, MetadataCommand, Package, PackageId};

const CORE: &str = "selvedge-core";
const BIN: &str = "selvedge-bin";
const FS: &str = "selvedge-fs";
const COMMAND: &str = "selvedge-command";
const NEW: [&str; 4] = [
    "selvedge-opcua-common",
    "selvedge-opcua-write",
    "selvedge-command-mqtt",
    "selvedge-gateway",
];
const ADAPTERS: [&str; 9] = [
    "selvedge-wal",
    "selvedge-connectors",
    "selvedge-checks",
    "selvedge-api",
    "selvedge-ingest-json",
    "selvedge-mapping-csv",
    "selvedge-mapping-xlsx",
    "selvedge-mqtt",
    "selvedge-tui",
];

/// Crates core must never pull in, directly or transitively.
/// Matched as exact names or as a prefix followed by `-`.
const BANNED_IN_CORE: [&str; 12] = [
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

/// Names of workspace crates that `package` depends on as normal dependencies.
fn normal_workspace_deps(
    package: &Package,
    workspace: &HashMap<String, &Package>,
) -> BTreeSet<String> {
    package
        .dependencies
        .iter()
        .filter(|d| d.kind == DependencyKind::Normal && workspace.contains_key(&d.name))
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
    let names: BTreeSet<String> = workspace_packages(&meta).into_keys().collect();
    let expected: BTreeSet<String> = ADAPTERS
        .iter()
        .chain([&CORE, &BIN, &FS, &COMMAND])
        .chain(NEW.iter())
        .map(|s| s.to_string())
        .collect();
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
fn adapters_depend_only_on_core_and_the_leaf_filesystem_utility() {
    let meta = metadata();
    let ws = workspace_packages(&meta);
    for adapter in ADAPTERS {
        let deps = normal_workspace_deps(ws[adapter], &ws);
        let mut allowed = BTreeSet::from([CORE.to_string()]);
        if matches!(adapter, "selvedge-wal" | "selvedge-mqtt") {
            allowed.insert(FS.to_string());
        }
        if adapter == "selvedge-connectors" {
            allowed.insert("selvedge-opcua-common".into());
        }
        assert!(
            deps.is_subset(&allowed),
            "{adapter} may depend only on {CORE}, found {deps:?}"
        );
    }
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
        if matches!(package.name.as_str(), BIN | "selvedge-gateway") {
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
    assert!(normal_workspace_deps(ws["selvedge-opcua-common"], &ws).is_empty());
    assert_eq!(
        normal_workspace_deps(ws["selvedge-command-mqtt"], &ws),
        BTreeSet::from([CORE.into()])
    );
    assert_eq!(
        normal_workspace_deps(ws["selvedge-opcua-write"], &ws),
        BTreeSet::from([CORE.into(), COMMAND.into(), "selvedge-opcua-common".into()])
    );
    for name in ADAPTERS.iter().copied().chain([BIN]) {
        let deps = normal_closure(&meta, &ws[name].id);
        assert!(
            !deps.contains("selvedge-opcua-write")
                && !deps.contains("selvedge-gateway")
                && !deps.contains("selvedge-command-mqtt")
        );
    }
    assert!(
        !normal_closure(&meta, &ws["selvedge-opcua-common"].id).contains("async-opcua-client"),
        "shared address types must not acquire network client capability"
    );
}
