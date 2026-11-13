//! Installed write package host. Only packages a person approved for writing
//! (exact id and digest, write contract) are launched, and only by the gateway.
use kyubi_command::{NativeStatus, NativeWrite, NotSentReason, WriteDriver, WriteOutcome};
use kyubi_core::adapter::{EntryPoint, InstalledAdapter, ResourceKind};
use kyubi_core::adapter_write::{
    CONTRACT, Declaration, NotSent, Operation, Outcome, Reply, Request, Target, VERSION,
};
use kyubi_core::{BoxFuture, SourceChannel};
use kyubi_process::{Admission, ManagedChild, ProcessSpec};
use kyubi_write_process::frame;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ffi::OsString, path::PathBuf, sync::Arc, time::Duration};
use tokio::io::{AsyncWriteExt, BufReader};

/// A person's approval of one installed package for writing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    /// Installed package identity.
    pub package: String,
    /// Exact reviewed package digest.
    pub digest: String,
}
/// A resolved, approved write package and its digest-pinned declaration.
#[derive(Clone, Serialize)]
pub struct Writer {
    /// Installed package identity.
    pub package: String,
    /// Exact reviewed package digest.
    pub digest: String,
    /// What the package declared it can write and how it reads back.
    pub declaration: Declaration,
    #[serde(skip)]
    process: ProcessSpec,
}
/// Bounds for control exchanges that precede a known declaration.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    /// Largest frame accepted before and after Declare.
    pub frame_bytes: usize,
    /// Deadline for Declare, Resolve, Open and Close.
    pub control: Duration,
}
impl Writer {
    /// Resolve an approval against installed packages. Anything that is not
    /// the exact approved write package is refused and never launched.
    pub async fn resolve(
        installed: &[(InstalledAdapter, PathBuf)],
        approval: &Approval,
        bounds: Bounds,
        admission: &Admission,
    ) -> Result<Self, String> {
        let (package, artifact) = installed
            .iter()
            .find(|(p, _)| p.manifest.id == approval.package && p.digest == approval.digest)
            .ok_or_else(|| {
                format!(
                    "write package {} with the approved digest is not installed",
                    approval.package
                )
            })?;
        if package.manifest.resources != ResourceKind::Write
            || package.manifest.contract != CONTRACT
        {
            return Err(format!(
                "package {} is not a write package; it cannot be approved for writing",
                approval.package
            ));
        }
        let EntryPoint::Native { arguments, .. } = &package.manifest.entry else {
            return Err("write packages must be native artifacts".into());
        };
        // Reviewed run-time documents reach the package exactly as for sources
        // and destinations: inventory-pinned, absent means the compiled default.
        let process = ProcessSpec {
            executable: artifact.clone(),
            arguments: arguments.iter().map(OsString::from).collect(),
            environment: kyubi_config::installed_sources::data_environment(package, artifact)?,
        };
        let mut session = Session::spawn(&process, bounds, admission)?;
        let Outcome::Declared { declaration } = session
            .exchange(Operation::Declare {}, bounds.control)
            .await
            .map_err(|_| format!("write package {} did not declare", approval.package))?
        else {
            return Err(format!(
                "write package {} gave no declaration",
                approval.package
            ));
        };
        session.close(bounds.control).await;
        declaration.validate()?;
        if package.manifest.protocols != [declaration.namespace.clone()] {
            return Err("declared namespace differs from the reviewed manifest".into());
        }
        Ok(Self {
            package: approval.package.clone(),
            digest: approval.digest.clone(),
            declaration,
            process,
        })
    }
    /// Ask the package to resolve a reviewed settings document.
    pub async fn resolve_settings(
        &self,
        document: String,
        saved: Option<kyubi_core::connection_setup::SetupDraft>,
        bounds: Bounds,
        admission: &Admission,
    ) -> Result<String, String> {
        let mut session = Session::spawn(&self.process, self.bounds(bounds), admission)?;
        let outcome = session
            .exchange(Operation::Resolve { document, saved }, bounds.control)
            .await
            .map_err(|_| "write package settings exchange failed".to_owned());
        session.close(bounds.control).await;
        match outcome? {
            Outcome::Resolved { operating } => Ok(operating),
            Outcome::Refused { reason } => Err(reason),
            _ => Err("write package settings exchange failed".into()),
        }
    }
    /// Open and close one target without device I/O, as a startup check.
    pub async fn check(
        &self,
        target: &Target,
        operating: Option<&str>,
        bounds: Bounds,
        admission: &Admission,
    ) -> Result<(), String> {
        let mut session = Session::spawn(&self.process, self.bounds(bounds), admission)?;
        let opened = session.open(target, operating, bounds.control).await;
        session.close(bounds.control).await;
        opened
    }
    fn bounds(&self, bounds: Bounds) -> Bounds {
        Bounds {
            frame_bytes: bounds.frame_bytes.min(self.declaration.frame_bytes.get()),
            ..bounds
        }
    }
    #[cfg(test)]
    pub(crate) fn fixture(package: &str, declaration: Declaration) -> Self {
        Self {
            package: package.into(),
            digest: "0".repeat(64),
            declaration,
            process: ProcessSpec {
                executable: PathBuf::new(),
                arguments: Vec::new(),
                environment: BTreeMap::new(),
            },
        }
    }
    /// Data-directory environment for one target's package session.
    pub fn environment(directory: PathBuf) -> BTreeMap<OsString, OsString> {
        BTreeMap::from([(
            kyubi_core::adapter_source::DATA_DIRECTORY_ENV.into(),
            directory.into_os_string(),
        )])
    }
}
struct Session {
    child: ManagedChild,
    stdin: tokio::process::ChildStdin,
    stdout: BufReader<tokio::process::ChildStdout>,
    next: u64,
    bounds: Bounds,
}
enum Failure {
    /// Nothing reached the package.
    Before,
    /// The frame may have reached the package.
    After,
}
impl Session {
    fn spawn(process: &ProcessSpec, bounds: Bounds, admission: &Admission) -> Result<Self, String> {
        let permit = admission.acquire().map_err(|e| e.to_string())?;
        let mut child = ManagedChild::spawn(process, permit)
            .map_err(|e| format!("{}: {e}", process.executable.display()))?;
        let handle = child.get().map_err(|e| e.to_string())?;
        let stdin = handle
            .stdin
            .take()
            .ok_or("write package input unavailable")?;
        let stdout = handle
            .stdout
            .take()
            .ok_or("write package output unavailable")?;
        Ok(Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            next: 1,
            bounds,
        })
    }
    async fn exchange(&mut self, operation: Operation, wait: Duration) -> Result<Outcome, Failure> {
        let request = Request {
            version: VERSION,
            request_id: self.next,
            operation,
        };
        let bytes =
            frame::encode(&request, self.bounds.frame_bytes).map_err(|_| Failure::Before)?;
        let id = self.next;
        self.next = self.next.checked_add(1).ok_or(Failure::Before)?;
        let exchange = async {
            self.stdin
                .write_all(&bytes)
                .await
                .map_err(|_| Failure::After)?;
            self.stdin.flush().await.map_err(|_| Failure::After)?;
            frame::read::<_, Reply>(&mut self.stdout, self.bounds.frame_bytes)
                .await
                .map_err(|_| Failure::After)?
                .ok_or(Failure::After)
        };
        let reply = tokio::time::timeout(wait, exchange)
            .await
            .map_err(|_| Failure::After)??;
        if reply.version != VERSION || reply.request_id != id {
            return Err(Failure::After);
        }
        Ok(reply.outcome)
    }
    async fn open(
        &mut self,
        target: &Target,
        operating: Option<&str>,
        wait: Duration,
    ) -> Result<(), String> {
        match self
            .exchange(
                Operation::Open {
                    target: target.clone(),
                    operating: operating.map(str::to_owned),
                },
                wait,
            )
            .await
        {
            Ok(Outcome::Opened {}) => Ok(()),
            Ok(Outcome::Refused { reason }) => Err(reason),
            _ => Err("write package did not open the target".into()),
        }
    }
    async fn close(mut self, wait: Duration) {
        let _ = self.exchange(Operation::Close {}, wait).await;
        let _ = self.stdin.shutdown().await;
        if let Ok(child) = self.child.get() {
            let _ = tokio::time::timeout(wait, child.wait()).await;
        }
    }
}

