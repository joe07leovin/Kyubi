//! Package side: wrap a package's own driver or transport on the pipe.
use crate::fence::{Admit, Rule, Tags};
use crate::{plain, to_wire};
use kyubi_adapter_contract::adapter_write::{
    DriverOpen, DriverReply, DriverRequest, IntakeOpen, IntakeReply, IntakeRequest, ReseedFrame,
    WireExpect, WireNotSent, WireOutcome, WriteFrame,
};
use kyubi_command_contract::command::CommandId;
use kyubi_command_contract::write::{
    Expected, FencePair, Keeps, NativeWrite, WriteDriver, WriteTimeout,
};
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
    let mut gate = match PairGate::open(std::path::Path::new(&request.state)) {
        Ok(gate) => gate,
        Err(reason) => {
            kyubi_fs::say!("write driver refused: {reason}");
            let reason = plain(&reason);
            return send(&mut output, &DriverReply::Refused { reason }, frame_bytes).await;
        }
    };
    // The package's own fence gate tags request ids under its own key.
    let tags = Tags::random();
    let (channel, mut driver) = match target(adapter, &request) {
        Ok(channel) => match open(channel.clone(), request).await {
            Ok((driver, settings)) => {
                let fencing = crate::fence::to_wire(driver.fencing());
                let conditional = driver.conditional();
                send(
                    &mut output,
                    &DriverReply::Ready {
                        settings,
                        fencing,
                        conditional,
                    },
                    frame_bytes,
                )
                .await?;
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
        let outcome = match request {
            DriverRequest::Open(_) => return Err(ServeError::Contract),
            DriverRequest::Write(frame) => {
                write(&mut gate, tags.as_ref(), &mut driver, &channel, frame).await
            }
            DriverRequest::Reseed(frame) => reseed(&mut gate, &mut driver, &frame).await,
            DriverRequest::Stale(frame) => stale(&gate, &mut driver, &channel, frame).await,
        };
        send(&mut output, &DriverReply::Outcome(outcome), frame_bytes).await?;
    }
    Ok(())
}

async fn write<D: WriteDriver>(
    gate: &mut PairGate,
    tags: Option<&Tags>,
    driver: &mut D,
    channel: &SourceChannel,
    frame: WriteFrame,
) -> WireOutcome {
    let pair = FencePair {
        generation: frame.generation,
        sequence: frame.sequence,
    };
    let (Ok(id), Some(timeout)) = (
        CommandId::new(frame.id),
        WriteTimeout::from_millis(frame.timeout_ms),
    ) else {
        return WireOutcome::NotSent(WireNotSent::UnsupportedTarget);
    };
    let Some(tag) = tags.map(|t| t.tag(id.as_str())) else {
        kyubi_fs::say!("write refused: no random key for request tags");
        return WireOutcome::NotSent(WireNotSent::Fenced);
    };
    let expect = frame.expect;
    match gate.admit(pair, tag) {
        Err(reason) => {
            kyubi_fs::say!("write refused: {reason}");
            return WireOutcome::NotSent(WireNotSent::Fenced);
        }
        // The same request again: answered as before, nothing sent twice.
        Ok(Some(before)) => return before,
        Ok(None) => {}
    }
    let command = command(id, channel, frame.value, timeout, pair, expect)
        .with_parameters(frame.parameters.map(String::into_bytes).unwrap_or_default());
    let outcome = to_wire(driver.write(&command).await);
    gate.answered(&outcome);
    outcome
}

fn command(
    id: CommandId,
    channel: &SourceChannel,
    value: i64,
    timeout: WriteTimeout,
    pair: FencePair,
    expect: Option<WireExpect>,
) -> NativeWrite {
    let command = NativeWrite::new(id, channel.clone(), value, timeout).with_fence(pair);
    match expect {
        Some(e) => command.with_expect(Expected::new(e.value, f64::from_bits(e.tolerance))),
        None => command,
    }
}

/// Commissioning's deliberately stale write: past this package's own fence, which would refuse
/// it, so the controller's answer is seen; taken only below the last pair this package sent (so
/// it can never be a pair a real request still gets), and never kept.
async fn stale<D: WriteDriver>(
    gate: &PairGate,
    driver: &mut D,
    channel: &SourceChannel,
    frame: WriteFrame,
) -> WireOutcome {
    let pair = FencePair {
        generation: frame.generation,
        sequence: frame.sequence,
    };
    let below = gate.kept.as_ref().is_some_and(|k| {
        pair < FencePair {
            generation: k.generation,
            sequence: k.sequence,
        }
    });
    let (Ok(id), Some(timeout), true, None) = (
        CommandId::new(frame.id),
        WriteTimeout::from_millis(frame.timeout_ms),
        below,
        frame.parameters.as_ref(),
    ) else {
        kyubi_fs::say!("stale write refused: its pair is not below the last one this package sent");
        return WireOutcome::NotSent(WireNotSent::UnsupportedTarget);
    };
    let command = command(id, channel, frame.value, timeout, pair, frame.expect);
    to_wire(driver.stale(&command).await)
}

async fn reseed<D: WriteDriver>(
    gate: &mut PairGate,
    driver: &mut D,
    frame: &ReseedFrame,
) -> WireOutcome {
    let pair = FencePair {
        generation: frame.generation,
        sequence: frame.sequence,
    };
    let Some(timeout) = WriteTimeout::from_millis(frame.timeout_ms) else {
        return WireOutcome::NotSent(WireNotSent::DeadlineExpired);
    };
    if let Err(reason) = gate.admit(pair, crate::fence::SEED_TAG) {
        kyubi_fs::say!("re-seed refused: {reason}");
        return WireOutcome::NotSent(WireNotSent::Fenced);
    }
    let outcome = to_wire(driver.reseed(pair, timeout).await);
    gate.answered(&outcome);
    outcome
}

/// The fence rule on the package side, kept in the package's state folder (`fence`): this box
/// never sends one pair for two requests, never a pair below one it sent, and answers a repeat
/// of the last request as before without sending it again. It guards this box only; the
/// controller's own check is the fence form (docs/designs/write-ownership.md). A pair that
/// cannot be kept refuses the write (on a numbered box); a kept pair that cannot be read
/// refuses the driver and is left as found (audit N01). Only a state folder with no `fence`
/// file is a new installation.
struct PairGate {
    file: Option<std::path::PathBuf>,
    kept: Option<Kept>,
}

/// The last request this package sent, as kept.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Kept {
    generation: u64,
    sequence: u64,
    request: u64,
    /// Its outcome; uncertain until the driver answered.
    outcome: WireOutcome,
}

