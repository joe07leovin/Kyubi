//! Admission belongs to the socket lifetime, including incomplete HTTP headers.
use std::{
    io,
    net::SocketAddr,
    num::{NonZeroU64, NonZeroUsize},
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
    sync::{OwnedSemaphorePermit, Semaphore, watch},
};
pub struct Bounded {
    socket: TcpListener,
    slots: Arc<Semaphore>,
    retry: Duration,
    stop: watch::Receiver<bool>,
}
impl Bounded {
    pub fn new(
        socket: TcpListener,
        slots: NonZeroUsize,
        retry: NonZeroU64,
        stop: watch::Receiver<bool>,
    ) -> Self {
        Self {
            socket,
            slots: Arc::new(Semaphore::new(slots.get())),
            retry: Duration::from_millis(retry.get()),
            stop,
        }
    }
}
pub struct Connection {
    socket: TcpStream,
    _permit: OwnedSemaphorePermit,
    stopped: Pin<Box<dyn Future<Output = ()> + Send>>,
    closing: bool,
}
impl axum::serve::Listener for Bounded {
    type Io = Connection;
    type Addr = SocketAddr;
    async fn accept(&mut self) -> (Connection, SocketAddr) {
        loop {
            let permit = match self.slots.clone().acquire_owned().await {
                Ok(p) => p,
                Err(_) => std::future::pending().await,
            };
            match self.socket.accept().await {
                Ok((socket, addr)) => {
                    let mut stop = self.stop.clone();
                    let stopped = Box::pin(async move {
                        let _ = stop.wait_for(|v| *v).await;
                    });
                    return (
                        Connection {
                            socket,
                            _permit: permit,
                            stopped,
                            closing: false,
                        },
                        addr,
                    );
                }
                Err(_) => tokio::time::sleep(self.retry).await,
            }
        }
    }
    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }
}
impl Connection {
    fn cancelled(&mut self, cx: &mut Context<'_>) -> bool {
        if !self.closing && self.stopped.as_mut().poll(cx).is_ready() {
            self.closing = true;
        }
        self.closing
    }
}
impl AsyncRead for Connection {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.cancelled(cx) {
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.socket).poll_read(cx, buf)
    }
}
impl AsyncWrite for Connection {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.cancelled(cx) {
            return Poll::Ready(Err(io::Error::from(io::ErrorKind::BrokenPipe)));
        }
        Pin::new(&mut self.socket).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.socket).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.socket).poll_shutdown(cx)
    }
}
