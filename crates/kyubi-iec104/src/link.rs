use crate::{
    codec::{self, Frame},
    settings::Settings,
    tls::{self, Socket},
};
use kyubi_adapter_contract::{adapter_source::SourceNotice, configuration::SecurityPolicy};
use kyubi_core::GapCause;
use std::{collections::VecDeque, path::Path, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::Instant,
};

#[derive(Debug)]
pub(crate) struct Lost(pub GapCause);
impl From<codec::Invalid> for Lost {
    fn from(_: codec::Invalid) -> Self {
        Self(GapCause::Disconnected)
    }
}
pub(crate) enum Packet {
    Asdu(codec::Asdu),
    Idle,
    Stopped,
}
pub(crate) struct Link {
    socket: Socket,
    settings: Settings,
    send: u16,
    receive: u16,
    acknowledged: u16,
    pending: VecDeque<Instant>,
    unacked: u16,
    ack_due: Option<Instant>,
    test_due: Option<Instant>,
    stop_due: Option<Instant>,
    last_activity: Instant,
    buffer: [u8; codec::MAX_APDU],
    used: usize,
}
impl Link {
    pub async fn open(
        settings: &Settings,
        index: usize,
        directory: &Path,
        security: SecurityPolicy,
    ) -> Result<(Self, Vec<SourceNotice>), tls::Failure> {
        let (socket, notices) = tls::connect(settings, index, directory, security).await?;
        let mut link = Self {
            socket,
            settings: settings.clone(),
            send: 0,
            receive: 0,
            acknowledged: 0,
            pending: VecDeque::new(),
            unacked: 0,
            ack_due: None,
            test_due: None,
            stop_due: None,
            last_activity: Instant::now(),
            buffer: [0; codec::MAX_APDU],
            used: 0,
        };
        link.write(Frame::U(codec::START_ACT))
            .await
            .map_err(|_| kyubi_adapter_contract::adapter_source::SourceFailure::Disconnected)?;
        let deadline = Instant::now() + settings.t1;
        loop {
            match link.frame(deadline).await {
                Ok(Some(Frame::U(codec::START_CON))) => break,
                Ok(Some(Frame::U(codec::TEST_ACT))) => {
                    link.write(Frame::U(codec::TEST_CON)).await.map_err(|_| {
                        kyubi_adapter_contract::adapter_source::SourceFailure::Disconnected
                    })?
                }
                Ok(None) => {
                    return Err(tls::Failure {
                        reason: kyubi_adapter_contract::adapter_source::SourceFailure::Disconnected,
                        gap: GapCause::Silence,
                        notices: vec![],
                    });
                }
                _ => {
                    return Err(
                        kyubi_adapter_contract::adapter_source::SourceFailure::Disconnected.into(),
                    );
                }
            }
        }
        link.send_i(codec::interrogation(settings.casdu, codec::ACTIVATION))
            .await
            .map_err(|_| kyubi_adapter_contract::adapter_source::SourceFailure::Disconnected)?;
        Ok((link, notices))
    }
    async fn write(&mut self, frame: Frame) -> Result<(), Lost> {
        let bytes = frame.encode()?;
        tokio::time::timeout(self.settings.t1, self.socket.write_all(&bytes))
            .await
            .map_err(|_| Lost(GapCause::Silence))?
            .map_err(|_| Lost(GapCause::Disconnected))?;
        // t3 is receive-idleness, so sending probes/ACKs must not postpone it.
        Ok(())
    }
    async fn send_i(&mut self, asdu: Vec<u8>) -> Result<(), Lost> {
        if self.pending.len() >= self.settings.k {
            return Err(Lost(GapCause::Silence));
        }
        self.write(Frame::I {
            send: self.send,
            receive: self.receive,
            asdu,
        })
        .await?;
        self.send = (self.send + 1) & codec::SEQUENCE_MASK;
        self.pending.push_back(Instant::now());
        self.unacked = 0;
        self.ack_due = None;
        Ok(())
    }
    fn ack(&mut self, n: u16) -> Result<(), Lost> {
        let count = usize::from(n.wrapping_sub(self.acknowledged) & codec::SEQUENCE_MASK);
        if count > self.pending.len() {
            return Err(Lost(GapCause::Disconnected));
        }
        for _ in 0..count {
            self.pending.pop_front();
        }
        self.acknowledged = n;
        Ok(())
    }
    /// read() is cancellation safe. Header/body progress survives every idle host pull.
    async fn frame(&mut self, deadline: Instant) -> Result<Option<Frame>, Lost> {
        loop {
            if Instant::now() >= deadline {
                return Ok(None);
            }
            let wanted = if self.used < 2 {
                2
            } else {
                let length = usize::from(self.buffer[1]);
                if self.buffer[0] != codec::START
                    || !(codec::CONTROL..=codec::MAX_BODY).contains(&length)
                {
                    return Err(Lost(GapCause::Disconnected));
                }
                length + 2
            };
            if self.used == wanted && self.used >= 2 + codec::CONTROL {
                let f = Frame::decode(&self.buffer[2..wanted])?;
                self.used = 0;
                self.last_activity = Instant::now();
                return Ok(Some(f));
            }
            let count = tokio::select! {
                value=self.socket.read(&mut self.buffer[self.used..wanted])=>value.map_err(|_|Lost(GapCause::Disconnected))?,
                ()=tokio::time::sleep_until(deadline)=>return Ok(None),
            };
            if count == 0 {
                return Err(Lost(GapCause::Disconnected));
            }
            self.used += count;
        }
    }
    pub async fn request_stop(&mut self) -> Result<(), Lost> {
        self.write(Frame::U(codec::STOP_ACT)).await?;
        self.stop_due = Some(Instant::now() + self.settings.t1);
        Ok(())
    }
    pub async fn next(&mut self, until: Instant) -> Result<Packet, Lost> {
        loop {
            let now = Instant::now();
            if self
                .pending
                .front()
                .is_some_and(|v| now >= *v + self.settings.t1)
                || self.test_due.is_some_and(|v| now >= v)
                || self.stop_due.is_some_and(|v| now >= v)
            {
                return Err(Lost(GapCause::Silence));
            }
            if self.ack_due.is_some_and(|v| now >= v) {
                self.write(Frame::S(self.receive)).await?;
                self.unacked = 0;
                self.ack_due = None;
            }
            if self.test_due.is_none()
                && self.stop_due.is_none()
                && now >= self.last_activity + self.settings.t3
            {
                self.write(Frame::U(codec::TEST_ACT)).await?;
                self.test_due = Some(Instant::now() + self.settings.t1);
            }
            let mut deadline = until;
            for d in [
                self.pending.front().map(|v| *v + self.settings.t1),
                self.test_due,
                self.stop_due,
                self.ack_due,
                if self.test_due.is_none() && self.stop_due.is_none() {
                    Some(self.last_activity + self.settings.t3)
                } else {
                    None
                },
            ]
            .into_iter()
            .flatten()
            {
                deadline = deadline.min(d);
            }
            let Some(frame) = self.frame(deadline).await? else {
                if Instant::now() >= until {
                    return Ok(Packet::Idle);
                } else {
                    continue;
                }
            };
            match frame {
                Frame::S(n) => self.ack(n)?,
                Frame::U(codec::TEST_ACT) => self.write(Frame::U(codec::TEST_CON)).await?,
                Frame::U(codec::TEST_CON) => {
                    if self.test_due.take().is_none() {
                        return Err(Lost(GapCause::Disconnected));
                    }
                }
                Frame::U(codec::STOP_CON) if self.stop_due.is_some() => return Ok(Packet::Stopped),
                Frame::U(codec::STOP_ACT) => {
                    self.write(Frame::U(codec::STOP_CON)).await?;
                    return Err(Lost(GapCause::Disconnected));
                }
                Frame::U(_) => return Err(Lost(GapCause::Disconnected)),
                Frame::I {
                    send,
                    receive,
                    asdu,
                } => {
                    self.ack(receive)?;
                    if send != self.receive {
                        return Err(Lost(GapCause::Disconnected));
                    }
                    self.receive = (self.receive + 1) & codec::SEQUENCE_MASK;
                    self.unacked += 1;
                    self.ack_due
                        .get_or_insert(Instant::now() + self.settings.t2);
                    if self.unacked >= self.settings.w {
                        self.write(Frame::S(self.receive)).await?;
                        self.unacked = 0;
                        self.ack_due = None;
                    }
                    return Ok(Packet::Asdu(codec::asdu(&asdu, self.settings.offset)?));
                }
            }
        }
    }
    pub async fn stop(&mut self) -> Result<(), Lost> {
        self.request_stop().await?;
        let deadline = Instant::now() + self.settings.t1;
        loop {
            match self.next(deadline).await? {
                Packet::Stopped => return Ok(()),
                Packet::Idle => return Err(Lost(GapCause::Silence)),
                _ => {}
            }
        }
    }
}

// No reconnect, queue or timer state lives outside this adapter.
pub(crate) fn delay(duration: Duration) -> Instant {
    Instant::now() + duration
}
