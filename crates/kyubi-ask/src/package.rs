//! A provider that is a reviewed local program: the request on its standard input as JSON, one
//! reply on its standard output (`draft`, `refused`, `cut_off` or `unavailable`). It does not
//! stream; the whole answer is reported once it is there.

use crate::{Drafted, Drafter, Failure, Partial, Request, Usage};
use serde::Deserialize;
use std::time::Instant;

/// A reviewed program as a provider.
pub struct PackageDrafter {
    /// The provider's name in the site's Ask settings.
    pub name: String,
    /// How to start it.
    pub spec: kyubi_process::ProcessSpec,
    /// How many may run at once.
    pub admission: kyubi_process::Admission,
    /// The largest request.
    pub request_bytes: usize,
    /// The largest reply.
    pub response_bytes: usize,
}

#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum PackageReply {
    Draft { answer: String },
    Refused,
    CutOff,
    Unavailable,
}

#[async_trait::async_trait]
impl Drafter for PackageDrafter {
    fn name(&self) -> &str {
        &self.name
    }

    async fn draft(&self, request: &Request<'_>, partial: Partial<'_>) -> Result<Drafted, Failure> {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let started = Instant::now();
        let request = kyubi_process::encode_bounded(request, self.request_bytes)
            .map_err(|_| Failure::Invalid)?;
        tracing::info!(bytes = request.len(), provider = %self.name, "Sending an Ask request");
        let permit = self.admission.acquire().map_err(|_| Failure::Unavailable)?;
        let mut managed = kyubi_process::ManagedChild::start(&self.spec, permit)
            .await
            .map_err(|_| Failure::Unavailable)?;
        let child = managed.get().map_err(|_| Failure::Unavailable)?;
        let mut stdin = child.stdin.take().ok_or(Failure::Unavailable)?;
        let stdout = child.stdout.take().ok_or(Failure::Unavailable)?;
        let output = async {
            let mut bytes = Vec::new();
            stdout
                .take((self.response_bytes as u64).saturating_add(1))
                .read_to_end(&mut bytes)
                .await
                .map_err(|_| Failure::Unavailable)?;
            if bytes.len() > self.response_bytes {
                return Err(Failure::CutOff);
            }
            Ok(bytes)
        };
        let input = async move {
            stdin
                .write_all(&request)
                .await
                .map_err(|_| Failure::Unavailable)?;
            stdin.shutdown().await.map_err(|_| Failure::Unavailable)
        };
        let (_, bytes) = tokio::try_join!(input, output)?;
        if !child
            .wait()
            .await
            .map_err(|_| Failure::Unavailable)?
            .success()
        {
            return Err(Failure::Unavailable);
        }
        let total_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        match serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)? {
            PackageReply::Draft { answer } => {
                partial(&answer);
                Ok(Drafted {
                    text: answer,
                    usage: Usage {
                        first_text_ms: Some(total_ms),
                        total_ms,
                        ..Usage::default()
                    },
                })
            }
            PackageReply::Refused => Err(Failure::Refused),
            PackageReply::CutOff => Err(Failure::CutOff),
            PackageReply::Unavailable => Err(Failure::Unavailable),
        }
    }
}
