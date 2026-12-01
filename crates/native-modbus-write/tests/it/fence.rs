//! The register-block fence form against a Modbus TCP device in this test whose PLC program
//! keeps the shared fence rule: generation, sequence, request and value arrive in one FC16, the
//! program applies the value to the set point only above the pair in its status registers, and
//! a program that forgets its status on restart takes nothing until the lease holder re-seeds it.
//! Runs the shared fence contract (the same one every write-capable package passes), the
//! commissioning stale write, and the conditional write this form offers: the block also carries
//! the value the point must hold, and the program writes only while it does.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_adapter_contract::adapter_write::DriverOpen;
use kyubi_command_contract::command::CommandId;
use kyubi_command_contract::write::{
    FencePair, Keeps, NativeWrite, NotSentReason, Refusal, WriteDriver, WriteOutcome, WriteTimeout,
};
use kyubi_core::{ChannelAddress, PayloadEncoding, SourceChannel};
use kyubi_write_process::contract::{self, Carried, Controller};
use kyubi_write_process::fence::{Admit, Rule, SEED_TAG};
use native_modbus_write::{FENCE_REGISTERS, REFUSED_MOVED, REFUSED_STALE, fence_of, fence_words};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Zero-based: the set point 4x00001, the block 4x00020, the status 4x00040, the start count
/// 3x00001.
const POINT: u16 = 0;
const BLOCK: u16 = 19;
const STATUS: u16 = 39;

struct Plc {
    holding: BTreeMap<u16, u16>,
    starts: u16,
    rule: Rule,
    applied: Vec<i64>,
    carried: Option<Carried>,
    requests: usize,
    /// The program checks the value too: the block carries the expected value and tolerance.
    conditional: bool,
    /// Why it refused the last block (the 13th status register of a conditional program).
    why: u16,
}

impl Plc {
    fn status(&mut self) {
        let words = match self.rule.last() {
            Some((pair, request)) => fence_words(pair, request),
            None => vec![0; usize::from(FENCE_REGISTERS)],
        };
        for (i, word) in words.into_iter().enumerate() {
            self.holding
                .insert(STATUS + u16::try_from(i).unwrap(), word);
        }
        self.holding.insert(STATUS + FENCE_REGISTERS, self.why);
    }

    /// The program: one block in, the rule, the set point and the status out.
    fn block(&mut self, words: &[u16]) {
        let (fence, request) = fence_of(words).unwrap();
        let rest = &words[usize::from(FENCE_REGISTERS)..];
        if rest.is_empty() && request == SEED_TAG {
            self.rule.seed(fence);
        } else {
            // A conditional block: the expected value, the tolerance (an f64, four registers),
            // then the value.
            let (condition, value) = match (self.conditional, rest) {
                (false, [word]) => (None, *word),
                (true, [expect, t0, t1, t2, t3, word]) => {
                    let bits = [t0, t1, t2, t3]
                        .iter()
                        .fold(0_u64, |n, w| (n << 16) | u64::from(**w));
                    (Some((*expect, f64::from_bits(bits))), *word)
                }
                _ => return,
            };
            self.carried = Some(Carried {
                fence,
                request,
                value: i64::from(value),
            });
            let holds = condition.is_none_or(|(expect, tolerance)| {
                let now = self.holding.get(&POINT).copied().unwrap_or(0);
                (f64::from(now) - f64::from(expect)).abs() <= tolerance
            });
            self.why = match self.rule.check(fence, request) {
                Admit::Apply if !holds => REFUSED_MOVED,
                Admit::Apply => {
                    self.rule.admit(fence, request);
                    self.holding.insert(POINT, value);
                    self.applied.push(i64::from(value));
                    0
                }
                Admit::Duplicate => 0,
                Admit::Stale | Admit::Unseeded => REFUSED_STALE,
            };
        }
        self.status();
    }
}

#[derive(Clone)]
struct Device(Arc<Mutex<Plc>>);

