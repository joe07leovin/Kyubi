#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Hole 63: every check of a signature, a registration, the policy chain and the kill switch,
//! with the hostile case for each.
use super::cbor::{self, CborError, CborLimits, Value};
use super::digest::{Purpose, RequestFacts, challenge, clear_kill};
use super::policy::{
    Admission, ApprovalPolicy, FrontDoorKey, Head, Person, PolicyError, Recovery,
    RecoverySignature, SignedPolicy, TargetClass, admit,
};
use super::registration;
use super::testing::{GOOD_FLAGS, SoftKey, cbor as w, countersign, limits, sign_policy, site};
use super::trust::{TrustEvent, TrustState, engaged_digest};
use super::webauthn::{self, AssertionError, Site};
use kyubi_adapter_contract::adapter_write::{Assertion, FrontDoorSignature};
use ring::signature::KeyPair as _;
use std::collections::BTreeMap;
use std::num::NonZeroU32;

const CODE: &str = "K7QF-2M9X-VR4D-8HTM-PW3C";

fn cbor_limits() -> CborLimits {
    CborLimits {
        max_bytes: 4096,
        max_depth: 4,
        max_items: 64,
    }
}

fn recovery_pair() -> ring::signature::Ed25519KeyPair {
    crate::keys::recovery_signing_key(CODE, b"site-salt", NonZeroU32::new(10).unwrap()).unwrap()
}

/// A policy: `admins` and `approvers` by key, one class `pumps` needing `n` approvers.
fn policy(admins: &[(&str, &SoftKey)], approvers: &[(&str, &SoftKey)], n: u32) -> ApprovalPolicy {
    let mut people: Vec<Person> = admins
        .iter()
        .map(|(name, key)| Person {
            name: (*name).into(),
            keys: vec![key.key()],
            admin: true,
            requests: false,
            approves: vec![],
        })
        .collect();
    people.extend(approvers.iter().map(|(name, key)| Person {
        name: (*name).into(),
        keys: vec![key.key()],
        admin: false,
        requests: true,
        approves: vec!["pumps".into()],
    }));
    ApprovalPolicy {
        version: 1,
        previous: kyubi_fs::hex::encode(&[0; 32]),
        site: site(),
        people,
        quorum: 1,
        classes: vec![TargetClass {
            name: "pumps".into(),
            targets: vec!["speed".into()],
            approvers: n,
            weaker_tier: false,
        }],
        unsigned_requesters: vec!["rule-hot-tank".into()],
        kill_clear_approvals: 1,
        recovery: Recovery {
            public: kyubi_fs::hex::encode(recovery_pair().public_key().as_ref()),
            salt: kyubi_fs::hex::encode(b"site-salt"),
            rounds: 10,
            min_interval_ms: 60_000,
        },
        front_door: None,
        limits: limits(),
    }
}

fn next(of: &ApprovalPolicy, previous: [u8; 32]) -> ApprovalPolicy {
    ApprovalPolicy {
        version: of.version + 1,
        previous: kyubi_fs::hex::encode(&previous),
        ..of.clone()
    }
}

fn facts<'a>(value: i64, policy: &'a [u8; 32]) -> RequestFacts<'a> {
    RequestFacts {
        id: "w-1",
        target: "speed",
        encoding: "i16be",
        value,
        parameters: &[],
        unit: "rpm",
        by: "ann",
        issued_at_ms: 1_000,
        expires_at_ms: 31_000,
        gateway_policy: &[9; 32],
        approval_policy: policy,
    }
}

// ---- CBOR ----

