//! Independent clean-room FINS fixture; does not import the adapter's codec.
#![allow(dead_code, clippy::unwrap_used)]
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream, UdpSocket},
    task::JoinHandle,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    None,
    Drop,
    End,
    Close,
    WrongSid,
    Short,
    Unreadable,
}
#[derive(Debug, Clone)]
pub struct Read {
    pub code: u8,
    pub word: u16,
    pub bit: u8,
    pub count: u16,
    pub sid: u8,
}
pub struct State {
    pub reads: Mutex<Vec<Read>>,
    pub commands: Mutex<Vec<[u8; 2]>>,
    pub connections: AtomicUsize,
    pub remaining: AtomicUsize,
    pub fault: Fault,
}
pub struct Server {
    pub address: String,
    pub state: Arc<State>,
    task: JoinHandle<()>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}
pub enum Answer {
    Drop,
    Frames(Vec<Vec<u8>>),
}
fn response(request: &[u8], end: u16, data: &[u8]) -> Vec<u8> {
    let mut bytes = vec![
        0xc0,
        0,
        2,
        request[6],
        request[7],
        request[8],
        request[3],
        request[4],
        request[5],
        request[9],
        request[10],
        request[11],
    ];
    bytes.extend(end.to_be_bytes());
    bytes.extend(data);
    bytes
}
pub fn answer(state: &State, request: &[u8]) -> Answer {
    assert!(request.len() >= 12);
    assert_eq!(&request[..3], &[0x80, 0, 2]);
    let command = [request[10], request[11]];
    state.commands.lock().unwrap().push(command);
    match command {
        [5, 1] => {
            assert_eq!(&request[12..], &[0]);
            let mut data = vec![b' '; 40];
            data[..12].copy_from_slice(b"CJ2M-CPU SIM");
            data[20..24].copy_from_slice(b"2.00");
            Answer::Frames(vec![response(request, 0, &data)])
        }
        [6, 1] => Answer::Frames(vec![response(request, 0, &[0, 2])]),
        [1, 1] => {
            assert_eq!(request.len(), 18);
            let code = request[12];
            let word = u16::from_be_bytes([request[13], request[14]]);
            let bit = request[15];
            let count = u16::from_be_bytes([request[16], request[17]]);
            state.reads.lock().unwrap().push(Read {
                code,
                word,
                bit,
                count,
                sid: request[9],
            });
            let fault = take_fault(&state.remaining);
            if fault && matches!(state.fault, Fault::Drop | Fault::Close) {
                return Answer::Drop;
            }
            if fault && state.fault == Fault::End {
                return Answer::Frames(vec![response(request, 0x1103, &[])]);
            }
            let bit_access = matches!(code,0x30..=0x33|0x02|0x0a|0x20..=0x2f|0xe0..=0xe8);
            if state.fault == Fault::Unreadable
                && !bit_access
                && word <= 13
                && u32::from(word) + u32::from(count) > 13
            {
                return Answer::Frames(vec![response(request, 0x1103, &[])]);
            }
            let mut data = Vec::new();
            for index in 0..u32::from(count) {
                if bit_access {
                    data.push(((u32::from(word) * 16 + u32::from(bit) + index) % 2) as u8);
                } else {
                    data.extend(
                        ((u16::from(code) << 8) ^ word.wrapping_add(index as u16)).to_be_bytes(),
                    );
                }
            }
            if fault && state.fault == Fault::Short {
                data.pop();
            }
            let good = response(request, 0, &data);
            if fault && state.fault == Fault::WrongSid {
                let mut stale = good.clone();
                stale[9] = stale[9].wrapping_sub(1);
                Answer::Frames(vec![stale, good])
            } else {
                Answer::Frames(vec![good])
            }
        }
        _ => panic!("Non-read command reached FINS fixture: {command:?}"),
    }
}
async fn read_frame(stream: &mut TcpStream) -> std::io::Result<(u32, Vec<u8>)> {
    let mut prefix = [0; 8];
    stream.read_exact(&mut prefix).await?;
    if &prefix[..4] != b"FINS" {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let count = u32::from_be_bytes(prefix[4..].try_into().unwrap()) as usize;
    if !(8..=2020).contains(&count) {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; count];
    stream.read_exact(&mut body).await?;
    assert_eq!(&body[4..8], &[0, 0, 0, 0]);
    Ok((
        u32::from_be_bytes(body[..4].try_into().unwrap()),
        body[8..].to_vec(),
    ))
}
async fn write_frame(stream: &mut TcpStream, command: u32, data: &[u8]) -> std::io::Result<()> {
    let mut bytes = b"FINS".to_vec();
    bytes.extend(((data.len() + 8) as u32).to_be_bytes());
    bytes.extend(command.to_be_bytes());
    bytes.extend([0, 0, 0, 0]);
    bytes.extend(data);
    stream.write_all(&bytes).await
}
async fn tcp_session(mut stream: TcpStream, state: Arc<State>) -> std::io::Result<()> {
    let (command, node) = read_frame(&mut stream).await?;
    assert_eq!(command, 0);
    assert_eq!(node.len(), 4);
    let requested = u32::from_be_bytes(node.try_into().unwrap());
    let client = if requested == 0 { 10 } else { requested };
    let mut data = client.to_be_bytes().to_vec();
    data.extend(1u32.to_be_bytes());
    write_frame(&mut stream, 1, &data).await?;
    state.connections.fetch_add(1, Ordering::SeqCst);
    loop {
        let (command, request) = read_frame(&mut stream).await?;
        assert_eq!(command, 2);
        assert_eq!(u32::from(request[7]), client);
        assert_eq!(request[4], 1);
        match answer(&state, &request) {
            Answer::Drop => {
                if state.fault == Fault::Close {
                    return Ok(());
                }
            }
            Answer::Frames(frames) => {
                for frame in frames {
                    write_frame(&mut stream, 2, &frame).await?;
                }
            }
        }
    }
}
pub async fn start(tcp: bool, fault: Fault, after: usize) -> Server {
    start_at(tcp, fault, after, "127.0.0.1:0").await
}
pub async fn start_at(tcp: bool, fault: Fault, after: usize, address: &str) -> Server {
    let state = Arc::new(State {
        reads: Mutex::new(Vec::new()),
        commands: Mutex::new(Vec::new()),
        connections: AtomicUsize::new(0),
        remaining: AtomicUsize::new(after),
        fault,
    });
    let shared = state.clone();
    let (address, task) = if tcp {
        let listener = TcpListener::bind(address).await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let task = tokio::spawn(async move {
            let mut children = tokio::task::JoinSet::new();
            while let Ok((stream, _)) = listener.accept().await {
                let s = shared.clone();
                children.spawn(async move {
                    let _ = tcp_session(stream, s).await;
                });
            }
        });
        (address, task)
    } else {
        let socket = UdpSocket::bind(address).await.unwrap();
        let address = socket.local_addr().unwrap().to_string();
        let task = tokio::spawn(async move {
            let mut buffer = [0; 2013];
            loop {
                let (n, peer) = socket.recv_from(&mut buffer).await.unwrap();
                if let Answer::Frames(frames) = answer(&shared, &buffer[..n]) {
                    for frame in frames {
                        socket.send_to(&frame, peer).await.unwrap();
                    }
                }
            }
        });
        (address, task)
    };
    Server {
        address,
        state,
        task,
    }
}

fn take_fault(counter: &AtomicUsize) -> bool {
    let mut value = counter.load(Ordering::SeqCst);
    while value != 0 {
        match counter.compare_exchange_weak(value, value - 1, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return value == 1,
            Err(current) => value = current,
        }
    }
    false
}