impl Controller for Device {
    fn applied(&self) -> Vec<i64> {
        self.0.lock().unwrap().applied.clone()
    }
    fn carried(&self) -> Option<Carried> {
        self.0.lock().unwrap().carried
    }
    fn reports_refusal(&self) -> bool {
        true
    }
    fn restart(&self) {
        let mut plc = self.0.lock().unwrap();
        plc.rule.restart();
        plc.starts = plc.starts.wrapping_add(1);
        plc.status();
    }
}

async fn device(keeps: Keeps) -> (u16, Device) {
    program(keeps, false).await
}

async fn program(keeps: Keeps, conditional: bool) -> (u16, Device) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let plc = Device(Arc::new(Mutex::new(Plc {
        holding: BTreeMap::new(),
        starts: 7,
        rule: Rule::new(keeps),
        applied: Vec::new(),
        carried: None,
        requests: 0,
        conditional,
        why: 0,
    })));
    plc.0.lock().unwrap().status();
    let held = plc.clone();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let held = held.clone();
            tokio::spawn(async move {
                loop {
                    let mut header = [0_u8; 7];
                    if stream.read_exact(&mut header).await.is_err() {
                        return;
                    }
                    let length = usize::from(u16::from_be_bytes([header[4], header[5]]));
                    let mut pdu = vec![0; length - 1];
                    stream.read_exact(&mut pdu).await.unwrap();
                    let at = u16::from_be_bytes([pdu[1], pdu[2]]);
                    let count = u16::from_be_bytes([pdu[3], pdu[4]]);
                    let reply: Vec<u8> = {
                        let mut plc = held.0.lock().unwrap();
                        plc.requests += 1;
                        match pdu[0] {
                            0x03 => {
                                let mut reply = vec![0x03, u8::try_from(count * 2).unwrap()];
                                for i in 0..count {
                                    let word = plc.holding.get(&(at + i)).copied().unwrap_or(0);
                                    reply.extend(word.to_be_bytes());
                                }
                                reply
                            }
                            0x04 if at == 0 && count == 1 => {
                                let mut reply = vec![0x04, 2];
                                reply.extend(plc.starts.to_be_bytes());
                                reply
                            }
                            0x10 if at == BLOCK => {
                                let words: Vec<u16> = (0..count)
                                    .map(|i| {
                                        let j = 6 + 2 * usize::from(i);
                                        u16::from_be_bytes([pdu[j], pdu[j + 1]])
                                    })
                                    .collect();
                                plc.block(&words);
                                pdu[..5].to_vec()
                            }
                            // The set point and the status are the program's: written only by it.
                            code => vec![code | 0x80, 0x02],
                        }
                    };
                    let mut answer = header[..4].to_vec();
                    answer.extend(u16::try_from(reply.len() + 1).unwrap().to_be_bytes());
                    answer.push(header[6]);
                    answer.extend(reply);
                    stream.write_all(&answer).await.unwrap();
                }
            });
        }
    });
    (port, plc)
}

fn target() -> SourceChannel {
    SourceChannel {
        device: kyubi_core::DeviceId::new("plc-1").unwrap(),
        adapter: "modbus-tcp".into(),
        address: ChannelAddress::new("4x00001").unwrap(),
        encoding: PayloadEncoding::U16Be,
    }
}

fn settings(keeps: &str, restart: &str) -> String {
    format!(
        "[modbus_write]\nfence_form = 'register-block'\nfence_block = '4x00020'\nfence_status = '4x00040'\nfence_keeps = '{keeps}'\nrestart_signal = '{restart}'\n"
    )
}

fn open(
    port: u16,
    document: &str,
    state: &std::path::Path,
) -> Result<native_modbus_write::ModbusWriteDriver, String> {
    native_modbus_write::open(
        target(),
        &DriverOpen {
            device: "plc-1".into(),
            address: "4x00001".into(),
            endpoint: format!("127.0.0.1:{port}"),
            state: state.to_string_lossy().into_owned(),
            acknowledge_insecure: true,
            document: Some(document.into()),
            saved: None,
            encoding: None,
            secrets: Default::default(),
        },
    )
    .map(|(driver, _)| driver)
}

