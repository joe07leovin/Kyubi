//! Gateway side: package processes behind the gateway's ports.
use crate::{from_wire, plain};
use kyubi_adapter_contract::adapter_write::{
    Declaration, Delivery, DriverOpen, DriverReply, DriverRequest, IntakeOpen, IntakeReply,
    IntakeRequest, ReseedFrame, WireExpect, WriteFrame,
};
use kyubi_command_contract::write::{
    FencePair, Fencing, NativeWrite, NotSentReason, WriteDriver, WriteOutcome, WriteTimeout,
};
use kyubi_core::BoxFuture;
use kyubi_process::framing::PrivateInput;
use kyubi_process::{Admission, ManagedChild, ProcessSpec};
use std::num::NonZeroUsize;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::mpsc;

/// Why a package could not be opened. The text never holds package output
/// beyond the package's own bounded refusal reason.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenError {
    /// The process could not be started.
    #[error("package could not be started: {0}")]
    Start(String),
    /// The package refused the open frame; nothing was sent to any device.
    #[error("package refused its settings: {0}")]
    Refused(String),
    /// The package did not answer within its declared open wait.
    #[error("package did not answer in time")]
    Timeout,
    /// The package answered outside the contract, or closed.
    #[error("package broke the contract")]
    Contract,
}

struct Pipe {
    // Owns the child: dropping the pipe kills it.
    _child: ManagedChild,
    input: ChildStdin,
    output: PrivateInput<ChildStdout>,
    frame_bytes: NonZeroUsize,
}
impl Pipe {
    async fn start(spec: &ProcessSpec, frame_bytes: NonZeroUsize) -> Result<Self, OpenError> {
        let admission = Admission::new(NonZeroUsize::MIN)
            .map_err(|error| OpenError::Start(error.to_string()))?;
        let permit = admission
            .acquire()
            .map_err(|error| OpenError::Start(error.to_string()))?;
        let mut child = ManagedChild::start(spec, permit)
            .await
            .map_err(|error| OpenError::Start(plain(&error.to_string())))?;
        let process = child
            .get()
            .map_err(|error| OpenError::Start(error.to_string()))?;
        let (Some(input), Some(output)) = (process.stdin.take(), process.stdout.take()) else {
            return Err(OpenError::Start("no pipe".into()));
        };
        Ok(Self {
            _child: child,
            input,
            output: PrivateInput::new(output, frame_bytes),
            frame_bytes,
        })
    }
    async fn send<T: serde::Serialize>(&mut self, frame: &T) -> Result<(), ()> {
        let bytes = kyubi_process::encode_private(frame, self.frame_bytes.get()).map_err(|_| ())?;
        self.input.write_all(&bytes).await.map_err(|_| ())?;
        self.input.flush().await.map_err(|_| ())
    }
    async fn receive<T: serde::de::DeserializeOwned>(&mut self) -> Result<T, ()> {
        let frame = self.output.frame().await.map_err(|_| ())?;
        let value = serde_json::from_slice(frame).map_err(|_| ());
        self.output.clear_frame();
        value
    }
}

async fn opened<R: serde::de::DeserializeOwned, T: serde::Serialize>(
    pipe: &mut Pipe,
    open: &T,
    wait: Duration,
) -> Result<R, OpenError> {
    tokio::time::timeout(wait, async {
        pipe.send(open).await.map_err(|()| OpenError::Contract)?;
        pipe.receive().await.map_err(|()| OpenError::Contract)
    })
    .await
    .map_err(|_| OpenError::Timeout)?
}

/// One installed write-driver package process owning one target.
///
/// After any doubt (a deadline, a closed pipe, an answer outside the contract,
/// or an attempt the gateway abandoned) the process is killed and the attempt
/// is `Uncertain`; the next command starts a fresh process, so nothing the old
/// one held is ever sent again.
pub struct PackageDriver {
    spec: ProcessSpec,
    declaration: Declaration,
    open: DriverOpen,
    adapter: String,
    pipe: Option<Pipe>,
    in_flight: bool,
    /// What the package declared for the point when it opened it (its fence form and whether
    /// it writes conditionally); a restarted process that declares otherwise is refused (the
    /// policy was approved against the first).
    fencing: (Fencing, bool),
}
impl std::fmt::Debug for PackageDriver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackageDriver")
            .field("adapter", &self.adapter)
            .field("device", &self.open.device)
            .field("running", &self.pipe.is_some())
            .finish_non_exhaustive()
    }
}
impl PackageDriver {
    /// Start the package and hand it its target; returns the driver and the
    /// package's canonical settings (JSON text) for the policy digest.
    ///
    /// # Errors
    /// The package cannot start, refuses, does not answer, or is not a write driver.
    pub async fn open(
        spec: ProcessSpec,
        declaration: Declaration,
        open: DriverOpen,
    ) -> Result<(Self, String), OpenError> {
        let adapter = declaration
            .adapter
            .clone()
            .ok_or_else(|| OpenError::Refused("not a write driver".into()))?;
        let mut driver = Self {
            spec,
            declaration,
            open,
            adapter,
            pipe: None,
            in_flight: false,
            fencing: (
                Fencing::Unfenced {
                    reason: String::new(),
                },
                false,
            ),
        };
        let (settings, fencing) = driver.start().await?;
        driver.fencing = fencing;
        Ok((driver, settings))
    }

