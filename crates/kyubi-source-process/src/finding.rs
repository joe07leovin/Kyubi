//! Finding devices, beside the source exchange and separate from its Read path.
//! Package side: `serve` answers the finding exchange. Host side: `Process` proxies
//! an installed reader; `ask` is the only way a question leaves, and it enforces the
//! signed approval, the never-ask list, the pace, stop, and a sealed record per
//! question written before the question is sent. No retry adds a question.
use crate::{Error, Host, InvocationPurpose, server};
use async_trait::async_trait;
use kyubi_config::finding::Gate;
use kyubi_core::{
    SourceError,
    adapter_capabilities::SourceDefinition,
    adapter_source::SourceFailure,
    finding::{
        Answer, FINDING_ENV, FINDING_VERSION, FindOperation, FindReply, FindRequest, FindResult,
        Finder, FindingDeclaration,
    },
};
use kyubi_process::ManagedChild;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::Write as _,
    net::IpAddr,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

/// Package side: answer finding requests until the host closes the pipe.
pub async fn serve<R, W>(
    input: R,
    mut output: W,
    finder: &mut dyn Finder,
    limits: server::Limits,
) -> Result<(), server::Error>
where
    R: AsyncRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send,
{
    let mut input = server::PrivateInput::new(input, limits.request_bytes);
    let mut expected = 1_u64;
    loop {
        let request: FindRequest = match input.frame().await {
            Ok(bytes) => {
                if !server::within_depth(bytes, limits.json_depth.get()) {
                    return Err(server::Error::Protocol);
                }
                serde_json::from_slice(bytes).map_err(|_| server::Error::Protocol)?
            }
            // The host closing its side ends finding; nothing is left to release.
            Err(server::Error::Io) => return Ok(()),
            Err(error) => return Err(error),
        };
        input.clear_frame();
        if request.version != FINDING_VERSION || request.request_id != expected {
            return Err(server::Error::Protocol);
        }
        expected = expected.checked_add(1).ok_or(server::Error::Protocol)?;
        let result = match request.operation {
            FindOperation::Declare {} => finder
                .declare()
                .await
                .map(|declaration| FindResult::Declared { declaration }),
            FindOperation::Listen { window_ms, limit } => finder
                .listen(window_ms, limit)
                .await
                .map(|answers| FindResult::Heard { answers }),
            FindOperation::Ask { address, wait_ms } => finder
                .ask(address, wait_ms)
                .await
                .map(|answer| FindResult::Answered { answer }),
        }
        .unwrap_or_else(|reason| FindResult::Failed { reason });
        let reply = FindReply {
            version: FINDING_VERSION,
            request_id: request.request_id,
            result,
        };
        let encoded = kyubi_process::encode_private(&reply, limits.reply_bytes.get())
            .or_else(|_| {
                kyubi_process::encode_private(
                    &FindReply {
                        version: FINDING_VERSION,
                        request_id: request.request_id,
                        result: FindResult::Failed {
                            reason: SourceFailure::Budget,
                        },
                    },
                    limits.reply_bytes.get(),
                )
            })
            .map_err(|_| server::Error::Protocol)?;
        output
            .write_all(&encoded)
            .await
            .map_err(|_| server::Error::Io)?;
        output.flush().await.map_err(|_| server::Error::Io)?;
    }
}

struct Live {
    _child: ManagedChild,
    input: tokio::process::ChildStdin,
    output: BufReader<tokio::process::ChildStdout>,
    counter: u64,
}

