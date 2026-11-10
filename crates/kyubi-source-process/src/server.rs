//! Bounded source-package endpoint. Native packages reuse the host's framing;
//! implementations in other languages implement the same published messages.
use async_trait::async_trait;
use kyubi_core::adapter_source::{
    SOURCE_VERSION, SourceFailure, SourceOperation, SourceReply, SourceRequest, SourceResult,
    WireEvent,
};
use std::num::NonZeroUsize;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

/// Explicit package-process budgets supplied by its reviewed invocation.
#[derive(Clone, Copy)]
pub struct Limits {
    /// Maximum request frame bytes, including LF.
    pub request_bytes: NonZeroUsize,
    /// Maximum response frame bytes, including LF.
    pub reply_bytes: NonZeroUsize,
    /// Maximum document nesting before typed deserialization.
    pub json_depth: NonZeroUsize,
}

/// Exact response context, supplied by the transport rather than guessed by an adapter.
#[derive(Clone, Copy)]
pub struct RequestContext {
    /// Correlation of this response envelope.
    pub request_id: u64,
    /// Complete response-frame capacity, including its LF delimiter.
    pub reply_bytes: NonZeroUsize,
}

/// Linear-time admission for ordered streaming batches. It reserves the actual
/// response envelope and counts each encoded event once before final serialization.
pub struct EventsBudget {
    budget: ReplyBudget,
}

/// Admission for one or two parallel response arrays. Callers supply the empty
/// response with its longest possible scalar fields/cursor already reserved.
pub struct ReplyBudget {
    remaining: usize,
    nonempty: bool,
}
impl ReplyBudget {
    /// Reserve the complete envelope, including correlation, scalar fields and LF.
    pub fn new(context: RequestContext, result: SourceResult) -> Result<Self, SourceFailure> {
        let empty = SourceReply {
            version: SOURCE_VERSION,
            request_id: context.request_id,
            result,
        };
        let bytes = kyubi_process::encode_private(&empty, context.reply_bytes.get())
            .map_err(|_| SourceFailure::Budget)?;
        Ok(Self {
            remaining: context.reply_bytes.get() - bytes.len(),
            nonempty: false,
        })
    }
    /// Reserve one event. False leaves both this budget and the caller's event
    /// untouched; keep that event pending for the next page rather than discarding it.
    pub fn admit<T: serde::Serialize>(&mut self, event: &T) -> bool {
        let comma = usize::from(self.nonempty);
        let Some(capacity) = self.remaining.checked_sub(comma) else {
            return false;
        };
        let Ok(encoded) = kyubi_process::encode_bounded(event, capacity) else {
            return false;
        };
        self.remaining -= encoded.len() + comma;
        self.nonempty = true;
        true
    }

    /// Admit a row into two parallel arrays (for example identity and metadata).
    /// Both arrays and both separators are charged atomically; false changes nothing.
    pub fn admit_pair<A: serde::Serialize, B: serde::Serialize>(
        &mut self,
        first: &A,
        second: &B,
    ) -> bool {
        let commas = usize::from(self.nonempty) * 2; // Two JSON-array separators.
        let Some(capacity) = self.remaining.checked_sub(commas) else {
            return false;
        };
        let Ok(first) = kyubi_process::encode_bounded(first, capacity) else {
            return false;
        };
        let Ok(second) = kyubi_process::encode_bounded(second, capacity - first.len()) else {
            return false;
        };
        self.remaining -= commas + first.len() + second.len();
        self.nonempty = true;
        true
    }
}
impl EventsBudget {
    /// Reserve the longest link label, completion spelling and optional issue.
    pub fn new(context: RequestContext) -> Result<Self, SourceFailure> {
        let issue = SourceFailure::ALL
            .iter()
            .copied()
            .max_by_key(|issue| serde_json::to_vec(issue).map_or(0, |bytes| bytes.len()));
        Ok(Self {
            budget: ReplyBudget::new(
                context,
                SourceResult::Events {
                    events: Vec::new(),
                    link: kyubi_core::operations::LinkState::Connecting,
                    finished: false,
                    issue,
                },
            )?,
        })
    }
    /// Reserve one ordered event; false leaves the event pending with the caller.
    pub fn admit(&mut self, event: &WireEvent) -> bool {
        self.budget.admit(event)
    }
}

/// Read-only package dispatch. It has no WAL or collector-control capability.
#[async_trait]
pub trait Backend: Send {
    /// Execute exactly one correlated operation; all vendor rules remain here.
    async fn handle(&mut self, operation: SourceOperation, context: RequestContext)
    -> SourceResult;
    /// Release resources after close, failure or lost parent input. EOF is not
    /// a successful collection drain and must never produce a success receipt.
    async fn shutdown(&mut self) -> Result<(), SourceFailure>;
}

