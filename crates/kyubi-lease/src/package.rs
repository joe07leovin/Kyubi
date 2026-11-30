//! A witness reached through a pinned witness package (audit N02): the box's write gateway
//! starts the package (its executable's SHA-256 checked first, every start), opens it with its
//! settings and secret, and asks over the lease frame contract (`kyubi_lease_contract::frames`).
//! Each call is bounded: a package that is slow, killed, or answers outside the contract is
//! stopped and the call fails, so the holder stops writing when its lease runs out and never
//! waits on the package. The next call starts it again.

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use kyubi_lease_contract::frames::{self, HostFrame, PackageFrame};
use kyubi_process::framing::PrivateInput;
use kyubi_process::{Admission, ManagedChild, ProcessSpec};

use kyubi_lease_contract::{Answer, Lease, Pending, Witness, WitnessError};

/// The pinned package and what it is opened with.
#[derive(Debug, Clone)]
pub struct PackageSettings {
    /// The package's executable, absolute.
    pub executable: PathBuf,
    /// Its SHA-256, lower-case hex: checked before every start.
    pub sha256: String,
    /// Where the witness is, `host:port`, as the settings name it (the placement check; the
    /// package must say the same when it opens).
    pub place: String,
    /// This box's name at the witness.
    pub holder: String,
    /// The package's own settings.
    pub settings: serde_json::Value,
    /// The secret it logs in with.
    pub secret: String,
    /// How long one call (and the open) may take.
    pub call: Duration,
    /// The largest frame either way.
    pub frame_bytes: NonZeroUsize,
}

struct Live {
    _child: ManagedChild,
    stdin: tokio::process::ChildStdin,
    stdout: PrivateInput<tokio::process::ChildStdout>,
}

/// The witness package.
pub struct PackageWitness {
    settings: PackageSettings,
    admission: Admission,
    live: tokio::sync::Mutex<Option<Live>>,
    next: AtomicU64,
}

impl std::fmt::Debug for PackageWitness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackageWitness")
            .field("executable", &self.settings.executable)
            .field("place", &self.settings.place)
            .finish_non_exhaustive()
    }
}