    /// The adapter id of the channels this driver owns.
    pub fn adapter(&self) -> &str {
        &self.adapter
    }

    async fn start(&mut self) -> Result<(String, (Fencing, bool)), OpenError> {
        self.pipe = None;
        let mut pipe = Pipe::start(&self.spec, self.declaration.frame_bytes).await?;
        let wait = Duration::from_millis(self.declaration.open_ms.get());
        match opened(&mut pipe, &DriverRequest::Open(self.open.clone()), wait).await? {
            DriverReply::Ready {
                settings,
                fencing,
                conditional,
            } => {
                self.pipe = Some(pipe);
                Ok((settings, (crate::fence::from_wire(fencing), conditional)))
            }
            DriverReply::Refused { reason } => Err(OpenError::Refused(plain(&reason))),
            DriverReply::Outcome(_) => Err(OpenError::Contract),
        }
    }

    async fn attempt(&mut self, command: &NativeWrite, stale: bool) -> WriteOutcome {
        let target = command.target();
        if target.adapter != self.adapter
            || target.device.as_str() != self.open.device
            || target.address.as_str() != self.open.address
            || Some(target.encoding.name())
                != Some(self.open.encoding.as_deref().unwrap_or("i16be"))
        {
            return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget);
        }
        if let Err(outcome) = self.ready().await {
            return outcome;
        }
        let parameters = if command.parameters().is_empty() {
            None
        } else {
            match String::from_utf8(command.parameters().to_vec()) {
                Ok(text) => Some(text),
                Err(_) => return WriteOutcome::NotSent(NotSentReason::InvalidValue),
            }
        };
        let frame = WriteFrame {
            id: command.id().as_str().to_owned(),
            value: command.value(),
            timeout_ms: u32::try_from(command.timeout().duration().as_millis()).unwrap_or(u32::MAX),
            generation: command.fence().generation,
            sequence: command.fence().sequence,
            parameters,
            // Only to a package that declared a conditional write: another would refuse it.
            expect: command
                .expect()
                .filter(|_| self.fencing.1)
                .map(|e| WireExpect {
                    value: e.value,
                    tolerance: e.tolerance().to_bits(),
                }),
        };
        self.exchange(if stale {
            DriverRequest::Stale(frame)
        } else {
            DriverRequest::Write(frame)
        })
        .await
    }

    /// A running package that declares what it declared first, or the outcome to answer.
    async fn ready(&mut self) -> Result<(), WriteOutcome> {
        if std::mem::take(&mut self.in_flight) {
            // The gateway abandoned the previous attempt mid-way.
            self.pipe = None;
        }
        if self.pipe.is_none() {
            match self.start().await {
                Ok((_, fencing)) if fencing == self.fencing => {}
                Ok(_) => {
                    kyubi_fs::say!(
                        "write package for {} changed its fence declaration since it was opened; refused",
                        self.open.device
                    );
                    self.pipe = None;
                    return Err(WriteOutcome::NotSent(NotSentReason::UnsupportedTarget));
                }
                Err(error) => {
                    kyubi_fs::say!(
                        "write package for {} unavailable: {error}",
                        self.open.device
                    );
                    return Err(WriteOutcome::NotSent(NotSentReason::NotConnected));
                }
            }
        }
        Ok(())
    }

    async fn reseeding(&mut self, fence: FencePair, timeout: WriteTimeout) -> WriteOutcome {
        if let Err(outcome) = self.ready().await {
            return outcome;
        }
        let frame = DriverRequest::Reseed(ReseedFrame {
            generation: fence.generation,
            sequence: fence.sequence,
            timeout_ms: u32::try_from(timeout.duration().as_millis()).unwrap_or(u32::MAX),
        });
        self.exchange(frame).await
    }

    /// Send one frame and take its one outcome.
    async fn exchange(&mut self, frame: DriverRequest) -> WriteOutcome {
        let Some(pipe) = self.pipe.as_mut() else {
            return WriteOutcome::NotSent(NotSentReason::NotConnected);
        };
        self.in_flight = true;
        if pipe.send(&frame).await.is_err() {
            // A frame cut short is never a valid frame: nothing was sent.
            self.in_flight = false;
            self.pipe = None;
            return WriteOutcome::NotSent(NotSentReason::NotConnected);
        }
        let outcome = match pipe.receive::<DriverReply>().await {
            Ok(DriverReply::Outcome(outcome)) => from_wire(outcome),
            _ => {
                kyubi_fs::say!(
                    "write package for {} closed or answered outside the contract; outcome uncertain",
                    self.open.device
                );
                self.pipe = None;
                WriteOutcome::Uncertain
            }
        };
        self.in_flight = false;
        outcome
    }
}
impl WriteDriver for PackageDriver {
    fn write<'a>(&'a mut self, command: &'a NativeWrite) -> BoxFuture<'a, WriteOutcome> {
        Box::pin(self.attempt(command, false))
    }
    fn stale<'a>(&'a mut self, command: &'a NativeWrite) -> BoxFuture<'a, WriteOutcome> {
        Box::pin(self.attempt(command, true))
    }
    fn fencing(&self) -> Fencing {
        self.fencing.0.clone()
    }
    fn conditional(&self) -> bool {
        self.fencing.1
    }
    fn reseed(&mut self, fence: FencePair, timeout: WriteTimeout) -> BoxFuture<'_, WriteOutcome> {
        Box::pin(self.reseeding(fence, timeout))
    }
    fn abandon(&mut self) {
        // Dropping the pipe kills the package, which closes its connection to the device.
        self.pipe = None;
        self.in_flight = false;
    }
}

