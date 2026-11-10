//! Raw history reads (ADR 0015, "How it runs" and "Read only"): one
//! `HistoryRead` per request with `ReadRawModifiedDetails`, following
//! continuation points, releasing any that are abandoned, every request and
//! the whole read bounded by a timeout.
//!
//! The paging logic is generic over [`HistoryTransport`] so it is tested
//! without a server; `ReadOnlySession::history_read_raw` supplies the
//! transport that sends the real request.

use std::num::{NonZeroU32, NonZeroUsize};
use std::time::Duration;

use kyubi_core::TimestampMs;
use opcua::types::{
    ByteString, DataValue, DateTime, HistoryData, HistoryReadResult, NodeId,
    ReadRawModifiedDetails, StatusCode,
};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// What to read: one node's raw values between two source times.
#[derive(Debug, Clone)]
pub struct RawHistoryQuery {
    /// The variable.
    pub node: NodeId,
    /// First source time asked for (inclusive).
    pub start: TimestampMs,
    /// Last source time asked for.
    pub end: TimestampMs,
    /// At most this many values per request (`NumValuesPerNode`).
    pub chunk_values: NonZeroU32,
    /// Stop following continuation points once this many values are held.
    /// The last chunk may go over it by less than one `chunk_values`.
    pub max_values: NonZeroUsize,
    /// One request, including releasing a continuation point.
    pub request_timeout: Duration,
    /// The whole read: all requests together.
    pub overall_timeout: Duration,
    /// Pause before each request that follows a continuation point, so a long
    /// read stays under a requests-per-second limit. Zero: no pause.
    pub min_interval: Duration,
    /// Shutdown. Once cancelled, no further request is sent, the one in
    /// flight is abandoned, the continuation point held is released (ADR
    /// 0015, "on stop or error"; bounded by `request_timeout`), and the read
    /// ends with [`HistoryError::Stopped`]. Values already received are not
    /// returned: nothing of a stopped read is stored, so its gap stays pending.
    pub stop: CancellationToken,
}

/// Why a raw history read ended.
#[derive(Debug)]
pub enum HistoryEnd {
    /// The server has no more values for the span.
    Complete,
    /// `max_values` was reached; the continuation point was released.
    Truncated,
    /// A later request failed after values had arrived; the continuation
    /// point was released. The values held are valid.
    Interrupted(HistoryError),
}

/// The values of a raw history read, in the order the server sent them.
#[derive(Debug)]
pub struct RawHistory {
    /// The values.
    pub values: Vec<DataValue>,
    /// How the read ended.
    pub end: HistoryEnd,
}

/// A raw history read that failed.
#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    /// The server or node has no history (`BadHistoryOperationUnsupported`
    /// or `BadNotReadable`).
    #[error("history is not supported here: {status}")]
    NotSupported {
        /// The status the server answered.
        status: StatusCode,
    },
    /// The node's result was another Bad status.
    #[error("HistoryRead result was {status}")]
    Bad {
        /// The status the server answered.
        status: StatusCode,
    },
    /// A request, or the whole read, took longer than its timeout.
    #[error("HistoryRead took longer than {after:?}")]
    TimedOut {
        /// The timeout that ran out.
        after: Duration,
    },
    /// The result held something other than `HistoryData`.
    #[error("HistoryRead returned {got}")]
    Unexpected {
        /// What came back.
        got: String,
    },
    /// There is no session to read from: the connection is lost.
    #[error("no session to read history from")]
    NoSession,
    /// The read was stopped by shutdown ([`RawHistoryQuery::stop`]); the
    /// continuation point held was released.
    #[error("history read stopped by shutdown")]
    Stopped,
    /// The service call failed.
    #[error("HistoryRead failed")]
    Service {
        /// The library's error, with the status code.
        #[source]
        source: opcua::types::Error,
    },
}

impl HistoryError {
    fn status(status: StatusCode) -> Self {
        if is_unsupported(status) {
            Self::NotSupported { status }
        } else {
            Self::Bad { status }
        }
    }

