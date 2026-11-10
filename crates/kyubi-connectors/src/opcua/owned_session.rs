//! Owned read-only session and its driver, for independent package operations.
//! Reuses the existing session connection/close budgets and event stream.
use super::{OpcUaDevice, ReadOnlySession, SessionEvents};
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub(super) enum Error {
    #[error(transparent)]
    Session(#[from] super::SessionError),
    #[error("read-only session did not connect within its declared deadline")]
    ConnectDeadline,
    #[error("read-only session driver failed during close")]
    DriverClose,
    #[error("read-only session driver exceeded its close deadline")]
    CloseDeadline,
}
use futures_core::Stream;
use kyubi_core::EdgeId;
use opcua::client::SessionPollResult;
use std::{future::poll_fn, pin::Pin, time::Duration};
use tokio::{sync::watch, task::JoinHandle};

#[derive(Clone, Copy, Debug)]
enum State {
    Connecting,
    Connected(u64),
    Down,
    Ended,
}

pub(super) struct OwnedSession {
    pub session: ReadOnlySession,
    driver: Option<JoinHandle<()>>,
    state: watch::Receiver<State>,
    close_timeout: Duration,
}
impl OwnedSession {
    pub async fn connect(device: &OpcUaDevice, edge: &EdgeId) -> Result<Self> {
        let (session, events) = ReadOnlySession::connect(device, edge).await?;
        let (sender, state) = watch::channel(State::Connecting);
        let driver = tokio::spawn(poll(events, sender));
        // Install the abort-on-drop owner before the first wait. Cancelling an
        // open must not detach the session's event task.
        let mut owned = Self {
            session,
            driver: Some(driver),
            state,
            close_timeout: device.timeouts.close,
        };
        let connected = tokio::time::timeout(device.timeouts.session, async {
            owned
                .state
                .wait_for(|s| matches!(s, State::Connected(_) | State::Ended))
                .await
                .map(|state| *state)
        })
        .await;
        let ready = matches!(connected, Ok(Ok(State::Connected(_))));
        if !ready {
            let _ = owned.close().await;
            return Err(Error::ConnectDeadline);
        }
        Ok(owned)
    }
    /// A continuation cannot cross an ended or re-established server session.
    pub fn epoch(&self) -> Option<u64> {
        match *self.state.borrow() {
            State::Connected(epoch) => Some(epoch),
            _ => None,
        }
    }
    pub async fn close(mut self) -> Result<()> {
        let closed = self.session.close().await;
        // Keep the driver in its drop owner throughout the wait as well.
        if let Some(driver) = self.driver.as_mut() {
            match tokio::time::timeout(self.close_timeout, &mut *driver).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => return Err(Error::DriverClose),
                Err(_) => {
                    driver.abort();
                    let _ = (&mut *driver).await;
                    return Err(Error::CloseDeadline);
                }
            }
        }
        closed.map_err(Error::from)
    }
}
impl Drop for OwnedSession {
    fn drop(&mut self) {
        if let Some(driver) = &self.driver {
            driver.abort();
        }
    }
}
async fn poll(mut events: SessionEvents, sender: watch::Sender<State>) {
    let mut epoch = 0_u64; // Session-local identity, never wraps or reuses.
    while let Some(event) = poll_fn(|cx| Pin::new(&mut events).poll_next(cx)).await {
        match event {
            Ok(SessionPollResult::Reconnected(_)) => {
                let Some(next) = epoch.checked_add(1) else {
                    break;
                };
                epoch = next;
                sender.send_replace(State::Connected(epoch));
            }
            Ok(SessionPollResult::ConnectionLost(_))
            | Ok(SessionPollResult::ReconnectFailed(_))
            | Err(_) => {
                sender.send_replace(State::Down);
            }
            _ => {}
        }
    }
    sender.send_replace(State::Ended);
}
