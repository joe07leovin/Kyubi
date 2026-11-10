//! Incremental package history, using the existing read/release transport.
use opcua::types::{ByteString, DataValue, ReadRawModifiedDetails};
use tokio::time::Instant;

use super::history::{
    HistoryError, HistoryTransport, RawHistoryQuery, next_chunk, opcua_time, release,
};

pub(super) struct Page {
    pub values: Vec<DataValue>,
    pub ended: bool,
    pub complete: bool,
}

/// At most one bounded server page is held. The caller owns the independent
/// session; dropping a live collection session is never part of history paging.
pub(super) struct Pages {
    query: RawHistoryQuery,
    details: ReadRawModifiedDetails,
    continuation: ByteString,
    deadline: Instant,
    next_request: Instant,
    total: usize,
    ended: bool,
}
impl Pages {
    pub fn new(query: RawHistoryQuery) -> Result<Self, HistoryError> {
        let now = Instant::now();
        let deadline = now
            .checked_add(query.overall_timeout)
            .ok_or(HistoryError::TimedOut {
                after: query.overall_timeout,
            })?;
        let details = ReadRawModifiedDetails {
            is_read_modified: false,
            start_time: opcua_time(query.start),
            end_time: opcua_time(query.end),
            num_values_per_node: query.chunk_values.get(),
            return_bounds: false,
        };
        Ok(Self {
            query,
            details,
            continuation: ByteString::null(),
            deadline,
            next_request: now,
            total: 0,
            ended: false,
        })
    }

    pub async fn page<T: HistoryTransport>(&mut self, transport: &T) -> Result<Page, HistoryError> {
        if self.ended {
            return Err(HistoryError::Unexpected {
                got: "history traversal already ended".into(),
            });
        }
        let answer = tokio::select! {
            biased;
            () = self.query.stop.cancelled() => None,
            answer = async {
                tokio::time::sleep_until(self.next_request.min(self.deadline)).await;
                next_chunk(transport, &self.query, &self.details, &self.continuation, self.deadline).await
            } => Some(answer),
        };
        let Some(answer) = answer else {
            self.close(transport).await;
            return Err(HistoryError::Stopped);
        };
        let (values, next, complete) = match answer {
            Ok(answer) => answer,
            Err((error, abandoned)) => {
                self.continuation = abandoned;
                self.close(transport).await;
                return Err(error);
            }
        };
        self.continuation = next;
        // A server that violates NumValuesPerNode must not create an unbounded
        // package page or have excess values silently truncated.
        if values.len() > self.query.chunk_values.get() as usize {
            self.close(transport).await;
            return Err(HistoryError::Unexpected {
                got: "history page exceeds its requested value budget".into(),
            });
        }
        let Some(total) = self.total.checked_add(values.len()) else {
            self.close(transport).await;
            return Err(HistoryError::Unexpected {
                got: "history count overflow".into(),
            });
        };
        self.total = total;
        let server_ended = self.continuation.is_null_or_empty();
        let ended = server_ended || self.total >= self.query.max_values.get();
        if ended {
            self.close(transport).await;
        } else {
            let Some(next_request) = Instant::now().checked_add(self.query.min_interval) else {
                self.close(transport).await;
                return Err(HistoryError::TimedOut {
                    after: self.query.overall_timeout,
                });
            };
            self.next_request = next_request;
        }
        Ok(Page {
            values,
            ended,
            complete: server_ended && complete,
        })
    }

    /// Abandonment, failure and explicit close all release a held point through
    /// the same bounded mechanism used by the existing whole-span reader.
    pub async fn close<T: HistoryTransport>(&mut self, transport: &T) {
        self.ended = true;
        if !self.continuation.is_null_or_empty() {
            release(transport, &self.query, &self.details, &self.continuation).await;
            self.continuation = ByteString::null();
        }
    }
}