/// [`WriteDriver`] over one approved package session for one target.
/// A possibly delivered attempt that is not answered is uncertain, and the
/// session is discarded; nothing is ever resent.
pub struct ProcessWriteDriver {
    writer: Arc<Writer>,
    channel: SourceChannel,
    target: Target,
    operating: Option<String>,
    process: ProcessSpec,
    bounds: Bounds,
    admission: Arc<Admission>,
    session: Option<Session>,
}
impl ProcessWriteDriver {
    /// Bind one approved package to one approved target.
    pub fn new(
        writer: Arc<Writer>,
        channel: SourceChannel,
        target: Target,
        operating: Option<String>,
        environment: BTreeMap<OsString, OsString>,
        bounds: Bounds,
        admission: Arc<Admission>,
    ) -> Self {
        let mut process = writer.process.clone();
        process.environment.extend(environment);
        let bounds = writer.bounds(bounds);
        Self {
            writer,
            channel,
            target,
            operating,
            process,
            bounds,
            admission,
            session: None,
        }
    }
    /// Start the package session ahead of the first attempt.
    pub async fn prepare(&mut self) -> Result<(), String> {
        if self.session.is_none() {
            let mut session = Session::spawn(&self.process, self.bounds, &self.admission)?;
            session
                .open(&self.target, self.operating.as_deref(), self.bounds.control)
                .await?;
            self.session = Some(session);
        }
        Ok(())
    }
    async fn once(&mut self, command: &NativeWrite) -> WriteOutcome {
        let declaration = &self.writer.declaration;
        if command.target() != &self.channel {
            return WriteOutcome::NotSent(NotSentReason::UnsupportedTarget);
        }
        let value = i64::from(command.value());
        if !declaration.accepts(value) {
            return WriteOutcome::NotSent(NotSentReason::InvalidValue);
        }
        let duration = command.timeout().duration();
        let Ok(timeout_ms) = u32::try_from(duration.as_millis()) else {
            return WriteOutcome::NotSent(NotSentReason::DeadlineExpired);
        };
        if !(declaration.deadline_min_ms..=declaration.deadline_max_ms).contains(&timeout_ms) {
            return WriteOutcome::NotSent(NotSentReason::DeadlineExpired);
        }
        if self.prepare().await.is_err() {
            self.session = None;
            return WriteOutcome::NotSent(NotSentReason::NotConnected);
        }
        let Some(session) = self.session.as_mut() else {
            return WriteOutcome::NotSent(NotSentReason::NotConnected);
        };
        let outcome = session
            .exchange(
                Operation::Write {
                    id: command.id().as_str().to_owned(),
                    value,
                    timeout_ms,
                },
                duration,
            )
            .await;
        let outcome = match outcome {
            Ok(Outcome::Accepted { status }) => WriteOutcome::Accepted(NativeStatus::new(status)),
            Ok(Outcome::Rejected { status }) => WriteOutcome::Rejected(NativeStatus::new(status)),
            Ok(Outcome::NotSent { reason }) => WriteOutcome::NotSent(match reason {
                NotSent::NotConnected => NotSentReason::NotConnected,
                NotSent::UnsupportedTarget => NotSentReason::UnsupportedTarget,
                NotSent::InvalidValue => NotSentReason::InvalidValue,
                NotSent::DeadlineExpired => NotSentReason::DeadlineExpired,
            }),
            Ok(Outcome::Refused { .. }) => WriteOutcome::NotSent(NotSentReason::UnsupportedTarget),
            Err(Failure::Before) => WriteOutcome::NotSent(NotSentReason::NotConnected),
            Ok(_) | Err(Failure::After) => WriteOutcome::Uncertain,
        };
        if matches!(outcome, WriteOutcome::Uncertain) {
            // The session may hold a late answer; never reuse it.
            self.session = None;
        }
        outcome
    }
}
impl WriteDriver for ProcessWriteDriver {
    fn write<'a>(&'a mut self, command: &'a NativeWrite) -> BoxFuture<'a, WriteOutcome> {
        Box::pin(self.once(command))
    }
}
