//! The Modbus TCP write driver against a tiny Modbus TCP device in this test (FC05, FC06,
//! FC16, exceptions for an unknown address): each datatype goes out as the right function and
//! registers, a refusal is `Rejected` with its code, a device that is down is `NotConnected`, one
//! that stays silent is `Uncertain`, and nothing is sent twice.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_adapter_contract::adapter_write::DriverOpen;
use kyubi_command_contract::command::{CommandId, CommandRequest, value};
use kyubi_command_contract::write::{
    NativeWrite, NotSentReason, WriteDriver, WriteOutcome, WriteTimeout,
};
use kyubi_core::{ChannelAddress, PayloadEncoding, SourceChannel};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// What the device holds, and how many requests it received.
#[derive(Default)]
struct Memory {
    coils: BTreeMap<u16, bool>,
    registers: BTreeMap<u16, u16>,
    requests: usize,
}

/// A Modbus TCP device holding 100 coils and 100 registers; it answers nothing when silent.
async fn device(silent: bool) -> (u16, Arc<Mutex<Memory>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let memory = Arc::new(Mutex::new(Memory::default()));
    let held = memory.clone();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let held = held.clone();
            tokio::spawn(async move {
                let mut header = [0_u8; 7];
                if stream.read_exact(&mut header).await.is_err() {
                    return;
                }
                let length = usize::from(u16::from_be_bytes([header[4], header[5]]));
                let mut pdu = vec![0; length - 1];
                stream.read_exact(&mut pdu).await.unwrap();
                held.lock().unwrap().requests += 1;
                if silent {
                    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                    return;
                }
                let at = u16::from_be_bytes([pdu[1], pdu[2]]);
                let reply: Vec<u8> = {
                    let mut memory = held.lock().unwrap();
                    match pdu[0] {
                        0x05 if at < 100 => {
                            memory.coils.insert(at, pdu[3] == 0xFF);
                            pdu.clone()
                        }
                        0x06 if at < 100 => {
                            memory
                                .registers
                                .insert(at, u16::from_be_bytes([pdu[3], pdu[4]]));
                            pdu.clone()
                        }
                        0x10 if at < 100 => {
                            let count = u16::from_be_bytes([pdu[3], pdu[4]]);
                            for i in 0..count {
                                let j = 6 + 2 * usize::from(i);
                                memory
                                    .registers
                                    .insert(at + i, u16::from_be_bytes([pdu[j], pdu[j + 1]]));
                            }
                            pdu[..5].to_vec()
                        }
                        code => vec![code | 0x80, 0x02],
                    }
                };
                let mut answer = header[..4].to_vec();
                answer.extend(u16::try_from(reply.len() + 1).unwrap().to_be_bytes());
                answer.push(header[6]);
                answer.extend(reply);
                stream.write_all(&answer).await.unwrap();
            });
        }
    });
    (port, memory)
}

fn target(address: &str, encoding: PayloadEncoding) -> SourceChannel {
    SourceChannel {
        device: kyubi_core::DeviceId::new("plc-1").unwrap(),
        adapter: "modbus-tcp".into(),
        address: ChannelAddress::new(address).unwrap(),
        encoding,
    }
}

fn driver(
    port: u16,
    channel: &SourceChannel,
    document: &str,
) -> native_modbus_write::ModbusWriteDriver {
    native_modbus_write::open(
        channel.clone(),
        &DriverOpen {
            device: "plc-1".into(),
            address: channel.address.to_string(),
            endpoint: format!("127.0.0.1:{port}"),
            state: String::new(),
            acknowledge_insecure: true,
            document: Some(document.into()),
            saved: None,
            encoding: None,
            secrets: Default::default(),
        },
    )
    .unwrap()
    .0
}