#[test]
fn cbor_reads_the_subset_and_refuses_everything_else() {
    let good = w::map(vec![
        (w::text("a"), w::int(-7)),
        (
            w::int(1),
            w::array(vec![w::bytes(b"xy"), vec![0xf5], vec![0xf6]]),
        ),
    ]);
    let value = cbor::decode(&good, cbor_limits()).unwrap();
    assert_eq!(value.text_key("a").and_then(Value::as_int), Some(-7));
    assert_eq!(
        value.int_key(1),
        Some(&Value::Array(vec![
            Value::Bytes(b"xy".to_vec()),
            Value::Bool(true),
            Value::Null
        ]))
    );
    let refused = |bytes: &[u8], why: CborError| {
        assert_eq!(cbor::decode(bytes, cbor_limits()), Err(why), "{bytes:x?}");
    };
    // Truncated: a string claiming more bytes than are there, a header cut short.
    refused(&[0x45, 1, 2], CborError::Truncated);
    refused(&[0x19, 1], CborError::Truncated);
    refused(&[], CborError::Truncated);
    // A huge length header allocates nothing: refused before reading.
    refused(&w::raw_head(2, u64::MAX), CborError::Truncated);
    refused(&w::raw_head(4, u64::MAX), CborError::Truncated);
    refused(&w::raw_head(5, 1 << 40), CborError::Truncated);
    // Outside the subset.
    refused(
        &[0x5f, 0xff],
        CborError::Unsupported("an indefinite length"),
    );
    refused(&[0xc0, 0x00], CborError::Unsupported("a tag"));
    refused(
        &[0xfb, 0, 0, 0, 0, 0, 0, 0, 0],
        CborError::Unsupported("a float"),
    );
    refused(&[0x1c], CborError::Unsupported("a reserved value"));
    refused(&[0xf0], CborError::Unsupported("a simple value"));
    // Two readers could take different values: refused.
    refused(
        &w::map(vec![(w::int(1), w::int(1)), (w::int(1), w::int(2))]),
        CborError::DuplicateKey,
    );
    refused(&[0x62, 0xff, 0xfe], CborError::InvalidText);
    refused(&[0x01, 0x01], CborError::Trailing);
    // Deep nesting and many items stop at the limits.
    let mut deep = w::int(0);
    for _ in 0..10 {
        deep = w::array(vec![deep]);
    }
    refused(&deep, CborError::TooDeep);
    refused(
        &w::array((0..100).map(|_| w::int(0)).collect()),
        CborError::TooMany,
    );
    refused(&vec![0x40; 5000], CborError::Oversized);
}

// ---- Registration ----

#[test]
fn a_security_key_registers_with_none_or_self_attestation_es256_and_ed25519() {
    let challenge = [3; 32];
    for key in [SoftKey::es256("cred-a"), SoftKey::ed25519("cred-b")] {
        for packed in [false, true] {
            let (object, client) = key.register(&site(), &challenge, packed);
            let registered =
                registration::verify(&object, &client, &site(), &challenge, cbor_limits(), 255)
                    .unwrap();
            assert_eq!(registered.credential, key.credential());
            assert_eq!(registered.key, key.public());
            assert_eq!(
                registered.attestation,
                if packed { "packed-self" } else { "none" }
            );
        }
    }
}

#[test]
fn a_hostile_registration_is_refused_with_its_reason() {
    let key = SoftKey::es256("cred-a");
    let challenge = [3; 32];
    let verify = |object: &[u8], client: &[u8], at: &Site| {
        registration::verify(object, client, at, &challenge, cbor_limits(), 255)
    };
    let (object, client) = key.register(&site(), &challenge, false);
    // Another challenge, another site.
    assert!(registration::verify(&object, &client, &site(), &[4; 32], cbor_limits(), 255).is_err());
    let other = Site {
        hostname: "other.example".into(),
        origin: "https://other.example".into(),
    };
    assert!(verify(&object, &client, &other).is_err());
    // No PIN; a synced passkey; no attested key.
    for flags in [0x41, 0x4d, 0x05] {
        let (object, client) = key.register_with(&site(), &challenge, false, flags, &[]);
        assert!(
            verify(&object, &client, &site()).is_err(),
            "flags {flags:x}"
        );
    }
    // Bytes after the key without the extension flag.
    let (object, client) = key.register_with(&site(), &challenge, false, 0x45, &[0x00]);
    assert!(verify(&object, &client, &site()).is_err());
    // A self-attestation signed by another key.
    let (forged, forged_client) = SoftKey::es256("cred-a").register(&site(), &challenge, true);
    let mut object_value = cbor::decode(&forged, cbor_limits()).unwrap();
    let (honest, _) = key.register(&site(), &challenge, false);
    let honest = cbor::decode(&honest, cbor_limits()).unwrap();
    if let Value::Map(pairs) = &mut object_value {
        for (k, v) in pairs.iter_mut() {
            if *k == Value::Text("authData".into()) {
                *v = honest.text_key("authData").unwrap().clone();
            }
        }
    }
    let rebuilt = rebuild(&object_value);
    assert!(matches!(
        verify(&rebuilt, &forged_client, &site()),
        Err(registration::RegistrationError::SelfSignature)
    ));
    // A certificate chain and an unknown format are not taken.
    for (fmt, statement) in [
        ("packed", w::map(vec![(w::text("x5c"), w::array(vec![]))])),
        ("tpm", w::map(vec![])),
        ("none", w::map(vec![(w::text("alg"), w::int(-7))])),
    ] {
        let object = w::map(vec![
            (w::text("fmt"), w::text(fmt)),
            (w::text("attStmt"), statement),
            (
                w::text("authData"),
                w::bytes(honest.text_key("authData").unwrap().as_bytes().unwrap()),
            ),
        ]);
        assert!(verify(&object, &client, &site()).is_err(), "{fmt}");
    }
    // Garbage, and an id longer than allowed.
    assert!(verify(b"\xff\x00garbage", &client, &site()).is_err());
    assert!(registration::verify(&object, &client, &site(), &challenge, cbor_limits(), 3).is_err());
    // An IP address is never a site.
    let ip = Site {
        hostname: "192.168.1.20".into(),
        origin: "https://192.168.1.20".into(),
    };
    assert!(ip.validate().unwrap_err().contains("IP address"));
    assert!(
        Site {
            hostname: "kyubi.example".into(),
            origin: "http://kyubi.example".into()
        }
        .validate()
        .is_err()
    );
    site().validate().unwrap();
}