/// Host side: one installed reader in its finding exchange. Started lazily, restarted
/// after any failure; starting a process sends nothing on the network.
pub struct Process {
    host: Host,
    live: Option<Live>,
}
impl crate::Factory {
    /// Prepare a reader connection's package for finding; nothing is launched yet.
    /// No credentials are captured: finding is read-only and unauthenticated.
    pub async fn finder(&self, definition: &SourceDefinition) -> Result<Process, SourceError> {
        let host = self
            .capability_host(
                &definition.instance(),
                Some(&definition.connection.settings),
                InvocationPurpose::Setup,
            )
            .await?;
        Ok(Process { host, live: None })
    }
}
impl Process {
    /// Wrap an already prepared host, for composition roots and tests.
    pub fn new(host: Host) -> Self {
        Self { host, live: None }
    }
    fn start(&self) -> Result<Live, Error> {
        let mut spec = self.host.spec.clone();
        spec.environment
            .insert(FINDING_ENV.into(), FINDING_VERSION.to_string().into());
        let mut child = ManagedChild::spawn(&spec, self.host.admission.acquire()?)
            .map_err(|e| Error::Detail(format!("{}: {e}", spec.executable.display())))?;
        let process = child
            .get()
            .map_err(|e| Error::Detail(format!("{}: {e}", spec.executable.display())))?;
        let input = process.stdin.take().ok_or(Error::Io)?;
        let output = process.stdout.take().ok_or(Error::Io)?;
        Ok(Live {
            _child: child,
            input,
            output: BufReader::with_capacity(self.host.limits.io_buffer_bytes.get(), output),
            counter: 0,
        })
    }
    async fn exchange(
        &mut self,
        operation: FindOperation,
        extra: Duration,
    ) -> Result<FindResult, Error> {
        // Taking the pipes first makes cancellation drop (kill) the child.
        let mut live = match self.live.take() {
            Some(live) => live,
            None => self.start()?,
        };
        live.counter = live.counter.checked_add(1).ok_or(Error::Protocol)?;
        let request = FindRequest {
            version: FINDING_VERSION,
            request_id: live.counter,
            operation,
        };
        let encoded = kyubi_process::encode_private(&request, self.host.limits.request_bytes.get())
            .map_err(|_| Error::Budget)?;
        let limit = self.host.limits.response_bytes.get();
        let reply = tokio::time::timeout(
            Duration::from_millis(self.host.limits.request_timeout_ms.get()) + extra,
            async {
                live.input
                    .write_all(&encoded)
                    .await
                    .map_err(|_| Error::Io)?;
                live.input.flush().await.map_err(|_| Error::Io)?;
                let bytes = crate::read_frame(&mut live.output, limit).await?;
                serde_json::from_slice::<FindReply>(&bytes).map_err(|_| Error::Protocol)
            },
        )
        .await
        .map_err(|_| Error::Timeout)??;
        if reply.version != FINDING_VERSION || reply.request_id != request.request_id {
            return Err(Error::Protocol);
        }
        let shape = matches!(
            (&request.operation, &reply.result),
            (_, FindResult::Failed { .. })
                | (FindOperation::Declare {}, FindResult::Declared { .. })
                | (FindOperation::Listen { .. }, FindResult::Heard { .. })
                | (FindOperation::Ask { .. }, FindResult::Answered { .. })
        );
        if !shape {
            return Err(Error::Protocol);
        }
        self.live = Some(live);
        Ok(reply.result)
    }
}
fn failure(error: Error) -> SourceFailure {
    match error {
        Error::Rejected(reason) => reason,
        Error::Budget => SourceFailure::Budget,
        Error::Timeout => SourceFailure::Unreachable,
        Error::Configuration => SourceFailure::Configuration,
        _ => SourceFailure::Unsupported,
    }
}
#[async_trait]
impl Finder for Process {
    async fn declare(&mut self) -> Result<FindingDeclaration, SourceFailure> {
        match self
            .exchange(FindOperation::Declare {}, Duration::ZERO)
            .await
            .map_err(failure)?
        {
            FindResult::Declared { declaration } => {
                declaration
                    .validate()
                    .map_err(|_| SourceFailure::Configuration)?;
                Ok(declaration)
            }
            FindResult::Failed { reason } => Err(reason),
            _ => Err(SourceFailure::Unsupported),
        }
    }
    async fn listen(&mut self, window_ms: u64, limit: usize) -> Result<Vec<Answer>, SourceFailure> {
        match self
            .exchange(
                FindOperation::Listen { window_ms, limit },
                Duration::from_millis(window_ms),
            )
            .await
            .map_err(failure)?
        {
            FindResult::Heard { answers } if answers.len() <= limit => {
                for answer in &answers {
                    answer
                        .validate()
                        .map_err(|_| SourceFailure::MalformedDocument)?;
                }
                Ok(answers)
            }
            FindResult::Failed { reason } => Err(reason),
            _ => Err(SourceFailure::Budget),
        }
    }
    async fn ask(
        &mut self,
        address: IpAddr,
        wait_ms: u64,
    ) -> Result<Option<Answer>, SourceFailure> {
        match self
            .exchange(
                FindOperation::Ask { address, wait_ms },
                Duration::from_millis(wait_ms),
            )
            .await
            .map_err(failure)?
        {
            FindResult::Answered { answer } => {
                if let Some(answer) = &answer
                    && (answer.address != address || answer.validate().is_err())
                {
                    return Err(SourceFailure::MalformedDocument);
                }
                Ok(answer)
            }
            FindResult::Failed { reason } => Err(reason),
            _ => Err(SourceFailure::Unsupported),
        }
    }
}

