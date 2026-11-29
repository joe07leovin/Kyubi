//! Installed publisher executable. The collector never constructs a broker transport.
use async_trait::async_trait;
use kyubi_adapter_contract::{adapter_sink::MappingRow, connection_setup::SetupDraft};
use kyubi_core::{Envelope, LogId, SeqId};
use kyubi_credentials::CredentialValues;
use kyubi_mqtt::{
    BrokerAddr, Credentials, MqttKokonoeTransport, MqttKokonoeTransportBuilder, TlsOptions,
    package::{self, Format, Package},
};
use kyubi_sink_process::{Error, server::Backend};
use std::path::PathBuf;
struct Native {
    format: Format,
    package: Option<Package<MqttKokonoeTransport>>,
    directory: PathBuf,
}
#[async_trait]
impl Backend for Native {
    fn speaks(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        self.package
            .as_ref()
            .map(Backend::speaks)
            .unwrap_or_default()
    }
    fn window(&mut self, in_flight: std::num::NonZeroUsize) -> std::num::NonZeroUsize {
        match self.package.as_mut() {
            Some(package) => package.window(in_flight),
            None => in_flight,
        }
    }
    fn peer_versions(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        self.package
            .as_ref()
            .map(Backend::peer_versions)
            .unwrap_or_default()
    }
    async fn validate(&mut self, settings: SetupDraft) -> Result<(), Error> {
        package::validate_settings(self.format, &settings)
    }
    fn query_roles(
        &self,
        settings: &SetupDraft,
        lines: &[kyubi_adapter_contract::adapter_sink::MappedLine],
        signals: &[kyubi_adapter_contract::adapter_sink::SignalIdentity],
        mappings: &[kyubi_adapter_contract::adapter_sink::MappingRow],
    ) -> Result<kyubi_adapter_contract::adapter_sink::ScreenAnswer, Error> {
        // Each reading's topic carries its own point path, so shared addresses stay apart.
        package::query_roles(self.format, settings, lines, signals, mappings)
    }
    async fn open(
        &mut self,
        log: LogId,
        settings: SetupDraft,
        mappings: Vec<MappingRow>,
        mut credentials: CredentialValues,
    ) -> Result<(), Error> {
        use sha2::{Digest, Sha256};
        self.validate(settings.clone()).await?;
        let value = |key: &str| {
            settings
                .values
                .get(key)
                .map(String::as_str)
                .ok_or(Error::Protocol)
        };
        let brokers = package::brokers(&settings)?;
        let encrypted = brokers.iter().any(BrokerAddr::tls);
        let suffix = kyubi_core::Hash32::from_bytes(
            Sha256::digest(self.directory.as_os_str().as_encoded_bytes()).into(),
        )
        .to_string();
        let mut builder =
            MqttKokonoeTransportBuilder::new(format!("{}-{suffix}", value("client_id")?))
                .brokers(brokers);
        if matches!(self.format, Format::Sparkplug) {
            // With templates on, the layout's broker limit is the packet budget births need.
            let layout = kyubi_mqtt::layout::Layout::load(
                settings
                    .values
                    .get("layout")
                    .map(String::as_str)
                    .unwrap_or("layout.toml"),
            )
            .map_err(Error::Detail)?;
            let outgoing_packet_bytes = layout.sparkplug.as_ref().filter(|t| t.templates()).map_or(
                kyubi_mqtt::DEFAULT_SETTINGS.outgoing_packet_bytes,
                |t| {
                    t.max_birth_bytes
                        .max(kyubi_mqtt::DEFAULT_SETTINGS.outgoing_packet_bytes)
                },
            );
            builder = builder
                .will_retain(false)
                .settings(kyubi_mqtt::MqttSettings {
                    clean_session: true,
                    outgoing_packet_bytes,
                    ..kyubi_mqtt::DEFAULT_SETTINGS
                });
        }
        if encrypted {
            let policy = package::policy().map_err(|_| Error::Protocol)?;
            let path = |name: &str| value(name).map(std::path::PathBuf::from);
            let client = match credentials.remove("client_key") {
                Some(key) => Some((path("client_cert_file")?, key.expose().as_bytes().to_vec())),
                None => None,
            };
            let options = TlsOptions::from_files(
                &path("ca_file")?,
                client
                    .as_ref()
                    .map(|(cert, key)| (cert.as_path(), key.clone())),
                policy.request_bytes,
            )
            .map_err(|e| match e {
                kyubi_security::Error::Io(_) => Error::Io,
                _ => Error::Protocol,
            })?;
            builder = builder.tls(options);
        }
        match (
            credentials.remove("username"),
            credentials.remove("password"),
        ) {
            (Some(username), Some(password)) => {
                builder = builder.credentials(Credentials::new(username, password))
            }
            (None, None) => {}
            _ => return Err(Error::Protocol),
        }
        if !credentials.is_empty() {
            return Err(Error::Protocol);
        }
        let transport = builder.build().map_err(|_| Error::Protocol)?;
        let mut package = Package::new(
            self.format,
            package::policy().map_err(|_| Error::Protocol)?,
            self.directory.clone(),
            Some(transport),
        );
        package
            .open(log, settings, mappings, CredentialValues::new())
            .await?;
        self.package = Some(package);
        Ok(())
    }
    // Every capability the manifest declares reaches the package: the map's lines, its target
    // description and previews were declared but dropped here before 2026-11-29.
    fn lines(&mut self, lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>) {
        if let Some(package) = self.package.as_mut() {
            package.lines(lines);
        }
    }
    async fn describe(
        &mut self,
        only: Vec<String>,
    ) -> Result<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>, Error> {
        self.package
            .as_mut()
            .ok_or(Error::Protocol)?
            .describe(only)
            .await
    }
    async fn preview(
        &mut self,
        envelopes: Vec<Envelope>,
        lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
        limit: std::num::NonZeroUsize,
    ) -> Result<(Vec<kyubi_adapter_contract::adapter_sink::PreviewItem>, u64), Error> {
        self.package
            .as_mut()
            .ok_or(Error::Protocol)?
            .preview(envelopes, lines, limit)
            .await
    }
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error> {
        self.package
            .as_mut()
            .ok_or(Error::Protocol)?
            .deliver(envelopes)
            .await
    }
    async fn maintain(&mut self) -> Result<(), Error> {
        self.package
            .as_mut()
            .ok_or(Error::Protocol)?
            .maintain()
            .await
    }
    async fn close(&mut self) -> Result<(), Error> {
        if let Some(package) = &mut self.package {
            package.close().await?;
        }
        self.package = None;
        Ok(())
    }
}
fn run() -> Result<(), String> {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() < 2 || args[0] != "--format" {
        return Err("Explicit package format required".into());
    }
    let format = match args[1].as_str() {
        "json" => Format::Json,
        "sparkplug" => Format::Sparkplug,
        _ => return Err("Unknown package format".into()),
    };
    args.drain(..2);
    if args.first().is_some_and(|arg| arg == "--package-manifest") {
        if args.len() != 4 {
            return Err("Invalid artifact inventory".into());
        }
        print!(
            "{}",
            toml::to_string(&package::manifest(
                format,
                args[1].clone(),
                args[2].clone(),
                args[3].parse().map_err(|_| "Invalid artifact length")?
            )?)
            .map_err(|_| "Invalid manifest")?
        );
        return Ok(());
    }
    if !args.is_empty() {
        return Err("Unexpected package arguments".into());
    }
    let directory = std::env::var_os(kyubi_adapter_contract::adapter_source::DATA_DIRECTORY_ENV)
        .map(PathBuf::from)
        .ok_or("Package data directory missing")?;
    let mut native = Native {
        format,
        package: None,
        directory,
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "Runtime unavailable")?
        .block_on(kyubi_sink_process::server::serve(
            tokio::io::stdin(),
            tokio::io::stdout(),
            &mut native,
            package::policy()?,
        ))
        .map_err(|_| "Package stopped".into())
}
fn main() -> std::process::ExitCode {
    if run().is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        eprintln!("Publisher package stopped; details withheld");
        std::process::ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_wrapper_passes_the_hosts_window_and_answers_the_clients_limit() -> Result<(), String>
    {
        let package = Package::new(Format::Json, package::policy()?, PathBuf::new(), None);
        let mut native = Native {
            format: Format::Json,
            package: Some(package),
            directory: PathBuf::new(),
        };
        let asked = std::num::NonZeroUsize::new(518).ok_or("window")?;
        let limit = kyubi_mqtt::DEFAULT_SETTINGS
            .max_window
            .min(kyubi_mqtt::DEFAULT_SETTINGS.inflight_limit)
            .min(kyubi_mqtt::DEFAULT_SETTINGS.ack_capacity);
        assert_eq!(native.window(asked).get() as u64, limit);
        let small = std::num::NonZeroUsize::new(8).ok_or("window")?;
        assert_eq!(native.window(small), small);
        Ok(())
    }
    #[test]
    fn native_wrapper_preserves_package_peer_evidence() -> Result<(), String> {
        for format in [Format::Json, Format::Sparkplug] {
            let package = Package::new(format, package::policy()?, PathBuf::new(), None);
            let expected = package.peer_versions();
            assert!(!expected.is_empty());
            let native = Native {
                format,
                package: Some(package),
                directory: PathBuf::new(),
            };
            assert_eq!(native.peer_versions(), expected);
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod context_capability_tests {
    use super::*;
    #[test]
    fn executable_forwards_its_open_packages_declared_context_capability() {
        for format in [Format::Json, Format::Sparkplug] {
            let directory = tempfile::tempdir().unwrap();
            let mut native = Native {
                format,
                package: None,
                directory: directory.path().into(),
            };
            assert!(native.speaks().is_empty());
            native.package = Some(Package::new(
                format,
                package::policy().unwrap(),
                native.directory.clone(),
                None,
            ));
            assert!(!native.speaks().is_empty());
            let manifest =
                package::manifest(format, "fixture.exe".into(), "0".repeat(64), 1).unwrap();
            assert!(
                manifest
                    .sink
                    .unwrap()
                    .capabilities
                    .contains(&kyubi_adapter_contract::adapter_sink::Capability::Context)
            );
            let mut peers = native.peer_versions();
            peers.extend(native.speaks());
            manifest.compatibility.check_peer(&peers).unwrap();
        }
    }
}