impl PairGate {
    const FILE: &'static str = "fence";

    fn open(state: &std::path::Path) -> Result<Self, String> {
        let file = (!state.as_os_str().is_empty()).then(|| state.join(Self::FILE));
        let kept = match &file {
            None => None,
            Some(path) => Self::read(path)?,
        };
        Ok(Self { file, kept })
    }

    fn read(path: &std::path::Path) -> Result<Option<Kept>, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(format!(
                    "the kept fence {} cannot be read ({e}); writes are refused until it is repaired",
                    path.display()
                ));
            }
        };
        serde_json::from_str(&text).map(Some).map_err(|_| {
            format!(
                "the kept fence {} is damaged; it is left as found and writes are refused until it is repaired",
                path.display()
            )
        })
    }

    /// `Ok(Some(outcome))` for a repeat of the last request, `Ok(None)` when it may be sent
    /// (and is kept as sent, uncertain, before it leaves), else why not.
    fn admit(&mut self, pair: FencePair, request: u64) -> Result<Option<WireOutcome>, String> {
        let mut rule = match &self.kept {
            Some(kept) => Rule::kept(
                Keeps::Retentive,
                FencePair {
                    generation: kept.generation,
                    sequence: kept.sequence,
                },
                kept.request,
            ),
            None => Rule::new(Keeps::Retentive),
        };
        match rule.admit(pair, request) {
            Admit::Duplicate => {
                return Ok(self.kept.as_ref().map(|k| k.outcome.clone()));
            }
            Admit::Stale | Admit::Unseeded if request == crate::fence::SEED_TAG => {
                // A re-seed is taken when above everything this box sent.
                if !rule.seed(pair) {
                    return Err(format!(
                        "re-seed pair {}/{} is not above the last one sent",
                        pair.generation, pair.sequence
                    ));
                }
            }
            Admit::Stale | Admit::Unseeded => {
                let last = rule.last().map(|(p, _)| p).unwrap_or_default();
                return Err(format!(
                    "pair {}/{} is not above {}/{}: another box took over, or a delayed request",
                    pair.generation, pair.sequence, last.generation, last.sequence
                ));
            }
            Admit::Apply => {}
        }
        let kept = Kept {
            generation: pair.generation,
            sequence: pair.sequence,
            request,
            outcome: WireOutcome::Uncertain,
        };
        match &self.file {
            Some(file) => kyubi_fs::save(file, &serde_json::to_vec(&kept).unwrap_or_default())
                .map_err(|e| format!("the fence cannot be kept: {e}"))?,
            None if pair.generation > 0 => {
                return Err("no state folder to keep the fence in".into());
            }
            None => {}
        }
        self.kept = Some(kept);
        Ok(None)
    }

    /// The driver's answer to the request kept last. A failure to keep it leaves it uncertain,
    /// which a repeat then answers: never claimed better than known.
    fn answered(&mut self, outcome: &WireOutcome) {
        let Some(kept) = self.kept.as_mut() else {
            return;
        };
        kept.outcome = outcome.clone();
        if let Some(file) = &self.file
            && let Err(e) = kyubi_fs::save(file, &serde_json::to_vec(&*kept).unwrap_or_default())
        {
            kyubi_fs::say!("the fence's outcome cannot be kept: {e}");
        }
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