/// Which way a reader finds; a reader without the way finds nothing.
pub async fn offers(finder: &mut dyn Finder) -> FindingDeclaration {
    finder.declare().await.unwrap_or_default()
}

/// Bounded listening: only for a reader that declares it; nothing is sent by the host.
pub async fn listen(
    finder: &mut dyn Finder,
    window_ms: u64,
    limit: usize,
) -> Result<Vec<Answer>, String> {
    if offers(finder).await.listen.is_none() {
        return Err("This reader does not declare listening; it finds nothing".into());
    }
    finder
        .listen(window_ms, limit)
        .await
        .map_err(|reason| format!("Listening failed: {reason:?}"))
}

/// One sealed entry in the question record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Position, from one.
    pub seq: u64,
    /// Seal of the previous entry; zeros for the first.
    pub prev: String,
    /// Local time, milliseconds.
    pub at_ms: i64,
    /// `question` (written before it is sent) or `outcome`.
    pub kind: String,
    /// The single address asked.
    pub address: IpAddr,
    /// Reader connection that asked.
    pub reader: String,
    /// Seal of the approval the question ran under.
    pub approval: String,
    /// Outcome in plain words, for outcome entries.
    #[serde(default)]
    pub outcome: String,
    /// Seal over every field above.
    pub seal: String,
}
impl Entry {
    fn expected(&self) -> String {
        let text = format!(
            "kyubi/finding-question/v1\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}",
            self.seq,
            self.prev,
            self.at_ms,
            self.kind,
            self.address,
            self.reader,
            self.approval,
            self.outcome
        );
        Sha256::digest(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}
const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// Read and verify every sealed entry; a broken chain is refused, never repaired.
pub fn records(path: &Path, limit: std::num::NonZeroUsize) -> Result<Vec<Entry>, String> {
    let bytes = match kyubi_fs::read_bounded(path, limit) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("Cannot read {}: {e}", path.display())),
    };
    let text = std::str::from_utf8(&bytes).map_err(|_| "Question record is not UTF-8")?;
    let mut prev = GENESIS.to_owned();
    let mut entries = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let entry: Entry = serde_json::from_str(line)
            .map_err(|_| format!("Question record line {} is damaged", n + 1))?;
        if entry.prev != prev || entry.seal != entry.expected() || entry.seq != n as u64 + 1 {
            return Err(format!(
                "Question record line {} breaks its seal; asking refused",
                n + 1
            ));
        }
        prev = entry.seal.clone();
        entries.push(entry);
    }
    Ok(entries)
}

/// Append-only sealed question record. Each entry is flushed to disk before return.
pub struct Journal {
    path: PathBuf,
    prev: String,
    next: u64,
}
impl Journal {
    /// Open and verify the record; a damaged record stops asking.
    pub fn open(path: &Path, limit: std::num::NonZeroUsize) -> Result<Self, String> {
        let entries = records(path, limit)?;
        Ok(Self {
            path: path.to_owned(),
            prev: entries
                .last()
                .map_or_else(|| GENESIS.to_owned(), |e| e.seal.clone()),
            next: entries.len() as u64 + 1,
        })
    }
    fn seal(&mut self, mut entry: Entry) -> Result<u64, String> {
        entry.seq = self.next;
        entry.prev = self.prev.clone();
        entry.seal = entry.expected();
        let mut line = serde_json::to_string(&entry).map_err(|e| e.to_string())?;
        line.push('\n');
        let io = |e: std::io::Error| format!("Cannot seal question record: {e}");
        if let Some(parent) = self.path.parent() {
            kyubi_fs::create_dir_durable(parent).map_err(io)?;
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(io)?;
        file.write_all(line.as_bytes())
            .and_then(|()| file.sync_data())
            .map_err(io)?;
        self.prev = entry.seal;
        self.next += 1;
        Ok(entry.seq)
    }
}

/// What happened to one address in an asking run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Asked once; the answer, or None for no answer within the wait.
    Asked {
        /// Address.
        address: IpAddr,
        /// Answer.
        answer: Option<Answer>,
    },
    /// Asked once; the reader failed. Not retried.
    Failed {
        /// Address.
        address: IpAddr,
        /// Fixed reason.
        reason: SourceFailure,
    },
    /// Not asked: on the never-ask list.
    Skipped {
        /// Address.
        address: IpAddr,
        /// The never-ask entry that covers it.
        entry: String,
    },
}
/// How an asking run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    /// Questions sent; each has a sealed record.
    pub questions: u64,
    /// Why it ended early, if it did.
    pub stopped: Option<String>,
}

