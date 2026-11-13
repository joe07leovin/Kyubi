//! One-shot read-only plugin process supervision. This is not an OS sandbox.
use crate::plugin::read::{
    DecodedPage, PageBinding, PageLimits, PlanLimits, ReadPlan, ResultError,
};
use crate::plugin::{self, Manifest, Operation, ProtocolError};
pub use kyubi_process::ProcessSpec;
use kyubi_process::{Admission, ManagedChild};
use serde_json::Value;
use std::{
    num::{NonZeroU64, NonZeroUsize},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Per-instance runtime budgets from deployment settings.
#[derive(Clone, Copy, serde::Deserialize)]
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
    capacity: Admission,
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
            || tokio::time::Instant::now()
                .checked_add(Duration::from_millis(limits.timeout_ms.get()))
                .is_none()
        {
            return Err(HostError::Configuration);
        }
        Ok(Self {
            spec,
            limits,
            capacity: Admission::new(limits.max_in_flight).map_err(|_| HostError::Configuration)?,
        })
    }
    /// Free invocation slots. A terminating child retains its slot until reaped.
    pub fn available_capacity(&self) -> usize {
        self.capacity.available()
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
        let permit = self.capacity.acquire().map_err(|_| HostError::Busy)?;
        let request = plugin::encode_request(
            request_id,
            operation,
            params,
            self.limits.request_bytes.get(),
        )?;
        let output =
            tokio::time::timeout(Duration::from_millis(self.limits.timeout_ms.get()), async {
                let mut child =
                    ManagedChild::spawn(&self.spec, permit).map_err(|_| HostError::Launch)?;
                let mut stdin = child
                    .get()
                    .map_err(|_| HostError::Io)?
                    .stdin
                    .take()
                    .ok_or(HostError::Io)?;
                let stdout = child
                    .get()
                    .map_err(|_| HostError::Io)?
                    .stdout
                    .take()
                    .ok_or(HostError::Io)?;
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
                let wait = async {
                    child
                        .get()
                        .map_err(|_| HostError::Io)?
                        .wait()
                        .await
                        .map_err(|_| HostError::Io)
                };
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
