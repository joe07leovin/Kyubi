//! Signed simulator tokens, not an unverified-claims mock. No external service or real key.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::signature::RsaKeyPair;
use rsa::{pkcs1::DecodeRsaPrivateKey, pkcs8::DecodePrivateKey, traits::PublicKeyParts};
use serde_json::{Value, json};
use std::{
    num::NonZeroUsize,
    sync::{Arc, Barrier},
    thread,
};
const ISSUER: &str = "https://issuer.example/plant";
const CLIENT: &str = "site-client";
const SUBJECT: &str = "opaque-account";
// Existing disposable RSA fixture, never a site or identity-provider private key.
const KEY: &[u8] = include_bytes!(
    "../../../kyubi-iec104/src/tests/fixtures/identity-made-before-rsa-0.10/own/private/key.der"
);
pub(super) fn name(s: &str) -> Name {
    Name::new(s).unwrap()
}
fn time() -> Time {
    Time {
        unix_s: 1000,
        monotonic_ms: 1,
    }
}
pub(super) struct Fixture {
    signer: RsaKeyPair,
    keys: Vec<u8>,
}
impl Fixture {
    pub(super) fn new() -> Self {
        let signer = RsaKeyPair::from_pkcs8(KEY)
            .or_else(|_| RsaKeyPair::from_der(KEY))
            .unwrap();
        let private = rsa::PrivateKey::from_pkcs8_der(KEY)
            .or_else(|_| rsa::PrivateKey::from_pkcs1_der(KEY))
            .unwrap();
        let unpad = |v: &[u8]| {
            URL_SAFE_NO_PAD.encode(&v[v.iter().position(|b| *b != 0).unwrap_or(v.len())..])
        };
        let keys = serde_json::to_vec(&json!({"keys":[{"kty":"RSA","kid":"fixture","alg":"RS256","use":"sig","key_ops":["verify"],"n":unpad(&private.n().to_be_bytes()),"e":unpad(&private.e().to_be_bytes())}]})).unwrap();
        Self { signer, keys }
    }
    fn signed(&self, header: &Value, claims: &str) -> String {
        self.signed_header(&header.to_string(), claims)
    }
    fn signed_header(&self, header: &str, claims: &str) -> String {
        let signed = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header),
            URL_SAFE_NO_PAD.encode(claims)
        );
        let mut signature = vec![0; self.signer.public().modulus_len()];
        self.signer
            .sign(
                &ring::signature::RSA_PKCS1_SHA256,
                &ring::rand::SystemRandom::new(),
                signed.as_bytes(),
                &mut signature,
            )
            .unwrap();
        format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature))
    }
    pub(super) fn token(&self, nonce: &str, change: impl FnOnce(&mut Value)) -> String {
        let mut claims =
            json!({"iss":ISSUER,"sub":SUBJECT,"aud":CLIENT,"exp":1010,"iat":990,"nonce":nonce});
        change(&mut claims);
        self.signed(
            &json!({"alg":"RS256","kid":"fixture","typ":"JWT"}),
            &claims.to_string(),
        )
    }
    pub(super) fn verifier(&self, change: impl FnOnce(&mut Policy)) -> Verifier {
        let mut p = policy();
        change(&mut p);
        let keys = p
            .providers
            .iter()
            .map(|p| (p.id.clone(), self.keys.clone()))
            .collect();
        Verifier::capture(p, keys, &settings(), 0).unwrap()
    }
}
pub(super) fn settings() -> Settings {
    let mut s = Settings::bundled().unwrap();
    s.identities.clear();
    s.roles.clear();
    s.roles
        .insert(name("shift-reviewer"), vec![kyubi_engine_api::Group::Look]);
    s
}
pub(super) fn policy() -> Policy {
    let mut p = Policy::bundled().unwrap();
    p.providers.push(Provider {
        id: name("work"),
        issuer: ISSUER.into(),
        client_id: CLIENT.into(),
        algorithm: Algorithm::RS256,
        bindings: vec![Binding {
            subject: SUBJECT.into(),
            person: name("alice"),
            role: name("shift-reviewer"),
        }],
    });
    p
}
fn run(f: &Fixture, v: &Verifier, change: impl FnOnce(&mut Value)) -> Result<Caller, Refused> {
    let challenge = v.begin(&name("work"), time().monotonic_ms).unwrap();
    let token = f.token(challenge.nonce(), change);
    v.verify(&name("work"), challenge.nonce(), &token, time())
}
#[test]
fn exact_issuer_subject_mapping_and_local_role_data_determine_caller() {
    let f = Fixture::new();
    let v = f.verifier(|_| {});
    let caller = run(&f, &v, |c| {
        c["email"] = json!("admin@example.test");
        c["groups"] = json!(["owner"]);
        c["role"] = json!("operator");
    })
    .unwrap();
    assert_eq!(caller.person.as_ref().unwrap().as_str(), "alice");
    assert_eq!(caller.role.as_ref().unwrap().as_str(), "shift-reviewer");
    assert!(
        crate::rights::check(&settings().roles, &caller, kyubi_engine_api::Group::Look).is_ok()
    );
    assert_eq!(
        crate::rights::check(&settings().roles, &caller, kyubi_engine_api::Group::Act),
        Err(kyubi_engine_api::Error::Forbidden)
    );
    assert_eq!(
        run(&f, &v, |c| c["sub"] = json!("not-mapped")),
        Err(Refused::Unmapped)
    );
    let mut keyless = Policy::bundled().unwrap();
    keyless.providers.clear();
    let disabled = Verifier::capture(keyless, BTreeMap::new(), &settings(), 0).unwrap();
    assert!(matches!(
        disabled.begin(&name("work"), 1),
        Err(Refused::Policy)
    ));
}
#[test]
fn signature_issuer_audience_nonce_and_claim_shapes_fail_closed() {
    let f = Fixture::new();
    let v = f.verifier(|_| {});
    for (field, value) in [
        ("iss", json!("https://other.example/plant")),
        ("iss", json!(format!("{ISSUER}/"))),
        ("aud", json!("other-client")),
        ("aud", json!([])),
        ("aud", json!([CLIENT, CLIENT])),
        ("aud", json!([CLIENT, "other-client"])),
        ("azp", json!("other-client")),
        ("nonce", json!("other-attempt")),
        ("sub", json!("")),
        ("sub", json!("canary\n")),
        ("exp", json!("1010")),
        ("iat", json!(-1)),
        ("iat", json!(1010)),
        ("exp", Value::Null),
    ] {
        assert_eq!(
            run(&f, &v, |c| c[field] = value),
            Err(Refused::Token),
            "{field}"
        );
    }
    assert!(
        run(&f, &v, |c| {
            c["aud"] = json!([CLIENT, "other-client"]);
            c["azp"] = json!(CLIENT);
        })
        .is_ok()
    );
    let c = v.begin(&name("work"), 1).unwrap();
    let mut token = f.token(c.nonce(), |_| {}).into_bytes();
    let i = token.len() - 3;
    token[i] = if token[i] == b'A' { b'B' } else { b'A' };
    assert_eq!(
        v.verify(
            &name("work"),
            c.nonce(),
            &String::from_utf8(token).unwrap(),
            time()
        ),
        Err(Refused::Token)
    );
    for header in [
        json!({"alg":"none","kid":"fixture"}),
        json!({"alg":"HS256","kid":"fixture"}),
        json!({"alg":"RS256","kid":"other"}),
        json!({"alg":"RS256","kid":"fixture","jku":"https://attacker.invalid/keys"}),
        json!({"alg":"RS256","kid":"fixture","crit":["b64"],"b64":false}),
        json!({"alg":"RS256","kid":"fixture","typ":"at+jwt"}),
    ] {
        let c = v.begin(&name("work"), 1).unwrap();
        let token = f.signed(&header, &json!({"iss":ISSUER,"sub":SUBJECT,"aud":CLIENT,"exp":1010,"iat":990,"nonce":c.nonce()}).to_string());
        assert_eq!(
            v.verify(&name("work"), c.nonce(), &token, time()),
            Err(Refused::Token)
        );
    }
}
#[test]
fn duplicate_security_claims_malformed_oversize_and_deep_tokens_are_refused_without_echo() {
    let f = Fixture::new();
    let v = f.verifier(|_| {});
    for raw in [
        "",
        "one",
        "a.b.c.d",
        "a.b.",
        "eyJhbGciOiJub25lIn0.e30.",
        "CANARY-DO-NOT-ECHO",
    ] {
        let c = v.begin(&name("work"), 1).unwrap();
        let refusal = v.verify(&name("work"), c.nonce(), raw, time()).unwrap_err();
        assert_eq!(refusal, Refused::Token);
        assert!(!format!("{refusal:?} {refusal}").contains("CANARY"));
    }
    let c = v.begin(&name("work"), 1).unwrap();
    let claims = format!(
        "{{\"iss\":\"{ISSUER}\",\"iss\":\"{ISSUER}\",\"sub\":\"{SUBJECT}\",\"aud\":\"{CLIENT}\",\"exp\":1010,\"iat\":990,\"nonce\":\"{}\"}}",
        c.nonce()
    );
    let token = f.signed(&json!({"alg":"RS256","kid":"fixture"}), &claims);
    assert_eq!(
        v.verify(&name("work"), c.nonce(), &token, time()),
        Err(Refused::Token)
    );
    let c = v.begin(&name("work"), 1).unwrap();
    let oversized = "x".repeat(v.limits.token_bytes.get() + 1);
    assert_eq!(
        v.verify(&name("work"), c.nonce(), &oversized, time()),
        Err(Refused::Token)
    );
    assert_eq!(
        run(&f, &v, |c| {
            let mut nested = Value::Null;
            for _ in 0..v.limits.json_depth.get() + 1 {
                nested = json!([nested]);
            }
            c["extension"] = nested;
        }),
        Err(Refused::Token)
    );
}
#[test]
fn time_limits_use_injected_utc_and_monotonic_clocks_including_boundaries_and_overflow() {
    let f = Fixture::new();
    let v = f.verifier(|p| p.limits.clock_skew_s = 0);
    for (field, value) in [("exp", 1000), ("iat", 1001), ("nbf", 1001)] {
        assert_eq!(
            run(&f, &v, |c| c[field] = json!(value)),
            Err(Refused::Token)
        );
    }
    let skew = f.verifier(|p| p.limits.clock_skew_s = 2);
    assert!(run(&f, &skew, |c| c["iat"] = json!(1002)).is_ok());
    assert_eq!(
        run(&f, &skew, |c| c["iat"] = json!(1003)),
        Err(Refused::Token)
    );
    assert!(run(&f, &skew, |c| c["exp"] = json!(999)).is_ok());
    assert_eq!(
        run(&f, &skew, |c| c["exp"] = json!(998)),
        Err(Refused::Token)
    );
    let short = f.verifier(|p| {
        p.limits.token_age_s = 5.try_into().unwrap();
        p.limits.clock_skew_s = 0;
    });
    assert_eq!(run(&f, &short, |_| {}), Err(Refused::Token));
    // Local token age still bounds acceptance even if the provider gives a far-future expiry.
    assert!(run(&f, &v, |c| c["exp"] = json!(u64::MAX)).is_ok());
    assert_eq!(
        run(&f, &skew, |c| c["exp"] = json!(u64::MAX)),
        Err(Refused::Token)
    );
    let c = v.begin(&name("work"), 10).unwrap();
    let token = f.token(c.nonce(), |_| {});
    assert_eq!(
        v.verify(
            &name("work"),
            c.nonce(),
            &token,
            Time {
                unix_s: 1000,
                monotonic_ms: 9
            }
        ),
        Err(Refused::Challenge)
    );
    let c = v.begin(&name("work"), 1).unwrap();
    let token = f.token(c.nonce(), |_| {});
    assert_eq!(
        v.verify(
            &name("work"),
            c.nonce(),
            &token,
            Time {
                unix_s: 1000,
                monotonic_ms: 1 + v.limits.challenge_ms.get()
            }
        ),
        Err(Refused::Challenge)
    );
    assert!(matches!(
        v.begin(&name("work"), v.until_ms),
        Err(Refused::KeysExpired)
    ));
    let p = policy();
    let keys = BTreeMap::from([(name("work"), f.keys.clone())]);
    assert!(matches!(
        Verifier::capture(p, keys, &settings(), u64::MAX),
        Err(Refused::Policy)
    ));
}
#[test]
fn challenge_capacity_busy_admission_and_one_use_are_explicit() {
    let f = Fixture::new();
    let v = f.verifier(|p| p.limits.challenges = NonZeroUsize::MIN);
    let c = v.begin(&name("work"), 1).unwrap();
    assert!(matches!(v.begin(&name("work"), 1), Err(Refused::Busy)));
    v.checks
        .store(v.limits.checks_in_flight.get(), Ordering::Release);
    let token = f.token(c.nonce(), |_| {});
    assert_eq!(
        v.verify(&name("work"), c.nonce(), &token, time()),
        Err(Refused::Busy)
    );
    assert_eq!(
        v.challenges.lock().unwrap().len(),
        1,
        "busy is not an admitted attempt"
    );
    v.checks.store(0, Ordering::Release);
    v.verify(&name("work"), c.nonce(), &token, time()).unwrap();
    assert_eq!(
        v.verify(&name("work"), c.nonce(), &token, time()),
        Err(Refused::Challenge)
    );
    let failed = v.begin(&name("work"), 1).unwrap();
    assert_eq!(
        v.verify(&name("work"), failed.nonce(), "bad", time()),
        Err(Refused::Token)
    );
    let corrected = f.token(failed.nonce(), |_| {});
    assert_eq!(
        v.verify(&name("work"), failed.nonce(), &corrected, time()),
        Err(Refused::Challenge)
    );
    let expired = v.begin(&name("work"), 1).unwrap();
    assert!(
        v.begin(&name("work"), v.limits.challenge_ms.get() + 1)
            .is_ok()
    );
    assert_eq!(
        v.verify(&name("work"), expired.nonce(), &token, time()),
        Err(Refused::Challenge)
    );
}
#[test]
fn concurrent_replay_has_one_winner_and_signed_load_keeps_state_bounded() {
    let f = Arc::new(Fixture::new());
    let v = Arc::new(f.verifier(|p| p.limits.checks_in_flight = 16.try_into().unwrap()));
    let c = v.begin(&name("work"), 1).unwrap();
    let token = Arc::new(f.token(c.nonce(), |_| {}));
    let nonce = Arc::new(c.nonce().to_owned());
    let barrier = Arc::new(Barrier::new(16));
    let threads: Vec<_> = (0..16)
        .map(|_| {
            let v = v.clone();
            let t = token.clone();
            let n = nonce.clone();
            let b = barrier.clone();
            thread::spawn(move || {
                b.wait();
                v.verify(&name("work"), &n, &t, time())
            })
        })
        .collect();
    let mut accepted = 0;
    for worker in threads {
        match worker.join().unwrap() {
            Ok(_) => accepted += 1,
            Err(Refused::Challenge | Refused::Busy) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(accepted, 1);
    assert_eq!(v.challenges.lock().unwrap().len(), 0);
    let started = std::time::Instant::now();
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let v = v.clone();
            let f = f.clone();
            thread::spawn(move || {
                for _ in 0..64 {
                    run(&f, &v, |_| {}).unwrap();
                    assert!(v.challenges.lock().unwrap().len() <= v.limits.challenges.get());
                }
            })
        })
        .collect();
    for worker in threads {
        worker.join().unwrap();
    }
    eprintln!(
        "OIDC signed load: 512 accepted, elapsed {:?}; no latency/plant capacity claim",
        started.elapsed()
    );
    assert_eq!(v.challenges.lock().unwrap().len(), 0);
    assert_eq!(v.checks.load(Ordering::Acquire), 0);
}
#[test]
fn policy_and_public_keys_refuse_ambiguity_bad_roles_bounds_and_private_material() {
    let f = Fixture::new();
    let capture = |p: Policy, bytes: Vec<u8>| {
        Verifier::capture(p, BTreeMap::from([(name("work"), bytes)]), &settings(), 0)
    };
    let mut p = policy();
    p.providers[0].bindings[0].role = name("unknown");
    assert!(matches!(capture(p, f.keys.clone()), Err(Refused::Policy)));
    let mut p = policy();
    let duplicate = p.providers[0].bindings[0].clone();
    p.providers[0].bindings.push(duplicate);
    assert!(matches!(capture(p, f.keys.clone()), Err(Refused::Policy)));
    for issuer in [
        "http://issuer.example",
        "https://user:password@issuer.example",
        "https://issuer.example?x=1",
        "https://issuer.example/#fragment",
    ] {
        let mut p = policy();
        p.providers[0].issuer = issuer.into();
        assert!(matches!(capture(p, f.keys.clone()), Err(Refused::Policy)));
    }
    for bytes in [
        b"not JSON".to_vec(),
        b"{\"keys\":[]}".to_vec(),
        vec![b'x'; policy().limits.jwks_bytes.get() + 1],
    ] {
        assert!(matches!(capture(policy(), bytes), Err(Refused::Policy)));
    }
    let mut keys: Value = serde_json::from_slice(&f.keys).unwrap();
    keys["keys"][0]["d"] = json!("PRIVATE-CANARY");
    let e = capture(policy(), serde_json::to_vec(&keys).unwrap())
        .err()
        .unwrap();
    assert_eq!(e, Refused::Policy);
    assert!(!format!("{e:?} {e}").contains("PRIVATE-CANARY"));
    let mut keys: Value = serde_json::from_slice(&f.keys).unwrap();
    let duplicate = keys["keys"][0].clone();
    keys["keys"].as_array_mut().unwrap().push(duplicate);
    assert!(matches!(
        capture(policy(), serde_json::to_vec(&keys).unwrap()),
        Err(Refused::Policy)
    ));
    let mut p = policy();
    p.limits.key_bytes = NonZeroUsize::MIN;
    assert!(matches!(capture(p, f.keys.clone()), Err(Refused::Policy)));
    let mut p = policy();
    p.limits.keys = NonZeroUsize::MIN;
    let mut keys: Value = serde_json::from_slice(&f.keys).unwrap();
    keys["keys"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kty":"EC","kid":"other"}));
    assert!(matches!(
        capture(p, serde_json::to_vec(&keys).unwrap()),
        Err(Refused::Policy)
    ));
}

#[test]
fn identical_subjects_at_distinct_issuers_are_distinct_and_cannot_cross_login_attempts() {
    let f = Fixture::new();
    let mut p = policy();
    let mut second = p.providers[0].clone();
    second.id = name("other");
    second.issuer = "https://other.example/site".into();
    second.bindings[0].person = name("bob");
    p.providers.push(second);
    let keys = p
        .providers
        .iter()
        .map(|p| (p.id.clone(), f.keys.clone()))
        .collect();
    let v = Verifier::capture(p, keys, &settings(), 0).unwrap();
    let c = v.begin(&name("other"), 1).unwrap();
    let token = f.token(c.nonce(), |c| {
        c["iss"] = json!("https://other.example/site")
    });
    let caller = v.verify(&name("other"), c.nonce(), &token, time()).unwrap();
    assert_eq!(caller.person.unwrap().as_str(), "bob");
    let c = v.begin(&name("work"), 1).unwrap();
    let token = f.token(c.nonce(), |c| {
        c["iss"] = json!("https://other.example/site")
    });
    assert_eq!(
        v.verify(&name("work"), c.nonce(), &token, time()),
        Err(Refused::Token)
    );
    let mut p = policy();
    let mut duplicate = p.providers[0].clone();
    duplicate.id = name("alternate-client");
    duplicate.client_id = "other-client".into();
    duplicate.bindings[0].person = name("different-person");
    p.providers.push(duplicate);
    let keys = p
        .providers
        .iter()
        .map(|p| (p.id.clone(), f.keys.clone()))
        .collect();
    assert!(matches!(
        Verifier::capture(p, keys, &settings(), 0),
        Err(Refused::Policy)
    ));
}

#[test]
fn unknown_callbacks_never_allocate_a_person_or_challenge_and_time_cannot_rewind_key_capture() {
    let f = Fixture::new();
    let v = f.verifier(|_| {});
    let nonce = "0".repeat(64);
    for _ in 0..10_000 {
        assert_eq!(
            v.verify(&name("work"), &nonce, "untrusted", time()),
            Err(Refused::Challenge)
        );
    }
    assert_eq!(v.challenges.lock().unwrap().len(), 0);
    assert_eq!(v.checks.load(Ordering::Acquire), 0);
    let p = policy();
    let keys = BTreeMap::from([(name("work"), f.keys.clone())]);
    let captured = Verifier::capture(p, keys, &settings(), 10).unwrap();
    assert!(matches!(
        captured.begin(&name("work"), 9),
        Err(Refused::KeysExpired)
    ));
}

#[test]
fn concurrent_check_admission_holds_the_budget_until_guards_drop() {
    let checks = AtomicUsize::new(0);
    let entered = Barrier::new(16);
    let release = Barrier::new(16);
    thread::scope(|scope| {
        for _ in 0..16 {
            let (checks, entered, release) = (&checks, &entered, &release);
            scope.spawn(move || {
                let guard = Check::acquire(checks, 3);
                entered.wait();
                assert_eq!(checks.load(Ordering::Acquire), 3);
                release.wait();
                drop(guard);
            });
        }
    });
    assert_eq!(checks.load(Ordering::Acquire), 0);
    let guard = Check::acquire(&checks, 1).unwrap();
    assert!(matches!(Check::acquire(&checks, 1), Err(Refused::Busy)));
    drop(guard);
    assert!(Check::acquire(&checks, 1).is_ok());
}

// Provider-shaped headers use only a disposable key and issuer. The private
// deployment_hint fields below are invented extension controls, not provider claims.
fn entra_header() -> Value {
    json!({"alg":"RS256","typ":"JWT","kid":"fixture","x5t":"unused-thumbprint"})
}
fn google_header() -> Value {
    json!({"alg":"RS256","kid":"fixture","typ":"JWT","deployment_hint":{"region":"example"}})
}
fn okta_header() -> Value {
    json!({"typ":"JWT","kid":"fixture","alg":"RS256","deployment_hint":["example"]})
}
fn signed_header_token(f: &Fixture, header: &Value, nonce: &str) -> String {
    f.signed(
        header,
        &json!({"iss":ISSUER,"sub":SUBJECT,"aud":CLIENT,"exp":1010,"iat":990,"nonce":nonce})
            .to_string(),
    )
}
fn accepts_opaque_header(header: Value) {
    let f = Fixture::new();
    let v = f.verifier(|_| {});
    let c = v.begin(&name("work"), 1).unwrap();
    let token = signed_header_token(&f, &header, c.nonce());
    let caller = v.verify(&name("work"), c.nonce(), &token, time()).unwrap();
    assert_eq!(caller.person.unwrap().as_str(), "alice");
    assert_eq!(caller.role.unwrap().as_str(), "shift-reviewer");
}
fn refuses_header_trust_changes(header: Value) {
    let f = Fixture::new();
    let v = f.verifier(|_| {});
    for (field, value) in [
        ("crit", json!([])),
        ("b64", json!(true)),
        ("b64", json!(false)),
        ("jku", json!("https://attacker.invalid/keys")),
        ("jwk", json!({"kty":"RSA","kid":"fixture"})),
        ("x5u", json!("https://attacker.invalid/cert")),
        ("x5c", json!(["attacker-certificate"])),
    ] {
        for value in [value, Value::Null] {
            let c = v.begin(&name("work"), 1).unwrap();
            let mut altered = header.clone();
            altered[field] = value;
            let token = signed_header_token(&f, &altered, c.nonce());
            assert_eq!(
                v.verify(&name("work"), c.nonce(), &token, time()),
                Err(Refused::Token),
                "{field}"
            );
            // A failed callback cannot be repaired and replayed on the consumed attempt.
            let corrected = signed_header_token(&f, &header, c.nonce());
            assert_eq!(
                v.verify(&name("work"), c.nonce(), &corrected, time()),
                Err(Refused::Challenge)
            );
        }
    }
}
#[test]
fn entra_shaped_id_token_accepts_a_noncritical_thumbprint() {
    accepts_opaque_header(entra_header());
}
#[test]
fn entra_shaped_id_token_refuses_processing_and_key_source_headers() {
    refuses_header_trust_changes(entra_header());
}
#[test]
fn google_shaped_id_token_accepts_opaque_extension_metadata() {
    accepts_opaque_header(google_header());
}
#[test]
fn google_shaped_id_token_refuses_processing_and_key_source_headers() {
    refuses_header_trust_changes(google_header());
}
#[test]
fn okta_shaped_id_token_accepts_opaque_extension_metadata() {
    accepts_opaque_header(okta_header());
}
#[test]
fn okta_shaped_id_token_refuses_processing_and_key_source_headers() {
    refuses_header_trust_changes(okta_header());
}
#[test]
fn ignored_header_metadata_cannot_replace_security_fields_or_claims() {
    let f = Fixture::new();
    let v = f.verifier(|_| {});
    for duplicate in [
        r#""alg":"none","alg":"RS256","kid":"fixture""#,
        r#""alg":"RS256","kid":"other","kid":"fixture""#,
        r#""alg":"RS256","kid":"fixture","typ":"at+jwt","typ":"JWT""#,
    ] {
        let c = v.begin(&name("work"), 1).unwrap();
        let header = format!("{{{duplicate}}}");
        let claims =
            json!({"iss":ISSUER,"sub":SUBJECT,"aud":CLIENT,"exp":1010,"iat":990,"nonce":c.nonce()});
        let token = f.signed_header(&header, &claims.to_string());
        assert_eq!(
            v.verify(&name("work"), c.nonce(), &token, time()),
            Err(Refused::Token)
        );
    }
    let c = v.begin(&name("work"), 1).unwrap();
    let original = signed_header_token(&f, &entra_header(), c.nonce());
    let (_, tail) = original.split_once('.').unwrap();
    let mut altered = entra_header();
    altered["x5t"] = json!("changed-without-signing");
    let tampered = format!("{}.{tail}", URL_SAFE_NO_PAD.encode(altered.to_string()));
    assert_eq!(
        v.verify(&name("work"), c.nonce(), &tampered, time()),
        Err(Refused::Token)
    );
    let c = v.begin(&name("work"), 1).unwrap();
    let mut header = entra_header();
    header["sub"] = json!(SUBJECT);
    header["roles"] = json!(["owner"]);
    let token = f.signed(
        &header,
        &json!({"iss":ISSUER,"sub":"unmapped","aud":CLIENT,"exp":1010,"iat":990,"nonce":c.nonce()})
            .to_string(),
    );
    assert_eq!(
        v.verify(&name("work"), c.nonce(), &token, time()),
        Err(Refused::Unmapped)
    );
}
#[test]
fn ignored_header_extensions_still_obey_byte_and_depth_limits() {
    let f = Fixture::new();
    let v = f.verifier(|_| {});
    let mut nested = Value::Null;
    for _ in 0..v.limits.json_depth.get() + 1 {
        nested = json!([nested]);
    }
    for extra in [nested, json!("x".repeat(v.limits.token_bytes.get()))] {
        let c = v.begin(&name("work"), 1).unwrap();
        let mut header = google_header();
        header["extra"] = extra;
        let token = signed_header_token(&f, &header, c.nonce());
        assert_eq!(
            v.verify(&name("work"), c.nonce(), &token, time()),
            Err(Refused::Token)
        );
    }
}
