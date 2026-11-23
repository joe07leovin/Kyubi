//! Package side: wrap a package's own driver or transport on the pipe.
use crate::{plain, to_wire};
use kyubi_adapter_contract::adapter_write::{
    DriverOpen, DriverReply, DriverRequest, IntakeOpen, IntakeReply, IntakeRequest, WireNotSent,
    WireOutcome,
};
use kyubi_command_contract::command::CommandId;
use kyubi_command_contract::write::{NativeWrite, WriteDriver, WriteTimeout};
use kyubi_core::{BoxFuture, ChannelAddress, DeviceId, PayloadEncoding, SourceChannel};
use kyubi_process::framing::{FrameError, PrivateInput};
use std::future::Future;
use std::num::NonZeroUsize;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

/// Why serving stopped.
#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    /// A frame outside the contract or the bound.
    #[error("host broke the contract")]
    Contract,
    /// The pipe failed.
    #[error("pipe failed")]
    Pipe,
}

async fn send<W: AsyncWrite + Unpin, T: serde::Serialize>(
    output: &mut W,
    frame: &T,
    limit: NonZeroUsize,
) -> Result<(), ServeError> {
    let bytes =
        kyubi_process::encode_private(frame, limit.get()).map_err(|_| ServeError::Contract)?;
    output
        .write_all(&bytes)
        .await
        .map_err(|_| ServeError::Pipe)?;
    output.flush().await.map_err(|_| ServeError::Pipe)
}

/// The next frame, or `None` when the host closed the pipe.
async fn receive<R: AsyncRead + Unpin, T: serde::de::DeserializeOwned>(
    input: &mut PrivateInput<R>,
) -> Result<Option<T>, ServeError> {
    match input.frame().await {
        Ok(frame) => {
            let value = serde_json::from_slice(frame).map_err(|_| ServeError::Contract);
            input.clear_frame();
            value.map(Some)
        }
        Err(FrameError::Closed) => Ok(None),
        Err(FrameError::TooLarge) => Err(ServeError::Contract),
        Err(FrameError::Io(_)) => Err(ServeError::Pipe),
    }
}

/// The one target a driver process owns, as the port names it.
///
/// # Errors
/// The device id or address is not a valid channel.
pub fn target(adapter: &str, open: &DriverOpen) -> Result<SourceChannel, String> {
    let channel = SourceChannel {
        device: DeviceId::new(&open.device).map_err(|e| e.to_string())?,
        adapter: adapter.to_owned(),
        address: ChannelAddress::new(&open.address).map_err(|e| e.to_string())?,
        encoding: match open.encoding.as_deref() {
            None => PayloadEncoding::I16Be,
            Some(name) => PayloadEncoding::from_name(name)
                .ok_or_else(|| format!("unknown encoding {name}"))?,
        },
    };
    channel.validate().map_err(|e| e.to_string())?;
    Ok(channel)
}

/// Serve one write driver on `input` / `output` (the process's stdin/stdout).
///
/// `open` builds the package's driver from the first frame and returns it with
/// its canonical settings (JSON text); an `Err` is shown to the person as the
/// refusal and nothing is sent. Each write frame is one attempt; a frame with
/// an invalid id or budget is answered `NotSent` without calling the driver.
///
/// # Errors
/// The host broke the contract or the pipe failed.
pub async fn serve_driver<R, W, F, Fut, D>(
    input: R,
    mut output: W,
    adapter: &str,
    frame_bytes: NonZeroUsize,
    open: F,
) -> Result<(), ServeError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnOnce(SourceChannel, DriverOpen) -> Fut,
    Fut: Future<Output = Result<(D, String), String>>,
    D: WriteDriver,
{
    let mut input = PrivateInput::new(input, frame_bytes);
    let Some(DriverRequest::Open(request)) = receive(&mut input).await? else {
        return Err(ServeError::Contract);
    };
    let mut gate = match FenceGate::open(std::path::Path::new(&request.state)) {
        Ok(gate) => gate,
        Err(error) => {
            let reason = plain(&format!("fencing authority cannot be opened: {error}"));
            return send(&mut output, &DriverReply::Refused { reason }, frame_bytes).await;
        }
    };
    let (channel, mut driver) = match target(adapter, &request) {
        Ok(channel) => match open(channel.clone(), request).await {
            Ok((driver, settings)) => {
                send(&mut output, &DriverReply::Ready { settings }, frame_bytes).await?;
                (channel, driver)
            }
            Err(reason) => {
                let reason = plain(&reason);
                return send(&mut output, &DriverReply::Refused { reason }, frame_bytes).await;
            }
        },
        Err(reason) => {
            let reason = plain(&reason);
            return send(&mut output, &DriverReply::Refused { reason }, frame_bytes).await;
        }
    };
    while let Some(request) = receive::<_, DriverRequest>(&mut input).await? {
        let DriverRequest::Write(frame) = request else {
            return Err(ServeError::Contract);
        };
        // Keep the local authority lease through the attempt; opening/describing alone
        // never creates state. Separate machines still require external exclusion.
        let authority = match gate.admit(frame.fence) {
            Ok(authority) => authority,
            Err(reason) => {
                eprintln!("write refused: {reason}");
                send(
                    &mut output,
                    &DriverReply::Outcome(WireOutcome::NotSent(WireNotSent::Fenced)),
                    frame_bytes,
                )
                .await?;
                continue;
            }
        };
        let outcome = match (
            CommandId::new(frame.id),
            WriteTimeout::from_millis(frame.timeout_ms),
        ) {
            (Ok(id), Some(timeout)) => {
                let command = NativeWrite::new(id, channel.clone(), frame.value, timeout)
                    .with_parameters(frame.parameters.map(String::into_bytes).unwrap_or_default());
                to_wire(driver.write(&command).await)
            }
            (Err(_), _) => WireOutcome::NotSent(WireNotSent::UnsupportedTarget),
            (_, None) => WireOutcome::NotSent(WireNotSent::DeadlineExpired),
        };
        // Release before acknowledging the attempt so a receiver's next request cannot race
        // the lease of an attempt whose outcome it already received.
        drop(authority);
        send(&mut output, &DriverReply::Outcome(outcome), frame_bytes).await?;
    }
    Ok(())
}

