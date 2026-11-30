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
    // Kept authority that cannot be read refuses the driver: it is never taken as none.
    let mut gate = match FenceGate::open(std::path::Path::new(&request.state)) {
        Ok(gate) => gate,
        Err(reason) => {
            kyubi_fs::say!("write driver refused: {reason}");
            let reason = plain(&reason);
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
        if let Err(reason) = gate.admit(frame.fence) {
            kyubi_fs::say!("write refused: {reason}");
            send(
                &mut output,
                &DriverReply::Outcome(WireOutcome::NotSent(WireNotSent::Fenced)),
                frame_bytes,
            )
            .await?;
            continue;
        }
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
        send(&mut output, &DriverReply::Outcome(outcome), frame_bytes).await?;
    }
    Ok(())
}

/// The fencing rule on the package side: writes only from the highest fencing number seen, the
/// number kept in the package's state folder (`fence`) so a restart does not forget a takeover.
/// A number that cannot be kept refuses the write: never two writers. A kept number that cannot
/// be read (damaged, unreadable) refuses the driver and is left as found (audit N01): only a
/// state folder with no `fence` file at all is a new installation, starting from none.
struct FenceGate {
    file: Option<std::path::PathBuf>,
    highest: u64,
}

impl FenceGate {
    const FILE: &'static str = "fence";

    fn open(state: &std::path::Path) -> Result<Self, String> {
        let file = (!state.as_os_str().is_empty()).then(|| state.join(Self::FILE));
        let highest = match &file {
            None => 0,
            Some(path) => Self::kept(path)?,
        };
        Ok(Self { file, highest })
    }

    /// The number kept at `path`: none for a file that is not there (a new installation),
    /// else the number it holds, or why it cannot be trusted.
    fn kept(path: &std::path::Path) -> Result<u64, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => {
                return Err(format!(
                    "the kept fencing number {} cannot be read ({e}); writes are refused until it is repaired",
                    path.display()
                ));
            }
        };
        text.trim().parse::<u64>().map_err(|_| {
            format!(
                "the kept fencing number {} is damaged; it is left as found and writes are refused until it is repaired",
                path.display()
            )
        })
    }

    fn admit(&mut self, fence: u64) -> Result<(), String> {
        if fence < self.highest {
            return Err(format!(
                "fencing number {fence} is below {}: another box took over",
                self.highest
            ));
        }
        if fence > self.highest {
            let Some(file) = &self.file else {
                return Err("no state folder to keep the fencing number in".into());
            };
            kyubi_fs::save(file, fence.to_string().as_bytes())
                .map_err(|e| format!("the fencing number cannot be kept: {e}"))?;
            self.highest = fence;
        }
        Ok(())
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