fn rebuild(value: &Value) -> Vec<u8> {
    match value {
        Value::Int(n) => w::int(*n),
        Value::Bytes(b) => w::bytes(b),
        Value::Text(t) => w::text(t),
        Value::Array(items) => w::array(items.iter().map(rebuild).collect()),
        Value::Map(pairs) => w::map(
            pairs
                .iter()
                .map(|(k, v)| (rebuild(k), rebuild(v)))
                .collect(),
        ),
        Value::Bool(b) => vec![if *b { 0xf5 } else { 0xf4 }],
        Value::Null => vec![0xf6],
    }
}

// ---- Assertions ----

#[test]
fn an_assertion_is_believed_only_for_this_site_this_digest_with_pin_and_a_rising_counter() {
    let key = SoftKey::es256("cred-a");
    let digest = facts(5, &[1; 32]).digest();
    let expect = challenge(Purpose::Approve, &digest);
    let check = |signature, seen| {
        webauthn::verify(&signature, &key.public(), seen, &site(), &expect, &limits())
    };
    let good = key.sign(&site(), Purpose::Approve, &digest);
    assert_eq!(check(good.clone(), 0).unwrap().count, 1);
    // A replay of the same signature: its counter did not go up.
    assert_eq!(check(good, 1), Err(AssertionError::Counter));
    // An approval for a different value, or for another purpose, is another challenge.
    let other = facts(6, &[1; 32]).digest();
    assert!(matches!(
        check(key.sign(&site(), Purpose::Approve, &other), 0),
        Err(AssertionError::ClientData(_))
    ));
    assert!(matches!(
        check(key.sign(&site(), Purpose::Request, &digest), 0),
        Err(AssertionError::ClientData(_))
    ));
    let cases = [
        (
            "other.example",
            "https://kyubi.example",
            "webauthn.get",
            GOOD_FLAGS,
        ),
        (
            "kyubi.example",
            "https://evil.example",
            "webauthn.get",
            GOOD_FLAGS,
        ),
        (
            "kyubi.example",
            "https://kyubi.example",
            "webauthn.create",
            GOOD_FLAGS,
        ),
        (
            "kyubi.example",
            "https://kyubi.example",
            "webauthn.get",
            0x01,
        ),
        (
            "kyubi.example",
            "https://kyubi.example",
            "webauthn.get",
            0x04,
        ),
        (
            "kyubi.example",
            "https://kyubi.example",
            "webauthn.get",
            0x0d,
        ),
    ];
    for (rp, origin, kind, flags) in cases {
        let signature = key.sign_with(rp, origin, kind, &expect, flags, 50);
        assert!(
            check(signature, 0).is_err(),
            "{rp} {origin} {kind} {flags:x}"
        );
    }
    // Another key's signature.
    let stranger = SoftKey::es256("cred-a");
    assert_eq!(
        check(stranger.sign(&site(), Purpose::Approve, &digest), 0),
        Err(AssertionError::Signature)
    );
    // Tampered and oversized parts.
    let mut tampered = key.sign(&site(), Purpose::Approve, &digest);
    tampered.signature.replace_range(0..2, "AA");
    assert!(check(tampered, 0).is_err());
    let mut huge = key.sign(&site(), Purpose::Approve, &digest);
    huge.client_data = "A".repeat(100_000);
    assert_eq!(check(huge, 0), Err(AssertionError::Shape));
    // A key that keeps no counter: accepted, marked "no counter".
    let flat = SoftKey::ed25519("cred-z").without_counter();
    let checked = webauthn::verify(
        &flat.sign(&site(), Purpose::Approve, &digest),
        &flat.public(),
        0,
        &site(),
        &expect,
        &limits(),
    )
    .unwrap();
    assert!(!checked.counter);
    // Once a counter was seen, 0 is a copied key.
    assert_eq!(
        webauthn::verify(
            &flat.sign(&site(), Purpose::Approve, &digest),
            &flat.public(),
            3,
            &site(),
            &expect,
            &limits()
        ),
        Err(AssertionError::Counter)
    );
}