fn command(channel: &SourceChannel, n: f64) -> NativeWrite {
    let fixture = kyubi_command_contract::testing::request("m-1");
    let request = CommandRequest::new(
        CommandId::new("m-1").unwrap(),
        channel.clone(),
        value::from_number(channel.encoding, n).unwrap(),
        fixture.context().clone(),
    )
    .unwrap();
    NativeWrite::from_request(&request, WriteTimeout::from_millis(1_000).unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn each_datatype_goes_out_as_its_function_and_registers() {
    let (port, memory) = device(false).await;
    let speed = target("4x00010:INT", PayloadEncoding::I16Be);
    let outcome = driver(port, &speed, "").write(&command(&speed, -5.0)).await;
    assert!(matches!(outcome, WriteOutcome::Accepted(_)), "{outcome:?}");
    let temp = target("holding-register:20:REAL", PayloadEncoding::F32Be);
    let outcome = driver(port, &temp, "").write(&command(&temp, 21.5)).await;
    assert!(matches!(outcome, WriteOutcome::Accepted(_)), "{outcome:?}");
    let little = target("4x00030:REAL", PayloadEncoding::F32Be);
    let outcome = driver(port, &little, "[modbus_write]\nword_order = 'little'\n")
        .write(&command(&little, 21.5))
        .await;
    assert!(matches!(outcome, WriteOutcome::Accepted(_)), "{outcome:?}");
    let enable = target("0x00005", PayloadEncoding::Bool);
    let outcome = driver(port, &enable, "")
        .write(&command(&enable, 1.0))
        .await;
    assert!(matches!(outcome, WriteOutcome::Accepted(_)), "{outcome:?}");
    let memory = memory.lock().unwrap();
    // 1-based addresses, as the reader's.
    assert_eq!(memory.registers[&9], (-5_i16).cast_unsigned());
    let words = 21.5_f32.to_bits();
    assert_eq!(
        (memory.registers[&19], memory.registers[&20]),
        ((words >> 16) as u16, words as u16)
    );
    assert_eq!(
        (memory.registers[&29], memory.registers[&30]),
        (words as u16, (words >> 16) as u16)
    );
    assert!(memory.coils[&4]);
    assert_eq!(memory.requests, 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_a_down_device_and_a_silent_one_are_told_apart_and_never_retried() {
    let (port, memory) = device(false).await;
    let far = target("4x00500", PayloadEncoding::U16Be);
    let outcome = driver(port, &far, "").write(&command(&far, 7.0)).await;
    assert!(
        matches!(outcome, WriteOutcome::Rejected(s) if s.get() == 2),
        "{outcome:?}"
    );
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let point = target("4x00001", PayloadEncoding::U16Be);
    let outcome = driver(closed, &point, "")
        .write(&command(&point, 7.0))
        .await;
    assert_eq!(outcome, WriteOutcome::NotSent(NotSentReason::NotConnected));
    let (quiet, heard) = device(true).await;
    let outcome = driver(quiet, &point, "[modbus_write]\ntimeout_ms = 200\n")
        .write(&command(&point, 7.0))
        .await;
    assert_eq!(outcome, WriteOutcome::Uncertain);
    assert_eq!(heard.lock().unwrap().requests, 1);
    assert_eq!(memory.lock().unwrap().requests, 1);
}

#[test]
fn what_cannot_be_written_is_refused_at_open() {
    let open = |address: &str, encoding, endpoint: &str, consent| {
        native_modbus_write::open(
            target(address, encoding),
            &DriverOpen {
                device: "plc-1".into(),
                address: address.into(),
                endpoint: endpoint.into(),
                state: String::new(),
                acknowledge_insecure: consent,
                document: None,
                saved: None,
                encoding: None,
                secrets: Default::default(),
            },
        )
        .map(|_| ())
    };
    for endpoint in ["127.0.0.1:502", "127.0.0.2:502", "[::1]:502"] {
        assert!(
            open("4x00001", PayloadEncoding::U16Be, endpoint, true).is_ok(),
            "{endpoint}"
        );
    }
    for (address, encoding, endpoint, consent) in [
        ("3x00001", PayloadEncoding::U16Be, "127.0.0.1:502", true),
        ("1x00001", PayloadEncoding::Bool, "127.0.0.1:502", true),
        ("4x00000", PayloadEncoding::U16Be, "127.0.0.1:502", true),
        ("0x00001", PayloadEncoding::U16Be, "127.0.0.1:502", true),
        ("4x00001", PayloadEncoding::U16Be, "192.0.2.1:502", true),
        // A name is never trusted, `localhost` included: the hosts file can redirect it.
        ("4x00001", PayloadEncoding::U16Be, "localhost:502", true),
        ("4x00001", PayloadEncoding::U16Be, "127.0.0.1:502", false),
    ] {
        assert!(
            open(address, encoding, endpoint, consent).is_err(),
            "{address} {endpoint}"
        );
    }
    native_modbus_write::manifest("p".into(), "0".repeat(64), 1).unwrap();
}
