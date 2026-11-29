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
    #[serde(default)]
    adapter: Option<String>,
    profile: PathBuf,
    timeout_ms: NonZeroU64,
    max_response_bytes: NonZeroU64,
    #[serde(default)]
    allow_loopback_http: bool,
    delivery: Option<DeliverySettings>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeliverySettings {
    outbox: PathBuf,
    ingress: std::net::SocketAddr,
    #[serde(deserialize_with = "kyubi_credentials::deserialize_reference")]
    ingress_token: String,
    timeout_ms: NonZeroU64,
}

pub(crate) struct Preview {
    pub summary: String,
    pub delivery: Option<DeliveryPlan>,
}

pub(crate) struct DeliveryPlan {
    settings_digest: String,
    profile_digest: String,
    package_digest: String,
    pub summary: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Summary {
    scope: String,
    instance: String,
    resource: String,
    profile_digest: Option<String>,
    page_records: usize,
    has_more: bool,
}

impl Summary {
    fn decode(output: &[u8]) -> anyhow::Result<Self> {
        serde_json::from_slice(output).map_err(|_| {
            anyhow::anyhow!(
                "Invalid business preview summary; check adapter output shape and types"
            )
        })
    }
    fn display(self) -> anyhow::Result<String> {
        use kyubi_adapter_contract::submission::IdentityPart;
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

fn read_settings(config: &Path) -> anyhow::Result<(Settings, String)> {
    let path = config.with_file_name(CONFIG);
    kyubi_collector::channels::Channels::load(config)?;
    let budget = kyubi_collector::settings::effective(config)?
        .runtime
        .runtime_input_max_bytes;
    let bytes = kyubi_collector::adapter_settings::read(&path, budget).with_context(|| {
        format!(
            "Cannot read business preview settings at {}",
            path.display()
        )
    })?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| anyhow::anyhow!("Business preview settings must be UTF-8"))?;
    let settings: Settings =
        kyubi_config::input::parse_toml(text).context("Invalid business preview settings")?;
    if !settings.profile.is_absolute() {
        bail!("Business preview requires an absolute profile path");
    }
    if let Some(delivery) = &settings.delivery
        && (!delivery.outbox.is_absolute() || !delivery.ingress.ip().is_loopback())
    {
        bail!("Delivery requires an absolute outbox path and a loopback ingress");
    }
    Ok((
        settings,
        kyubi_collector::mapping_commit::digest_of(text.as_bytes()),
    ))
}

pub(crate) fn preview(config: &Path) -> anyhow::Result<Preview> {
    let (settings, settings_digest) = read_settings(config)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (command, package_digest, checked) = adapter_command(config, &settings, false, None)?;
    let output = runtime
        .block_on(run_adapter(
            command,
            &checked,
            settings.timeout_ms,
            settings.max_response_bytes,
        ))
        .context(
            "Business preview failed. Check profile, session reference, and server reachability",
        )?;
    let response = Summary::decode(&output)?;
    let profile_digest = response
        .profile_digest
        .as_deref()
        .and_then(|value| value.parse::<kyubi_core::Hash32>().ok())
        .map(|digest| digest.to_string());
    let summary = response.display()?;
    let delivery = settings
        .delivery
        .zip(profile_digest)
        .map(|(delivery, profile_digest)| DeliveryPlan {
            settings_digest,
            profile_digest,
            package_digest: package_digest.clone(),
            summary: format!(
                "{summary}\nProfile: {}\nOutbox: {}\nIngress: {}",
                settings.profile.display(),
                delivery.outbox.display(),
                delivery.ingress,
            ),
        });
    Ok(Preview { summary, delivery })
}

pub(crate) fn deliver(config: &Path, plan: DeliveryPlan) -> anyhow::Result<String> {
    let (settings, digest) = read_settings(config)?;
    if digest != plan.settings_digest {
        bail!("Business settings changed after review. Preview and review again.");
    }
    let delivery = settings
        .delivery
        .as_ref()
        .context("Business delivery is unavailable")?;
    let (command, package_digest, checked) =
        adapter_command(config, &settings, true, Some(&plan.profile_digest))?;
    if package_digest != plan.package_digest {
        bail!("Business package changed after review; preview again");
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime
        .block_on(run_adapter(
            command,
            &checked,
            delivery.timeout_ms,
            settings.max_response_bytes,
        ))
        .context(
            "Delivery did not report completion. Check the existing outbox and WAL before retrying",
        )?;
    Ok("Delivered one snapshot traversal and saved its checkpoint.".into())
}

fn adapter_command(
    config: &Path,
    settings: &Settings,
    delivery: bool,
    profile_digest: Option<&str>,
) -> anyhow::Result<(tokio::process::Command, String, Vec<kyubi_fs::PinnedFile>)> {
    let channels = kyubi_collector::workspace::load(config)?;
    let policy = kyubi_collector::settings::effective(config)?;
    use kyubi_adapter_contract::adapter::PackageRepository;
    let repository = kyubi_config::packages::DirectoryPackages::in_state(
        &kyubi_collector::state::dir(config),
        policy.packages,
    )
    .map_err(anyhow::Error::msg)?;
    let packages = repository.installed().map_err(anyhow::Error::msg)?;
    let matches: Vec<_> = channels
        .installed
        .definitions_for(
            kyubi_adapter_contract::adapter::ResourceKind::Business,
            policy.security,
        )
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .filter_map(|definition| {
            let package = packages
                .iter()
                .find(|p| p.digest == definition.connection.digest)?;
            let presentation = match package
                .manifest
                .section::<kyubi_business::business_presentation::Declaration>(
            ) {
                Ok(presentation) => presentation?,
                Err(error) => return Some(Err(error)),
            };
            (settings
                .adapter
                .as_ref()
                .is_none_or(|id| id == &definition.connection.id)
                && !presentation.preview_arguments.is_empty())
            .then_some(Ok((definition, presentation)))
        })
        .collect::<Result<_, _>>()?;
    anyhow::ensure!(
        matches.len() == 1,
        "Select one installed business connection declaring a preview entry point"
    );
    let (definition, presentation) = &matches[0];
    anyhow::ensure!(
        !delivery || !presentation.delivery_arguments.is_empty(),
        "Business package does not declare delivery"
    );
    let instance = definition.instance();
    let launch = kyubi_config::installed_sources::resolve_instance(
        &kyubi_collector::state::dir(config),
        &instance,
        policy.packages,
        policy.packages.executable_bytes,
    )
    .map_err(anyhow::Error::msg)?;
    let mut command = tokio::process::Command::new(launch.executable);
    command.args(launch.arguments).envs(launch.data_environment);
    let values = std::collections::BTreeMap::from([
        ("profile", settings.profile.to_string_lossy().into_owned()),
        ("profile_digest", profile_digest.unwrap_or("").to_owned()),
        (
            "outbox",
            settings
                .delivery
                .as_ref()
                .map(|d| d.outbox.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ),
        (
            "ingress",
            settings
                .delivery
                .as_ref()
                .map(|d| format!("http://{}", d.ingress))
                .unwrap_or_default(),
        ),
        (
            "ingress_token_reference",
            settings
                .delivery
                .as_ref()
                .map(|d| d.ingress_token.clone())
                .unwrap_or_default(),
        ),
    ]);
    let primary = if delivery {
        &presentation.delivery_arguments
    } else {
        &presentation.preview_arguments
    };
    for arg in primary.iter().chain(
        presentation
            .local_arguments
            .iter()
            .filter(|_| settings.allow_loopback_http),
    ) {
        if let Some(key) = arg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            command.arg(
                values
                    .get(key)
                    .context("Unknown business entry argument reference")?,
            );
        } else {
            command.arg(arg);
        }
    }
    command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    Ok((command, launch.package.digest, launch.checked))
}

async fn run_adapter(
    command: tokio::process::Command,
    checked: &[kyubi_fs::PinnedFile],
    timeout_ms: NonZeroU64,
    max_response_bytes: NonZeroU64,
) -> anyhow::Result<Vec<u8>> {
    // The package's bytes are checked again right before the start and held across it; the
    // start is made from what was checked (the shared start check).
    let held = kyubi_process::Checked::hold(checked)
        .context("Business package changed since review; it was not started")?;
    let prepared = command.as_std();
    let mut start = held
        .command(std::path::Path::new(prepared.get_program()))
        .context("Business package cannot be started from its checked file")?;
    start.args(prepared.get_args());
    for (key, value) in prepared.get_envs() {
        match value {
            Some(value) => start.env(key, value),
            None => start.env_remove(key),
        };
    }
    start
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    drop(command);
    let mut child = start
        .spawn()
        .context("Cannot launch installed business adapter")?;
    drop(held);
    let stdout = child
        .stdout
        .take()
        .context("Adapter output is unavailable")?;
    let limit = max_response_bytes.get();
    let read = async {
        let mut output = Vec::new();
        stdout.take(limit).read_to_end(&mut output).await?;
        if u64::try_from(output.len())? == limit {
            bail!("Business adapter exceeded its response budget");
        }
        Ok::<_, anyhow::Error>(output)
    };
    let (status, output) = tokio::time::timeout(Duration::from_millis(timeout_ms.get()), async {
        tokio::try_join!(async { Ok(child.wait().await?) }, read)
    })
    .await
    .context("Business adapter timed out")??;
    if !status.success() {
        bail!("Business adapter exited unsuccessfully");
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::unwrap_used)]
    fn delivery_refuses_a_changed_settings_file_before_starting_the_adapter() {
        let temp = tempfile::tempdir().unwrap();
        let config = temp.path().join("channels.toml");
        std::fs::write(
            &config,
            format!(
                "[edge]\nid='preview-test'\nstate_dir={:?}\n",
                temp.path().join("state")
            ),
        )
        .unwrap();
        let document = format!(
            "profile = {:?}\ntimeout_ms = 10000\nmax_response_bytes = 4096\n",
            temp.path().join("profile.json"),
        );
        std::fs::write(config.with_file_name(CONFIG), document).unwrap();
        let error = deliver(
            &config,
            DeliveryPlan {
                settings_digest: String::new(),
                profile_digest: String::new(),
                package_digest: String::new(),
                summary: String::new(),
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("settings changed after review"));
    }

    #[test]
    fn invalid_summary_drops_submitted_values_and_parser_causes() {
        let body = br#"{"scope":"plant","instance":"maintenance","resource":"WorkOrder","page_records":"private-input-regression-marker","has_more":false}"#;
        let error = Summary::decode(body)
            .err()
            .unwrap_or_else(|| panic!("invalid summary accepted"));
        for diagnostic in [
            error.to_string(),
            format!("{error:#}"),
            format!("{error:?}"),
        ] {
            assert!(!diagnostic.contains("private-input-regression-marker"));
            assert!(!diagnostic.contains("page_records"));
        }
        assert_eq!(error.chain().count(), 1);
    }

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
    #[ignore = "configured business preview; run python tools/checks.py tests rehearsals with fixture settings"]
    #[allow(clippy::unwrap_used)]
    fn configured_business_preview_reads_fixture_through_the_adapter_process() {
        let config = std::env::var_os("KYUBI_TEST_BUSINESS_PREVIEW_CONFIG").unwrap_or_else(|| {
            panic!("set KYUBI_TEST_BUSINESS_PREVIEW_CONFIG for this explicit rehearsal")
        });
        let summary = preview(Path::new(&config)).unwrap();
        assert!(summary.summary.contains("demo-plant/maint-assets"));
        assert!(summary.summary.contains("More pages available."));
        if let Some(plan) = summary.delivery {
            assert!(
                deliver(Path::new(&config), plan)
                    .unwrap()
                    .contains("checkpoint")
            );
        }
    }
}