    fn service(source: opcua::types::Error) -> Self {
        let status = source.status();
        if is_unsupported(status) {
            Self::NotSupported { status }
        } else {
            Self::Service { source }
        }
    }
}

fn is_unsupported(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::BadHistoryOperationUnsupported | StatusCode::BadNotReadable
    )
}

/// Sends one `HistoryRead` for one node.
pub(super) trait HistoryTransport {
    /// With `release` set, frees `continuation` instead of reading.
    async fn read(
        &self,
        details: &ReadRawModifiedDetails,
        node: &NodeId,
        continuation: &ByteString,
        release: bool,
    ) -> Result<HistoryReadResult, opcua::types::Error>;
}

/// Reads `query`, following continuation points.
pub(super) async fn read_raw<T: HistoryTransport>(
    transport: &T,
    query: &RawHistoryQuery,
) -> Result<RawHistory, HistoryError> {
    let details = ReadRawModifiedDetails {
        is_read_modified: false,
        start_time: opcua_time(query.start),
        end_time: opcua_time(query.end),
        num_values_per_node: query.chunk_values.get(),
        return_bounds: false,
    };
    let deadline = Instant::now() + query.overall_timeout;
    let mut values: Vec<DataValue> = Vec::new();
    let mut continuation = ByteString::null();
    loop {
        let answer = tokio::select! {
            biased;
            () = query.stop.cancelled() => None,
            answer = next_chunk(transport, query, &details, &continuation, deadline) => Some(answer),
        };
        // Stopped: the request in flight is abandoned; the continuation point
        // it was sent with is released (one it consumed is refused, harmlessly;
        // one the abandoned answer carried is freed with the session).
        let Some(answer) = answer else {
            return stopped(transport, query, &details, &continuation).await;
        };
        match answer {
            Ok((chunk, next, complete)) => {
                values.extend(chunk);
                if next.is_null_or_empty() {
                    return Ok(RawHistory {
                        values,
                        end: if complete {
                            HistoryEnd::Complete
                        } else {
                            HistoryEnd::Truncated
                        },
                    });
                }
                if values.len() >= query.max_values.get() {
                    release(transport, query, &details, &next).await;
                    return Ok(RawHistory {
                        values,
                        end: HistoryEnd::Truncated,
                    });
                }
                continuation = next;
                if !query.min_interval.is_zero() {
                    tokio::select! {
                        biased;
                        () = query.stop.cancelled() => {
                            return stopped(transport, query, &details, &continuation).await;
                        }
                        () = tokio::time::sleep(query.min_interval) => {}
                    }
                }
            }
            Err((error, abandoned)) => {
                if !abandoned.is_null_or_empty() {
                    release(transport, query, &details, &abandoned).await;
                }
                return if values.is_empty() {
                    Err(error)
                } else {
                    Ok(RawHistory {
                        values,
                        end: HistoryEnd::Interrupted(error),
                    })
                };
            }
        }
    }
}

/// One request. On failure, returns the continuation point to release: the
/// one sent (a timed-out or failed request may not have consumed it) or the
/// one the unusable answer carried.
pub(super) async fn next_chunk<T: HistoryTransport>(
    transport: &T,
    query: &RawHistoryQuery,
    details: &ReadRawModifiedDetails,
    continuation: &ByteString,
    deadline: Instant,
) -> Result<(Vec<DataValue>, ByteString, bool), (HistoryError, ByteString)> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    let allowed = remaining.min(query.request_timeout);
    if allowed.is_zero() {
        return Err((
            HistoryError::TimedOut {
                after: query.overall_timeout,
            },
            continuation.clone(),
        ));
    }
    let answer = tokio::time::timeout(
        allowed,
        transport.read(details, &query.node, continuation, false),
    )
    .await;
    let result = match answer {
        Err(_) => {
            let after = if remaining < query.request_timeout {
                query.overall_timeout
            } else {
                query.request_timeout
            };
            return Err((HistoryError::TimedOut { after }, continuation.clone()));
        }
        Ok(Err(source)) => return Err((HistoryError::service(source), continuation.clone())),
        Ok(Ok(result)) => result,
    };
    if result.status_code.is_bad() {
        return Err((
            HistoryError::status(result.status_code),
            result.continuation_point,
        ));
    }
    let complete = result.status_code != StatusCode::GoodMoreData;
    if result.history_data.is_null() {
        return Ok((Vec::new(), result.continuation_point, complete));
    }
    match result.history_data.inner_as::<HistoryData>() {
        Some(data) => Ok((
            data.data_values.clone().unwrap_or_default(),
            result.continuation_point,
            complete,
        )),
        None => Err((
            HistoryError::Unexpected {
                got: result
                    .history_data
                    .type_name()
                    .unwrap_or("an unknown type")
                    .to_owned(),
            },
            result.continuation_point,
        )),
    }
}

