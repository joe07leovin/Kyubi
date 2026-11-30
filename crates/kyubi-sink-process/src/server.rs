//! Package-side bounded dispatch; only a destination backend can confirm delivery.
use crate::Error;
use async_trait::async_trait;
use kyubi_adapter_contract::{
    adapter_sink::{DeliveryPolicy, MappingRow, Operation, Outcome, Reply, VERSION},
    connection_setup::SetupDraft,
};
use kyubi_core::{Envelope, LogId, SeqId};
use kyubi_credentials::{CredentialValues, SecretValue};
use kyubi_process::framing::PrivateInput;
use kyubi_process::json::within_depth;
use serde::Deserialize;
use std::{collections::BTreeMap, num::NonZeroUsize};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

/// Small destination-specific lifecycle. No command execution or WAL append exists.
#[async_trait]
pub trait Backend: Send {
    /// Versions of the sealed evidence this backend renders (for example context rows),
    /// reported with the peer versions; legacy backends render none.
    fn speaks(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        Vec::new()
    }
    /// Versions observed after successful connect, never guessed release numbers.
    fn peer_versions(&self) -> Vec<kyubi_adapter_contract::adapter_versions::PeerVersion> {
        Vec::new()
    }
    /// Validate adapter-owned fields; do not publish data or advance progress.
    async fn validate(&mut self, settings: SetupDraft) -> Result<(), Error>;
    /// Open one destination with transient credentials and approved context.
    async fn open(
        &mut self,
        log: LogId,
        settings: SetupDraft,
        mappings: Vec<MappingRow>,
        credentials: CredentialValues,
    ) -> Result<(), Error>;
    /// Wait for all destination confirmations before returning the last sequence.
    async fn deliver(&mut self, envelopes: Vec<Envelope>) -> Result<SeqId, Error>;
    /// What the records of the delivery that just ended were written without (counted from
    /// the CLR forms it sent, `kyubi_clr::lost::LossTally`), taken once after every delivery. The
    /// server hands it to the host only with a confirmation: a refused or failed batch counts
    /// none, and its retry is counted when it is confirmed.
    fn lost(&mut self) -> Option<kyubi_adapter_contract::adapter_sink::Lost> {
        None
    }
    /// The host's in-flight window for the next deliveries, sent only to a package that
    /// declares the window capability. Returns the window it uses: within its own native
    /// limit, which the host then learns.
    fn window(&mut self, in_flight: NonZeroUsize) -> NonZeroUsize {
        in_flight
    }
    /// Perform session maintenance without advancing evidence progress.
    async fn maintain(&mut self) -> Result<(), Error> {
        Ok(())
    }
    /// The opened target as it describes itself, for the host's mapping-contract check
    /// (asked only of a package that declares the describe capability).
    async fn describe(
        &mut self,
        _only: Vec<String>,
    ) -> Result<Vec<kyubi_adapter_contract::adapter_sink::DescribedField>, Error> {
        Err(Error::Detail(
            "this output cannot describe its target".into(),
        ))
    }
    /// The contract (`output@version`) the next delivery is made under.
    fn contract(&mut self, _contract: Option<String>) {}
    /// The signed contract's lines the next delivery is written from; empty when none is
    /// signed (the package's layout applies).
    fn lines(&mut self, _lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>) {}
    /// The record in force before the next delivery (the newest context set sealed before it),
    /// handed once after the package opens mid-log; a package that resolves records against
    /// what came before them starts from it.
    fn resume(&mut self, _in_force: Envelope) {}
    /// What landed at the target, newest first, at most `limit` (asked only of a package that
    /// declares the arrived capability).
    async fn arrived(
        &mut self,
        _limit: NonZeroUsize,
        _after: Option<String>,
    ) -> Result<
        (
            Vec<kyubi_adapter_contract::adapter_sink::ArrivedItem>,
            Option<String>,
        ),
        Error,
    > {
        Err(Error::Detail(
            "this output cannot read back what arrived at its target".into(),
        ))
    }
    /// What a delivery under `lines` would send for `envelopes`, rendered by the delivering
    /// code without sending or changing anything; at most `limit` items and how many more
    /// (asked only of a package that declares the preview capability).
    async fn preview(
        &mut self,
        _envelopes: Vec<Envelope>,
        _lines: Vec<kyubi_adapter_contract::adapter_sink::MappedLine>,
        _limit: NonZeroUsize,
    ) -> Result<(Vec<kyubi_adapter_contract::adapter_sink::PreviewItem>, u64), Error> {
        Err(Error::Detail(
            "this output cannot show what it will send without sending it".into(),
        ))
    }
    /// Release resources on explicit close, protocol failure or parent EOF.
    async fn close(&mut self) -> Result<(), Error>;
}
struct Transient(SecretValue);
impl<'de> Deserialize<'de> for Transient {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = String::deserialize(d)?;
        SecretValue::new(value, NonZeroUsize::MAX)
            .map(Self)
            .map_err(|_| serde::de::Error::custom("invalid credential"))
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PrivateRequest {
    version: u32,
    request_id: u64,
    operation: PrivateOperation,
}
#[derive(Deserialize)]
struct PrivateOperation {
    #[serde(default)]
    credentials: Option<BTreeMap<String, Transient>>,
    #[serde(flatten)]
    operation: Operation,
}
/// Serve until a confirmed close. Every exit releases package-owned resources.
pub async fn serve<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    input: R,
    mut output: W,
    backend: &mut dyn Backend,
    policy: DeliveryPolicy,
) -> Result<(), Error> {
    let mut input = PrivateInput::new(input, policy.request_bytes);
    let mut expected = 1_u64;
    let mut opened = false;
    let mut released = false;
    let mut secrets = CredentialValues::new();
    let result = async {
        loop {
            let bytes = input.frame().await?;
            if !within_depth(bytes, policy.json_depth.get()) {
                return Err(Error::Protocol);
            }
            let request: PrivateRequest =
                serde_json::from_slice(bytes).map_err(|_| Error::Protocol)?;
            input.clear_frame();
            if request.version != VERSION || request.request_id != expected {
                return Err(Error::Protocol);
            }
            expected = expected.checked_add(1).ok_or(Error::Protocol)?;
            let private = request.operation;
            if private.credentials.is_some() && !matches!(private.operation, Operation::Open { .. })
            {
                return Err(Error::Protocol);
            }
            let closed = matches!(private.operation, Operation::Close {});
            let outcome = match private.operation {
                Operation::PeerVersions {} if opened => Ok(Outcome::PeerVersions {
                    versions: {
                        let mut versions = backend.peer_versions();
                        versions.extend(backend.speaks());
                        versions
                    },
                }),
                Operation::Validate { settings } if !opened => {
                    backend.validate(settings).await.map(|()| Outcome::Valid {})
                }
                Operation::Open {
                    log,
                    settings,
                    mappings,
                } if !opened => {
                    let credentials: CredentialValues = private
                        .credentials
                        .ok_or(Error::Protocol)?
                        .into_iter()
                        .map(|(key, value)| (key, value.0))
                        .collect();
                    secrets = credentials.clone();
                    let log = log.parse::<LogId>().map_err(|_| Error::Protocol)?;
                    backend
                        .open(log, settings, mappings, credentials)
                        .await
                        .map(|()| {
                            opened = true;
                            Outcome::Opened {}
                        })
                }
                Operation::Describe { only, lines } if opened => {
                    if !lines.is_empty() {
                        backend.lines(lines);
                    }
                    backend
                        .describe(only)
                        .await
                        .map(|fields| Outcome::Described { fields })
                }
                Operation::Arrived { limit, after } if opened => backend
                    .arrived(limit, after)
                    .await
                    .map(|(items, next)| Outcome::Arrived { items, next }),
                Operation::Preview {
                    envelopes,
                    old_layouts,
                    opened: inner,
                    lines,
                    limit,
                } if opened => {
                    let decoded = kyubi_adapter_contract::adapter_sink::decode_delivery(
                        &envelopes,
                        &old_layouts,
                    )
                    .and_then(|batch| {
                        kyubi_adapter_contract::adapter_sink::with_opened(batch, &inner)
                    })
                    .map_err(|_| Error::Protocol)?;
                    backend
                        .preview(decoded, lines, limit)
                        .await
                        .map(|(items, more)| Outcome::Previewed {
                            items: masked(items, limit, &secrets),
                            more,
                        })
                }
                Operation::Deliver {
                    envelopes,
                    window,
                    old_layouts,
                    opened: inner,
                    contract,
                    lines,
                    in_force,
                } if opened => {
                    backend.contract(contract);
                    backend.lines(lines);
                    if let Some(bytes) = in_force {
                        let envelope =
                            kyubi_adapter_contract::adapter_sink::decode_in_force(&bytes)
                                .map_err(|_| Error::Protocol)?;
                        backend.resume(envelope);
                    }
                    // The host adjusts the batch; the request bytes bound it.
                    let decoded = kyubi_adapter_contract::adapter_sink::decode_delivery(
                        &envelopes,
                        &old_layouts,
                    )
                    .and_then(|batch| {
                        kyubi_adapter_contract::adapter_sink::with_opened(batch, &inner)
                    })
                    .map_err(|_| Error::Protocol)?;
                    let window = window.map(|window| backend.window(window));
                    let first = decoded.first().ok_or(Error::Protocol)?.id();
                    let through = decoded.last().ok_or(Error::Protocol)?.id();
                    let delivered = backend.deliver(decoded).await;
                    // Taken after every delivery, so what a failed one counted never reaches
                    // the next confirmation.
                    let lost = backend.lost();
                    match delivered {
                        Ok(ack) if ack == through => Ok(Outcome::Delivered {
                            through: ack.get(),
                            window,
                            lost,
                        }),
                        // A record the far side never accepts is an answer, not a failure:
                        // the session stays open and the host decides what happens next.
                        Err(Error::Refused { at, reason }) if first <= at && at <= through => {
                            Ok(Outcome::Refused {
                                at: at.get(),
                                reason: Error::destination(reason, &secrets).to_string(),
                            })
                        }
                        Ok(_) | Err(Error::Refused { .. }) => Err(Error::Protocol),
                        Err(error) => Err(error),
                    }
                }
                Operation::Maintain {} if opened => {
                    backend.maintain().await.map(|()| Outcome::Maintained {})
                }
                Operation::Close {} => {
                    released = true;
                    backend.close().await.map(|()| Outcome::Closed {})
                }
                _ => return Err(Error::Protocol),
            };
            let failed = outcome.is_err();
            let mut reply = Reply {
                version: VERSION,
                request_id: request.request_id,
                outcome: outcome.unwrap_or_else(|error| Outcome::Rejected {
                    reason: Error::destination(error, &secrets).to_string(),
                }),
            };
            let bytes = loop {
                match kyubi_process::encode_private(&reply, policy.response_bytes.get()) {
                    Ok(bytes) => break bytes,
                    Err(_) => match &mut reply.outcome {
                        Outcome::Rejected { reason } | Outcome::Refused { reason, .. }
                            if !reason.is_empty() =>
                        {
                            let mut end = reason.len() / 2;
                            while !reason.is_char_boundary(end) {
                                end -= 1;
                            }
                            reason.truncate(end);
                        }
                        // The first loss's words are cut to fit the answer budget; its count
                        // and position always fit.
                        Outcome::Delivered {
                            lost: Some(lost), ..
                        } if !lost.reason.is_empty() || !lost.field.is_empty() => {
                            let text = if lost.reason.len() >= lost.field.len() {
                                &mut lost.reason
                            } else {
                                &mut lost.field
                            };
                            let mut end = text.len() / 2;
                            while !text.is_char_boundary(end) {
                                end -= 1;
                            }
                            text.truncate(end);
                        }
                        // A preview larger than the package's answer budget keeps what fits
                        // and counts the rest; it never fails for being long.
                        Outcome::Previewed { items, more } if !items.is_empty() => {
                            items.pop();
                            *more = more.saturating_add(1);
                        }
                        _ => return Err(Error::Protocol),
                    },
                }
            };
            output
                .write_all(&bytes)
                .await
                .map_err(|error| Error::io(std::path::Path::new("stdout"), error))?;
            output
                .flush()
                .await
                .map_err(|error| Error::io(std::path::Path::new("stdout"), error))?;
            if failed {
                return Err(Error::Destination);
            }
            if closed {
                return Ok(());
            }
        }
    }
    .await;
    if released {
        result
    } else {
        let release = backend.close().await;
        result.and(release)
    }
}

