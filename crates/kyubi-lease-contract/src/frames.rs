//! The lease frame contract between a box's write gateway (the host) and a witness package
//! (audit N02): one JSON object per line, each bounded, over the package's stdin and stdout.
//!
//! ```text
//! host    -> package: {"frame":"open","holder":..,"settings":{..},"secret":..}
//! package -> host:    {"frame":"ready","place":"witness.example:8883"} | {"frame":"refused","reason":..}
//! host    -> package: {"frame":"read","id":1} | {"frame":"acquire","id":2,"ttl_ms":..,"floor":..}
//!                   | {"frame":"renew","id":3,"generation":..,"ttl_ms":..}
//! package -> host:    {"frame":"answer","id":..,"answer":"granted"|"held"|"none","holder":..,"generation":..}
//!                   | {"frame":"failed","id":..,"kind":"unreachable"|"refused"|"contract","words":..}
//! ```
//!
//! One request at a time; each answer names its request's id. The secret travels in the open
//! frame only, and frames are read into a buffer that is cleared as they are taken.

use std::num::NonZeroUsize;

use kyubi_process::framing::{FrameError, PrivateInput};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

use crate::{Answer, Lease, Witness, WitnessError};

/// A frame the host writes, tagged by its `frame` field; unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "frame", rename_all = "snake_case", deny_unknown_fields)]
pub enum HostFrame {
    /// The first frame: who this box is, the package's own settings, its secret.
    Open {
        /// This box's name at the witness.
        holder: String,
        /// The package's settings, opaque to the host.
        settings: serde_json::Value,
        /// The secret the package logs in with (never logged).
        secret: String,
    },
    /// The lease as it stands.
    Read {
        /// Chosen by the host; [`answer_of`] refuses an answer to any other.
        id: u64,
    },
    /// Take the lease, or keep a tenure already held: [`Witness::acquire`].
    Acquire {
        /// Chosen by the host; [`answer_of`] refuses an answer to any other.
        id: u64,
        /// For how long, ms.
        ttl_ms: u64,
        /// The highest generation the asker's write log sealed: a new tenure is above it.
        floor: u64,
    },
    /// Extend a held tenure: [`Witness::renew`].
    Renew {
        /// Chosen by the host; [`answer_of`] refuses an answer to any other.
        id: u64,
        /// The generation of the tenure to extend.
        generation: u64,
        /// For how long, ms.
        ttl_ms: u64,
    },
}

/// A witness's word on the wire: `granted`, `held` or `none`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Said {
    /// The asker holds it.
    Granted,
    /// Another holds it.
    Held,
    /// Never held (an answer to read only).
    None,
}

/// Why a witness package could not answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    /// The witness could not be reached.
    Unreachable,
    /// The witness refused the request itself; becomes [`WitnessError::Refused`].
    Refused,
    /// The witness answered outside its contract.
    Contract,
}

/// A frame the package writes, tagged by its `frame` field; unknown fields are refused.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "frame", rename_all = "snake_case", deny_unknown_fields)]
pub enum PackageFrame {
    /// Open: ready, at this place (for the host's placement check).
    Ready {
        /// Where the witness is, `host:port`.
        place: String,
    },
    /// Open refused, with why.
    Refused {
        /// The open callback's reason; the package stops serving after sending it.
        reason: String,
    },
    /// The witness's answer to request `id`, read by [`answer_of`].
    Answer {
        /// The request this answers; [`answer_of`] refuses any other.
        id: u64,
        /// `none` comes with an empty `holder` and generation 0.
        answer: Said,
        /// The holder (empty: none).
        holder: String,
        /// The lease's generation, its fencing number.
        generation: u64,
    },
    /// No answer, with why.
    Failed {
        /// The request this answers; [`answer_of`] refuses any other.
        id: u64,
        /// Mapped one to one onto a [`WitnessError`] by [`answer_of`].
        kind: Failure,
        /// Carried as that [`WitnessError`]'s text.
        words: String,
    },
}

/// Why a pipe failed (either side).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PipeError {
    /// A frame that is not one of the contract's, or too large.
    #[error("a frame outside the lease contract")]
    Contract,
    /// The pipe closed or failed.
    #[error("the pipe closed or failed")]
    Pipe,
}

/// Write one frame, bounded by `limit`, and flush it.
///
/// # Errors
/// It is larger than `limit`, or the pipe failed.
pub async fn send<W: AsyncWrite + Unpin, T: serde::Serialize>(
    output: &mut W,
    frame: &T,
    limit: NonZeroUsize,
) -> Result<(), PipeError> {
    let bytes =
        kyubi_process::encode_private(frame, limit.get()).map_err(|_| PipeError::Contract)?;
    output
        .write_all(&bytes)
        .await
        .map_err(|_| PipeError::Pipe)?;
    output.flush().await.map_err(|_| PipeError::Pipe)
}

