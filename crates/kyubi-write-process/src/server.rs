//! Package-side bounded dispatch. Only a backend touches the device; this
//! loop enforces the declared range, deadline and one attempt per id.
use crate::{Error, frame};
use kyubi_core::BoxFuture;
use kyubi_core::adapter_write::{
    Declaration, NotSent, Operation, Outcome, Reply, Request, Target, VERSION,
};
use kyubi_core::connection_setup::SetupDraft;
use std::collections::HashSet;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

/// Small device-specific lifecycle. No approval, audit, retry or readback.
pub trait Backend: Send {
    /// The package's fixed write declaration.
    fn declaration(&self) -> Declaration;
    /// Resolve a reviewed settings document into canonical operating data.
    fn resolve(&mut self, _document: &str, _saved: Option<&SetupDraft>) -> Result<String, String> {
        Err("this package declares no workspace settings".into())
    }
    /// Validate and capture one target. Must not perform device I/O.
    fn open<'a>(
        &'a mut self,
        target: &'a Target,
        operating: Option<&'a str>,
    ) -> BoxFuture<'a, Result<(), String>>;
    /// One native attempt. A possibly dispatched failure is `Uncertain`.
    fn write<'a>(&'a mut self, value: i64, timeout: Duration) -> BoxFuture<'a, Outcome>;
    /// Release resources.
    fn close<'a>(&'a mut self) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

/// Serve on this process's standard input and output.
pub async fn serve_stdio(backend: &mut dyn Backend) -> Result<(), Error> {
    serve(tokio::io::stdin(), tokio::io::stdout(), backend).await
}

/// Serve until Close or end of input. Every exit releases backend resources.
pub async fn serve<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    input: R,
    mut output: W,
    backend: &mut dyn Backend,
) -> Result<(), Error> {
    let declaration = backend.declaration();
    declaration.validate().map_err(|_| Error::Protocol)?;
    let limit = declaration.frame_bytes.get();
    let mut input = BufReader::new(input);
    let mut expected = 1_u64;
    let mut opened = false;
    let mut attempted = HashSet::new();
    let result = async {
        loop {
            let Some(request) = frame::read::<_, Request>(&mut input, limit).await? else {
                return Ok(());
            };
            if request.version != VERSION || request.request_id != expected {
                return Err(Error::Protocol);
            }
            expected = expected.checked_add(1).ok_or(Error::Protocol)?;
            let closing = matches!(request.operation, Operation::Close {});
            let outcome = match request.operation {
                Operation::Declare {} => Outcome::Declared {
                    declaration: declaration.clone(),
                },
                Operation::Resolve { document, saved } => {
                    match backend.resolve(&document, saved.as_ref()) {
                        Ok(operating) => Outcome::Resolved { operating },
                        Err(reason) => Outcome::Refused { reason },
                    }
                }
                Operation::Open { target, operating } if !opened => {
                    if !declaration.encodings.contains(&target.encoding) {
                        Outcome::Refused {
                            reason: "target encoding is not declared by this package".into(),
                        }
                    } else {
                        match backend.open(&target, operating.as_deref()).await {
                            Ok(()) => {
                                opened = true;
                                Outcome::Opened {}
                            }
                            Err(reason) => Outcome::Refused { reason },
                        }
                    }
                }
                Operation::Write {
                    id,
                    value,
                    timeout_ms,
                } if opened => {
                    if !attempted.insert(id) {
                        Outcome::Refused {
                            reason: "one attempt per command id".into(),
                        }
                    } else if !declaration.accepts(value) {
                        Outcome::NotSent {
                            reason: NotSent::InvalidValue,
                        }
                    } else if !(declaration.deadline_min_ms..=declaration.deadline_max_ms)
                        .contains(&timeout_ms)
                    {
                        Outcome::NotSent {
                            reason: NotSent::DeadlineExpired,
                        }
                    } else {
                        let budget = Duration::from_millis(u64::from(timeout_ms));
                        tokio::time::timeout(budget, backend.write(value, budget))
                            .await
                            .unwrap_or(Outcome::Uncertain {})
                    }
                }
                Operation::Close {} => Outcome::Closed {},
                _ => Outcome::Refused {
                    reason: "operation not valid in this session state".into(),
                },
            };
            let reply = Reply {
                version: VERSION,
                request_id: request.request_id,
                outcome,
            };
            output
                .write_all(&frame::encode(&reply, limit)?)
                .await
                .map_err(|_| Error::Io)?;
            output.flush().await.map_err(|_| Error::Io)?;
            if closing {
                return Ok(());
            }
        }
    }
    .await;
    backend.close().await;
    result
}
