//! Web composition only: existing application ports, no new source lifecycle or WAL writer.
use anyhow::Result;
use kyubi_core::{operations::StatusRead, ports::WorkspaceReferenceKind};
use std::{path::Path, time::Duration};

pub(crate) fn open(
    config: &Path,
    policy_file: Option<&Path>,
    by: Option<String>,
    browser: bool,
) -> Result<()> {
    let captured = crate::settings::effective(config)?;
    let file = policy_file
        .map(Path::to_path_buf)
        .unwrap_or_else(|| config.with_file_name("web.toml"));
    let policy = kyubi_web::policy::Policy::load(&file, captured.runtime.runtime_input_max_bytes)
        .map_err(anyhow::Error::msg)?;
    let raw = crate::inspect::Backend::with_capacity(
        config,
        captured.runtime.inspect_index_capacity,
        false,
    )
    .with_policy(captured.inspection);
    let business = crate::inspect::Backend::with_capacity(
        config,
        captured.runtime.inspect_index_capacity,
        true,
    )
    .with_policy(captured.inspection);
    let status = crate::operations::Backend {
        state: crate::state::dir(config),
        max_bytes: captured.runtime.operations_max_bytes.get(),
    };
    let reference_config = config.to_path_buf();
    let graph_config = config.to_path_buf();
    let workspace = crate::workspace::ui::application(config, by);
    let editable = workspace.as_ref().is_ok_and(|(_, editable)| *editable);
    let ports = kyubi_web::workspace::Ports {
        packages: kyubi_config::packages::DirectoryPackages::new(
            std::path::absolute(crate::state::dir(config))?.join("adapter-packages"), captured.packages,
        ).map(|repository| kyubi_integration::PackageManager::new(Box::new(repository))),
        ontology: Box::new(move || {
            let channels =
                crate::channels::Channels::load(&graph_config).map_err(|e| e.to_string())?;
            crate::ontology::graph(
                channels.ontology.as_deref(),
                captured.runtime.runtime_input_max_bytes,
            )
            .map_err(|e| format!("{e:#}"))
        }),
        editable,
        web_settings: kyubi_web::policy::FilePolicy::new(
            &file,
            captured.runtime.runtime_input_max_bytes,
        ),
        workspace: workspace
            .map(|(port, _)| port)
            .map_err(|e| format!("{e:#}")),
        evidence: Box::new(raw),
        business: Box::new(business),
        status: Box::new(move || {
            let snapshot = status.snapshot().map_err(|e| e.to_string())?;
            let now = kyubi_core::TimestampMs::new(
                i64::try_from(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_err(|e| e.to_string())?
                        .as_millis(),
                )
                .map_err(|e| e.to_string())?,
            );
            let mut encoded = crate::operations::encode(&snapshot);
            encoded["freshness_max_ms"] = serde_json::json!(captured.ui.freshness_ms.get());
            encoded["freshness"] = serde_json::json!(format!(
                "{:?}",
                snapshot.freshness(now, Duration::from_millis(captured.ui.freshness_ms.get()))
            ));
            encoded["sample_age_ms"] = serde_json::json!(now.get().checked_sub(snapshot.at.get()));
            Ok(encoded)
        }),
        reference: Box::new(move |kind| {
            match kind {
                WorkspaceReferenceKind::Model => crate::model_show::reference(&reference_config),
                WorkspaceReferenceKind::Ontology => {
                    crate::ontology_show::reference(&reference_config)
                }
            }
            .map_err(|e| format!("{e:#}"))
        }),
    };
    let services =
        kyubi_web::workspace::Services::new(ports, policy.clone()).map_err(anyhow::Error::msg)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async{
        let mut launch=kyubi_web::Launch::bind(&policy).await.map_err(anyhow::Error::msg)?;
        println!("Kyubi web: http://{}",launch.address().map_err(anyhow::Error::msg)?);
        // Explicit local pairing handoff, never a tracing event or URL parameter.
        println!("One-use browser pairing code: {}",launch.bootstrap);
        launch.pairing_handoff=Some(std::sync::Arc::new(|code|println!("Next one-use browser pairing code: {code}")));
        println!("Local HTTP loopback only. Keep the pairing code private. Ctrl+C closes web; collection continues.");
        if browser {
            let url = format!("http://{}", launch.address().map_err(anyhow::Error::msg)?);
            tokio::spawn(async move {
                if let Err(error) = open_browser(&url).await {
                    eprintln!("Could not open the default browser: {error}. Open {url} manually; web remains available.");
                }
            });
        }
        kyubi_web::serve(launch,policy,services).await.map_err(anyhow::Error::msg)
    })
}

async fn open_browser(url: &str) -> Result<()> {
    let mut command = browser_command(url);
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let status = command.status().await?;
    anyhow::ensure!(
        status.success(),
        "system URL launcher exited unsuccessfully"
    );
    Ok(())
}

fn browser_command(url: &str) -> tokio::process::Command {
    #[cfg(windows)]
    {
        let mut command = tokio::process::Command::new("powershell.exe");
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$ErrorActionPreference='Stop'; Start-Process -FilePath $env:KYUBI_BROWSER_URL",
        ]);
        command.env("KYUBI_BROWSER_URL", url);
        command
    }
    #[cfg(target_os = "macos")]
    {
        let mut command = tokio::process::Command::new("open");
        command.arg(url);
        command
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let mut command = tokio::process::Command::new("xdg-open");
        command.arg(url);
        command
    }
}

#[cfg(test)]
mod tests {
    use crate::cli::{Cli, Command};
    use clap::Parser as _;

    #[test]
    fn web_launch_defaults_to_browser_with_explicit_headless_option() {
        for (arguments, headless) in [
            (vec!["kyubi", "web"], false),
            (vec!["kyubi", "web", "--no-browser"], true),
        ] {
            let parsed = Cli::try_parse_from(arguments);
            assert!(
                matches!(parsed, Ok(Cli { command: Some(Command::Web { no_browser, .. }), .. }) if no_browser == headless)
            );
        }
    }
}