fn make(id: &str, value: i64, fence: FencePair) -> NativeWrite {
    NativeWrite::new(
        CommandId::new(id).unwrap(),
        target(),
        value,
        WriteTimeout::from_millis(2_000).unwrap(),
    )
    .with_fence(fence)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retentive_register_block_passes_the_fence_contract() {
    let (port, plc) = device(Keeps::Retentive).await;
    let state = tempfile::tempdir().unwrap();
    let mut driver = open(port, &settings("retentive", ""), state.path()).unwrap();
    contract::fenced(&mut driver, &plc, &make, [11, 12, 13, 14]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forgetful_register_block_is_reseeded_and_passes_the_fence_contract() {
    let (port, plc) = device(Keeps::Reseed).await;
    let state = tempfile::tempdir().unwrap();
    let mut driver = open(port, &settings("reseed", "3x00001"), state.path()).unwrap();
    contract::fenced(&mut driver, &plc, &make, [21, 22, 23, 24]).await;
    // The start count is kept: a new process of this package (same state) writes on.
    let mut again = open(port, &settings("reseed", "3x00001"), state.path()).unwrap();
    let next = FencePair {
        generation: 2,
        sequence: 50,
    };
    assert!(matches!(
        again.write(&make("kept", 25, next)).await,
        WriteOutcome::Accepted(_)
    ));
    // A box that never saw this PLC start (another box's package) is asked to re-seed first.
    let other = tempfile::tempdir().unwrap();
    let mut fresh = open(port, &settings("reseed", "3x00001"), other.path()).unwrap();
    assert_eq!(
        fresh
            .write(&make(
                "fresh",
                26,
                FencePair {
                    generation: 2,
                    sequence: 51
                }
            ))
            .await,
        WriteOutcome::NotSent(NotSentReason::Reseed)
    );
    assert_eq!(plc.applied().last(), Some(&25));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_old_primary_is_refused_once_the_new_holder_has_written() {
    let (port, plc) = device(Keeps::Retentive).await;
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut old = open(port, &settings("retentive", ""), a.path()).unwrap();
    let mut new = open(port, &settings("retentive", ""), b.path()).unwrap();
    let pair = |generation, sequence| FencePair {
        generation,
        sequence,
    };
    // In the same window both still send; the old one's first write lands before the new
    // holder has written: that is the unfenced remainder the design names.
    assert!(matches!(
        old.write(&make("old-1", 1, pair(1, 8))).await,
        WriteOutcome::Accepted(_)
    ));
    assert!(matches!(
        new.write(&make("new-1", 2, pair(2, 1))).await,
        WriteOutcome::Accepted(_)
    ));
    // From the new holder's first write on, the old box is refused, whatever its sequence. The
    // old box reads the new holder's request in the status: its own may have been taken and
    // written over just as well, so it cannot say refused, only uncertain (hole 31 review).
    assert_eq!(
        old.write(&make("old-2", 3, pair(1, 9_000))).await,
        WriteOutcome::Uncertain
    );
    assert_eq!(plc.applied(), vec![1, 2]);
    // The new holder, whose request the status still holds, reads a refusal as one.
    assert_eq!(
        new.write(&make("new-late", 4, pair(1, 9_001))).await,
        WriteOutcome::Refused(Refusal::Stale)
    );
    assert_eq!(plc.applied(), vec![1, 2]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_point_without_a_form_declares_itself_and_bad_fences_are_refused_at_open() {
    let (port, _) = device(Keeps::Retentive).await;
    let state = tempfile::tempdir().unwrap();
    let plain = open(port, "", state.path()).unwrap();
    contract::unfenced(&plain);
    for (document, why) in [
        (settings("reseed", ""), "a forgetful PLC without a restart signal"),
        (settings("sometimes", ""), "an unknown keeping"),
        (
            "[modbus_write]\nfence_form = 'register-block'\nfence_status = '4x00040'\n".to_owned(),
            "no block",
        ),
        (
            "[modbus_write]\nfence_form = 'register-block'\nfence_block = '3x00020'\nfence_status = '4x00040'\n".to_owned(),
            "a block of input registers",
        ),
        (
            "[modbus_write]\nfence_form = 'register-block'\nfence_block = '4x65530'\nfence_status = '4x00040'\n".to_owned(),
            "a block past the last register",
        ),
        (
            "[modbus_write]\nfence_form = 'method-call'\n".to_owned(),
            "a form this package does not offer",
        ),
    ] {
        assert!(open(port, &document, state.path()).is_err(), "{why}");
    }
    // A damaged kept start count refuses the driver rather than guess.
    std::fs::write(state.path().join("restart-signal"), "seven").unwrap();
    assert!(open(port, &settings("reseed", "3x00001"), state.path()).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stale_commissioning_write_reaches_the_plc_and_is_refused_in_words() {
    for (keeps, setting, restart) in [
        (Keeps::Retentive, "retentive", ""),
        (Keeps::Reseed, "reseed", "3x00001"),
    ] {
        let (port, plc) = device(keeps).await;
        let state = tempfile::tempdir().unwrap();
        let mut driver = open(port, &settings(setting, restart), state.path()).unwrap();
        let mut pair = FencePair {
            generation: 3,
            sequence: 10,
        };
        if keeps == Keeps::Reseed {
            assert!(matches!(
                driver
                    .reseed(pair, WriteTimeout::from_millis(2_000).unwrap())
                    .await,
                WriteOutcome::Accepted(_)
            ));
            pair.sequence += 1;
        }
        contract::stale_refused(&mut driver, &plc, &make, 31, pair).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conditional_block_writes_only_while_the_point_holds_the_expected_value() {
    let (port, plc) = program(Keeps::Retentive, true).await;
    let state = tempfile::tempdir().unwrap();
    let document = format!("{}fence_conditional = 'yes'\n", settings("retentive", ""));
    let mut driver = open(port, &document, state.path()).unwrap();
    contract::conditional(
        &mut driver,
        &plc,
        &make,
        0,
        [41, 42, 43],
        FencePair {
            generation: 4,
            sequence: 1,
        },
    )
    .await;
    // The commissioning stale write on a conditional point: refused for its pair, not its value.
    contract::stale_refused(
        &mut driver,
        &plc,
        &|id, value, fence| {
            make(id, value, fence)
                .with_expect(kyubi_command_contract::write::Expected::new(43, 0.0))
        },
        43,
        FencePair {
            generation: 4,
            sequence: 20,
        },
    )
    .await;
    // Without a condition nothing is sent to a conditional point; without a fence form a
    // conditional write is refused at open.
    let plain = make(
        "no-condition",
        44,
        FencePair {
            generation: 4,
            sequence: 30,
        },
    );
    assert_eq!(
        driver.write(&plain).await,
        WriteOutcome::NotSent(NotSentReason::InvalidValue)
    );
    assert!(
        open(
            port,
            "[modbus_write]\nfence_conditional = 'yes'\n",
            state.path()
        )
        .is_err()
    );
    assert!(
        open(
            port,
            &format!("{}fence_conditional = 'maybe'\n", settings("retentive", "")),
            state.path()
        )
        .is_err()
    );
    // A plain program's driver declares no condition.
    let (port, _) = device(Keeps::Retentive).await;
    let other = tempfile::tempdir().unwrap();
    assert!(
        !open(port, &settings("retentive", ""), other.path())
            .unwrap()
            .conditional()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_flood_of_stale_writes_is_refused_each_time_and_never_applied() {
    let (port, plc) = device(Keeps::Retentive).await;
    let state = tempfile::tempdir().unwrap();
    let mut driver = open(port, &settings("retentive", ""), state.path()).unwrap();
    let top = FencePair {
        generation: 5,
        sequence: 1,
    };
    assert!(matches!(
        driver.write(&make("top", 9, top)).await,
        WriteOutcome::Accepted(_)
    ));
    for n in 0..200_u64 {
        let outcome = driver
            .write(&make(
                &format!("stale-{n}"),
                1,
                FencePair {
                    generation: n % 5,
                    sequence: u64::MAX - n,
                },
            ))
            .await;
        assert_eq!(outcome, WriteOutcome::Refused(Refusal::Stale));
    }
    assert_eq!(plc.applied(), vec![9]);
}
