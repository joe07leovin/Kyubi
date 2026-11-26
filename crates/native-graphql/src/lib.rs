//! GraphQL messages for the shared HTTP and WebSocket transports.
mod error;
use error::require;
/// Protocol-specific result and errors.
pub use error::{Error, Result};
use graphql_parser::query::{Definition, OperationDefinition, parse_query};
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// A single named GraphQL document in reviewed profile data.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    /// Server operation name, also sent when selecting the operation.
    pub name: String,
    /// Site-defined GraphQL document.
    pub document: String,
}

/// The capability through which the host opened the adapter.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    /// HTTP read.
    Query,
    /// Approved HTTP write.
    Mutation,
    /// Live WebSocket read.
    Subscription,
}

impl Operation {
    /// Prepare one payload. Values from the template engine remain JSON variables.
    pub fn payload(&self, capability: Capability, variables: Map<String, Value>) -> Result<Value> {
        let document = parse_query::<String>(&self.document)
            .map_err(|_| Error::Invalid("invalid GraphQL document"))?;
        let mut matched = false;
        for definition in document.definitions {
            let Definition::Operation(op) = definition else {
                continue;
            };
            let (name, kind) = match op {
                OperationDefinition::Query(q) => (q.name, Capability::Query),
                OperationDefinition::Mutation(m) => (m.name, Capability::Mutation),
                OperationDefinition::Subscription(s) => (s.name, Capability::Subscription),
                OperationDefinition::SelectionSet(_) => {
                    return Err(Error::Invalid("expected a named operation"));
                }
            };
            if name.as_ref() == Some(&self.name) {
                require(
                    !matched && kind == capability,
                    "ambiguous or unauthorized operation",
                )?;
                matched = true;
            }
        }
        require(matched, "no matching operation in profile")?;
        Ok(json!({"query": self.document, "operationName": self.name, "variables": variables}))
    }
}

/// Extract a successful result for profile mapping or paging.
pub fn result_data(reply: &Value) -> Result<&Value> {
    if let Some(errors) = reply.get("errors") {
        require(
            errors.as_array().is_some_and(Vec::is_empty),
            "GraphQL reported errors",
        )?;
    }
    reply
        .get("data")
        .filter(|data| data.is_object())
        .ok_or(Error::Invalid("missing GraphQL data"))
}

/// One action on the graphql-transport-ws protocol.
#[derive(Debug, PartialEq)]
pub enum Action {
    /// Write a JSON control message through the WebSocket adapter.
    Send(Value),
    /// Deliver data through profile mapping.
    Data(Value),
    /// The operation ended.
    Complete,
    /// No application data.
    Idle,
}

/// A single subscription, reset after each successful WebSocket upgrade.
pub struct Subscription {
    id: String,
    payload: Value,
    phase: Phase,
}

#[derive(PartialEq)]
enum Phase {
    AwaitAck,
    Active,
    Ended,
}

impl Subscription {
    /// Create a session and the connection_init message for this socket.
    pub fn start(
        id: String,
        operation: &Operation,
        variables: Map<String, Value>,
        init: Map<String, Value>,
    ) -> Result<(Self, Value)> {
        require(!id.is_empty(), "missing subscription id")?;
        let payload = operation.payload(Capability::Subscription, variables)?;
        Ok((
            Self {
                id,
                payload,
                phase: Phase::AwaitAck,
            },
            json!({"type":"connection_init","payload":init}),
        ))
    }

    /// Advance the subscription from an incoming JSON frame.
    pub fn receive(&mut self, frame: Value) -> Result<Action> {
        require(self.phase != Phase::Ended, "subscription ended")?;
        match frame.get("type").and_then(Value::as_str) {
            Some("ping") => {
                let mut pong = json!({"type":"pong"});
                if let Some(payload) = frame.get("payload") {
                    pong["payload"] = payload.clone();
                }
                Ok(Action::Send(pong))
            }
            Some("pong") => Ok(Action::Idle),
            Some("connection_ack") if self.phase == Phase::AwaitAck => {
                self.phase = Phase::Active;
                Ok(Action::Send(
                    json!({"id": self.id, "type":"subscribe", "payload":self.payload}),
                ))
            }
            kind if self.phase == Phase::Active
                && frame.get("id").and_then(Value::as_str) == Some(self.id.as_str()) =>
            {
                match kind {
                    Some("next") => Ok(Action::Data(result_data(&frame["payload"])?.clone())),
                    Some("complete") => {
                        self.phase = Phase::Ended;
                        Ok(Action::Complete)
                    }
                    Some("error") => {
                        self.phase = Phase::Ended;
                        Err(Error::Invalid("subscription failed"))
                    }
                    _ => Err(Error::Invalid("unexpected subscription message")),
                }
            }
            _ => Err(Error::Invalid("unexpected subscription message")),
        }
    }
}

pub mod socket;

pub mod http;

pub mod installed;