/// What an intake package reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntakeEvent {
    /// A request or approval.
    Delivery(Delivery),
    /// A message outside the transport's address contract.
    Foreign,
    /// The transport is down; the package reconnects by itself.
    Down,
}

/// The intake package has stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("command intake package stopped")]
pub struct IntakeGone;

/// Sends results to the intake package; bounded, never blocks the gateway
/// longer than the caller's wait.
#[derive(Clone, Debug)]
pub struct ResultSender(mpsc::Sender<IntakeRequest>);
impl ResultSender {
    /// Queue one result for `actor`.
    ///
    /// # Errors
    /// The intake process is gone.
    pub async fn send(&self, actor: &str, body: String) -> Result<(), IntakeGone> {
        self.0
            .send(IntakeRequest::Result {
                actor: actor.to_owned(),
                body,
            })
            .await
            .map_err(|_| IntakeGone)
    }
}

/// One installed command-intake package process.
#[derive(Debug)]
pub struct PackageIntake {
    events: mpsc::Receiver<IntakeEvent>,
    sender: ResultSender,
}
impl PackageIntake {
    /// Start the package and open its transport. `queue` bounds events held for
    /// the gateway: when it is full the package's pipe fills and the package
    /// stops taking messages, which slows the far side instead of dropping.
    ///
    /// # Errors
    /// The package cannot start, refuses, does not answer, or is not an intake.
    pub async fn open(
        spec: ProcessSpec,
        declaration: Declaration,
        open: IntakeOpen,
        queue: NonZeroUsize,
    ) -> Result<Self, OpenError> {
        if declaration.adapter.is_some() {
            return Err(OpenError::Refused("not a command intake".into()));
        }
        let mut pipe = Pipe::start(&spec, declaration.frame_bytes).await?;
        let wait = Duration::from_millis(declaration.open_ms.get());
        match opened(&mut pipe, &IntakeRequest::Open(open), wait).await? {
            IntakeReply::Ready => {}
            IntakeReply::Refused { reason } => return Err(OpenError::Refused(plain(&reason))),
            _ => return Err(OpenError::Contract),
        }
        let (event_tx, events) = mpsc::channel(queue.get());
        let (result_tx, mut results) = mpsc::channel::<IntakeRequest>(queue.get());
        let Pipe {
            _child: child,
            mut input,
            mut output,
            frame_bytes,
        } = pipe;
        tokio::spawn(async move {
            let _child = child;
            let writer = async {
                while let Some(result) = results.recv().await {
                    let Ok(bytes) = kyubi_process::encode_private(&result, frame_bytes.get())
                    else {
                        kyubi_fs::say!(
                            "command result larger than the intake frame bound; not sent"
                        );
                        continue;
                    };
                    if input.write_all(&bytes).await.is_err() || input.flush().await.is_err() {
                        break;
                    }
                }
            };
            let reader = async {
                loop {
                    let event = match output.frame().await {
                        Ok(frame) => match serde_json::from_slice::<IntakeReply>(frame) {
                            Ok(IntakeReply::Delivery(delivery)) => IntakeEvent::Delivery(delivery),
                            Ok(IntakeReply::Foreign) => IntakeEvent::Foreign,
                            Ok(IntakeReply::Down) => IntakeEvent::Down,
                            _ => {
                                kyubi_fs::say!(
                                    "command intake answered outside the contract; stopped"
                                );
                                break;
                            }
                        },
                        Err(_) => break,
                    };
                    output.clear_frame();
                    if event_tx.send(event).await.is_err() {
                        break;
                    }
                }
            };
            // Either side ending ends the process; the gateway sees `None`.
            tokio::select! { () = writer => {}, () = reader => {} }
        });
        Ok(Self {
            events,
            sender: ResultSender(result_tx),
        })
    }
    /// The next event; `None` once the package has stopped.
    pub async fn next(&mut self) -> Option<IntakeEvent> {
        self.events.recv().await
    }
    /// The result sender.
    pub fn sender(&self) -> ResultSender {
        self.sender.clone()
    }
}