// ---- The policy chain ----

#[test]
fn the_first_policy_is_trusted_on_first_use_and_each_next_one_needs_the_admins_quorum() {
    let (root, bea) = (SoftKey::es256("root"), SoftKey::es256("bea"));
    let first = policy(&[("root", &root)], &[("bea", &bea)], 1);
    let counters = BTreeMap::new();
    // Unsigned, or signed by a non-admin: refused.
    let unsigned = SignedPolicy {
        policy: first.clone(),
        signatures: vec![],
        recovery: None,
    };
    assert!(matches!(
        admit(None, &unsigned, &counters, None, 0),
        Err(PolicyError::Unsigned { .. })
    ));
    assert!(
        admit(
            None,
            &sign_policy(first.clone(), &[&bea]),
            &counters,
            None,
            0
        )
        .is_err()
    );
    let admitted = admit(
        None,
        &sign_policy(first.clone(), &[&root]),
        &counters,
        None,
        0,
    )
    .unwrap();
    assert!(
        matches!(admitted.admission, Admission::FirstUse { ref fingerprints } if fingerprints.len() == 1)
    );
    let head = Head {
        policy: first.clone(),
        digest: admitted.digest,
    };
    // The next version, signed by the admin in force.
    let mut second = next(&first, admitted.digest);
    second.people[1].approves.clear();
    second.classes[0].approvers = 1;
    second.people.push(Person {
        name: "cy".into(),
        keys: vec![SoftKey::es256("cy").key()],
        admin: false,
        requests: false,
        approves: vec!["pumps".into()],
    });
    let signed_second = sign_policy(second.clone(), &[&root]);
    let moved: BTreeMap<_, _> = admitted.counters.into_iter().collect();
    assert_eq!(
        admit(Some(&head), &signed_second, &moved, None, 0)
            .unwrap()
            .admission,
        Admission::Quorum
    );
    // A new admin cannot sign itself in: the signers are the previous version's admins.
    let intruder = SoftKey::es256("intruder");
    let mut grab = next(&first, head.digest);
    grab.people.push(Person {
        name: "intruder".into(),
        keys: vec![intruder.key()],
        admin: true,
        requests: false,
        approves: vec![],
    });
    assert!(
        admit(
            Some(&head),
            &sign_policy(grab, &[&intruder]),
            &moved,
            None,
            0
        )
        .is_err()
    );
    // Rollback: the first version again, or a skipped one, is out of sequence.
    assert!(matches!(
        admit(
            Some(&head),
            &sign_policy(first.clone(), &[&root]),
            &moved,
            None,
            0
        ),
        Err(PolicyError::OutOfSequence { .. })
    ));
    let mut skipped = next(&first, head.digest);
    skipped.version = 3;
    assert!(matches!(
        admit(
            Some(&head),
            &sign_policy(skipped, &[&root]),
            &moved,
            None,
            0
        ),
        Err(PolicyError::OutOfSequence { .. })
    ));
    // A quorum of two needs two distinct admins.
    let ada = SoftKey::es256("ada");
    let mut two = policy(&[("root", &root), ("ada", &ada)], &[("bea", &bea)], 1);
    two.quorum = 2;
    assert!(matches!(
        admit(
            None,
            &sign_policy(two.clone(), &[&root, &root]),
            &counters,
            None,
            0
        ),
        Err(PolicyError::Unsigned {
            found: 1,
            needed: 2
        })
    ));
    admit(None, &sign_policy(two, &[&root, &ada]), &counters, None, 0).unwrap();
    // An impossible class (two approvers, one person) is not a policy.
    assert!(
        policy(&[("root", &root)], &[("bea", &bea)], 2)
            .validate()
            .is_err()
    );
}

