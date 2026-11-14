#![allow(dead_code, clippy::unwrap_used)]
//! Independent clean-room wire simulator: literal APCI/ASDU grammar, no adapter codec.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
    time::{Duration, sleep},
};
pub struct Server {
    pub address: String,
    pub starts: Arc<AtomicUsize>,
    pub interrogations: Arc<AtomicUsize>,
    pub task: JoinHandle<()>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}
#[derive(Clone, Copy)]
pub enum Mode {
    Live,
    UntimedLive,
    DropFirst,
    Silent,
    Unknown,
    UnknownUnselected,
    UnknownReconnect,
    Causes,
    Fragmented,
    NoStart,
    NoGi,
    Quiet,
}
pub async fn frame<S: AsyncRead + Unpin>(stream: &mut S) -> std::io::Result<Vec<u8>> {
    let mut head = [0; 2];
    stream.read_exact(&mut head).await?;
    if head[0] != 0x68 || head[1] < 4 {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; head[1] as usize];
    stream.read_exact(&mut body).await?;
    Ok(body)
}
async fn send<S: AsyncWrite + Unpin>(
    stream: &mut S,
    body: &[u8],
    fragmented: bool,
) -> std::io::Result<()> {
    let bytes = [&[0x68, body.len() as u8][..], body].concat();
    if fragmented {
        for b in bytes {
            stream.write_all(&[b]).await?;
            sleep(Duration::from_millis(2)).await;
        }
    } else {
        stream.write_all(&bytes).await?;
    }
    Ok(())
}
pub async fn information<S: AsyncWrite + Unpin>(
    stream: &mut S,
    send_seq: &mut u16,
    receive: u16,
    asdu: &[u8],
    fragmented: bool,
) -> std::io::Result<()> {
    let bytes = [
        &(*send_seq << 1).to_le_bytes()[..],
        &(receive << 1).to_le_bytes()[..],
        asdu,
    ]
    .concat();
    send(stream, &bytes, fragmented).await?;
    *send_seq = (*send_seq + 1) & 0x7fff;
    Ok(())
}
pub fn value(type_id: u8, cot: u8, ioa: u32, element: &[u8]) -> Vec<u8> {
    let mut a = vec![type_id, 1, cot, 0, 1, 0];
    a.extend(&ioa.to_le_bytes()[..3]);
    a.extend(element);
    a
}
pub fn gi(cot: u8) -> Vec<u8> {
    vec![100, 1, cot, 0, 1, 0, 0, 0, 0, 20]
}
pub async fn session<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    mode: Mode,
    first: bool,
    starts: Arc<AtomicUsize>,
    interrogations: Arc<AtomicUsize>,
) -> std::io::Result<()> {
    let start = frame(&mut stream).await?;
    assert_eq!(start, [7, 0, 0, 0]);
    starts.fetch_add(1, Ordering::SeqCst);
    if matches!(mode, Mode::NoStart) {
        sleep(Duration::from_secs(10)).await;
        return Ok(());
    }
    send(&mut stream, &[11, 0, 0, 0], false).await?;
    let request = frame(&mut stream).await?;
    assert_eq!(&request[4..], gi(6));
    interrogations.fetch_add(1, Ordering::SeqCst);
    if matches!(mode, Mode::Silent) {
        sleep(Duration::from_secs(10)).await;
        return Ok(());
    }
    let mut seq = 0;
    let mut receive = 1;
    if matches!(
        mode,
        Mode::Unknown | Mode::UnknownReconnect | Mode::UnknownUnselected
    ) {
        // End-of-initialisation and normalised-without-quality are not selectable.
        information(
            &mut stream,
            &mut seq,
            receive,
            &value(70, 4, 0, &[0]),
            false,
        )
        .await?;
        information(
            &mut stream,
            &mut seq,
            receive,
            &value(21, 20, 2, &[0, 0]),
            false,
        )
        .await?;
    }
    information(&mut stream, &mut seq, receive, &gi(7), false).await?;
    // Keep the dated unit-test fixture unchanged; the live smoke fixture uses
    // receive time so a new session is not pinned to an old device timestamp.
    let (type_id, element) = if matches!(mode, Mode::UntimedLive) {
        (1, vec![1]) // M_SP_NA, no device timestamp.
    } else {
        (32, vec![1, 0, 0, 0, 0, 0, 1, 1, 26]) // M_ST_TB, 2026-01-01 UTC.
    };
    information(
        &mut stream,
        &mut seq,
        receive,
        &value(type_id, 20, 1, &element),
        matches!(mode, Mode::Fragmented),
    )
    .await?;
    if !matches!(mode, Mode::NoGi) {
        information(&mut stream, &mut seq, receive, &gi(10), false).await?;
    }
    if matches!(
        mode,
        Mode::Unknown | Mode::UnknownReconnect | Mode::UnknownUnselected
    ) {
        information(
            &mut stream,
            &mut seq,
            receive,
            &[
                200,
                1,
                3,
                0,
                1,
                0,
                if matches!(mode, Mode::UnknownUnselected) {
                    2
                } else {
                    1
                },
                0,
                0,
                42,
            ],
            false,
        )
        .await?;
    }
    if matches!(mode, Mode::DropFirst | Mode::UnknownReconnect) && first {
        return Ok(());
    }
    if matches!(mode, Mode::Causes) {
        for cot in monitor_causes() {
            let mut element = element.clone();
            element[0] = cot;
            element[1] = if cot & 0x40 != 0 { 0x80 } else { 0 };
            information(
                &mut stream,
                &mut seq,
                receive,
                &value(32, cot, 1, &element),
                false,
            )
            .await?;
        }
    }
    if matches!(mode, Mode::Quiet) {
        sleep(Duration::from_secs(10)).await;
        return Ok(());
    }
    let (mut reader, mut writer) = tokio::io::split(stream);
    let mut acknowledged = 0u16;
    loop {
        // Keep the same pending frame future while publishing ticks occur.
        // read_exact must not be cancelled after consuming just a header.
        let bytes = {
            let reading = frame(&mut reader);
            tokio::pin!(reading);
            loop {
                tokio::select! {
                    bytes=&mut reading=>break bytes?,
                    ()=sleep(Duration::from_millis(20)), if (seq.wrapping_sub(acknowledged)&0x7fff)<12=>{information(&mut writer,&mut seq,receive,&value(type_id,3,1,&element),false).await?;},
                }
            }
        };
        match bytes[0] {
            0x43 => send(&mut writer, &[0x83, 0, 0, 0], false).await?,
            0x13 => {
                send(&mut writer, &[0x23, 0, 0, 0], false).await?;
                return Ok(());
            }
            1 => {
                acknowledged = u16::from_le_bytes([bytes[2], bytes[3]]) >> 1;
            }
            _ if bytes[0] & 1 == 0 => {
                receive = (u16::from_le_bytes([bytes[0], bytes[1]]) >> 1) + 1;
                acknowledged = u16::from_le_bytes([bytes[2], bytes[3]]) >> 1;
            }
            _ => {}
        }
    }
}
pub fn monitor_causes() -> Vec<u8> {
    [
        vec![1, 2, 3, 5, 20],
        (21..=36).collect(),
        vec![0x81, 0x43, 0xc5],
    ]
    .concat()
}
pub async fn start(mode: Mode) -> Server {
    start_at(mode, "127.0.0.1:0").await
}
pub async fn start_at(mode: Mode, address: &str) -> Server {
    let listener = TcpListener::bind(address).await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let starts = Arc::new(AtomicUsize::new(0));
    let interrogations = Arc::new(AtomicUsize::new(0));
    let s = starts.clone();
    let i = interrogations.clone();
    let task = tokio::spawn(async move {
        let mut first = true;
        let mut children = tokio::task::JoinSet::new();
        while let Ok((socket, _)) = listener.accept().await {
            let s = s.clone();
            let i = i.clone();
            let f = first;
            first = false;
            children.spawn(async move {
                let _ = session(socket, mode, f, s, i).await;
            });
        }
    });
    Server {
        address,
        starts,
        interrogations,
        task,
    }
}
