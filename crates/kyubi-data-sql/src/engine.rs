//! The engine API face of Ask the data: the views as the screens list them, a query's digest,
//! and the bounded store of answers every front door shares (each its caller's alone).

use crate::{Answer, Checked, Limits, Refused, Views, check, fill, run};
use kyubi_engine_api as api;
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The views and limits, as `/v1/data/views` gives them.
pub fn views_view(views: &Views, limits: &Limits) -> api::DataViewsView {
    let wide = |v: usize| u64::try_from(v).unwrap_or(u64::MAX);
    api::DataViewsView {
        views: views
            .views
            .iter()
            .map(|v| api::DataTableView {
                name: v.name.clone(),
                description: v.description.clone(),
                columns: v
                    .columns
                    .iter()
                    .map(|c| api::DataColumnView {
                        name: c.name.clone(),
                        kind: c.kind.sql().to_ascii_lowercase(),
                        description: c.description.clone(),
                    })
                    .collect(),
            })
            .collect(),
        answer_rows: wide(limits.answer_rows),
        answer_bytes: wide(limits.answer_bytes),
        time_ms: limits.time_ms,
        view_rows: wide(limits.view_rows),
    }
}

/// The SHA-256 of a query's text, as its access record names it.
pub fn digest(sql: &str) -> api::Digest {
    api::Digest(kyubi_core::Hash32::from_bytes(
        Sha256::digest(sql.as_bytes()).into(),
    ))
}

/// Check `sql`, fill the views it reads through `read` (a read request in, the read's answer as
/// the screens receive it out), and run it.
pub async fn answer<F, Fut>(
    views: &Views,
    limits: &Limits,
    sql: &str,
    mut read: F,
) -> Result<Answer, Refused>
where
    F: FnMut(api::LookQuery) -> Fut,
    Fut: Future<Output = Result<Value, String>>,
{
    let checked: Checked = check(sql, views, limits)?;
    let mut filled = BTreeMap::new();
    for name in &checked.views {
        let view = views
            .get(name)
            .ok_or_else(|| Refused(format!("{name} is not one of the data views")))?;
        let rows = fill(view, limits, |request| {
            let query = serde_json::from_value::<api::LookQuery>(request)
                .map_err(|e| format!("its read request is not one the engine takes: {e}"));
            let reading = query.map(&mut read);
            async move {
                match reading {
                    Ok(reading) => reading.await,
                    Err(e) => Err(e),
                }
            }
        })
        .await?;
        filled.insert(name.clone(), rows);
    }
    run(&checked, views, limits, &filled)
}

fn value(v: Value) -> api::DataValue {
    match v {
        Value::Null => api::DataValue::Null,
        Value::Number(n) => n
            .as_i64()
            .map(api::DataValue::Integer)
            .or_else(|| n.as_f64().map(api::DataValue::Real))
            .unwrap_or(api::DataValue::Null),
        Value::String(s) => api::DataValue::Text(s),
        other => api::DataValue::Text(other.to_string()),
    }
}

struct Entry {
    owner: api::Caller,
    view: api::DataAnswerView,
    started: Instant,
}

/// A front door's answers, bounded: the oldest goes first.
pub struct Answers {
    answers: Arc<Mutex<BTreeMap<u64, Entry>>>,
    next: AtomicU64,
    max: usize,
}

fn ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

impl Answers {
    /// At most `max` answers kept.
    pub fn new(max: usize) -> Self {
        Self {
            answers: Arc::default(),
            next: AtomicU64::new(1),
            max: max.max(1),
        }
    }

    /// Keep `sql`'s answer as `work` gives it; the handle is the caller's alone.
    pub fn start(
        &self,
        caller: &api::Caller,
        sql: &str,
        work: impl Future<Output = Result<Answer, Refused>> + Send + 'static,
    ) -> Result<api::JobHandle, api::Error> {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        let handle = api::JobHandle {
            id: api::Name::new(format!("data-query-{number}"))?,
        };
        {
            let mut answers = self.answers.lock().map_err(|_| api::Error::Unavailable)?;
            while answers.len() >= self.max {
                let Some(oldest) = answers.keys().next().copied() else {
                    break;
                };
                answers.remove(&oldest);
            }
            answers.insert(
                number,
                Entry {
                    owner: caller.clone(),
                    view: api::DataAnswerView {
                        sql: sql.to_owned(),
                        digest: digest(sql),
                        state: api::DataQueryState::Running,
                        refused: None,
                        columns: Vec::new(),
                        rows: Vec::new(),
                        truncated: None,
                        views: Vec::new(),
                        elapsed_ms: 0,
                    },
                    started: Instant::now(),
                },
            );
        }
        let answers = self.answers.clone();
        tokio::spawn(async move {
            let result = work.await;
            if let Ok(mut answers) = answers.lock()
                && let Some(entry) = answers.get_mut(&number)
            {
                entry.view.elapsed_ms = ms(entry.started);
                match result {
                    Ok(answer) => {
                        entry.view.state = api::DataQueryState::Ready;
                        entry.view.columns = answer.columns;
                        entry.view.rows = answer
                            .rows
                            .into_iter()
                            .map(|row| row.into_iter().map(value).collect())
                            .collect();
                        entry.view.truncated = answer.truncated;
                        entry.view.views = answer
                            .views
                            .into_iter()
                            .map(|v| api::DataFilledView {
                                view: v.view,
                                rows: u64::try_from(v.rows).unwrap_or(u64::MAX),
                                complete: v.complete,
                            })
                            .collect();
                    }
                    Err(Refused(reason)) => {
                        entry.view.state = api::DataQueryState::Refused;
                        entry.view.refused = Some(reason);
                    }
                }
            }
        });
        Ok(handle)
    }

    /// The answer as it stands; another caller's is not found.
    pub fn get(
        &self,
        caller: &api::Caller,
        job: &api::JobHandle,
    ) -> Result<api::DataAnswerView, api::Error> {
        let number: u64 = job
            .id
            .as_str()
            .strip_prefix("data-query-")
            .and_then(|n| n.parse().ok())
            .ok_or(api::Error::NotFound)?;
        let answers = self.answers.lock().map_err(|_| api::Error::Unavailable)?;
        let entry = answers
            .get(&number)
            .filter(|e| e.owner == *caller)
            .ok_or(api::Error::NotFound)?;
        let mut view = entry.view.clone();
        if view.state == api::DataQueryState::Running {
            view.elapsed_ms = ms(entry.started);
        }
        Ok(view)
    }
}
