use crate::{
    codec::{self, Command, Header},
    point::Block,
    settings::Settings,
};
use std::{
    io,
    net::{Ipv4Addr, SocketAddrV4},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, UdpSocket},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Error {
    #[error("FINS request timed out")]
    Timeout,
    #[error("FINS transport disconnected")]
    Disconnected,
    #[error("FINS response representation rejected")]
    Protocol,
    #[error("FINS request refused with end code {0:04x}")]
    End(u16),
}
impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Self::Disconnected
    }
}
impl From<codec::Error> for Error {
    fn from(e: codec::Error) -> Self {
        match e {
            codec::Error::End(code) => Self::End(code),
            _ => Self::Protocol,
        }
    }
}
enum Socket {
    Udp(UdpSocket),
    Tcp(TcpStream),
}
pub(crate) struct Session {
    settings: Settings,
    socket: Option<Socket>,
    source: u8,
    destination: u8,
    sid: u8,
}
impl Session {
    pub fn disconnect(&mut self) {
        self.socket = None;
    }
    pub fn new(settings: Settings) -> Self {
        Self {
            source: settings.sa1,
            destination: settings.destination(),
            settings,
            socket: None,
            sid: 0,
        }
    }
    async fn establish(&mut self) -> Result<(), Error> {
        if self.settings.tcp {
            let mut stream = TcpStream::connect(self.settings.endpoint).await?;
            stream.set_nodelay(true)?;
            let frame = codec::tcp_frame(0, &u32::from(self.settings.sa1).to_be_bytes())?;
            stream.write_all(&frame).await?;
            let data = read_tcp(&mut stream, 1).await?;
            if data.len() != 8 {
                return Err(Error::Protocol);
            }
            let source = u32::from_be_bytes(data[..4].try_into().map_err(|_| Error::Protocol)?);
            let dest = u32::from_be_bytes(data[4..].try_into().map_err(|_| Error::Protocol)?);
            if !(1..=u32::from(codec::NODE_MAX)).contains(&source)
                || !(1..=u32::from(codec::NODE_MAX)).contains(&dest)
                || self.settings.sa1 != 0 && source != u32::from(self.settings.sa1)
                || self
                    .settings
                    .da1
                    .is_some_and(|node| dest != u32::from(node))
            {
                return Err(Error::Protocol);
            }
            self.source = source as u8;
            self.destination = dest as u8;
            self.socket = Some(Socket::Tcp(stream));
        } else {
            let socket = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).await?;
            socket.connect(self.settings.endpoint).await?;
            self.source = if self.settings.sa1 == 0 {
                match socket.local_addr()?.ip() {
                    std::net::IpAddr::V4(ip) => ip.octets()[3],
                    _ => return Err(Error::Protocol),
                }
            } else {
                self.settings.sa1
            };
            if !(1..=codec::NODE_MAX).contains(&self.source) {
                return Err(Error::Protocol);
            }
            self.socket = Some(Socket::Udp(socket));
        }
        Ok(())
    }
    async fn attempt(&mut self, command: Command, parameters: &[u8]) -> Result<Vec<u8>, Error> {
        if self.socket.is_none() {
            self.establish().await?;
        }
        self.sid = self.sid.wrapping_add(1);
        let header = Header {
            icf: 0x80,
            rsv: 0,
            gct: codec::GATEWAYS,
            dna: self.settings.dna,
            da1: self.destination,
            da2: self.settings.da2,
            sna: self.settings.sna,
            sa1: self.source,
            sa2: 0,
            sid: self.sid,
        };
        let request = codec::request(header, command, parameters)?;
        match self.socket.as_mut().ok_or(Error::Disconnected)? {
            Socket::Udp(socket) => {
                if socket.send(&request).await? != request.len() {
                    return Err(Error::Disconnected);
                }
                let mut buffer = [0u8; codec::MAX_FRAME + 1];
                loop {
                    let count = socket.recv(&mut buffer).await?;
                    match codec::response(&buffer[..count], header, command) {
                        Err(codec::Error::Correlation) => continue,
                        result => return Ok(result?.to_vec()),
                    }
                }
            }
            Socket::Tcp(stream) => {
                stream.write_all(&codec::tcp_frame(2, &request)?).await?;
                loop {
                    let data = read_tcp(stream, 2).await?;
                    match codec::response(&data, header, command) {
                        Err(codec::Error::Correlation) => continue,
                        result => return Ok(result?.to_vec()),
                    }
                }
            }
        }
    }
    pub async fn request(&mut self, command: Command, parameters: &[u8]) -> Result<Vec<u8>, Error> {
        for attempt in 0..=self.settings.retries {
            let timeout = self.settings.timeout;
            let result = tokio::time::timeout(timeout, self.attempt(command, parameters))
                .await
                .unwrap_or(Err(Error::Timeout));
            match result {
                Ok(data) => return Ok(data),
                Err(error) => {
                    self.disconnect();
                    if error != Error::Timeout || attempt == self.settings.retries {
                        return Err(error);
                    }
                }
            }
        }
        Err(Error::Timeout)
    }
    pub async fn memory(&mut self, block: Block) -> Result<Vec<u8>, Error> {
        let data = self.request(Command::Memory, &block.parameters()).await?;
        if data.len() != usize::from(block.count) * block.bytes_per_unit()
            || block.bit && data.iter().any(|b| *b > 1)
        {
            return Err(Error::Protocol);
        }
        Ok(data)
    }
}
async fn read_tcp(stream: &mut TcpStream, command: u32) -> Result<Vec<u8>, Error> {
    let mut prefix = [0; codec::TCP_PREFIX];
    stream.read_exact(&mut prefix).await?;
    let mut bytes = vec![0; codec::tcp_length(&prefix)?];
    stream.read_exact(&mut bytes).await?;
    Ok(codec::tcp_data(&bytes, command)?.to_vec())
}
