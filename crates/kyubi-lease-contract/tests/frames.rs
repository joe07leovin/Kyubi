//! The lease frame contract (audit N02): a witness package serves its witness over it, and a
//! host that breaks it (oversized, truncated, garbage, a second open, no open) ends the serve
//! without an answer; an answer to another request is refused by the host.
#![allow(clippy::unwrap_used)]

use std::num::NonZeroUsize;
use std::sync::Mutex;
use std::time::Duration;

use kyubi_lease_contract::frames::{self, Failure, HostFrame, PackageFrame, PipeError, Said};
use kyubi_lease_contract::{Answer, Lease, LeaseCore, Pending, Witness, WitnessError};
use kyubi_process::framing::PrivateInput;
use tokio::io::AsyncWriteExt;

const LIMIT: NonZeroUsize = NonZeroUsize::new(4096).unwrap();

/// A witness keeping one lease core, its clock moved by hand.
struct Core(Mutex<(LeaseCore, u64)>);
impl Witness for Core {
    fn place(&self) -> String {
        "witness.example:8883".into()
    }
    fn read(&self) -> Pending<'_, Option<Lease>> {
        Box::pin(async move {
            let held = self.0.lock().unwrap();
            Ok(held.0.held(held.1).cloned())
        })
    }
    fn acquire<'a>(&'a self, holder: &'a str, ttl: Duration, floor: u64) -> Pending<'a, Answer> {
        Box::pin(async move {
            let mut held = self.0.lock().unwrap();
            let now = held.1;
            Ok(held.0.acquire(holder, ttl, floor, now))
        })
    }
    fn renew<'a>(&'a self, holder: &'a str, generation: u64, ttl: Duration) -> Pending<'a, Answer> {
        Box::pin(async move {
            if generation == 99 {
                return Err(WitnessError::Unreachable("example cut".into()));
            }
            let mut held = self.0.lock().unwrap();
            let now = held.1;
            Ok(held.0.renew(holder, generation, ttl, now))
        })
    }
}

/// Serve on in-memory pipes, one each way (so closing the host's side ends the package's input).
fn served() -> (
    tokio::io::DuplexStream,
    PrivateInput<tokio::io::DuplexStream>,
    tokio::task::JoinHandle<Result<(), PipeError>>,
) {
    let (host_out, package_in) = tokio::io::duplex(64 * 1024);
    let (package_out, host_in) = tokio::io::duplex(64 * 1024);
    let task = tokio::spawn(frames::serve(
        package_in,
        package_out,
        LIMIT,
        |holder, settings, secret| async move {
            assert_eq!(
                (holder.as_str(), secret.as_str()),
                ("box-a", "example-secret")
            );
            if settings["refuse"].as_bool() == Some(true) {
                return Err("example refusal".to_owned());
            }
            Ok(Box::new(Core(Mutex::new((LeaseCore::new(), 0)))) as Box<dyn Witness>)
        },
    ));
    (host_out, PrivateInput::new(host_in, LIMIT), task)
}

fn open(refuse: bool) -> HostFrame {
    HostFrame::Open {
        holder: "box-a".into(),
        settings: serde_json::json!({ "refuse": refuse }),
        secret: "example-secret".into(),
    }
}

