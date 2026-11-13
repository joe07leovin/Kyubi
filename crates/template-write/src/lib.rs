//! Copy this package; replace the loopback register protocol and its simulator.
//! Keep the standard server, the declaration files and the shared write suite.
use kyubi_core::adapter::{AdapterManifest, PackageFile};
use kyubi_core::adapter_write::{Declaration, NotSent, Outcome, Target};
use kyubi_core::{BoxFuture, connection_setup::SetupAdapter};
use kyubi_write_process::server::Backend;
use std::net::SocketAddr;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

/// Fixture budgets, from the adjacent policy file.
#[derive(serde::Deserialize)]
pub struct Policy {
    /// Package and simulator worker threads.
    pub runtime_threads: std::num::NonZeroUsize,
    /// Longest device line.
    pub line_bytes: usize,
    /// Device connect deadline (ms).
    pub connect_timeout_ms: u64,
    /// Register value at simulator start.
    pub initial_value: i64,
}
/// Captured fixture policy.
pub fn policy() -> Result<Policy, String> {
    toml::from_str(include_str!(
        "../../../connectors/template-write/policy.toml"
    ))
    .map_err(|e| e.to_string())
}
/// What this package can write and how it reads back.
pub fn declaration() -> Result<Declaration, String> {
    let declaration: Declaration = toml::from_str(include_str!(
        "../../../connectors/template-write/write.toml"
    ))
    .map_err(|e| e.to_string())?;
    declaration.validate()?;
    Ok(declaration)
}
/// Package identity and settings form.
pub fn setup() -> Result<SetupAdapter, String> {
    toml::from_str(include_str!(
        "../../../connectors/template-write/setup.toml"
    ))
    .map_err(|e| e.to_string())
}
/// The standard write manifest builder, not a private format.
pub fn manifest(path: String, sha256: String, bytes: u64) -> Result<AdapterManifest, String> {
    kyubi_write_process::package::manifest(
        PackageFile {
            path,
            sha256,
            bytes,
        },
        env!("CARGO_PKG_VERSION"),
        setup()?,
        declaration()?.namespace,
        Default::default(),
    )
}

/// Replace this backend with your device protocol: one attempt, no retry.
#[derive(Default)]
pub struct Native {
    target: Option<(SocketAddr, String)>,
}
impl Backend for Native {
    fn declaration(&self) -> Declaration {
        declaration().unwrap_or_else(|_| Declaration {
            namespace: String::new(),
            encodings: Vec::new(),
            minimum: 0,
            maximum: -1,
            deadline_min_ms: 0,
            deadline_max_ms: 0,
            readback: kyubi_core::adapter_write::Readback::NormalSource,
            frame_bytes: std::num::NonZeroUsize::MIN,
            settings_owner: None,
        })
    }
    fn open<'a>(
        &'a mut self,
        target: &'a Target,
        _: Option<&'a str>,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let endpoint: SocketAddr = target
                .endpoint
                .parse()
                .map_err(|_| "endpoint must be a loopback host:port")?;
            if !endpoint.ip().is_loopback()
                || target.address.is_empty()
                || target.address.contains(char::is_whitespace)
            {
                return Err("loopback endpoint and one-word address required".into());
            }
            self.target = Some((endpoint, target.address.clone()));
            Ok(())
        })
    }
    fn write<'a>(&'a mut self, value: i64, timeout: Duration) -> BoxFuture<'a, Outcome> {
        Box::pin(async move {
            let Some((endpoint, address)) = self.target.clone() else {
                return Outcome::NotSent {
                    reason: NotSent::UnsupportedTarget,
                };
            };
            let Ok(policy) = policy() else {
                return Outcome::NotSent {
                    reason: NotSent::NotConnected,
                };
            };
            let connect = Duration::from_millis(policy.connect_timeout_ms).min(timeout);
            let Ok(Ok(stream)) = tokio::time::timeout(connect, TcpStream::connect(endpoint)).await
            else {
                return Outcome::NotSent {
                    reason: NotSent::NotConnected,
                };
            };
            let mut stream = BufReader::new(stream);
            if stream
                .get_mut()
                .write_all(format!("write {address} {value}\n").as_bytes())
                .await
                .is_err()
            {
                return Outcome::Uncertain {};
            }
            let mut line = String::new();
            let limit = u64::try_from(policy.line_bytes).unwrap_or(u64::MAX);
            match (&mut stream).take(limit).read_line(&mut line).await {
                Ok(n) if n > 0 && line.trim_end() == "ok" => Outcome::Accepted { status: 0 },
                Ok(n) if n > 0 && line.trim_end() == "refused" => Outcome::Rejected { status: 1 },
                // Sent but unanswered or unreadable: the device may hold it.
                _ => Outcome::Uncertain {},
            }
        })
    }
}

