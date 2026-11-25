//! The Kubernetes Lease witness against a fake API server with a `resourceVersion`
//! compare-and-swap (audit N02): one tenure at a time, a lease given away only after its
//! holder stopped renewing it for its length plus the drift allowance, and hostile answers
//! refused.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/fake_api.rs"]
mod fake_api;

use std::time::Duration;

use fake_api::{FakeApi, Mode, TOKEN};
use kyubi_lease::k8s::{K8sLease, Settings};
use kyubi_lease::{Answer, Witness, WitnessError};

const TTL: Duration = Duration::from_secs(1);

fn witness(api: &FakeApi) -> K8sLease {
    K8sLease::new(Settings {
        server: api.url.clone(),
        namespace: "example-site".into(),
        name: "example-writer".into(),
        token: TOKEN.into(),
        ca_pem: None,
        drift: Duration::from_millis(200),
        call: Duration::from_secs(2),
        answer_bytes: 64 * 1024,
        plaintext_fixture: true,
    })
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_tenure_at_a_time_and_a_lease_goes_only_once_its_holder_stopped() {
    let api = FakeApi::start().await;
    // Two boxes, each with its own client (its own observation clock).
    let a = witness(&api);
    let b = witness(&api);
    let granted = a.acquire("box-a", TTL).await.unwrap();
    assert!(matches!(&granted, Answer::Granted(l) if l.holder == "box-a" && l.generation == 1));
    // While box-a renews (each renewal a new resourceVersion), box-b never gets it.
    for _ in 0..8 {
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(matches!(
            a.renew("box-a", 1, TTL).await.unwrap(),
            Answer::Granted(_)
        ));
        assert!(
            matches!(b.acquire("box-b", TTL).await.unwrap(), Answer::Held(l) if l.holder == "box-a")
        );
    }
    // box-a stops. box-b gets it only once it has seen the same version for TTL + drift.
    let stopped = std::time::Instant::now();
    let taken = loop {
        match b.acquire("box-b", TTL).await.unwrap() {
            Answer::Granted(lease) => break lease,
            Answer::Held(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    };
    assert!(stopped.elapsed() >= TTL, "{:?}", stopped.elapsed());
    assert_eq!((taken.holder.as_str(), taken.generation), ("box-b", 2));
    // The old holder's renewal is refused, naming the new tenure.
    assert!(
        matches!(a.renew("box-a", 1, TTL).await.unwrap(), Answer::Held(l) if l.holder == "box-b" && l.generation == 2)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn racing_takers_get_one_tenure_by_the_compare_and_swap() {
    let api = FakeApi::start().await;
    let first = witness(&api);
    first.acquire("box-0", TTL).await.unwrap();
    // Eight boxes all see the lease unchanged past its length, then race for it.
    let racers: Vec<K8sLease> = (0..8).map(|_| witness(&api)).collect();
    for r in &racers {
        let _ = r.acquire("box-x", TTL).await.unwrap();
    }
    tokio::time::sleep(TTL + Duration::from_millis(300)).await;
    let answers = futures(&racers).await;
    let granted: Vec<_> = answers
        .iter()
        .filter_map(|a| match a {
            Answer::Granted(l) => Some(l.clone()),
            Answer::Held(_) => None,
        })
        .collect();
    assert_eq!(granted.len(), 1, "{answers:?}");
    assert_eq!(granted[0].generation, 2);
    assert!(api.inner.lock().unwrap().conflicts >= 1);
}

async fn futures(racers: &[K8sLease]) -> Vec<Answer> {
    let mut tasks = Vec::new();
    for (i, r) in racers.iter().enumerate() {
        let name = format!("box-{}", i + 1);
        tasks.push(async move { r.acquire(&name, TTL).await.unwrap() });
    }
    let mut out = Vec::new();
    // All at once: polled together on this task.
    let joined = join_all(tasks).await;
    out.extend(joined);
    out
}

async fn join_all<F: std::future::Future>(futures: Vec<F>) -> Vec<F::Output> {
    let mut pinned: Vec<_> = futures.into_iter().map(Box::pin).collect();
    let mut done: Vec<Option<F::Output>> = (0..pinned.len()).map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut all = true;
        for (i, f) in pinned.iter_mut().enumerate() {
            if done[i].is_none() {
                match f.as_mut().poll(cx) {
                    std::task::Poll::Ready(v) => done[i] = Some(v),
                    std::task::Poll::Pending => all = false,
                }
            }
        }
        if all {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
    done.into_iter().map(Option::unwrap).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_or_hostile_api_server_grants_nothing() {
    let api = FakeApi::start().await;
    let a = witness(&api);
    a.acquire("box-a", TTL).await.unwrap();
    for (mode, contract) in [
        (Mode::Cut, false),
        (Mode::Garbage, true),
        (Mode::Huge, true),
        (Mode::Negative, true),
    ] {
        api.set(mode);
        let answer = a.renew("box-a", 1, TTL).await;
        match (contract, &answer) {
            (true, Err(WitnessError::Contract(_))) | (false, Err(WitnessError::Unreachable(_))) => {
            }
            _ => panic!("{mode:?}: {answer:?}"),
        }
    }
    api.set(Mode::Honest);
    // A wrong token is refused by the server and said so.
    let mut settings = Settings {
        server: api.url.clone(),
        namespace: "example-site".into(),
        name: "example-writer".into(),
        token: "not-the-token".into(),
        ca_pem: None,
        drift: Duration::ZERO,
        call: Duration::from_secs(2),
        answer_bytes: 64 * 1024,
        plaintext_fixture: true,
    };
    let wrong = K8sLease::new(settings.clone()).unwrap();
    assert!(matches!(
        wrong.acquire("box-b", TTL).await,
        Err(WitnessError::Refused(_))
    ));
    // Plain http without the fixture flag, or a hostile name, is refused before any call.
    settings.plaintext_fixture = false;
    assert!(K8sLease::new(settings.clone()).is_err());
    settings.plaintext_fixture = true;
    settings.name = "../../secrets".into();
    assert!(K8sLease::new(settings).is_err());
}