/// The fencing rule on the package side: writes only from the highest fencing number seen, the
/// number kept in the package's state folder (`fence`) so a restart does not forget a takeover.
/// Invalid or unreadable authority refuses opening the driver; it is never reset.
/// This is local monotonic admission, not proof of cross-machine exclusion.
struct FenceGate {
    file: Option<std::path::PathBuf>,
    highest: u64,
    publication: Publication,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Publication {
    New,
    CounterOnly,
    Initialized,
}

impl FenceGate {
    const FILE: &'static str = "fence";
    const INITIALIZED: &'static str = "fence.initialized";
    const INITIALIZED_VERSION: &'static [u8] = b"1";

    fn open(state: &std::path::Path) -> std::io::Result<Self> {
        let file = (!state.as_os_str().is_empty()).then(|| state.join(Self::FILE));
        // An explicitly stateless driver remains usable only for unnumbered writes.
        let Some(path) = file.as_ref() else {
            return Ok(Self {
                file,
                highest: 0,
                publication: Publication::New,
            });
        };
        // Opening is also used by read-only describe. Only admission may create state.
        // Windows reports a file used as an ancestor as NotFound, too. Check the nearest
        // existing ancestor so that error cannot masquerade as a fresh state directory.
        let mut ancestor = state;
        loop {
            match std::fs::metadata(ancestor) {
                Ok(metadata) if metadata.is_dir() => break,
                Ok(_) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "fencing state is not a directory",
                    ));
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    ancestor = ancestor.parent().ok_or(error)?;
                }
                Err(error) => return Err(error),
            }
        }
        let initialized = state.join(Self::INITIALIZED);
        let marked = match std::fs::symlink_metadata(&initialized) {
            Ok(metadata) if metadata.is_file() => {
                let limit = NonZeroUsize::new(Self::INITIALIZED_VERSION.len())
                    .ok_or_else(|| std::io::Error::other("invalid initialization format"))?;
                if kyubi_fs::read_bounded(&initialized, limit)? != Self::INITIALIZED_VERSION {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "invalid fencing initialization record",
                    ));
                }
                true
            }
            Ok(_) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "fencing initialization record is not a regular file",
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => return Err(error),
        };
        // Decimal u64 plus an optional CRLF: a format bound, not operating policy.
        let bound = NonZeroUsize::new(u64::MAX.to_string().len() + "\r\n".len())
            .ok_or_else(|| std::io::Error::other("invalid fencing format bound"))?;
        let mut publication = if marked {
            Publication::Initialized
        } else {
            Publication::CounterOnly
        };
        let highest = match std::fs::symlink_metadata(path) {
            Ok(metadata) => {
                if !metadata.is_file() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "fencing authority is not a regular file",
                    ));
                }
                let bytes = kyubi_fs::read_bounded(path, bound)?;
                std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|text| text.trim().parse().ok())
                    .ok_or_else(|| {
                        std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            "invalid fencing authority",
                        )
                    })?
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if marked {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "initialized fencing authority is missing",
                    ));
                }
                publication = Publication::New;
                0
            }
            Err(error) => return Err(error),
        };
        Ok(Self {
            file,
            highest,
            publication,
        })
    }

    fn admit(&mut self, fence: u64) -> Result<Option<kyubi_fs::FileLease>, String> {
        let Some(file) = self.file.as_ref() else {
            return if fence == 0 {
                Ok(None)
            } else {
                Err("no state folder to keep the fencing number in".into())
            };
        };
        let state = file.parent().ok_or("fencing state has no parent")?;
        kyubi_fs::create_dir_durable(state).map_err(|e| e.to_string())?;
        let lease = kyubi_fs::FileLease::acquire(file).map_err(|e| e.to_string())?;
        // Another process may have published after this one opened. Never overwrite its
        // authority with a cached value, or recreate a lost initialized record.
        let current = Self::open(state).map_err(|e| e.to_string())?;
        if current.highest < self.highest {
            return Err("retained fencing authority moved backwards".into());
        }
        if fence < current.highest {
            return Err(format!(
                "fencing number {fence} is below retained authority {}",
                current.highest
            ));
        }
        if current.publication == Publication::New || fence > current.highest {
            kyubi_fs::save(file, fence.to_string().as_bytes())
                .map_err(|e| format!("the fencing number cannot be kept: {e}"))?;
        }
        if current.publication != Publication::Initialized {
            kyubi_fs::save(&state.join(Self::INITIALIZED), Self::INITIALIZED_VERSION)
                .map_err(|e| format!("fencing initialization cannot be kept: {e}"))?;
        }
        self.highest = fence;
        self.publication = Publication::Initialized;
        Ok(Some(lease))
    }
}

