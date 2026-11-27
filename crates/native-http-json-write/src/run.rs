//! Running one approved command: its requests, lookups, upserts and link, in order.
use crate::{
    HttpJsonWriteDriver,
    profile::{Call, Escape, JsonEscape, Lookup, Param, Shape, Upsert, body, check, created_id},
};
use kyubi_command_contract::write::{NativeStatus, NativeWrite, NotSentReason, WriteOutcome};
use kyubi_http_common::{
    Error,
    client::{Body, Method, Request},
    paging::PageFacts,
    template::{Position, Template},
};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, time::Duration};

/// Why a command stopped.
enum Stop {
    NotSent(NotSentReason),
    Rejected(u16),
    Uncertain,
}

fn stop(error: &Error) -> Stop {
    match error {
        Error::Connect | Error::Tls | Error::RateLimited | Error::Auth(_) => {
            Stop::NotSent(NotSentReason::NotConnected)
        }
        Error::Template(_) | Error::Target | Error::Config(_) | Error::Secret(_) => {
            Stop::NotSent(NotSentReason::InvalidValue)
        }
        Error::Budget(what) if what.starts_with("request") => {
            Stop::NotSent(NotSentReason::InvalidValue)
        }
        Error::Status(status) => Stop::Rejected(*status),
        _ => Stop::Uncertain,
    }
}

/// The values templates see: the command's fields and the ids earlier steps returned.
struct Vars {
    typed: Map<String, Value>,
    text: BTreeMap<String, String>,
}
impl Vars {
    fn new(given: Map<String, Value>) -> Self {
        let text = given
            .iter()
            .map(|(k, v)| {
                let t = match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                (k.clone(), t)
            })
            .collect();
        Self { typed: given, text }
    }
    /// An id keeps the JSON type it came in: a whole number stays a number in a body.
    fn set(&mut self, name: &str, id: &str) {
        let typed = match id.parse::<i64>() {
            Ok(n) if n.to_string() == id => Value::from(n),
            _ => Value::String(id.to_owned()),
        };
        self.typed.insert(name.to_owned(), typed);
        self.text.insert(name.to_owned(), id.to_owned());
    }
}

fn render(template: &str, vars: &Vars, position: Position<'_>) -> Result<String, Error> {
    Template::parse(template)?.render(&vars.text, position)
}

fn query(params: &[Param], vars: &Vars) -> Result<Vec<(String, String)>, Error> {
    params
        .iter()
        .map(|p| {
            let value = match p.escape {
                Escape::None => render(&p.value, vars, Position::Query)?,
                Escape::Json => render(&p.value, vars, Position::Body(&JsonEscape))?,
            };
            Ok((p.name.clone(), value))
        })
        .collect()
}

impl HttpJsonWriteDriver {
    fn request(&self, call: &Call, vars: &Vars, deadline: Duration) -> Result<Request, Error> {
        let mut request = Request::new(
            call.method,
            call.path
                .iter()
                .map(|s| render(s, vars, Position::PathSegment))
                .collect::<Result<_, _>>()?,
        );
        request.query = query(&call.query, vars)?;
        request.headers = self.headers.clone();
        for header in &call.headers {
            request.headers.push((
                header.name.clone(),
                render(&header.value, vars, Position::Header)?,
            ));
        }
        if let Some(template) = &call.body {
            let bytes = serde_json::to_vec(&body(template, &vars.typed))
                .map_err(|_| Error::Template("the body cannot be written"))?;
            request.body = Some(Body {
                content_type: self.content_type.clone(),
                bytes,
            });
        }
        request.timeout = Some(deadline);
        Ok(request)
    }

    /// A successful JSON answer that passes the profile's check.
    fn answer(&self, bytes: &[u8]) -> Option<Value> {
        let answer: Value = serde_json::from_slice(bytes).ok()?;
        match &self.accept {
            Some(accept) if answer.pointer(&accept.pointer) != Some(&accept.equals) => None,
            _ => Some(answer),
        }
    }

    /// Send one state-changing request; the id at `created_id`, or the status without one.
    async fn call(
        &self,
        call: &Call,
        vars: &Vars,
        deadline: Duration,
    ) -> Result<(u16, Option<String>), Stop> {
        let request = self.request(call, vars, deadline).map_err(|e| stop(&e))?;
        let response = self.client.send(&request).await.map_err(|e| stop(&e))?;
        if !response.is_success() {
            return Err(Stop::Rejected(response.status));
        }
        if self.accept.is_none() && call.created_id.is_none() {
            return Ok((response.status, None));
        }
        let answer = self.answer(&response.body).ok_or(Stop::Uncertain)?;
        let id = call
            .created_id
            .as_ref()
            .map(|pointer| created_id(&answer, pointer).ok_or(Stop::Uncertain))
            .transpose()?;
        Ok((response.status, id))
    }