/// Ends a read stopped by shutdown: releases `held` if there is one.
async fn stopped<T: HistoryTransport>(
    transport: &T,
    query: &RawHistoryQuery,
    details: &ReadRawModifiedDetails,
    held: &ByteString,
) -> Result<RawHistory, HistoryError> {
    if !held.is_null_or_empty() {
        release(transport, query, details, held).await;
    }
    Err(HistoryError::Stopped)
}

/// Frees a continuation point. Best effort, bounded by `request_timeout`: a
/// server that cannot be reached frees it with its session.
pub(super) async fn release<T: HistoryTransport>(
    transport: &T,
    query: &RawHistoryQuery,
    details: &ReadRawModifiedDetails,
    continuation: &ByteString,
) {
    let sent = tokio::time::timeout(
        query.request_timeout,
        transport.read(details, &query.node, continuation, true),
    )
    .await;
    match sent {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => {
            tracing::warn!(node = %query.node, %error, "releasing a history continuation point failed");
        }
        Err(_) => {
            tracing::warn!(node = %query.node, "releasing a history continuation point timed out");
        }
    }
}

/// OPC UA time (100 ns ticks since 1601) of a Unix-millisecond time.
pub(super) fn opcua_time(time: TimestampMs) -> DateTime {
    const UNIX_EPOCH_MS_SINCE_1601: i64 = 11_644_473_600_000;
    DateTime::from(
        time.get()
            .saturating_add(UNIX_EPOCH_MS_SINCE_1601)
            .saturating_mul(10_000),
    )
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use opcua::types::{ExtensionObject, Variant};

    use super::*;

    /// One scripted answer.
    enum Step {
        Chunk {
            values: u32,
            more: Option<&'static str>,
        },
        Status(StatusCode),
        ServiceError(StatusCode),
        Hang,
    }

    #[derive(Default)]
    struct Fake {
        script: Mutex<VecDeque<Step>>,
        /// (continuation sent, release flag), in order.
        sent: Mutex<Vec<(Vec<u8>, bool)>>,
        details: Mutex<Vec<ReadRawModifiedDetails>>,
    }

    impl Fake {
        fn scripted(steps: Vec<Step>) -> Self {
            Self {
                script: Mutex::new(steps.into()),
                ..Self::default()
            }
        }

        fn sent(&self) -> Vec<(Vec<u8>, bool)> {
            self.sent.lock().unwrap().clone()
        }
    }

    impl HistoryTransport for Fake {
        async fn read(
            &self,
            details: &ReadRawModifiedDetails,
            _node: &NodeId,
            continuation: &ByteString,
            release: bool,
        ) -> Result<HistoryReadResult, opcua::types::Error> {
            self.details.lock().unwrap().push(details.clone());
            self.sent
                .lock()
                .unwrap()
                .push((continuation.value.clone().unwrap_or_default(), release));
            if release {
                return Ok(HistoryReadResult {
                    status_code: StatusCode::Good,
                    continuation_point: ByteString::null(),
                    history_data: ExtensionObject::null(),
                });
            }
            let step = self.script.lock().unwrap().pop_front().expect("scripted");
            match step {
                Step::Chunk { values, more } => Ok(HistoryReadResult {
                    status_code: if more.is_some() {
                        StatusCode::GoodMoreData
                    } else {
                        StatusCode::Good
                    },
                    continuation_point: more
                        .map_or_else(ByteString::null, |m| ByteString::from(m.as_bytes())),
                    history_data: ExtensionObject::new(HistoryData {
                        data_values: Some(
                            (0..values)
                                .map(|i| DataValue::new_now(Variant::UInt32(i)))
                                .collect(),
                        ),
                    }),
                }),
                Step::Status(status_code) => Ok(HistoryReadResult {
                    status_code,
                    continuation_point: ByteString::null(),
                    history_data: ExtensionObject::null(),
                }),
                Step::ServiceError(status) => Err(opcua::types::Error::new(status, "scripted")),
                Step::Hang => std::future::pending().await,
            }
        }
    }

    fn query() -> RawHistoryQuery {
        RawHistoryQuery {
            node: NodeId::new(2, "StepUp"),
            start: TimestampMs::new(1_000),
            end: TimestampMs::new(61_000),
            chunk_values: NonZeroU32::new(3).unwrap(),
            max_values: NonZeroUsize::new(100).unwrap(),
            request_timeout: Duration::from_secs(5),
            overall_timeout: Duration::from_secs(30),
            min_interval: Duration::ZERO,
            stop: CancellationToken::new(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn package_pages_keep_continuations_without_collecting_the_entire_span() {
        let fake = Fake::scripted(vec![
            Step::Chunk {
                values: 3,
                more: Some("a"),
            },
            Step::Chunk {
                values: 2,
                more: None,
            },
        ]);
        let mut pages = super::super::history_pages::Pages::new(query()).unwrap();
        let first = pages.page(&fake).await.unwrap();
        assert_eq!(first.values.len(), 3);
        assert!(!first.ended && !first.complete);
        assert_eq!(fake.sent(), vec![(vec![], false)]);
        let last = pages.page(&fake).await.unwrap();
        assert_eq!(last.values.len(), 2);
        assert!(last.ended && last.complete);
        assert_eq!(fake.sent(), vec![(vec![], false), (b"a".to_vec(), false)]);
        assert!(pages.page(&fake).await.is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn package_pages_release_on_abandonment_stop_cap_and_bad_server_page() {
        for (count, stop, cap) in [
            (3, false, 100),
            (3, true, 100),
            (3, false, 3),
            (4, false, 100),
        ] {
            let fake = Fake::scripted(vec![Step::Chunk {
                values: count,
                more: Some("held"),
            }]);
            let mut q = query();
            q.max_values = NonZeroUsize::new(cap).unwrap();
            let cancellation = q.stop.clone();
            let mut pages = super::super::history_pages::Pages::new(q).unwrap();
            let first = pages.page(&fake).await;
            if count > 3 {
                assert!(first.is_err());
            } else {
                let first = first.unwrap();
                assert_eq!(first.ended, cap == 3);
                assert!(!first.complete);
            }
            if stop {
                cancellation.cancel();
                assert!(matches!(
                    pages.page(&fake).await,
                    Err(HistoryError::Stopped)
                ));
            } else {
                pages.close(&fake).await;
            }
            // Explicit close is idempotent and never rereads the released point.
            pages.close(&fake).await;
            assert_eq!(fake.sent(), vec![(vec![], false), (b"held".to_vec(), true)]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn package_pages_wait_under_the_original_overall_deadline_and_release_on_failure() {
        let fake = Fake::scripted(vec![Step::Chunk {
            values: 3,
            more: Some("held"),
        }]);
        let mut q = query();
        q.min_interval = Duration::from_secs(2);
        q.overall_timeout = Duration::from_secs(1);
        let mut pages = super::super::history_pages::Pages::new(q).unwrap();
        pages.page(&fake).await.unwrap();
        assert!(matches!(
            pages.page(&fake).await,
            Err(HistoryError::TimedOut { .. })
        ));
        assert_eq!(fake.sent(), vec![(vec![], false), (b"held".to_vec(), true)]);
    }

    #[tokio::test(start_paused = true)]
    async fn more_data_without_a_continuation_never_attests_complete_history() {
        let fake = Fake::scripted(vec![Step::Status(StatusCode::GoodMoreData)]);
        assert!(matches!(
            read_raw(&fake, &query()).await.unwrap().end,
            HistoryEnd::Truncated
        ));
        let fake = Fake::scripted(vec![Step::Status(StatusCode::GoodMoreData)]);
        let mut pages = super::super::history_pages::Pages::new(query()).unwrap();
        let page = pages.page(&fake).await.unwrap();
        assert!(page.ended && !page.complete);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stop_mid_read_abandons_the_request_and_releases_the_held_point() {
        let fake = Fake::scripted(vec![
            Step::Chunk {
                values: 3,
                more: Some("a"),
            },
            Step::Hang,
        ]);
        let q = query();
        let stop = q.stop.clone();
        let shutdown = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            stop.cancel();
        });
        let started = Instant::now();
        let error = read_raw(&fake, &q).await.unwrap_err();
        shutdown.await.unwrap();
        assert!(matches!(error, HistoryError::Stopped), "{error:?}");
        // At the stop, not at the 5 s request timeout.
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(
            fake.sent(),
            vec![
                (vec![], false),
                (b"a".to_vec(), false),
                (b"a".to_vec(), true)
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_stop_during_the_rate_limit_pause_releases_the_next_point() {
        let fake = Fake::scripted(vec![Step::Chunk {
            values: 3,
            more: Some("a"),
        }]);
        let mut q = query();
        q.min_interval = Duration::from_secs(10);
        let stop = q.stop.clone();
        let shutdown = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            stop.cancel();
        });
        let error = read_raw(&fake, &q).await.unwrap_err();
        shutdown.await.unwrap();
        assert!(matches!(error, HistoryError::Stopped), "{error:?}");
        assert_eq!(fake.sent(), vec![(vec![], false), (b"a".to_vec(), true)]);
    }

    #[tokio::test]
    async fn a_read_stopped_before_it_starts_sends_nothing() {
        let fake = Fake::scripted(vec![]);
        let q = query();
        q.stop.cancel();
        let error = read_raw(&fake, &q).await.unwrap_err();
        assert!(matches!(error, HistoryError::Stopped), "{error:?}");
        assert!(fake.sent().is_empty());
    }

    #[tokio::test]
    async fn follows_continuation_points_until_the_server_is_done() {
        let fake = Fake::scripted(vec![
            Step::Chunk {
                values: 3,
                more: Some("a"),
            },
            Step::Chunk {
                values: 3,
                more: Some("b"),
            },
            Step::Chunk {
                values: 1,
                more: None,
            },
        ]);
        let history = read_raw(&fake, &query()).await.unwrap();
        assert_eq!(history.values.len(), 7);
        assert!(matches!(history.end, HistoryEnd::Complete));
        assert_eq!(
            fake.sent(),
            vec![
                (vec![], false),
                (b"a".to_vec(), false),
                (b"b".to_vec(), false)
            ]
        );
    }

    #[tokio::test]
    async fn every_request_asks_for_raw_values_in_bounded_chunks() {
        let fake = Fake::scripted(vec![Step::Chunk {
            values: 0,
            more: None,
        }]);
        read_raw(&fake, &query()).await.unwrap();
        let details = fake.details.lock().unwrap()[0].clone();
        assert!(!details.is_read_modified);
        assert!(!details.return_bounds);
        assert_eq!(details.num_values_per_node, 3);
        // 1970-01-01 is 11_644_473_600 s after 1601-01-01.
        assert_eq!(
            details.start_time.ticks(),
            (11_644_473_600_000 + 1_000) * 10_000
        );
    }

    #[tokio::test]
    async fn the_value_cap_stops_paging_and_releases_the_continuation_point() {
        let fake = Fake::scripted(vec![
            Step::Chunk {
                values: 3,
                more: Some("a"),
            },
            Step::Chunk {
                values: 3,
                more: Some("b"),
            },
        ]);
        let mut q = query();
        q.max_values = NonZeroUsize::new(4).unwrap();
        let history = read_raw(&fake, &q).await.unwrap();
        assert_eq!(history.values.len(), 6);
        assert!(matches!(history.end, HistoryEnd::Truncated));
        assert_eq!(
            fake.sent(),
            vec![
                (vec![], false),
                (b"a".to_vec(), false),
                (b"b".to_vec(), true)
            ]
        );
    }

    #[tokio::test]
    async fn a_failure_after_values_keeps_them_and_releases() {
        let fake = Fake::scripted(vec![
            Step::Chunk {
                values: 3,
                more: Some("a"),
            },
            Step::ServiceError(StatusCode::BadConnectionClosed),
        ]);
        let history = read_raw(&fake, &query()).await.unwrap();
        assert_eq!(history.values.len(), 3);
        assert!(matches!(
            history.end,
            HistoryEnd::Interrupted(HistoryError::Service { .. })
        ));
        assert_eq!(
            fake.sent(),
            vec![
                (vec![], false),
                (b"a".to_vec(), false),
                (b"a".to_vec(), true)
            ]
        );
    }

    #[tokio::test]
    async fn a_bad_result_mid_read_keeps_values_and_has_nothing_to_release() {
        let fake = Fake::scripted(vec![
            Step::Chunk {
                values: 3,
                more: Some("a"),
            },
            Step::Status(StatusCode::BadContinuationPointInvalid),
        ]);
        let history = read_raw(&fake, &query()).await.unwrap();
        assert_eq!(history.values.len(), 3);
        assert!(matches!(
            history.end,
            HistoryEnd::Interrupted(HistoryError::Bad { .. })
        ));
        // Only the two reads: the Bad result carried no continuation point.
        assert_eq!(fake.sent().len(), 2);
    }

    #[tokio::test]
    async fn unsupported_statuses_are_typed_not_supported() {
        for status in [
            StatusCode::BadHistoryOperationUnsupported,
            StatusCode::BadNotReadable,
        ] {
            let fake = Fake::scripted(vec![Step::Status(status)]);
            let error = read_raw(&fake, &query()).await.unwrap_err();
            assert!(
                matches!(error, HistoryError::NotSupported { status: s } if s == status),
                "{error:?}"
            );
            let fake = Fake::scripted(vec![Step::ServiceError(status)]);
            let error = read_raw(&fake, &query()).await.unwrap_err();
            assert!(
                matches!(error, HistoryError::NotSupported { .. }),
                "{error:?}"
            );
        }
        let fake = Fake::scripted(vec![Step::Status(StatusCode::BadNodeIdUnknown)]);
        assert!(matches!(
            read_raw(&fake, &query()).await.unwrap_err(),
            HistoryError::Bad { .. }
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn a_request_that_never_answers_times_out_and_releases() {
        let fake = Fake::scripted(vec![
            Step::Chunk {
                values: 3,
                more: Some("a"),
            },
            Step::Hang,
        ]);
        let history = read_raw(&fake, &query()).await.unwrap();
        assert_eq!(history.values.len(), 3);
        assert!(matches!(
            history.end,
            HistoryEnd::Interrupted(HistoryError::TimedOut { after })
                if after == Duration::from_secs(5)
        ));
        assert_eq!(fake.sent().last(), Some(&(b"a".to_vec(), true)));
    }

    #[tokio::test(start_paused = true)]
    async fn the_overall_timeout_bounds_the_whole_read() {
        let fake = Fake::scripted(vec![Step::Hang]);
        let mut q = query();
        q.overall_timeout = Duration::from_secs(2);
        let error = read_raw(&fake, &q).await.unwrap_err();
        assert!(
            matches!(error, HistoryError::TimedOut { after } if after == Duration::from_secs(2)),
            "{error:?}"
        );
    }
}
