//! The ClamAV scan package: one file, one verdict, from the local ClamAV daemon (clamd) over
//! its INSTREAM command. Loopback only; the file is never written anywhere by this package.
use kyubi_adapter_contract::adapter::{AdapterManifest, PackageFile, ResourceKind};
use kyubi_adapter_contract::adapter_scan::{SCAN_CONTRACT, Verdict};
use kyubi_adapter_contract::connection_setup::SetupAdapter;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

const SETUP: &str = include_str!("../../../connectors/native-clamav-scan/setup.toml");

/// The installation manifest for exact artifact bytes.
///
/// # Errors
/// The shipped declarations are invalid.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    let setup: SetupAdapter = toml::from_str(SETUP).map_err(|e| e.to_string())?;
    let mut manifest = AdapterManifest::native(
        setup,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        SCAN_CONTRACT,
        ResourceKind::Scan,
    )
    .map_err(|e| e.to_string())?;
    manifest.protocols = vec!["clamd".into()];
    Ok(manifest)
}

/// The package's settings (its `scan.toml` table), each with the setup default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    host: String,
    port: u16,
    timeout: Duration,
    chunk: usize,
}

impl Settings {
    /// Read the settings document; a missing field takes its setup default.
    ///
    /// # Errors
    /// Not TOML, an unknown field, a value out of its range, or a host that is not loopback.
    pub fn parse(document: &str) -> Result<Self, String> {
        let table: toml::Table =
            toml::from_str(document).map_err(|_| "the scan settings are not TOML")?;
        let setup: SetupAdapter = toml::from_str(SETUP).map_err(|e| e.to_string())?;
        if let Some(unknown) = table
            .keys()
            .find(|k| !setup.fields.iter().any(|f| &f.id == *k))
        {
            return Err(format!("unknown scan setting {unknown}"));
        }
        let value = |id: &str| -> String {
            match table.get(id) {
                Some(toml::Value::String(s)) => s.clone(),
                Some(other) => other.to_string(),
                None => setup
                    .fields
                    .iter()
                    .find(|f| f.id == id)
                    .and_then(|f| f.default.clone())
                    .unwrap_or_default(),
            }
        };
        let number = |id: &str, lo: u64, hi: u64| -> Result<u64, String> {
            value(id)
                .parse::<u64>()
                .ok()
                .filter(|n| (lo..=hi).contains(n))
                .ok_or_else(|| format!("{id} must be a number from {lo} to {hi}"))
        };
        let host = value("clamd_host");
        let loopback = (host.as_str(), 0)
            .to_socket_addrs()
            .is_ok_and(|mut a| a.all(|a| a.ip().is_loopback()))
            || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
        if !loopback {
            return Err("clamd must be on this computer (a loopback address)".into());
        }
        Ok(Self {
            host,
            port: u16::try_from(number("clamd_port", 1, 65_535)?).map_err(|_| "bad port")?,
            timeout: Duration::from_millis(number("timeout_ms", 100, 600_000)?),
            chunk: usize::try_from(number("chunk_bytes", 1024, 16_777_216)?)
                .map_err(|_| "bad chunk")?,
        })
    }
}

fn unavailable(reason: impl Into<String>) -> Verdict {
    Verdict::Unavailable {
        reason: reason.into(),
    }
}

/// One clamd exchange. A failure is named by the stage it happened in (connecting, sending,
/// the reply), never by the operating system's error kind, which differs between systems.
fn ask(settings: &Settings, command: &[u8], body: Option<&[u8]>) -> Result<String, String> {
    let address = (settings.host.as_str(), settings.port)
        .to_socket_addrs()
        .map_err(|_| "clamd's address cannot be resolved")?
        .next()
        .ok_or("clamd's address cannot be resolved")?;
    let mut stream = TcpStream::connect_timeout(&address, settings.timeout)
        .map_err(|_| "clamd is not answering (no connection)")?;
    stream
        .set_read_timeout(Some(settings.timeout))
        .map_err(|_| "clamd is not answering (no connection)")?;
    stream
        .set_write_timeout(Some(settings.timeout))
        .map_err(|_| "clamd is not answering (no connection)")?;
    let sent = (|| -> std::io::Result<()> {
        stream.write_all(command)?;
        if let Some(body) = body {
            for piece in body.chunks(settings.chunk) {
                let length = u32::try_from(piece.len()).unwrap_or(u32::MAX);
                stream.write_all(&length.to_be_bytes())?;
                stream.write_all(piece)?;
            }
            stream.write_all(&0_u32.to_be_bytes())?;
        }
        stream.flush()
    })();
    sent.map_err(|_| "clamd stopped taking the file before it was whole")?;
    let mut reply = Vec::new();
    stream
        .take(4096)
        .read_to_end(&mut reply)
        .map_err(|_| "clamd took the file but did not answer")?;
    let text = String::from_utf8_lossy(&reply);
    Ok(text.trim_end_matches(['\0', '\n']).trim().to_owned())
}

/// The verdict of the local clamd on `bytes`.
pub fn scan(settings: &Settings, bytes: &[u8]) -> Verdict {
    let version = match ask(settings, b"zVERSION\0", None) {
        Ok(v) if v.starts_with("ClamAV") => v,
        Ok(_) => return unavailable("clamd's version answer was not understood"),
        Err(reason) => return unavailable(reason),
    };
    match ask(settings, b"zINSTREAM\0", Some(bytes)) {
        Ok(reply) => {
            let said = reply.strip_prefix("stream:").unwrap_or(&reply).trim();
            if said == "OK" {
                Verdict::Clean { by: version }
            } else if let Some(found) = said.strip_suffix("FOUND") {
                Verdict::Flagged {
                    found: found
                        .trim()
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(256)
                        .collect(),
                }
            } else {
                unavailable(format!(
                    "clamd could not scan it ({})",
                    said.chars().take(200).collect::<String>()
                ))
            }
        }
        Err(reason) => unavailable(reason),
    }
}