    /// Find the one record whose key the profile names; `None` when there is none.
    async fn lookup(
        &self,
        lookup: &Lookup,
        vars: &Vars,
        deadline: Duration,
    ) -> Result<Option<String>, Stop> {
        let unsupported = || Stop::NotSent(NotSentReason::UnsupportedTarget);
        let call = Call {
            method: Method::Get,
            path: lookup.path.clone(),
            query: lookup.query.clone(),
            headers: vec![],
            body: None,
            created_id: None,
        };
        let first = self.request(&call, vars, deadline).map_err(|e| stop(&e))?;
        let keys = std::iter::once(&lookup.key)
            .chain(&lookup.and)
            .map(|k| Ok((k.pointer.clone(), render(&k.equals, vars, Position::Query)?)))
            .collect::<Result<Vec<_>, Error>>()
            .map_err(|e| stop(&e))?;
        let records = |answer: &Value| -> Option<Vec<Value>> {
            match answer.pointer(&lookup.records) {
                Some(Value::Array(items)) => Some(items.clone()),
                _ => None,
            }
        };
        let facts = |response: &kyubi_http_common::client::Response| {
            let answer: Value = serde_json::from_slice(&response.body)
                .map_err(|_| Error::Paging("a lookup answer is not JSON"))?;
            Ok(PageFacts {
                items: records(&answer).map_or(0, |r| r.len()),
                cursor: lookup
                    .cursor
                    .as_ref()
                    .and_then(|p| answer.pointer(p))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            })
        };
        let mut pages = self.client.pages(first, &lookup.paging, facts);
        let mut found = Vec::new();
        loop {
            let page = match pages.next().await {
                Ok(Some(page)) => page,
                Ok(None) => break,
                Err(Error::Status(status)) => return Err(Stop::Rejected(status)),
                Err(Error::Paging(_) | Error::Budget(_) | Error::Encoding | Error::Redirect) => {
                    return Err(unsupported());
                }
                Err(error) => {
                    return Err(match stop(&error) {
                        Stop::Uncertain => unsupported(),
                        other => other,
                    });
                }
            };
            let answer = self.answer(&page.body).ok_or_else(unsupported)?;
            for record in records(&answer).ok_or_else(unsupported)? {
                let holds = keys
                    .iter()
                    .all(|(pointer, key)| match record.pointer(pointer) {
                        Some(Value::String(s)) => s == key,
                        Some(Value::Number(n)) => n.to_string() == *key,
                        _ => false,
                    });
                if holds {
                    found.push(created_id(&record, &lookup.id).ok_or_else(unsupported)?);
                }
            }
            if found.len() > 1 {
                break;
            }
        }
        match found.len() {
            0 => Ok(None),
            1 => Ok(found.pop()),
            n => {
                eprintln!("the key matches {n} records; nothing was sent");
                Err(Stop::NotSent(NotSentReason::InvalidValue))
            }
        }
    }

    async fn upsert(
        &self,
        upsert: &Upsert,
        vars: &mut Vars,
        deadline: Duration,
    ) -> Result<String, Stop> {
        match self.lookup(&upsert.lookup, vars, deadline).await? {
            Some(id) => {
                vars.set("id", &id);
                let (_, returned) = self.call(&upsert.update, vars, deadline).await?;
                Ok(returned.unwrap_or(id))
            }
            None => match self.call(&upsert.create, vars, deadline).await? {
                (_, Some(id)) => Ok(id),
                (_, None) => Err(Stop::Uncertain),
            },
        }
    }

    async fn run(
        &self,
        given: Map<String, Value>,
        deadline: Duration,
    ) -> Result<WriteOutcome, (Stop, bool)> {
        let mut vars = Vars::new(given);
        let mut wrote = false;
        let outcome = |status: u16, id: Option<String>| match id {
            Some(id) => WriteOutcome::Created(id),
            None => WriteOutcome::Accepted(NativeStatus::new(u32::from(status))),
        };
        match &self.shape {
            Shape::Single(call) => {
                let mut call = call.clone();
                if let Some(revision) = &self.action.revision {
                    // The guard is the point of the action: without it nothing is sent.
                    let value = vars
                        .text
                        .get(&revision.field)
                        .cloned()
                        .ok_or((Stop::NotSent(NotSentReason::InvalidValue), false))?;
                    call.headers.push(crate::profile::HeaderTemplate {
                        name: revision.header.clone(),
                        value: value.replace('{', "{{").replace('}', "}}"),
                    });
                }
                let (status, id) = self
                    .call(&call, &vars, deadline)
                    .await
                    .map_err(|s| (s, false))?;
                Ok(outcome(status, id))
            }
            Shape::Upsert(upsert) => self
                .upsert(upsert, &mut vars, deadline)
                .await
                .map(WriteOutcome::Created)
                .map_err(|s| (s, false)),
            Shape::Linked(steps, link) => {
                for step in steps {
                    let id = self
                        .upsert(&step.upsert, &mut vars, deadline)
                        .await
                        .map_err(|s| (s, wrote))?;
                    wrote = true;
                    vars.set(&step.name, &id);
                }
                if let Some(exists) = &link.exists
                    && let Some(id) = self
                        .lookup(exists, &vars, deadline)
                        .await
                        .map_err(|s| (s, wrote))?
                {
                    return Ok(WriteOutcome::Created(id));
                }
                let (status, id) = self
                    .call(&link.create, &vars, deadline)
                    .await
                    .map_err(|s| (s, wrote))?;
                Ok(outcome(status, id))
            }
        }
    }

    pub(crate) async fn send(&self, command: &NativeWrite) -> WriteOutcome {
        let given = match check(&self.action, command.parameters()) {
            Ok(given) => given,
            Err(reason) => {
                eprintln!(
                    "business write {} not sent: {reason}",
                    command.id().as_str()
                );
                return WriteOutcome::NotSent(NotSentReason::InvalidValue);
            }
        };
        match self.run(given, command.timeout().duration()).await {
            Ok(outcome) => outcome,
            // Something was already written: whatever stopped later, the outcome is open.
            Err((_, true)) => WriteOutcome::Uncertain,
            Err((Stop::NotSent(reason), false)) => WriteOutcome::NotSent(reason),
            Err((Stop::Rejected(status), false)) => {
                WriteOutcome::Rejected(NativeStatus::new(u32::from(status)))
            }
            Err((Stop::Uncertain, false)) => WriteOutcome::Uncertain,
        }
    }
}