#[test]
fn recovery_is_a_signature_by_the_recovery_key_enrols_one_key_and_is_rate_limited() {
    let root = SoftKey::es256("root");
    let bea = SoftKey::es256("bea");
    let first = policy(&[("root", &root)], &[("bea", &bea)], 1);
    let admitted = admit(
        None,
        &sign_policy(first.clone(), &[&root]),
        &BTreeMap::new(),
        None,
        0,
    )
    .unwrap();
    let head = Head {
        policy: first.clone(),
        digest: admitted.digest,
    };
    let new_admin = SoftKey::ed25519("new-root");
    let mut recovered = next(&first, head.digest);
    recovered.people[0].name = "new-root".into();
    recovered.people[0].keys = vec![new_admin.key()];
    let digest = recovered.digest().unwrap();
    let sign = |pair: &ring::signature::Ed25519KeyPair| SignedPolicy {
        policy: recovered.clone(),
        signatures: vec![new_admin.sign(&site(), Purpose::Policy, &digest)],
        recovery: Some(RecoverySignature {
            reason: "the admin key was lost in the flood".into(),
            signature: countersign(pair, Purpose::Recover, &digest),
        }),
    };
    // The code typed again (lower case, spaces) gives the same key: accepted.
    let typed = crate::keys::recovery_signing_key(
        &CODE.to_lowercase().replace('-', " "),
        b"site-salt",
        NonZeroU32::new(10).unwrap(),
    )
    .unwrap();
    let ok = admit(Some(&head), &sign(&typed), &BTreeMap::new(), None, 100).unwrap();
    assert!(matches!(ok.admission, Admission::Recovery { .. }));
    // Another code: refused. Too soon after the last recovery: refused.
    let wrong = crate::keys::recovery_signing_key(
        "0000-0000-0000-0000-0000",
        b"site-salt",
        NonZeroU32::new(10).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        admit(Some(&head), &sign(&wrong), &BTreeMap::new(), None, 100),
        Err(PolicyError::Recovery(_))
    ));
    assert!(
        admit(Some(&head), &sign(&typed), &BTreeMap::new(), Some(90), 100)
            .unwrap_err()
            .to_string()
            .contains("next may follow")
    );
    // A recovery that keeps two admins, or whose new key did not sign, is refused.
    let mut unsigned = sign(&typed);
    unsigned.signatures.clear();
    assert!(admit(Some(&head), &unsigned, &BTreeMap::new(), None, 100).is_err());
}

// ---- The sealed trust state ----

fn sealed(root: &SoftKey, bea: &SoftKey) -> (TrustState, ApprovalPolicy) {
    let first = policy(&[("root", root)], &[("bea", bea)], 1);
    let signed = sign_policy(first.clone(), &[root]);
    let admission = admit(None, &signed, &BTreeMap::new(), None, 0)
        .unwrap()
        .admission;
    let mut state = TrustState::default();
    state
        .apply(&TrustEvent::Policy {
            signed,
            admission,
            at_ms: 0,
        })
        .unwrap();
    (state, first)
}

#[test]
fn the_kill_switch_is_engaged_until_a_signed_clear_names_the_engage_in_force() {
    let (root, bea) = (SoftKey::es256("root"), SoftKey::es256("bea"));
    let (mut state, _) = sealed(&root, &bea);
    assert!(state.kill_engaged(), "no record: engaged");
    let engage = |at| TrustEvent::KillEngaged {
        by: "kyubi".into(),
        source: "first start".into(),
        at_ms: at,
    };
    let first = engage(1);
    state.apply(&first).unwrap();
    let digest = engaged_digest(&first);
    let policy = state.policy_digest().unwrap();
    let clear = |key: &SoftKey, person: &str, engaged: [u8; 32]| TrustEvent::KillClearSigned {
        engaged: kyubi_fs::hex::encode(&engaged),
        signature: key.sign(&site(), Purpose::ClearKill, &clear_kill(&engaged, &policy)),
        person: person.into(),
        at_ms: 2,
    };
    // A non-admin's key, or an admin's signature for another engage: refused.
    assert!(state.admits(&clear(&bea, "bea", digest)).is_err());
    assert!(state.admits(&clear(&root, "root", [5; 32])).is_err());
    let signed = clear(&root, "root", digest);
    state.apply(&signed).unwrap();
    assert!(!state.kill_engaged());
    // Engaged again: the earlier clear, replayed, clears nothing.
    let second = engage(3);
    state.apply(&second).unwrap();
    assert!(state.kill_engaged());
    assert!(state.admits(&signed).is_err());
    let replay_new_counter = clear(&root, "root", digest);
    assert!(state.admits(&replay_new_counter).is_err());
    state
        .apply(&clear(&root, "root", engaged_digest(&second)))
        .unwrap();
    assert!(!state.kill_engaged());
}

