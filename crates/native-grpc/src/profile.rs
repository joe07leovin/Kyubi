//! Bind profile data to the protobuf service discovered at runtime.
use crate::{Result, error::require};
use crate::{Transport, load_schema, method};
use prost_reflect::DescriptorPool;
use serde::Deserialize;
use serde_json::Value;
use std::{
    num::{NonZeroU64, NonZeroUsize},
    path::{Component, Path, PathBuf},
    time::Duration,
};
use tonic::transport::Channel;

/// A site's generic gRPC operations and message budgets.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// A reviewed .proto under the profile root. Omit to use server reflection.
    pub schema: Option<PathBuf>,
    /// Fully qualified service.
    pub service: String,
    /// Unary read method.
    pub read: String,
    /// Streaming read method.
    pub subscribe: String,
    /// Method selected by the write gateway.
    pub approved_write: String,
    /// Default input for the read operations.
    pub request: Value,
    /// Largest permitted inbound protobuf.
    pub incoming_bytes: NonZeroUsize,
    /// Largest permitted outbound protobuf.
    pub outgoing_bytes: NonZeroUsize,
    /// Deadline for opening and calling the method.
    pub timeout_ms: NonZeroU64,
}

/// Requested operation in the package.
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Operation {
    /// Unary snapshot.
    Read,
    /// Continuous server stream.
    Subscribe,
    /// Unary write invoked by the approved gateway.
    Write,
}

impl Profile {
    /// Load the local schema when selected. Only paths within the profile are accepted.
    pub fn local_schema(&self, root: &Path) -> Result<Option<DescriptorPool>> {
        let Some(relative) = &self.schema else {
            return Ok(None);
        };
        require(
            relative
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
            "invalid schema path",
        )?;
        let root = root.canonicalize()?;
        let file = root.join(relative).canonicalize()?;
        require(file.starts_with(&root), "schema path escapes the profile")?;
        Ok(Some(load_schema(&file, &[root])?))
    }

    /// Bind to a schema and a channel, checking method cardinality before network I/O.
    pub fn bind(
        &self,
        pool: &DescriptorPool,
        channel: Channel,
        op: Operation,
    ) -> Result<Transport> {
        require(
            self.approved_write != self.read && self.approved_write != self.subscribe,
            "write method also configured as read",
        )?;
        let name = match op {
            Operation::Read => &self.read,
            Operation::Subscribe => &self.subscribe,
            Operation::Write => &self.approved_write,
        };
        let desc = method(pool, &self.service, name)?;
        require(
            desc.is_server_streaming() == (op == Operation::Subscribe),
            "gRPC method has incompatible cardinality",
        )?;
        Transport::new(
            channel,
            desc,
            self.incoming_bytes.get(),
            self.outgoing_bytes.get(),
            Duration::from_millis(self.timeout_ms.get()),
        )
    }
}
