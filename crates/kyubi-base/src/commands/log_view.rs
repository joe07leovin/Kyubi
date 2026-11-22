//! The `log_view` command handlers (refactor R1: commands apart from the engine library).
use kyubi_collector::log_view::*;

use std::io::Write;
use std::path::Path;

use anyhow::anyhow;
use std::time::Duration;

use kyubi_wal::names::MANIFEST_FILE;

/// Runs `kyubi read` on the terminal.
pub fn read(
    config: &Path,
    args: &crate::cli::ReadArgs,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<()> {
    let settings = kyubi_collector::settings::effective(config)?;
    let policy = settings.presentation;
    let history = args.mapping_history;
    let dir = if history {
        kyubi_collector::mapping_history::dir_beside(&kyubi_collector::state::store(config))
    } else {
        log_dir(config, args.log.as_deref())
    };
    if history && !dir.join(MANIFEST_FILE).exists() {
        return Err(anyhow!(
            "no mapping history at {}; it starts with the first `kyubi mapping import`",
            dir.display()
        ));
    }
    let reader = open_with_policy(&dir, settings.storage, owners)?;
    let names = if history {
        Names::default()
    } else {
        Names::load(config)
    };
    let selection = Selection {
        last: args
            .last
            .or_else(|| args.since.is_none().then_some(policy.read_last.get())),
        since: args.since,
        tag: args.tag.clone(),
        gaps: args.gaps,
    };
    let now = now();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    if !args.json && !history && args.log.is_none() {
        for (owner, peers) in kyubi_collector::operations::peer_versions(
            config,
            settings.runtime.operations_max_bytes.get(),
        ) {
            for peer in peers {
                writeln!(
                    out,
                    "Peer {owner} | {}: {} (cached, not sealed history)",
                    peer.label,
                    peer.version.as_deref().unwrap_or("not announced")
                )?;
            }
        }
    }
    let shown = match show_with_policy(
        &reader,
        &names,
        &selection,
        now,
        args.json,
        (&mut out, &crate::style::Terminal),
        settings.inspection,
    ) {
        Ok(shown) => shown,
        Err(e) if broken_pipe(&e) => return Ok(()),
        Err(e) => return Err(e),
    };
    if let (Some(last), None) = (args.last, args.since)
        && last == 0
    {
        return Ok(());
    }
    if args.follow {
        let mut after = shown.last_seen;
        let follow = Selection {
            last: None,
            since: None,
            ..selection
        };
        loop {
            std::thread::sleep(Duration::from_millis(policy.follow_ms.get()));
            match follow_with_policy(
                &reader,
                &names,
                &follow,
                after,
                args.json,
                (&mut out, &crate::style::Terminal),
                (policy.follow_name_width.get(), settings.inspection),
            ) {
                Ok(next) => after = next,
                Err(e) if broken_pipe(&e) => return Ok(()),
                Err(e) => return Err(e),
            }
        }
    }
    Ok(())
}

/// Runs `kyubi verify` on the terminal: fails (exit status 1) if the log is damaged.
pub fn verify(
    config: &Path,
    args: &crate::cli::VerifyArgs,
    owners: &kyubi_core::KindOwners,
) -> anyhow::Result<()> {
    verify_to(
        &log_dir(config, args.log.as_deref()),
        &mut std::io::stdout(),
        &crate::style::Terminal,
        owners,
    )
}
