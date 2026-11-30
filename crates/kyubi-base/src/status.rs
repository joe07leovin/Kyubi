//! `kyubi status`: what the engine last reported, the roles that stopped, what was set aside
//! and the values delivered as no value, read from the state folder (a command, not the
//! engine; refactor R1).
use anyhow::{Result, anyhow};
use kyubi_adapter_contract::operations::*;
use kyubi_collector::operations::*;
use std::path::Path;
use std::time::Duration;

pub(crate) fn status(
    config: &Path,
    json_output: bool,
    registry: &crate::role::Registry,
    clock: &kyubi_collector::engine_ports::Clock,
) -> Result<()> {
    let policy = kyubi_collector::settings::existing(config)?
        .map_or_else(kyubi_collector::settings::bootstrap, |s| s.policy);
    let snapshot = Backend {
        state: kyubi_collector::state::dir(config),
        max_bytes: policy.runtime.operations_max_bytes.get(),
    }
    .snapshot()
    .map_err(|e| anyhow!(e))?;
    let freshness = snapshot.freshness(
        clock.now(),
        Duration::from_millis(policy.ui.freshness_ms.get()),
    );
    // Read from the store itself, so it is shown even while nothing runs.
    let positions = kyubi_collector::run_kokonoe::positions(
        &kyubi_collector::state::dir(config).join(kyubi_collector::run_kokonoe::DIR),
    );
    let aside = positions
        .set_aside_summaries()
        .map_err(|e| anyhow!("{e}"))?;
    let lost = positions.loss_summaries().map_err(|e| anyhow!("{e}"))?;
    // Roles that stopped are listed only when there are any, so a healthy status reads as before.
    let mut roles: Vec<(String, String)> =
        crate::role::stopped(&kyubi_collector::state::dir(config))
            .into_iter()
            .collect();
    roles.extend(registry.failed().iter().map(|(role, reason)| {
        (
            format!("the {role} role"),
            format!("failed to start: {reason}"),
        )
    }));
    if json_output {
        let mut value = encode(&snapshot);
        if !roles.is_empty() {
            value["stoppedRoles"] = roles
                .iter()
                .map(|(name, reason)| serde_json::json!({"name": name, "reason": reason}))
                .collect::<Vec<_>>()
                .into();
        }
        value["freshness"] = format!("{freshness:?}").into();
        value["setAside"] = aside
            .iter()
            .map(|(name, s)| {
                serde_json::json!({"destination": name, "count": s.count,
                    "firstCause": s.first_cause, "stopped": s.stopped})
            })
            .collect::<Vec<_>>()
            .into();
        value["lost"] = lost
            .iter()
            .map(|(name, s)| {
                serde_json::json!({"destination": name, "values": s.values,
                    "firstCause": s.first_cause})
            })
            .collect::<Vec<_>>()
            .into();
        println!("{value}");
        return Ok(());
    }
    println!(
        "Kyubi status | last sampled {} | {freshness:?} | instance {}",
        phase_word(snapshot.phase),
        snapshot.instance.get()
    );
    println!(
        "Sealed: {} values | {} payload bytes | {} gaps | raw head {}",
        snapshot.sealed_values,
        snapshot.sealed_payload_bytes,
        snapshot.sealed_gaps,
        snapshot
            .raw_head
            .map_or_else(|| "unavailable".into(), |n| n.get().to_string())
    );
    println!(
        "Rate: {} values/s | {} payload bytes/s",
        snapshot.values_rate.map_or_else(
            || "unavailable".into(),
            |r| format!(
                "{:.1} ({:.1}s window)",
                r.per_second,
                r.window.as_secs_f64()
            )
        ),
        snapshot
            .payload_rate
            .map_or_else(|| "unavailable".into(), |r| format!("{:.1}", r.per_second))
    );
    println!(
        "Append+sync: {} | worst {} | failed attempts {}",
        duration(snapshot.append),
        duration(snapshot.worst_append),
        snapshot.append_failures
    );
    if let Some(d) = &snapshot.decision {
        println!("Runtime: {:?} | {} | {}", d.outcome, d.record, d.reason);
    }
    for s in &snapshot.sources {
        print_peers(&s.device.to_string(), &s.peer_versions);
        if let Some(cause) = &s.diagnostic {
            println!(
                "  {}: {}{}",
                s.device,
                cause,
                s.next_try.map_or_else(
                    || "; stopped".into(),
                    |at| format!("; next try {}", at.get())
                )
            );
        }
        if let Some(at) = s.sealed_through {
            println!("  {}: sealed through at {}", s.device, at.get());
        }
        println!(
            "  {}: {} | {} source-delivered values | {} payload bytes{}",
            s.device,
            s.link.map_or("unavailable", |l| state_word(l.state)),
            s.received_values,
            s.payload_bytes,
            s.down_since
                .map_or(String::new(), |at| format!(" | down since {}", at.get()))
        );
    }
    for f in &snapshot.faces {
        print_peers(&f.name, &f.peer_versions);
        println!(
            "  Kyubi Host {}: {} | backlog {} records | last PUBACK {}{}",
            f.name,
            f.link.map_or("unavailable", |l| state_word(l.state)),
            f.backlog_records
                .map_or_else(|| "unavailable".into(), |n| n.to_string()),
            duration(f.puback),
            f.diagnostic
                .as_ref()
                .map_or(String::new(), |s| format!(" | {s}"))
        );
        if let Some(s) = &f.sizes {
            println!(
                "  {}: batch {} records | in flight {} | latency {} | {} records/s",
                f.name,
                s.batch_records,
                s.in_flight
                    .map_or_else(|| "the package's own".into(), |n| n.to_string()),
                duration(Some(s.latency)),
                s.records_per_second
            );
        }
        if let Some(state) = &f.state {
            println!(
                "  {}: {state}{}",
                f.name,
                f.next_try
                    .map_or(String::new(), |at| format!(" | next try {}", at.get()))
            );
        }
    }
    for (name, summary) in &lost {
        println!(
            "  {name}: {} value(s) delivered as no value{}",
            summary.values,
            summary
                .first_cause
                .as_ref()
                .map_or(String::new(), |cause| format!(" | first: {cause}"))
        );
    }
    for (name, summary) in &aside {
        println!(
            "  {name}: {} record(s) set aside, never accepted{}{}",
            summary.count,
            summary
                .first_cause
                .as_ref()
                .map_or(String::new(), |cause| format!(" | first cause: {cause}")),
            summary
                .stopped
                .as_ref()
                .map_or(String::new(), |reason| format!(
                    " | STOPPED, waiting for a person: {reason}"
                ))
        );
    }
    for (name, reason) in &roles {
        println!("Stopped: {name}: {reason}; collection continues");
    }
    if freshness != Freshness::Fresh {
        println!("Cached evidence only; current process/session health is unknown.");
    }
    Ok(())
}

fn print_peers(owner: &str, versions: &[kyubi_adapter_contract::adapter_versions::PeerVersion]) {
    for peer in versions {
        println!(
            "  {owner} | {}: {} (cached peer evidence)",
            peer.label,
            peer.version.as_deref().unwrap_or("not announced")
        );
    }
}

fn duration(value: Option<Duration>) -> String {
    value.map_or_else(
        || "unavailable".into(),
        |d| format!("{:.3} ms", d.as_secs_f64() * 1000.0),
    )
}