/// Read one frame; `None` when the other side closed.
///
/// # Errors
/// A frame that is too large or not of the contract, or a failed pipe.
pub async fn receive<R: AsyncRead + Unpin, T: serde::de::DeserializeOwned>(
    input: &mut PrivateInput<R>,
) -> Result<Option<T>, PipeError> {
    match input.frame().await {
        Ok(frame) => {
            let value = serde_json::from_slice(frame).map_err(|_| PipeError::Contract);
            input.clear_frame();
            value.map(Some)
        }
        Err(FrameError::Closed) => Ok(None),
        Err(FrameError::TooLarge) => Err(PipeError::Contract),
        Err(FrameError::Io(_)) => Err(PipeError::Pipe),
    }
}

/// The host's reading of an answer frame to request `id`.
///
/// # Errors
/// The frame is another request's, or says the witness failed.
pub fn answer_of(id: u64, frame: PackageFrame) -> Result<Option<Answer>, WitnessError> {
    match frame {
        PackageFrame::Answer {
            id: answered,
            answer,
            holder,
            generation,
        } if answered == id => {
            let lease = Lease { holder, generation };
            Ok(match answer {
                Said::Granted => Some(Answer::Granted(lease)),
                Said::Held => Some(Answer::Held(lease)),
                Said::None => None,
            })
        }
        PackageFrame::Failed {
            id: answered,
            kind,
            words,
        } if answered == id => Err(match kind {
            Failure::Unreachable => WitnessError::Unreachable(words),
            Failure::Refused => WitnessError::Refused(words),
            Failure::Contract => WitnessError::Contract(words),
        }),
        _ => Err(WitnessError::Contract(
            "the witness package answered another request".into(),
        )),
    }
}

/// A witness package's side: open the witness from the first frame, then answer each request
/// with it, one at a time, until the host closes the pipe.
///
/// # Errors
/// The host broke the contract or the pipe failed.
pub async fn serve<R, W, F, Fut>(
    input: R,
    mut output: W,
    limit: NonZeroUsize,
    open: F,
) -> Result<(), PipeError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnOnce(String, serde_json::Value, String) -> Fut,
    Fut: std::future::Future<Output = Result<Box<dyn Witness>, String>>,
{
    let mut input = PrivateInput::new(input, limit);
    let Some(HostFrame::Open {
        holder,
        settings,
        secret,
    }) = receive(&mut input).await?
    else {
        return Err(PipeError::Contract);
    };
    let witness = match open(holder.clone(), settings, secret).await {
        Ok(witness) => witness,
        Err(reason) => return send(&mut output, &PackageFrame::Refused { reason }, limit).await,
    };
    send(
        &mut output,
        &PackageFrame::Ready {
            place: witness.place(),
        },
        limit,
    )
    .await?;
    while let Some(frame) = receive::<_, HostFrame>(&mut input).await? {
        let (id, answer) = match frame {
            HostFrame::Open { .. } => return Err(PipeError::Contract),
            HostFrame::Read { id } => (
                id,
                witness.read().await.map(|lease| match lease {
                    Some(l) => (Said::Held, l),
                    None => (
                        Said::None,
                        Lease {
                            holder: String::new(),
                            generation: 0,
                        },
                    ),
                }),
            ),
            HostFrame::Acquire { id, ttl_ms, floor } => (
                id,
                witness
                    .acquire(&holder, std::time::Duration::from_millis(ttl_ms), floor)
                    .await
                    .map(said),
            ),
            HostFrame::Renew {
                id,
                generation,
                ttl_ms,
            } => (
                id,
                witness
                    .renew(
                        &holder,
                        generation,
                        std::time::Duration::from_millis(ttl_ms),
                    )
                    .await
                    .map(said),
            ),
        };
        let reply = match answer {
            Ok((answer, lease)) => PackageFrame::Answer {
                id,
                answer,
                holder: lease.holder,
                generation: lease.generation,
            },
            Err(error) => {
                let (kind, words) = match error {
                    WitnessError::Unreachable(w) => (Failure::Unreachable, w),
                    WitnessError::Refused(w) => (Failure::Refused, w),
                    WitnessError::Contract(w) => (Failure::Contract, w),
                };
                PackageFrame::Failed { id, kind, words }
            }
        };
        send(&mut output, &reply, limit).await?;
    }
    Ok(())
}

fn said(answer: Answer) -> (Said, Lease) {
    match answer {
        Answer::Granted(l) => (Said::Granted, l),
        Answer::Held(l) => (Said::Held, l),
    }
}
