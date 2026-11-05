//! Workspace-owned launch settings for a read-only business adapter.
use std::{
    num::NonZeroU64,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use anyhow::{Context as _, bail};
use serde::Deserialize;
use tokio::io::AsyncReadExt as _;

const CONFIG: &str = "business-preview.toml";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    python: PathBuf,
    profile: PathBuf,
    timeout_ms: NonZeroU64,
    max_response_bytes: NonZeroU64,
    #[serde(default)]
    allow_loopback_http: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Summary {
    scope: String,
    instance: String,
    resource: String,
    page_records: usize,
    has_more: bool,
}

impl Summary {
    fn display(self) -> anyhow::Result<String> {
        use kyubi_core::business::IdentityPart;
        let scope = IdentityPart::new(self.scope)?;
        let instance = IdentityPart::new(self.instance)?;
        let resource = IdentityPart::new(self.resource)?;
        let more = if self.has_more {
            "More pages available."
        } else {
            "End of dataset."
        };
        Ok(format!(
            "{}/{} · {}\n{} records on the first page. {more}",
            scope.as_str(),
            instance.as_str(),
            resource.as_str(),
            self.page_records
        ))
    }
}

pub(crate) fn openmaint(config: &Path) -> anyhow::Result<String> {
    let settings = config.with_file_name(CONFIG);
    let text = std::fs::read_to_string(&settings)
        .with_context(|| format!("Configure the openMAINT preview in {}", settings.display()))?;
    let settings: Settings = toml::from_str(&text).context("Invalid business preview settings")?;
    if !settings.python.is_absolute() || !settings.profile.is_absolute() {
        bail!("Business preview requires absolute Python and profile paths");
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(preview(settings))
}

async fn preview(settings: Settings) -> anyhow::Result<String> {
    let mut command = tokio::process::Command::new(settings.python);
    command
        .args(["-P", "-m", "kyubi_openmaint", "--preview", "--profile"])
        .arg(settings.profile)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    if settings.allow_loopback_http {
        command.arg("--allow-loopback-http");
    }
    let mut child = command
        .spawn()
        .context("Cannot launch openMAINT preview adapter")?;
    let stdout = child
        .stdout
        .take()
        .context("Preview output is unavailable")?;
    let limit = settings.max_response_bytes.get();
    let read = async {
        let mut output = Vec::new();
        stdout.take(limit).read_to_end(&mut output).await?;
        if u64::try_from(output.len())? == limit {
            bail!("Business preview exceeded its response budget");
        }
        Ok::<_, anyhow::Error>(output)
    };
    let (status, output) =
        tokio::time::timeout(Duration::from_millis(settings.timeout_ms.get()), async {
            tokio::try_join!(async { Ok(child.wait().await?) }, read)
        })
        .await
        .context("Business preview timed out")??;
    if !status.success() {
        bail!(
            "openMAINT preview failed. Check the profile, session reference, and server reachability."
        );
    }
    serde_json::from_slice::<Summary>(&output)
        .context("Invalid business preview summary")?
        .display()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::unwrap_used)]
    fn summary_preserves_scope_and_rejects_terminal_controls() {
        let valid = br#"{"scope":"plant","instance":"maintenance","resource":"WorkOrder","page_records":0,"has_more":false}"#;
        let summary = serde_json::from_slice::<Summary>(valid).unwrap();
        assert!(summary.display().unwrap().contains("plant/maintenance"));
        let invalid = br#"{"scope":"plant","instance":"maintenance","resource":"Work\u001bOrder","page_records":0,"has_more":false}"#;
        assert!(
            serde_json::from_slice::<Summary>(invalid)
                .unwrap()
                .display()
                .is_err()
        );
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn configured_business_preview_reads_fixture_through_the_adapter_process() {
        let Some(config) = std::env::var_os("KYUBI_TEST_BUSINESS_PREVIEW_CONFIG") else {
            return;
        };
        let summary = openmaint(Path::new(&config)).unwrap();
        assert!(summary.contains("demo-plant/maint-assets"));
        assert!(summary.contains("More pages available."));
    }
}