/// A package's command transport.
pub trait IntakeTransport: Send + 'static {
    /// The next neutral event: a delivery, a foreign message, or `Down` (after
    /// which the transport waits and reconnects by itself). Never cancelled.
    fn next(&mut self) -> BoxFuture<'_, IntakeReply>;
    /// Publishes results; shared with the transport's own loop.
    fn publisher(&self) -> Arc<dyn ResultPublisher>;
}

/// Publishes one result, best effort and bounded by the package.
pub trait ResultPublisher: Send + Sync {
    /// Publish `body` to `actor`.
    fn publish(&self, actor: String, body: String) -> BoxFuture<'static, ()>;
}

/// Serve one command intake on `input` / `output`.
///
/// `open` connects the package's transport from the first frame; an `Err` is
/// the refusal shown to the person. Events are written one at a time: while
/// the host is slow, the transport is not polled (so the far side is slowed,
/// nothing dropped).
///
/// # Errors
/// The host broke the contract or the pipe failed.
pub async fn serve_intake<R, W, F, Fut, T>(
    input: R,
    mut output: W,
    frame_bytes: NonZeroUsize,
    open: F,
) -> Result<(), ServeError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnOnce(IntakeOpen) -> Fut,
    Fut: Future<Output = Result<T, String>>,
    T: IntakeTransport,
{
    let mut input = PrivateInput::new(input, frame_bytes);
    let Some(IntakeRequest::Open(request)) = receive(&mut input).await? else {
        return Err(ServeError::Contract);
    };
    let mut transport = match open(request).await {
        Ok(transport) => transport,
        Err(reason) => {
            let reason = plain(&reason);
            return send(&mut output, &IntakeReply::Refused { reason }, frame_bytes).await;
        }
    };
    send(&mut output, &IntakeReply::Ready, frame_bytes).await?;
    let publisher = transport.publisher();
    // One event in hand at a time: the transport loop waits for the pipe.
    let (events_tx, mut events) = mpsc::channel(1);
    let pump = tokio::spawn(async move {
        loop {
            let event = transport.next().await;
            if events_tx.send(event).await.is_err() {
                break;
            }
        }
    });
    let result = loop {
        tokio::select! {
            event = events.recv() => match event {
                Some(event) => if let Err(error) = send(&mut output, &event, frame_bytes).await { break Err(error) },
                None => break Err(ServeError::Pipe),
            },
            request = receive::<_, IntakeRequest>(&mut input) => match request {
                Ok(Some(IntakeRequest::Result { actor, body })) => {
                    publisher.publish(actor, body).await;
                }
                Ok(Some(IntakeRequest::Open(_))) => break Err(ServeError::Contract),
                Ok(None) => break Ok(()),
                Err(error) => break Err(error),
            },
        }
    };
    pump.abort();
    result
}