#[tokio::test]
async fn a_package_serves_its_witness_request_by_request() {
    let (mut to, mut from, task) = served();
    frames::send(&mut to, &open(false), LIMIT).await.unwrap();
    assert_eq!(
        frames::receive::<_, PackageFrame>(&mut from).await.unwrap(),
        Some(PackageFrame::Ready {
            place: "witness.example:8883".into()
        })
    );
    frames::send(&mut to, &HostFrame::Read { id: 1 }, LIMIT)
        .await
        .unwrap();
    let reply = frames::receive::<_, PackageFrame>(&mut from)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        reply,
        PackageFrame::Answer {
            id: 1,
            answer: Said::None,
            ..
        }
    ));
    assert_eq!(frames::answer_of(1, reply).unwrap(), None);
    frames::send(
        &mut to,
        &HostFrame::Acquire {
            id: 2,
            ttl_ms: 9_000,
            floor: 0,
        },
        LIMIT,
    )
    .await
    .unwrap();
    let reply = frames::receive::<_, PackageFrame>(&mut from)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        frames::answer_of(2, reply).unwrap(),
        Some(Answer::Granted(Lease {
            holder: "box-a".into(),
            generation: 1
        }))
    );
    // A witness that failed: said so, with its kind and words.
    frames::send(
        &mut to,
        &HostFrame::Renew {
            id: 3,
            generation: 99,
            ttl_ms: 9_000,
        },
        LIMIT,
    )
    .await
    .unwrap();
    let reply = frames::receive::<_, PackageFrame>(&mut from)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        &reply,
        PackageFrame::Failed {
            id: 3,
            kind: Failure::Unreachable,
            ..
        }
    ));
    assert!(
        matches!(frames::answer_of(3, reply), Err(WitnessError::Unreachable(w)) if w == "example cut")
    );
    // An answer to another request is refused by the host.
    frames::send(&mut to, &HostFrame::Read { id: 4 }, LIMIT)
        .await
        .unwrap();
    let reply = frames::receive::<_, PackageFrame>(&mut from)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        frames::answer_of(5, reply),
        Err(WitnessError::Contract(_))
    ));
    drop(to);
    task.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_refused_open_is_said_and_nothing_is_served() {
    let (mut to, mut from, task) = served();
    frames::send(&mut to, &open(true), LIMIT).await.unwrap();
    assert_eq!(
        frames::receive::<_, PackageFrame>(&mut from).await.unwrap(),
        Some(PackageFrame::Refused {
            reason: "example refusal".into()
        })
    );
    task.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_host_outside_the_contract_ends_the_serve_without_an_answer() {
    for hostile in [
        // No open first.
        b"{\"frame\":\"read\",\"id\":1}\n".to_vec(),
        // Not JSON.
        b"{not a frame\n".to_vec(),
        // An unknown field.
        b"{\"frame\":\"open\",\"holder\":\"box-a\",\"settings\":{},\"secret\":\"s\",\"more\":1}\n"
            .to_vec(),
        // Longer than the limit, no newline in sight.
        vec![b'x'; LIMIT.get() + 10],
    ] {
        let (mut to, mut from, task) = served();
        to.write_all(&hostile).await.unwrap();
        to.flush().await.unwrap();
        assert_eq!(task.await.unwrap(), Err(PipeError::Contract));
        assert_eq!(
            frames::receive::<_, PackageFrame>(&mut from).await.unwrap(),
            None
        );
    }
    // A second open after the first.
    let (mut to, mut from, task) = served();
    frames::send(&mut to, &open(false), LIMIT).await.unwrap();
    frames::receive::<_, PackageFrame>(&mut from).await.unwrap();
    frames::send(&mut to, &open(false), LIMIT).await.unwrap();
    assert_eq!(task.await.unwrap(), Err(PipeError::Contract));
    // A truncated first frame, then the pipe closed: no open, so nothing is served.
    let (mut to, mut from, task) = served();
    to.write_all(b"{\"frame\":\"open\",\"hol").await.unwrap();
    drop(to);
    assert_eq!(task.await.unwrap(), Err(PipeError::Contract));
    assert_eq!(
        frames::receive::<_, PackageFrame>(&mut from).await.unwrap(),
        None
    );
}

#[tokio::test]
async fn a_frame_larger_than_the_limit_is_never_sent() {
    let (mut to, _from, _task) = served();
    let huge = HostFrame::Open {
        holder: "box-a".into(),
        settings: serde_json::json!({ "pad": "x".repeat(LIMIT.get()) }),
        secret: "example-secret".into(),
    };
    assert_eq!(
        frames::send(&mut to, &huge, LIMIT).await,
        Err(PipeError::Contract)
    );
}
