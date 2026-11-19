//! One ordered durable append boundary; compilation never holds this gate.
use crate::{Error, profile::Wire, table::Table};
use kyubi_core::{
    ActorId, Envelope, LogStore, MonoNs, Payload, PayloadEncoding, RawReading, Record, RunId,
    SourceChannel, SourceQuality, TimestampMs, translation::TranslationTableRevision,
};
use std::sync::Arc;
use tokio::sync::Mutex;
#[derive(Clone, Debug)]
/// Injected receive clocks for one observation.
pub struct Stamp {
    /// Process identity supplied by the host clock.
    pub run: RunId,
    /// Receive wall time supplied by the host.
    pub wall: TimestampMs,
    /// Receive monotonic time supplied by the host.
    pub mono: MonoNs,
}
#[derive(Debug)]
struct State<S> {
    store: S,
    table: Arc<Table>,
    stopped: bool,
    unmapped: u64,
}
#[derive(Debug)]
/// Single ordered writer gate for revisions and readings.
pub struct Runtime<S> {
    state: Mutex<State<S>>,
}
impl<S: LogStore> Runtime<S> {
    /// Open an empty raw log with its first durable revision.
    /// # Errors
    /// Nonempty log, invalid revision metadata or failed durable append.
    pub async fn start(
        mut store: S,
        table: Arc<Table>,
        author: ActorId,
        at: TimestampMs,
        changed: String,
    ) -> Result<Self, Error> {
        if store.log().kind != kyubi_core::LogKind::Raw {
            return Err(Error::Document("translation revisions require the raw log"));
        }
        if store.checked_head()?.is_some() {
            return Err(Error::Document("nonempty log requires resume"));
        }
        let record = revision(&table, author, at, changed)?;
        store.append(vec![record]).await?;
        Ok(Self {
            state: Mutex::new(State {
                store,
                table,
                stopped: false,
                unmapped: 0,
            }),
        })
    }
    /// Recover the last revision by streaming the existing log; caller supplies its exact table.
    /// # Errors
    /// Missing/mismatched revision or unreadable log. No replacement revision is invented.
    pub async fn resume(store: S, table: Arc<Table>) -> Result<Self, Error> {
        use futures_util::StreamExt;
        if store.log().kind != kyubi_core::LogKind::Raw {
            return Err(Error::Document("translation revisions require the raw log"));
        }
        let mut last = None;
        {
            let mut stream = store.replay(kyubi_core::SeqId::new(1)?);
            while let Some(e) = stream.next().await {
                match e?.record() {
                    Record::TranslationTableRevision(r) => last = Some(r.digest),
                    Record::RawPayload(_) if last.is_none() => {
                        return Err(Error::Document("reading before first translation revision"));
                    }
                    _ => (),
                }
            }
        }
        if last != Some(table.digest()) {
            return Err(Error::Document(
                "durable translation digest does not match supplied table",
            ));
        }
        Ok(Self {
            state: Mutex::new(State {
                store,
                table,
                stopped: false,
                unmapped: 0,
            }),
        })
    }
    /// Seal the revision and replace the table at the same ordered boundary.
    /// # Errors
    /// Invalid metadata, stopped runtime or failed durable append (stops further admission).
    pub async fn swap(
        &self,
        table: Arc<Table>,
        author: ActorId,
        at: TimestampMs,
        changed: String,
    ) -> Result<(), Error> {
        let record = revision(&table, author, at, changed)?;
        let mut state = self.state.lock().await;
        if state.stopped {
            return Err(Error::Stopped);
        }
        state.stopped = true;
        state.store.append(vec![record]).await?;
        let previous = std::mem::replace(&mut state.table, table);
        state.stopped = false;
        drop(state);
        drop(previous);
        Ok(())
    }
    /// Snapshot for outward operations; immutable old snapshots remain usable after a swap.
    pub async fn snapshot(&self) -> Arc<Table> {
        self.state.lock().await.table.clone()
    }
    /// Number of raw-address fallback readings durably accepted in this process.
    pub async fn unmapped(&self) -> u64 {
        self.state.lock().await.unmapped
    }
    /// Translate and durably append exactly once in the ordered writer gate.
    /// # Errors
    /// Malformed message or failed append; the latter stops admission until recovery.
    pub async fn ingest(
        &self,
        wire: &Wire,
        raw_channel: SourceChannel,
        stamp: Stamp,
    ) -> Result<Vec<Envelope>, Error> {
        let mut state = self.state.lock().await;
        if state.stopped {
            return Err(Error::Stopped);
        }
        if wire.path.len() > state.table.limits.text_bytes {
            return Err(Error::Budget("wire path bytes"));
        }
        if wire.bytes.len() > state.table.limits.message_bytes {
            return Err(Error::Budget("message bytes"));
        }
        let (channel, payload, time, quality, unmapped) =
            if let Some(entry) = state.table.ingress(&wire.path) {
                let model = entry.language.decode(wire)?;
                let mut channel = entry.channel.clone();
                channel.encoding = PayloadEncoding::Json;
                #[derive(serde::Serialize)]
                struct Translated<'a> {
                    #[serde(flatten)]
                    model: &'a crate::profile::Model,
                    wire_bytes: &'a [u8],
                }
                let payload = serde_json::to_vec(&Translated {
                    model: &model,
                    wire_bytes: &wire.bytes,
                })?;
                if payload.len() > state.table.limits.message_bytes {
                    return Err(Error::Budget("translated bytes"));
                }
                (
                    channel,
                    payload,
                    model.time_ms.map(TimestampMs::new),
                    model
                        .quality
                        .and_then(kyubi_core::QualityClass::from_code)
                        .map(|class| SourceQuality {
                            class,
                            native: None,
                        }),
                    false,
                )
            } else {
                raw_channel.validate()?;
                if raw_channel.address.as_str() != wire.path {
                    return Err(Error::Wire("raw fallback address differs from wire key"));
                }
                let mut channel = raw_channel;
                channel.encoding = PayloadEncoding::Bytes;
                (channel, wire.bytes.clone(), None, None, true)
            };
        let reading = RawReading {
            channel,
            payload: Payload::from(payload),
            run: stamp.run,
            t_wall: stamp.wall,
            t_mono: stamp.mono,
            t_origin: time,
            source_id: None,
            source_quality: quality,
            late: None,
        };
        state.stopped = true;
        let rows = state
            .store
            .append(vec![Record::RawPayload(reading)])
            .await?;
        if unmapped {
            state.unmapped = state.unmapped.saturating_add(1);
        }
        state.stopped = false;
        Ok(rows)
    }
    /// Return ownership of the durable store after stopping admission.
    pub fn into_store(self) -> S {
        self.state.into_inner().store
    }
}
fn revision(
    table: &Table,
    author: ActorId,
    at: TimestampMs,
    changed: String,
) -> Result<Record, Error> {
    if changed.is_empty()
        || changed.len() > table.limits.text_bytes
        || author.as_str().len() > table.limits.text_bytes
        || changed.chars().any(char::is_control)
        || author.as_str().chars().any(char::is_control)
    {
        return Err(Error::Document(
            "invalid revision author or change description",
        ));
    }
    Ok(Record::TranslationTableRevision(TranslationTableRevision {
        digest: table.digest(),
        changed,
        author,
        at,
    }))
}
