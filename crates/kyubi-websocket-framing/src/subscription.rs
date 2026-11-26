//! One pull-driven subscription. The caller reconnects through shared retry and auth policy.
use crate::{Error, Result, error::require};
use crate::{Event, Limits, receive, send};
use serde_json::Value;
use std::{
    io::{Read, Write},
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};

/// Change detection for one configured subscription and one logical channel.
#[derive(Default)]
pub struct Changes {
    previous: Option<Event>,
}

impl Changes {
    /// Commit the last accepted value only after the downstream consumer accepts it.
    pub fn deliver(
        &mut self,
        event: Event,
        accept: impl FnOnce(&Event) -> Result<()>,
    ) -> Result<()> {
        require(
            matches!(event, Event::Json(_) | Event::Binary(_)),
            "expected a data event",
        )?;
        if self.previous.as_ref() != Some(&event) {
            accept(&event)?;
            self.previous = Some(event);
        }
        Ok(())
    }
}

/// One socket generation. Reopening always sends the subscription again.
pub struct Session<S> {
    socket: WebSocket<S>,
    limits: Limits,
    interval: Duration,
    timeout: Duration,
    next_ping: Instant,
    pong_due: Option<Instant>,
}

impl<S: Read + Write> Session<S> {
    /// Open with a read timeout on the underlying stream shorter than the heartbeat interval.
    pub fn subscribe(
        mut socket: WebSocket<S>,
        message: &Value,
        limits: &Limits,
        interval: Duration,
        timeout: Duration,
        now: Instant,
    ) -> Result<Self> {
        require(
            !interval.is_zero() && !timeout.is_zero(),
            "invalid heartbeat timing",
        )?;
        let next_ping = now
            .checked_add(interval)
            .ok_or(Error::Invalid("heartbeat interval exceeds clock range"))?;
        send(
            &mut socket,
            Message::text(serde_json::to_string(message)?),
            limits,
        )?;
        Ok(Self {
            socket,
            limits: limits.clone(),
            interval,
            timeout,
            next_ping,
            pong_due: None,
        })
    }

    /// Send an application JSON message through the current socket.
    pub fn send_json(&mut self, message: &Value) -> Result<()> {
        send(
            &mut self.socket,
            Message::text(serde_json::to_string(message)?),
            &self.limits,
        )
    }

    /// Send a heartbeat when due. Missing its pong terminates this generation.
    pub fn heartbeat(&mut self, now: Instant) -> Result<()> {
        require(
            self.pong_due.is_none_or(|due| now < due),
            "WebSocket heartbeat timed out",
        )?;
        if self.pong_due.is_none() && now >= self.next_ping {
            self.pong_due = Some(
                now.checked_add(self.timeout)
                    .ok_or(Error::Invalid("heartbeat timeout exceeds clock range"))?,
            );
            self.next_ping = now
                .checked_add(self.interval)
                .ok_or(Error::Invalid("heartbeat interval exceeds clock range"))?;
            self.socket.send(Message::Ping(Default::default()))?;
        }
        Ok(())
    }

    /// Poll once. The socket's read timeout lets an idle subscriber service its heartbeat.
    pub fn poll(&mut self) -> Result<Option<Event>> {
        self.heartbeat(Instant::now())?;
        match receive(&mut self.socket) {
            Ok(event @ (Event::Json(_) | Event::Binary(_))) => Ok(Some(event)),
            Ok(Event::Closed) => Err(Error::Invalid("peer closed WebSocket subscription")),
            Ok(Event::Pong(bytes)) if bytes.is_empty() => {
                self.pong_due = None;
                Ok(None)
            }
            Ok(_) => Ok(None),
            Err(Error::Socket(error))
                if {
                    let err = error.as_ref();
                    matches!(err, tungstenite::Error::Io(io) if matches!(io.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut))
                } =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}