#[test]
fn a_command_is_signed_by_people_whose_role_and_class_allow_it_once_each() {
    let (root, bea) = (SoftKey::es256("root"), SoftKey::es256("bea"));
    let (mut state, _) = sealed(&root, &bea);
    let policy = state.policy_digest().unwrap();
    let subject = facts(5, &policy).digest();
    let signed =
        |key: &SoftKey, person: &str, purpose: Purpose, counter: bool| TrustEvent::Signed {
            command: "w-1".into(),
            target: "speed".into(),
            purpose: purpose.name().into(),
            subject: kyubi_fs::hex::encode(&subject),
            assertion: Assertion::Key(key.sign(&site(), purpose, &subject)),
            person: person.into(),
            weaker: false,
            counter,
            at_ms: 5,
        };
    // The admin approves no class; a key claiming another person is refused.
    assert!(
        state
            .admits(&signed(&root, "root", Purpose::Approve, true))
            .is_err()
    );
    assert!(
        state
            .admits(&signed(&bea, "root", Purpose::Approve, true))
            .is_err()
    );
    state
        .apply(&signed(&bea, "bea", Purpose::Approve, true))
        .unwrap();
    assert_eq!(state.signers("w-1").len(), 1);
    // The same person again (a replay with a new counter): refused.
    assert!(
        state
            .admits(&signed(&bea, "bea", Purpose::Approve, true))
            .is_err()
    );
    // A point in no class cannot be approved.
    let mut elsewhere = signed(&bea, "bea", Purpose::Refuse, true);
    if let TrustEvent::Signed { target, .. } = &mut elsewhere {
        *target = "valve".into();
    }
    assert!(state.admits(&elsewhere).is_err());
    // The weaker tier: refused where the class does not allow it, and with no front door key.
    let front = ring::signature::Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
    let weak = TrustEvent::Signed {
        command: "w-2".into(),
        target: "speed".into(),
        purpose: "approve".into(),
        subject: kyubi_fs::hex::encode(&subject),
        assertion: Assertion::FrontDoor(FrontDoorSignature {
            person: "bea".into(),
            signature: countersign(&front, Purpose::Approve, &subject),
        }),
        person: "bea".into(),
        weaker: true,
        counter: false,
        at_ms: 5,
    };
    assert!(state.admits(&weak).is_err());
    let mut allowing = policy_of(&state);
    allowing.version = 2;
    allowing.previous = kyubi_fs::hex::encode(&state.policy_digest().unwrap());
    allowing.classes[0].weaker_tier = true;
    allowing.front_door = Some(FrontDoorKey {
        public: kyubi_fs::hex::encode(front.public_key().as_ref()),
    });
    let signed_policy = sign_policy(allowing, &[&root]);
    state
        .apply(&TrustEvent::Policy {
            signed: signed_policy,
            admission: Admission::Quorum,
            at_ms: 6,
        })
        .unwrap();
    // The subject named the old policy; the countersignature is checked over it all the same.
    state.apply(&weak).unwrap();
    assert!(state.signers("w-2")[0].weaker);
}

fn policy_of(state: &TrustState) -> ApprovalPolicy {
    state.policy().unwrap().clone()
}

#[test]
fn a_replayed_log_is_checked_again_and_a_doctored_record_stops_it() {
    let (root, bea) = (SoftKey::es256("root"), SoftKey::es256("bea"));
    let first = policy(&[("root", &root)], &[("bea", &bea)], 1);
    let signed = sign_policy(first, &[&root]);
    // A record claiming a different admission than the signatures give.
    let mut state = TrustState::default();
    assert!(
        state
            .apply(&TrustEvent::Policy {
                signed: signed.clone(),
                admission: Admission::Quorum,
                at_ms: 0,
            })
            .is_err()
    );
    // A tampered policy under the same signatures.
    let mut tampered = signed;
    tampered.policy.classes[0].approvers = 1;
    tampered.policy.people[1].approves.push("pumps".into());
    tampered.policy.unsigned_requesters.push("anyone".into());
    let admission = Admission::FirstUse {
        fingerprints: vec![root.public().fingerprint().unwrap()],
    };
    assert!(
        state
            .apply(&TrustEvent::Policy {
                signed: tampered,
                admission,
                at_ms: 0,
            })
            .is_err()
    );
}