/// Controls of the loopback register device.
#[derive(Default)]
pub struct Device {
    registers: Mutex<std::collections::BTreeMap<String, i64>>,
    writes: AtomicU64,
    mode: Mutex<Mode>,
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    Answer,
    Cut,
    Hold,
}
impl Device {
    /// Device with one register at its initial value.
    pub fn new(address: &str, value: i64) -> Arc<Self> {
        let device = Arc::new(Self::default());
        if let Ok(mut registers) = device.registers.lock() {
            registers.insert(address.into(), value);
        }
        device
    }
    /// Current register value, read independently of the package.
    pub fn read(&self, address: &str) -> Option<i64> {
        self.registers.lock().ok()?.get(address).copied()
    }
    /// Writes received.
    pub fn writes(&self) -> u64 {
        self.writes.load(Ordering::SeqCst)
    }
    /// Receive the next write, then drop the connection: not applied, not answered.
    pub fn cut_next_write(&self) {
        if let Ok(mut mode) = self.mode.lock() {
            *mode = Mode::Cut;
        }
    }
    /// Receive the next write and hold it: not applied, not answered.
    pub fn hold_next_write(&self) {
        if let Ok(mut mode) = self.mode.lock() {
            *mode = Mode::Hold;
        }
    }
    fn take_mode(&self) -> Mode {
        self.mode
            .lock()
            .map(|mut mode| std::mem::take(&mut *mode))
            .unwrap_or(Mode::Cut)
    }
}
/// Serve the loopback register protocol: `write <address> <value>` → `ok`,
/// and `read <address>` → the value. One line each way.
pub async fn simulate(listener: TcpListener, device: Arc<Device>, line_bytes: usize) {
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            continue;
        };
        let device = device.clone();
        tokio::spawn(async move {
            let mut stream = BufReader::new(stream);
            loop {
                let mut line = String::new();
                let limit = u64::try_from(line_bytes).unwrap_or(u64::MAX);
                match (&mut stream).take(limit).read_line(&mut line).await {
                    Ok(n) if n > 0 => {}
                    _ => return,
                }
                let words: Vec<_> = line.split_whitespace().collect();
                let reply = match words.as_slice() {
                    ["write", address, value] => {
                        device.writes.fetch_add(1, Ordering::SeqCst);
                        match device.take_mode() {
                            Mode::Cut => return,
                            Mode::Hold => {
                                std::future::pending::<()>().await;
                                return;
                            }
                            Mode::Answer => {}
                        }
                        match (value.parse::<i64>(), device.registers.lock()) {
                            (Ok(value), Ok(mut registers)) if registers.contains_key(*address) => {
                                registers.insert((*address).into(), value);
                                "ok".to_owned()
                            }
                            _ => "refused".to_owned(),
                        }
                    }
                    ["read", address] => device
                        .read(address)
                        .map_or_else(|| "refused".into(), |v| v.to_string()),
                    _ => "refused".into(),
                };
                if stream
                    .get_mut()
                    .write_all(format!("{reply}\n").as_bytes())
                    .await
                    .is_err()
                {
                    return;
                }
            }
        });
    }
}