/// A preview never shows a credential: every resolved secret in its text becomes dots, and it
/// holds at most `limit` items whatever the package answered.
fn masked(
    items: Vec<kyubi_adapter_contract::adapter_sink::PreviewItem>,
    limit: NonZeroUsize,
    secrets: &CredentialValues,
) -> Vec<kyubi_adapter_contract::adapter_sink::PreviewItem> {
    let mut values: Vec<&str> = secrets
        .values()
        .map(SecretValue::expose)
        .filter(|v| !v.is_empty())
        .collect();
    values.sort_by_key(|value| std::cmp::Reverse(value.len()));
    let mask = |text: &str| {
        values
            .iter()
            .fold(text.to_owned(), |t, secret| t.replace(secret, MASK))
    };
    items
        .into_iter()
        .take(limit.get())
        .map(|item| kyubi_adapter_contract::adapter_sink::PreviewItem {
            place: mask(&item.place),
            pieces: item
                .pieces
                .into_iter()
                .map(|p| kyubi_adapter_contract::adapter_sink::PreviewPiece {
                    text: mask(&p.text),
                    value: p.value.map(|v| mask(&v)),
                    field: p.field,
                })
                .collect(),
        })
        .collect()
}

/// What a masked secret looks like in a preview.
pub const MASK: &str = "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}";

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod preview_tests {
    use super::*;
    use kyubi_adapter_contract::adapter_sink::{PreviewItem, PreviewPiece};

    #[test]
    fn a_preview_masks_every_secret_and_keeps_its_limit() {
        let mut secrets = CredentialValues::new();
        secrets.insert(
            "token".into(),
            SecretValue::new("s3cret".into(), NonZeroUsize::MAX).unwrap(),
        );
        let item = |n: &str| PreviewItem {
            place: format!("https://x/s3cret/{n}"),
            pieces: vec![PreviewPiece {
                text: "\"auth\": \"s3cret\"".into(),
                field: Some("auth".into()),
                value: Some("s3cret".into()),
            }],
        };
        let out = masked(
            vec![item("a"), item("b"), item("c")],
            NonZeroUsize::new(2).unwrap(),
            &secrets,
        );
        assert_eq!(out.len(), 2);
        let text = serde_json::to_string(&out).unwrap();
        assert!(!text.contains("s3cret"), "{text}");
        assert!(out[0].place.contains(MASK));
    }
}