impl PackageWitness {
    /// The witness package for these settings; nothing starts until the first call.
    ///
    /// # Errors
    /// A relative executable or a digest that is not one.
    pub fn new(settings: PackageSettings) -> Result<Self, WitnessError> {
        if !settings.executable.is_absolute() {
            return Err(WitnessError::Refused(
                "the witness package's executable must be an absolute path".into(),
            ));
        }
        if settings.sha256.len() != 64 || !settings.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(WitnessError::Refused(
                "the witness package's sha256 must be 64 hex digits".into(),
            ));
        }
        let admission =
            Admission::new(NonZeroUsize::MIN).map_err(|e| WitnessError::Refused(e.to_string()))?;
        Ok(Self {
            settings,
            admission,
            live: tokio::sync::Mutex::new(None),
            next: AtomicU64::new(1),
        })
    }

    /// Open a fixture before measuring lease requests. The handshake grants no lease.
    #[cfg(feature = "test-support")]
    pub async fn ready_for_test(mut self) -> Result<Self, WitnessError> {
        let live = self.start().await?;
        *self.live.get_mut() = Some(live);
        Ok(self)
    }

    async fn start(&self) -> Result<Live, WitnessError> {
        let s = &self.settings;
        // The start itself checks the pinned SHA-256 (once, on the file it then starts).
        let size = tokio::fs::metadata(&s.executable)
            .await
            .map_err(|e| WitnessError::Refused(format!("the witness package: {e}")))?
            .len();
        let pin = kyubi_fs::PinnedFile::resolved(
            &s.executable,
            s.sha256.clone(),
            usize::try_from(size)
                .ok()
                .and_then(std::num::NonZeroUsize::new)
                .ok_or_else(|| WitnessError::Refused("the witness package is empty".into()))?,
            // Read at a time: the witness's configured frame size.
            s.frame_bytes,
        )
        .map_err(|e| WitnessError::Refused(format!("the witness package: {e}")))?;
        let permit = self
            .admission
            .acquire()
            .map_err(|e| WitnessError::Unreachable(e.to_string()))?;
        let mut child = ManagedChild::start(
            &ProcessSpec {
                executable: s.executable.clone(),
                arguments: Vec::new(),
                environment: std::collections::BTreeMap::new(),
                checked: vec![pin],
            },
            permit,
        )
        .await
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::InvalidData {
                WitnessError::Refused(
                    "the witness package is not the pinned one (its SHA-256 differs)".into(),
                )
            } else {
                WitnessError::Unreachable(format!("the witness package did not start: {e}"))
            }
        })?;
        let process = child
            .get()
            .map_err(|e| WitnessError::Unreachable(e.to_string()))?;
        let (Some(mut stdin), Some(stdout)) = (process.stdin.take(), process.stdout.take()) else {
            return Err(WitnessError::Unreachable(
                "the witness package has no pipes".into(),
            ));
        };
        let mut stdout = PrivateInput::new(stdout, s.frame_bytes);
        let open = HostFrame::Open {
            holder: s.holder.clone(),
            settings: s.settings.clone(),
            secret: s.secret.clone(),
        };
        frames::send(&mut stdin, &open, s.frame_bytes)
            .await
            .map_err(|e| WitnessError::Unreachable(e.to_string()))?;
        match frames::receive::<_, PackageFrame>(&mut stdout).await {
            Ok(Some(PackageFrame::Ready { place })) if place == s.place => Ok(Live {
                _child: child,
                stdin,
                stdout,
            }),
            Ok(Some(PackageFrame::Ready { place })) => Err(WitnessError::Contract(format!(
                "the witness package opened {place}, not {}",
                s.place
            ))),
            Ok(Some(PackageFrame::Refused { reason })) => Err(WitnessError::Refused(reason)),
            Ok(Some(_)) => Err(WitnessError::Contract("an answer before the open".into())),
            Ok(None) => Err(WitnessError::Unreachable(
                "the witness package stopped".into(),
            )),
            Err(e) => Err(WitnessError::Contract(e.to_string())),
        }
    }

    async fn exchange(
        &self,
        live: &mut Option<Live>,
        frame: HostFrame,
        id: u64,
    ) -> Result<Option<Answer>, WitnessError> {
        if live.is_none() {
            *live = Some(self.start().await?);
        }
        let Some(open) = live.as_mut() else {
            return Err(WitnessError::Unreachable("no witness package".into()));
        };
        frames::send(&mut open.stdin, &frame, self.settings.frame_bytes)
            .await
            .map_err(|e| WitnessError::Unreachable(e.to_string()))?;
        match frames::receive::<_, PackageFrame>(&mut open.stdout).await {
            Ok(Some(reply)) => frames::answer_of(id, reply),
            Ok(None) => Err(WitnessError::Unreachable(
                "the witness package stopped".into(),
            )),
            Err(frames::PipeError::Pipe) => Err(WitnessError::Unreachable(
                "the witness package's pipe failed".into(),
            )),
            Err(frames::PipeError::Contract) => Err(WitnessError::Contract(
                "the witness package sent a frame outside the contract".into(),
            )),
        }
    }

    /// One bounded call; any failure stops the package (the next call starts it again).
    async fn ask(
        &self,
        frame: impl FnOnce(u64) -> HostFrame,
    ) -> Result<Option<Answer>, WitnessError> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut live = self.live.lock().await;
        let answered =
            tokio::time::timeout(self.settings.call, self.exchange(&mut live, frame(id), id)).await;
        match answered {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(error)) => {
                // Dropping the package kills it: nothing half-said stays on its pipe.
                *live = None;
                Err(error)
            }
            Err(_) => {
                *live = None;
                Err(WitnessError::Unreachable(
                    "the witness package did not answer in time".into(),
                ))
            }
        }
    }
}

impl Witness for PackageWitness {
    fn place(&self) -> String {
        self.settings.place.clone()
    }
    fn read(&self) -> Pending<'_, Option<Lease>> {
        Box::pin(async move {
            Ok(self
                .ask(|id| HostFrame::Read { id })
                .await?
                .map(|a| match a {
                    Answer::Granted(l) | Answer::Held(l) => l,
                }))
        })
    }
    fn acquire<'a>(&'a self, _holder: &'a str, ttl: Duration, floor: u64) -> Pending<'a, Answer> {
        Box::pin(async move {
            let ttl_ms = u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX);
            self.ask(|id| HostFrame::Acquire { id, ttl_ms, floor })
                .await?
                .ok_or_else(|| WitnessError::Contract("no lease in answer to acquire".into()))
        })
    }
    fn renew<'a>(
        &'a self,
        _holder: &'a str,
        generation: u64,
        ttl: Duration,
    ) -> Pending<'a, Answer> {
        Box::pin(async move {
            let ttl_ms = u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX);
            self.ask(|id| HostFrame::Renew {
                id,
                generation,
                ttl_ms,
            })
            .await?
            .ok_or_else(|| WitnessError::Contract("no lease in answer to renew".into()))
        })
    }
}