/// The only way a question leaves. Before every question the gate is read again: no
/// signed approval, a changed approval or a stop ends the run; the never-ask list and
/// the approved range always win. The k-th question never starts before
/// `start + (k-1) * every`, whatever happened to the one before. Each address is asked
/// once; a failure is recorded, never retried.
pub async fn ask(
    reader: &str,
    gate: &mut (dyn FnMut() -> Result<Gate, String> + Send),
    finder: &mut dyn Finder,
    journal: &mut Journal,
    clock: &(dyn Fn() -> i64 + Sync),
    on: &mut (dyn FnMut(&Event) + Send),
) -> Result<Summary, String> {
    let first = gate()?;
    if offers(finder).await.ask.is_none() {
        return Err("This reader does not declare asking; it finds nothing".into());
    }
    let mut summary = Summary {
        questions: 0,
        stopped: None,
    };
    let mut slot: Option<tokio::time::Instant> = None;
    let addresses: Vec<IpAddr> = first.range.addresses().collect();
    let stop = |summary: &mut Summary, why: String| {
        summary.stopped = Some(why);
    };
    for address in addresses {
        let current = match gate() {
            Ok(current) if current.seal == first.seal => current,
            Ok(_) => {
                stop(&mut summary, "The approval changed; asking ended".into());
                break;
            }
            Err(why) => {
                stop(&mut summary, why);
                break;
            }
        };
        if let Some(entry) = current.never(address) {
            on(&Event::Skipped {
                address,
                entry: entry.to_string(),
            });
            continue;
        }
        if let Some(slot) = slot {
            tokio::time::sleep_until(slot).await;
        }
        // Read again after waiting: a stop or never-ask entry made meanwhile wins.
        let current = match gate() {
            Ok(current) if current.seal == first.seal => current,
            Ok(_) => {
                stop(&mut summary, "The approval changed; asking ended".into());
                break;
            }
            Err(why) => {
                stop(&mut summary, why);
                break;
            }
        };
        if let Some(entry) = current.never(address) {
            on(&Event::Skipped {
                address,
                entry: entry.to_string(),
            });
            continue;
        }
        if !current.range.contains(address) {
            stop(&mut summary, "Address outside the approved range".into());
            break;
        }
        let started = tokio::time::Instant::now();
        slot = Some(started + Duration::from_millis(current.every_ms.get()));
        let question = journal.seal(Entry {
            seq: 0,
            prev: String::new(),
            at_ms: clock(),
            kind: "question".into(),
            address,
            reader: reader.into(),
            approval: current.seal.clone(),
            outcome: String::new(),
            seal: String::new(),
        })?;
        summary.questions += 1;
        // The package is told the approved wait; the host never waits past the pace.
        let result = tokio::time::timeout(
            Duration::from_millis(current.every_ms.get()),
            finder.ask(address, current.wait_ms.get()),
        )
        .await
        .unwrap_or(Ok(None));
        let event = match result {
            Ok(answer) => Event::Asked { address, answer },
            Err(reason) => Event::Failed { address, reason },
        };
        journal.seal(Entry {
            seq: 0,
            prev: String::new(),
            at_ms: clock(),
            kind: "outcome".into(),
            address,
            reader: reader.into(),
            approval: current.seal.clone(),
            outcome: match &event {
                Event::Asked {
                    answer: Some(a), ..
                } => format!("question {question}: answered: {}", a.what),
                Event::Asked { answer: None, .. } => format!("question {question}: no answer"),
                Event::Failed { reason, .. } => format!("question {question}: failed {reason:?}"),
                Event::Skipped { .. } => String::new(),
            },
            seal: String::new(),
        })?;
        on(&event);
    }
    Ok(summary)
}
