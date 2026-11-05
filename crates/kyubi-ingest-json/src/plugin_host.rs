//! One-shot read-only plugin process supervision. This is not an OS sandbox.
use crate::plugin::read::{
    DecodedPage, PageBinding, PageLimits, PlanLimits, ReadPlan, ResultError,
};
use crate::plugin::{self, Manifest, Operation, ProtocolError};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    num::{NonZeroU64, NonZeroUsize},
    path::PathBuf,
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::{OwnedSemaphorePermit, Semaphore},
};

/// Installed launch specification, supplied by trusted deployment composition.
/// Arguments never come from an inbound message and are not shell-expanded.
pub struct ProcessSpec {
    /// Absolute executable/interpreter path.
    pub executable: PathBuf,
    /// Fixed installed entry point and arguments.
    pub arguments: Vec<OsString>,
    /// Explicit child environment only. Ambient credentials/proxies are cleared.
    /// Windows SystemRoot is retained when not explicitly supplied.
    pub environment: BTreeMap<OsString, OsString>,
}
/// Per-instance runtime budgets from deployment settings.
#[derive(Clone, Copy)]
pub struct ProcessLimits {
    /// Whole invocation: spawn, stdin, stdout and process exit.
    pub timeout_ms: NonZeroU64,
    /// Serialized request bytes, also capped by the existing wire ceiling.
    pub request_bytes: NonZeroUsize,
    /// Reply bytes, also capped by the existing wire ceiling.
    pub response_bytes: NonZeroUsize,
    /// Simultaneous children; excess calls refuse rather than queue.
    pub max_in_flight: NonZeroUsize,
}
/// Redacted process failures never echo plugin stdout/stderr or parameters.
#[derive(Debug, thiserror::Error)]
pub enum HostError {
    /// Executable must be an explicitly installed absolute path.
    #[error("invalid plugin process configuration")]
    Configuration,
    /// Per-instance child capacity is occupied.
    #[error("plugin process capacity reached")]
    Busy,
    /// Could not launch the configured executable.
    #[error("cannot launch plugin process")]
    Launch,
    /// Pipe I/O failed.
    #[error("plugin process I/O failed")]
    Io,
    /// Process did not complete within its total budget.
    #[error("plugin process timed out")]
    Timeout,
    /// Process exited unsuccessfully.
    #[error("plugin process exited unsuccessfully")]
    Exit,
    /// Strict protocol validation failed.
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    /// Typed vendor result failed validation.
    #[error(transparent)]
    Result(#[from] ResultError),
}
/// Rust-owned process exchange; no scheduling, vendor HTTP, WAL or mutation.
/// Installed plugins are trusted code. This kills only the immediate child;
/// descendant containment and OS sandboxing require separate deployment support.
pub struct PluginHost {
    spec: ProcessSpec,
    limits: ProcessLimits,
    capacity: Arc<Semaphore>,
}
impl PluginHost {
    /// Retrieves a typed relative read plan, without executing HTTP.
    pub async fn plan_read(
        &self,
        request_id: &str,
        params: &Value,
        limits: PlanLimits,
    ) -> Result<ReadPlan, HostError> {
        Ok(ReadPlan::decode(
            self.call(request_id, Operation::PlanRead, params).await?,
            limits,
        )?)
    }
    /// Retrieves a validated page without delivering it or advancing a cursor.
    pub async fn decode_page(
        &self,
        request_id: &str,
        params: &Value,
        binding: &PageBinding,
        limits: PageLimits,
    ) -> Result<DecodedPage, HostError> {
        Ok(DecodedPage::decode(
            self.call(request_id, Operation::DecodePage, params).await?,
            binding,
            limits,
        )?)
    }
    /// Constructs an isolated instance without launching it or changing data.
    pub fn new(spec: ProcessSpec, limits: ProcessLimits) -> Result<Self, HostError> {
        if !spec.executable.is_absolute()
            || limits.max_in_flight.get() > Semaphore::MAX_PERMITS
            || tokio::time::Instant::now()
                .checked_add(Duration::from_millis(limits.timeout_ms.get()))
                .is_none()
        {
            return Err(HostError::Configuration);
        }
        Ok(Self {
            spec,
            limits,
            capacity: Arc::new(Semaphore::new(limits.max_in_flight.get())),
        })
    }
    /// Free invocation slots. A terminating child retains its slot until reaped.
    pub fn available_capacity(&self) -> usize {
        self.capacity.available_permits()
    }
    /// Discovers declared read capabilities through the same bounded exchange.
    pub async fn describe(&self, request_id: &str) -> Result<Manifest, HostError> {
        Ok(Manifest::decode(
            self.call(request_id, Operation::Describe, &serde_json::json!({}))
                .await?,
        )?)
    }
    /// Executes one read-protocol operation. Domain validation, secret references,
    /// activation and transport allowlists remain the host application's job.
    pub async fn call(
        &self,
        request_id: &str,
        operation: Operation,
        params: &Value,
    ) -> Result<Value, HostError> {
        let permit = self
            .capacity
            .clone()
            .try_acquire_owned()
            .map_err(|_| HostError::Busy)?;
        let request = plugin::encode_request(
            request_id,
            operation,
            params,
            self.limits.request_bytes.get(),
        )?;
        let mut command = tokio::process::Command::new(&self.spec.executable);
        command
            .args(&self.spec.arguments)
            .env_clear()
            .envs(&self.spec.environment)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
            if !self
                .spec
                .environment
                .keys()
                .any(|key| key.to_string_lossy().eq_ignore_ascii_case("SystemRoot"))
                && let Some(root) = std::env::var_os("SystemRoot")
            {
                command.env("SystemRoot", root);
            }
        }
        let output =
            tokio::time::timeout(Duration::from_millis(self.limits.timeout_ms.get()), async {
                let child = command.spawn().map_err(|_| HostError::Launch)?;
                let mut child = ReapingChild {
                    child: Some(child),
                    permit: Some(permit),
                };
                let mut stdin = child.get()?.stdin.take().ok_or(HostError::Io)?;
                let stdout = child.get()?.stdout.take().ok_or(HostError::Io)?;
                let limit = self.limits.response_bytes.get().min(crate::MAX_BODY_BYTES);
                let write = async {
                    stdin.write_all(&request).await.map_err(|_| HostError::Io)?;
                    stdin.shutdown().await.map_err(|_| HostError::Io)?;
                    drop(stdin);
                    Ok::<_, HostError>(())
                };
                let read = async {
                    let mut output = Vec::new();
                    stdout
                        .take((limit as u64) + 1)
                        .read_to_end(&mut output)
                        .await
                        .map_err(|_| HostError::Io)?;
                    if output.len() > limit {
                        return Err(ProtocolError::Budget.into());
                    }
                    Ok::<_, HostError>(output)
                };
                let wait = async { child.get()?.wait().await.map_err(|_| HostError::Io) };
                let (_, output, status) = tokio::try_join!(write, read, wait)?;
                if !status.success() {
                    return Err(HostError::Exit);
                }
                Ok(output)
            })
            .await
            .map_err(|_| HostError::Timeout)??;
        Ok(plugin::decode_reply(
            &output,
            request_id,
            operation,
            self.limits.response_bytes.get(),
        )?)
    }
}
// Cancellation/timeout starts termination, but admission remains occupied until
// the immediate child exits. Reapers are bounded by the same instance semaphore.
struct ReapingChild {
    child: Option<tokio::process::Child>,
    permit: Option<OwnedSemaphorePermit>,
}
impl ReapingChild {
    fn get(&mut self) -> Result<&mut tokio::process::Child, HostError> {
        self.child.as_mut().ok_or(HostError::Io)
    }
}
impl Drop for ReapingChild {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        if child.try_wait().is_ok_and(|status| status.is_some()) {
            return;
        }
        let _ = child.start_kill();
        let permit = self.permit.take();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = child.wait().await;
                drop(permit);
            });
        }
        // Outside a running runtime, kill_on_drop remains the final safeguard.
    }
}
