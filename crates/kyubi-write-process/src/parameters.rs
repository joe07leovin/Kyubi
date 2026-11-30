//! Bind a parameter-based package operation to the gateway's native write port.
use kyubi_adapter_contract::adapter_write::{WireNotSent, WireOutcome};
use kyubi_command_contract::write::{Fencing, NativeWrite, WriteDriver, WriteOutcome};
use kyubi_core::{BoxFuture, SourceChannel};
use std::time::Duration;

/// A single attempt using sealed command parameters and the remaining deadline.
pub trait ParameterWriter: Send {
    /// A lost reply must be reported as uncertain.
    fn attempt<'a>(
        &'a mut self,
        parameters: &'a [u8],
        timeout: Duration,
    ) -> BoxFuture<'a, WireOutcome>;
}

/// A package writer that owns only the target opened by the gateway.
pub struct Bound<W> {
    target: SourceChannel,
    writer: W,
}
impl<W: ParameterWriter> Bound<W> {
    /// Bind the operation to its exact source address and encoding.
    pub fn new(target: SourceChannel, writer: W) -> Self {
        Self { target, writer }
    }
}
impl<W: ParameterWriter> WriteDriver for Bound<W> {
    fn write<'a>(&'a mut self, command: &'a NativeWrite) -> BoxFuture<'a, WriteOutcome> {
        Box::pin(async move {
            let outcome = if command.target() != &self.target {
                WireOutcome::NotSent(WireNotSent::UnsupportedTarget)
            } else {
                self.writer
                    .attempt(command.parameters(), command.timeout().duration())
                    .await
            };
            crate::from_wire(outcome)
        })
    }
    fn fencing(&self) -> Fencing {
        Fencing::Unfenced {
            reason: "a business system's record carries no fence form".into(),
        }
    }
}
