//! The browser/code-flow walk uses the same signed-token fixture as verification tests.
#![allow(clippy::unwrap_used)]
use super::*;
use crate::oidc::tests::{Fixture, name};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
#[derive(Default)]
struct Clock {
    ms: AtomicU64,
}
impl WorkClock for Clock {
    fn now(&self) -> Time {
        Time {
            unix_s: 1000,
            monotonic_ms: self.ms.load(Ordering::Acquire),
        }
    }
}
#[derive(Clone, Copy)]
enum Mode {
    Good,
    Unmapped,
    Invalid,
    Oversize,
    Down,
    Hang,
    Slow,
}
struct Peer {
    fixture: Fixture,
    nonce: Mutex<String>,
    challenge: Mutex<String>,
    mode: Mutex<Mode>,
    calls: AtomicUsize,
    called: tokio::sync::Notify,
    clock: Arc<Clock>,
}
const CODE: &str = "CODE-CANARY&redirect_uri=https://attacker.invalid/";
impl Exchange for Peer {
    fn exchange<'a>(&'a self, request: TokenRequest<'a>) -> ExchangeResult<'a> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::AcqRel);
            self.called.notify_one();
            assert_eq!(request.endpoint, "https://issuer.example/oauth/token");
            let form: BTreeMap<String, String> =
                url::form_urlencoded::parse(request.form.as_bytes())
                    .into_owned()
                    .collect();
            assert_eq!(form["grant_type"], "authorization_code");
            assert_eq!(form["client_id"], "site-client");
            assert_eq!(
                form["redirect_uri"],
                "https://site.example/v1/login/work/callback"
            );
            assert_eq!(
                form["code"], CODE,
                "code remains one value, never another form field"
            );
            let expected = self.challenge.lock().unwrap().clone();
            assert_eq!(
                URL_SAFE_NO_PAD.encode(Sha256::digest(form["code_verifier"].as_bytes())),
                expected
            );
            let mode = *self.mode.lock().unwrap();
            match mode {
                Mode::Hang => std::future::pending().await,
                Mode::Down => Err(Refused::Exchange),
                Mode::Invalid => Ok(Zeroizing::new(b"PROVIDER-CANARY-not-json".to_vec())),
                Mode::Oversize => Ok(Zeroizing::new(vec![b'x'; request.response_bytes.get() + 1])),
                Mode::Good | Mode::Unmapped | Mode::Slow => {
                    if matches!(mode, Mode::Slow) {
                        self.clock.ms.store(300001, Ordering::Release);
                    }
                    let nonce = self.nonce.lock().unwrap().clone();
                    let token = self.fixture.token(&nonce, |c| {
                        if matches!(mode, Mode::Unmapped) {
                            c["sub"] = serde_json::json!("not-in-site-policy");
                        }
                    });
                    Ok(Zeroizing::new(serde_json::to_vec(&serde_json::json!({"id_token":token,"token_type":"Bearer","access_token":"unused-never-a-session"})).unwrap()))
                }
            }
        })
    }
}
fn policy() -> FlowPolicy {
    let mut p = FlowPolicy::bundled().unwrap();
    p.providers.push(FlowProvider {
        id: name("work"),
        authorization_endpoint: "https://issuer.example/oauth/authorize".into(),
        token_endpoint: "https://issuer.example/oauth/token".into(),
        redirect_uri: "https://site.example/v1/login/work/callback".into(),
        scopes: vec!["openid".into(), "profile".into()],
    });
    p
}
fn flow(change: impl FnOnce(&mut FlowPolicy)) -> (Arc<CodeFlow>, Arc<Peer>, Arc<Clock>) {
    let fixture = Fixture::new();
    let verifier = Arc::new(fixture.verifier(|_| {}));
    let clock = Arc::new(Clock::default());
    let peer = Arc::new(Peer {
        fixture,
        nonce: Mutex::new(String::new()),
        challenge: Mutex::new(String::new()),
        mode: Mutex::new(Mode::Good),
        calls: AtomicUsize::new(0),
        called: tokio::sync::Notify::new(),
        clock: clock.clone(),
    });
    let mut p = policy();
    change(&mut p);
    let ports: BTreeMap<Name, Arc<dyn Exchange>> =
        BTreeMap::from([(name("work"), peer.clone() as Arc<dyn Exchange>)]);
    (
        Arc::new(CodeFlow::capture(p, verifier, ports, clock.clone()).unwrap()),
        peer,
        clock,
    )
}
fn begin(flow: &CodeFlow, peer: &Peer) -> (Started, String) {
    let started = flow.begin(&name("work")).unwrap();
    let url = Url::parse(started.location()).unwrap();
    let query: BTreeMap<String, String> = url.query_pairs().into_owned().collect();
    assert_eq!(query["response_type"], "code");
    assert_eq!(query["code_challenge_method"], "S256");
    assert_eq!(query["scope"], "openid profile");
    assert!(!started.location().contains(started.browser_cookie()));
    assert!(!query.contains_key("code_verifier"));
    *peer.nonce.lock().unwrap() = query["nonce"].clone();
    *peer.challenge.lock().unwrap() = query["code_challenge"].clone();
    (started, query["state"].clone())
}
#[tokio::test]
async fn code_pkce_and_browser_binding_return_only_a_locally_mapped_identity_once() {
    let (flow, peer, _) = flow(|_| {});
    let (started, state) = begin(&flow, &peer);
    let caller = flow
        .complete(&name("work"), &state, started.browser_cookie(), CODE)
        .await
        .unwrap();
    assert_eq!(caller.person.unwrap().as_str(), "alice");
    assert_eq!(caller.role.unwrap().as_str(), "shift-reviewer");
    assert_eq!(peer.calls.load(Ordering::Acquire), 1);
    assert_eq!(
        flow.complete(&name("work"), &state, started.browser_cookie(), CODE)
            .await,
        Err(Refused::Challenge)
    );
    assert_eq!(peer.calls.load(Ordering::Acquire), 1);
    assert_eq!(flow.pending.lock().unwrap().len(), 0);
    assert_eq!(flow.verifier.challenges.lock().unwrap().len(), 0);
}
#[tokio::test]
async fn wrong_cookie_state_provider_expiry_and_hostile_code_never_reach_exchange() {
    let (flow, peer, clock) = flow(|_| {});
    let (started, state) = begin(&flow, &peer);
    assert_eq!(
        flow.complete(
            &name("work"),
            &"x".repeat(state.len()),
            started.browser_cookie(),
            CODE
        )
        .await,
        Err(Refused::Challenge)
    );
    assert_eq!(
        flow.pending.lock().unwrap().len(),
        1,
        "an unknown state cannot erase another attempt"
    );
    assert_eq!(
        flow.complete(&name("work"), &state, &"x".repeat(state.len()), CODE)
            .await,
        Err(Refused::Challenge)
    );
    assert_eq!(flow.verifier.challenges.lock().unwrap().len(), 0);
    let (started, state) = begin(&flow, &peer);
    assert_eq!(
        flow.complete(&name("other"), &state, started.browser_cookie(), CODE)
            .await,
        Err(Refused::Challenge)
    );
    let (started, state) = begin(&flow, &peer);
    clock.ms.store(300000, Ordering::Release);
    assert_eq!(
        flow.complete(&name("work"), &state, started.browser_cookie(), CODE)
            .await,
        Err(Refused::Challenge)
    );
    clock.ms.store(0, Ordering::Release);
    for code in [
        "".to_owned(),
        "code\nCANARY".to_owned(),
        "x".repeat(flow.limits.code_bytes.get() + 1),
    ] {
        let (started, state) = begin(&flow, &peer);
        assert_eq!(
            flow.complete(&name("work"), &state, started.browser_cookie(), &code)
                .await,
            Err(Refused::Token)
        );
    }
    assert_eq!(peer.calls.load(Ordering::Acquire), 0);
    assert_eq!(flow.pending.lock().unwrap().len(), 0);
}
#[tokio::test]
async fn failed_malformed_oversized_or_late_answers_consume_attempt_without_retry() {
    let (flow, peer, clock) = flow(|_| {});
    for (mode, expected) in [
        (Mode::Down, Refused::Exchange),
        (Mode::Invalid, Refused::Token),
        (Mode::Oversize, Refused::Token),
        (Mode::Unmapped, Refused::Unmapped),
        (Mode::Slow, Refused::Challenge),
    ] {
        clock.ms.store(0, Ordering::Release);
        *peer.mode.lock().unwrap() = mode;
        let (started, state) = begin(&flow, &peer);
        let before = peer.calls.load(Ordering::Acquire);
        let error = flow
            .complete(&name("work"), &state, started.browser_cookie(), CODE)
            .await
            .unwrap_err();
        assert_eq!(error, expected);
        assert!(!format!("{error:?} {error}").contains("CANARY"));
        assert_eq!(peer.calls.load(Ordering::Acquire), before + 1);
        assert_eq!(
            flow.complete(&name("work"), &state, started.browser_cookie(), CODE)
                .await,
            Err(Refused::Challenge)
        );
        assert_eq!(peer.calls.load(Ordering::Acquire), before + 1);
        assert_eq!(flow.verifier.challenges.lock().unwrap().len(), 0);
    }
}
#[tokio::test(start_paused = true)]
async fn hung_exchange_is_bounded_and_cancellation_closes_both_attempts() {
    let (flow, peer, _) = flow(|p| p.limits.exchanges = NonZeroUsize::MIN);
    *peer.mode.lock().unwrap() = Mode::Hang;
    let (started, state) = begin(&flow, &peer);
    assert_eq!(
        flow.complete(&name("work"), &state, started.browser_cookie(), CODE)
            .await,
        Err(Refused::Exchange)
    );
    assert_eq!(peer.calls.load(Ordering::Acquire), 1);
    assert_eq!(flow.verifier.challenges.lock().unwrap().len(), 0);
    // Consume the first call's stored permit before another notification can coalesce.
    peer.called.notified().await;
    let (started, state) = begin(&flow, &peer);
    let f = flow.clone();
    let task = tokio::spawn(async move {
        f.complete(&name("work"), &state, started.browser_cookie(), CODE)
            .await
    });
    peer.called.notified().await;
    let (blocked, state) = begin(&flow, &peer);
    assert_eq!(
        flow.complete(&name("work"), &state, blocked.browser_cookie(), CODE)
            .await,
        Err(Refused::Busy)
    );
    assert_eq!(
        flow.pending.lock().unwrap().len(),
        1,
        "busy preserves the unconsumed attempt"
    );
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!(
        flow.verifier.challenges.lock().unwrap().len(),
        1,
        "only the separate pending attempt remains"
    );
    *peer.mode.lock().unwrap() = Mode::Good;
    flow.complete(&name("work"), &state, blocked.browser_cookie(), CODE)
        .await
        .unwrap();
    assert_eq!(flow.verifier.challenges.lock().unwrap().len(), 0);
    assert_eq!(flow.exchanges.available_permits(), 1);
}
#[test]
fn unreviewed_endpoints_scope_overrides_and_provider_mismatches_are_refused() {
    let fixture = Fixture::new();
    let verifier = Arc::new(fixture.verifier(|_| {}));
    let clock = Arc::new(Clock::default());
    let peer: Arc<dyn Exchange> = Arc::new(Peer {
        fixture,
        nonce: Mutex::new(String::new()),
        challenge: Mutex::new(String::new()),
        mode: Mutex::new(Mode::Good),
        calls: AtomicUsize::new(0),
        called: tokio::sync::Notify::new(),
        clock: clock.clone(),
    });
    for bad in [
        "http://issuer.example/token",
        "https://user:password@issuer.example/token",
        "https://issuer.example/token?client_id=attacker",
        "https://issuer.example/token#fragment",
    ] {
        let mut p = policy();
        p.providers[0].token_endpoint = bad.into();
        assert!(matches!(
            CodeFlow::capture(
                p,
                verifier.clone(),
                BTreeMap::from([(name("work"), peer.clone())]),
                clock.clone()
            ),
            Err(Refused::Policy)
        ));
    }
    let mut p = policy();
    p.providers[0].scopes = vec!["profile".into()];
    assert!(matches!(
        CodeFlow::capture(
            p,
            verifier.clone(),
            BTreeMap::from([(name("work"), peer.clone())]),
            clock.clone()
        ),
        Err(Refused::Policy)
    ));
    let mut p = policy();
    p.providers[0].scopes.push("bad scope".into());
    assert!(matches!(
        CodeFlow::capture(
            p,
            verifier.clone(),
            BTreeMap::from([(name("work"), peer.clone())]),
            clock.clone()
        ),
        Err(Refused::Policy)
    ));
    assert!(matches!(
        CodeFlow::capture(policy(), verifier, BTreeMap::new(), clock),
        Err(Refused::Policy)
    ));
}

#[test]
fn full_browser_attempt_table_never_evicts_and_expiry_releases_both_bounds() {
    let (flow, peer, clock) = flow(|_| {});
    for _ in 0..flow.verifier.limits.challenges.get() {
        begin(&flow, &peer);
    }
    assert!(matches!(flow.begin(&name("work")), Err(Refused::Busy)));
    assert_eq!(
        flow.pending.lock().unwrap().len(),
        flow.verifier.limits.challenges.get()
    );
    assert_eq!(
        flow.verifier.challenges.lock().unwrap().len(),
        flow.verifier.limits.challenges.get()
    );
    clock
        .ms
        .store(flow.verifier.limits.challenge_ms.get(), Ordering::Release);
    begin(&flow, &peer);
    assert_eq!(flow.pending.lock().unwrap().len(), 1);
    assert_eq!(flow.verifier.challenges.lock().unwrap().len(), 1);
    let verifier = flow.verifier.clone();
    drop(flow);
    assert_eq!(
        verifier.challenges.lock().unwrap().len(),
        0,
        "dropping the coordinator cancels retained attempts"
    );
}