/// Fixed diagnostics; input, adapter errors and credential references are not printed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Broken input/output or unexpected parent EOF.
    #[error("package protocol connection closed")]
    Io,
    /// Invalid schema, correlation, version or document budget.
    #[error("package protocol request rejected")]
    Protocol,
    /// Package could not release its owned resources.
    #[error("package resource shutdown failed")]
    Shutdown,
}

/// Serve source-v3 frames until explicit successful close. Source-v4 private-open
/// decoding remains a separate credential-aware implementation, never a fallback.
pub async fn serve<R, W>(
    input: R,
    mut output: W,
    backend: &mut dyn Backend,
    limits: Limits,
) -> Result<(), Error>
where
    R: AsyncRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send,
{
    let mut input = BufReader::with_capacity(limits.request_bytes.get(), input);
    let mut expected = 1_u64; // Immutable first RPC correlation, not a deployment setting.
    let mut described = false;
    let mut released = false;
    let result = async {
        loop {
            if input.fill_buf().await.map_err(|_| Error::Io)?.is_empty() {
                return Err(Error::Io);
            }
            let bytes = zeroize::Zeroizing::new(
                crate::read_frame(&mut input, limits.request_bytes.get())
                    .await
                    .map_err(|_| Error::Protocol)?,
            );
            if !within_depth(&bytes, limits.json_depth.get()) {
                return Err(Error::Protocol);
            }
            let request: SourceRequest =
                serde_json::from_slice(&bytes).map_err(|_| Error::Protocol)?;
            if request.version != SOURCE_VERSION || request.request_id != expected {
                return Err(Error::Protocol);
            }
            expected = expected.checked_add(1).ok_or(Error::Protocol)?;
            if matches!(request.operation, SourceOperation::Describe {}) {
                if described {
                    return Err(Error::Protocol);
                }
                described = true;
            } else if !described {
                return Err(Error::Protocol);
            }
            let result = backend
                .handle(
                    request.operation,
                    RequestContext {
                        request_id: request.request_id,
                        reply_bytes: limits.reply_bytes,
                    },
                )
                .await;
            let closed = matches!(result, SourceResult::Closed {});
            let failed = matches!(result, SourceResult::Failed { .. });
            // A successful close receipt is evidence of released resources. Do
            // not emit it before shutdown, or hide a shutdown failure behind it.
            if closed {
                released = true;
                backend.shutdown().await.map_err(|_| Error::Shutdown)?;
            }
            let reply = SourceReply {
                version: SOURCE_VERSION,
                request_id: request.request_id,
                result,
            };
            let encoded = kyubi_process::encode_private(&reply, limits.reply_bytes.get())
                .map_err(|_| Error::Protocol)?;
            output.write_all(&encoded).await.map_err(|_| Error::Io)?;
            output.flush().await.map_err(|_| Error::Io)?;
            if closed {
                return Ok(());
            }
            if failed {
                return Err(Error::Protocol);
            }
        }
    }
    .await;
    if released {
        result
    } else {
        result.and(backend.shutdown().await.map_err(|_| Error::Shutdown))
    }
}

// Pre-admission scan only; serde still validates UTF-8, grammar, field uniqueness
// and the typed shape. Structural JSON bytes are immutable format constants.
fn within_depth(bytes: &[u8], maximum: usize) -> bool {
    let (mut depth, mut string, mut escaped) = (0_usize, false, false);
    for &byte in bytes {
        if string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                string = false;
            }
        } else {
            match byte {
                b'"' => string = true,
                b'{' | b'[' => {
                    depth += 1;
                    if depth > maximum {
                        return false;
                    }
                }
                b'}' | b']' => {
                    let Some(previous) = depth.checked_sub(1) else {
                        return false;
                    };
                    depth = previous;
                }
                _ => {}
            }
        }
    }
    depth == 0 && !string
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroUsize;
    use tokio::io::AsyncReadExt;

    #[test]
    fn paired_discovery_arrays_include_metadata_and_fit_the_exact_frame_ceiling() {
        use kyubi_core::{
            adapter_capabilities::DiscoveredChannel,
            adapter_source::{WireChannel, WireProtocol},
        };
        let named = DiscoveredChannel {
            hints: Default::default(),
            channel: WireChannel {
                settings: Default::default(),
                protocol: WireProtocol {
                    namespace: "fixture".into(),
                },
                address: "address".into(),
                encoding: "u64be".into(),
            },
            name: "original".into(),
            display_name: "Human name".into(),
            path: vec!["Folder".into()],
            properties: [("Source type".into(), "Scalar".into())].into(),
        };
        let reply = |channels, names| SourceReply {
            version: SOURCE_VERSION,
            request_id: u64::MAX,
            result: SourceResult::Browsed {
                issues: Vec::new(),
                channels,
                names,
                next: Some("next".into()),
                complete: false,
            },
        };
        let full = reply(vec![named.channel.clone()], vec![named.clone()]);
        let capacity =
            NonZeroUsize::new(serde_json::to_vec(&full).expect("fixture JSON").len() + 1)
                .expect("frame includes LF");
        let mut budget = ReplyBudget::new(
            RequestContext {
                request_id: u64::MAX,
                reply_bytes: capacity,
            },
            reply(Vec::new(), Vec::new()).result,
        )
        .expect("fixture header fits");
        assert!(budget.admit_pair(&named.channel, &named));
        assert!(!budget.admit_pair(&named.channel, &named));
        assert_eq!(
            kyubi_process::encode_private(&full, capacity.get())
                .expect("complete frame fits")
                .len(),
            capacity.get()
        );
    }

    struct Fixture {
        shutdowns: usize,
        fail_shutdown: bool,
    }
    #[async_trait]
    impl Backend for Fixture {
        async fn handle(&mut self, operation: SourceOperation, _: RequestContext) -> SourceResult {
            match operation {
                SourceOperation::Describe {} => SourceResult::Described {
                    id: "fixture".into(),
                    version: "1".into(),
                    capabilities: vec![kyubi_core::adapter::ReadCapability::Read],
                    protocols: Vec::new(),
                    credentials: Vec::new(),
                },
                SourceOperation::Close {} => SourceResult::Closed {},
                _ => SourceResult::Failed {
                    reason: SourceFailure::Unsupported,
                },
            }
        }
        async fn shutdown(&mut self) -> Result<(), SourceFailure> {
            self.shutdowns += 1;
            if self.fail_shutdown {
                Err(SourceFailure::Disconnected)
            } else {
                Ok(())
            }
        }
    }

    async fn exchange(input: &[u8], fixture: &mut Fixture) -> (Result<(), Error>, Vec<u8>) {
        let (writer, mut reader) = tokio::io::duplex(4096);
        let limits = Limits {
            request_bytes: NonZeroUsize::new(4096).expect("fixture budget"),
            reply_bytes: NonZeroUsize::new(4096).expect("fixture budget"),
            json_depth: NonZeroUsize::new(16).expect("fixture depth"),
        };
        let (result, bytes) = tokio::join!(serve(input, writer, fixture, limits), async {
            let mut bytes = Vec::new();
            reader
                .read_to_end(&mut bytes)
                .await
                .expect("fixture output");
            bytes
        });
        (result, bytes)
    }

    #[tokio::test]
    async fn successful_close_requires_resource_shutdown_and_never_runs_it_twice() {
        let input = b"{\"version\":3,\"request_id\":1,\"operation\":{\"kind\":\"describe\"}}\n{\"version\":3,\"request_id\":2,\"operation\":{\"kind\":\"close\"}}\n";
        for fail_shutdown in [false, true] {
            let mut fixture = Fixture {
                shutdowns: 0,
                fail_shutdown,
            };
            let (result, bytes) = exchange(input, &mut fixture).await;
            assert_eq!(fixture.shutdowns, 1);
            assert_eq!(result.is_ok(), !fail_shutdown);
            assert_eq!(
                String::from_utf8_lossy(&bytes).contains("\"closed\""),
                !fail_shutdown
            );
        }
    }

    #[tokio::test]
    async fn invalid_correlation_and_parent_eof_release_owned_resources_without_close_receipt() {
        for input in [
            &b"{\"version\":3,\"request_id\":2,\"operation\":{\"kind\":\"describe\"}}\n"[..],
            &b"{\"version\":3,\"request_id\":1,\"operation\":{\"kind\":\"describe\"}}\n"[..],
        ] {
            let mut fixture = Fixture {
                shutdowns: 0,
                fail_shutdown: false,
            };
            let (result, bytes) = exchange(input, &mut fixture).await;
            assert!(result.is_err());
            assert_eq!(fixture.shutdowns, 1);
            assert!(!String::from_utf8_lossy(&bytes).contains("\"closed\""));
        }
    }
    #[test]
    fn depth_admission_ignores_escaped_delimiters_but_bounds_containers() {
        assert!(within_depth(br#"{"text":"{\\\"[", "values":[]}"#, 2));
        assert!(!within_depth(b"[[[]]]", 2));
        assert!(!within_depth(b"}", 2));
        assert!(!within_depth(b"{", 2));
    }
}
