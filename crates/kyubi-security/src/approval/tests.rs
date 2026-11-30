#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Hole 63: every check of a signature, a registration, the policy chain and the kill switch,
//! with the hostile case for each.
use super::cbor::{self, CborError, CborLimits, Value};
use super::digest::{Purpose, RequestFacts, acknowledge_recovery, challenge, clear_kill};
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
    sealed_in(super::testing::trust_state(), root, bea)
}

fn sealed_in(mut state: TrustState, root: &SoftKey, bea: &SoftKey) -> (TrustState, ApprovalPolicy) {
    let first = policy(&[("root", root)], &[("bea", bea)], 1);
    let signed = sign_policy(first.clone(), &[root]);
    let admission = admit(None, &signed, &BTreeMap::new(), None, 0)
        .unwrap()
        .admission;
    state
        .apply(
            &TrustEvent::Policy {
                signed,
                admission,
                at_ms: 0,
            },
            0,
        )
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
    state.apply(&first, 1).unwrap();
    let digest = engaged_digest(&first, 1);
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
    state.apply(&signed, 2).unwrap();
    assert!(!state.kill_engaged());
    // Engaged again: the earlier clear, replayed, clears nothing.
    let second = engage(3);
    state.apply(&second, 3).unwrap();
    assert!(state.kill_engaged());
    assert!(state.admits(&signed).is_err());
    let replay_new_counter = clear(&root, "root", digest);
    assert!(state.admits(&replay_new_counter).is_err());
    state
        .apply(&clear(&root, "root", engaged_digest(&second, 3)), 4)
        .unwrap();
    assert!(!state.kill_engaged());
}

/// Load: thousands of commands signed one after another keep at most the ledger's capacity of
/// signed commands; those no longer open are dropped, and while every kept one is still open a
/// new command's signature is refused, never one of theirs evicted.
#[test]
fn signatures_are_kept_for_at_most_the_ledger_capacity_of_open_commands() {
    let (root, bea) = (SoftKey::es256("root"), SoftKey::es256("bea"));
    let capacity = 8;
    let (mut state, _) = sealed_in(
        TrustState::new(std::num::NonZeroUsize::new(capacity).unwrap()),
        &root,
        &bea,
    );
    let policy = state.policy_digest().unwrap();
    let request = |n: usize| {
        let id = format!("w-{n}");
        let subject = RequestFacts {
            id: &id,
            ..facts(5, &policy)
        }
        .digest();
        TrustEvent::Signed {
            command: id.clone(),
            target: "speed".into(),
            purpose: Purpose::Request.name().into(),
            subject: kyubi_fs::hex::encode(&subject),
            assertion: Assertion::Key(bea.sign(&site(), Purpose::Request, &subject)),
            person: "bea".into(),
            weaker: false,
            counter: true,
            at_ms: 5,
        }
    };
    // Only the last three commands are still open.
    let total = 3_000;
    for n in 0..total {
        let open = |c: &str| {
            c.strip_prefix("w-")
                .and_then(|n| n.parse::<usize>().ok())
                .is_some_and(|c| c + 3 > n)
        };
        state.apply_with(&request(n), n as u64 + 1, &open).unwrap();
        assert!(state.signed_commands() <= capacity, "after {n}");
    }
    assert!(!state.signers(&format!("w-{}", total - 1)).is_empty());
    // Filled with commands that all stay open: the next is refused, both before the seal and at
    // replay, and none of the open ones is evicted.
    let mut n = total;
    while state.signed_commands() < capacity {
        state.apply(&request(n), n as u64 + 1).unwrap();
        n += 1;
    }
    let next = request(n);
    let error = state.admits(&next).unwrap_err();
    assert!(error.contains("ledger keeps"), "{error}");
    assert!(state.apply(&next, n as u64 + 1).is_err());
    assert!(!state.signers(&format!("w-{}", n - 1)).is_empty());
    assert!(state.signed_commands() <= capacity);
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
        .apply(&signed(&bea, "bea", Purpose::Approve, true), 5)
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
        .apply(
            &TrustEvent::Policy {
                signed: signed_policy,
                admission: Admission::Quorum,
                at_ms: 6,
            },
            6,
        )
        .unwrap();
    // The subject named the old policy; the countersignature is checked over it all the same.
    state.apply(&weak, 7).unwrap();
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
    let mut state = super::testing::trust_state();
    assert!(
        state
            .apply(
                &TrustEvent::Policy {
                    signed: signed.clone(),
                    admission: Admission::Quorum,
                    at_ms: 0,
                },
                0
            )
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
            .apply(
                &TrustEvent::Policy {
                    signed: tampered,
                    admission,
                    at_ms: 0,
                },
                0
            )
            .is_err()
    );
}

// ---- Review fixes (hole 63, gateway piece) ----

/// A recovery to `recovered`, signed by the recovery code and the new admin key.
fn recovery_of(recovered: ApprovalPolicy, new_admin: &SoftKey) -> SignedPolicy {
    let digest = recovered.digest().unwrap();
    SignedPolicy {
        signatures: vec![new_admin.sign(&site(), Purpose::Policy, &digest)],
        recovery: Some(RecoverySignature {
            reason: "the admin key was lost in the flood".into(),
            signature: countersign(&recovery_pair(), Purpose::Recover, &digest),
        }),
        policy: recovered,
    }
}

fn recovered_from(of: &ApprovalPolicy, previous: [u8; 32], new_admin: &SoftKey) -> ApprovalPolicy {
    let mut recovered = next(of, previous);
    recovered.people[0].name = "new-root".into();
    recovered.people[0].keys = vec![new_admin.key()];
    recovered
}

fn recovery_event(signed: &SignedPolicy, at_ms: i64) -> TrustEvent {
    TrustEvent::Policy {
        signed: signed.clone(),
        admission: Admission::Recovery {
            reason: "the admin key was lost in the flood".into(),
        },
        at_ms,
    }
}

/// The gateway and the front door admit the next version by one check: the first recovery
/// waits its interval from the first policy, though no recovery was sealed yet.
#[test]
fn the_next_version_is_admitted_by_one_check_counting_from_the_first_policy() {
    let (root, bea) = (SoftKey::es256("root"), SoftKey::es256("bea"));
    let (state, first) = sealed(&root, &bea);
    let head = state.head().unwrap().clone();
    let new_admin = SoftKey::ed25519("new-root");
    let good = recovery_of(recovered_from(&first, head.digest, &new_admin), &new_admin);
    assert_eq!(state.last_recovery_ms(), None);
    let refused = state.admit_next(&good, 100).unwrap_err();
    assert!(refused.to_string().contains("next may follow"), "{refused}");
    assert!(state.admit_next(&good, 60_000).is_ok());
}

#[test]
fn a_recovery_changes_only_the_admin_and_blocks_writes_until_acknowledged() {
    let (root, bea) = (SoftKey::es256("root"), SoftKey::es256("bea"));
    let (mut state, first) = sealed(&root, &bea);
    let head = state.head().unwrap().clone();
    let new_admin = SoftKey::ed25519("new-root");
    // A recovery that adds an approver, lets the new admin approve, or changes a class: refused.
    let mut adds = recovered_from(&first, head.digest, &new_admin);
    adds.people.push(Person {
        name: "mallory".into(),
        keys: vec![SoftKey::es256("mallory").key()],
        admin: false,
        requests: true,
        approves: vec!["pumps".into()],
    });
    let mut approves = recovered_from(&first, head.digest, &new_admin);
    approves.people[0].approves = vec!["pumps".into()];
    let mut class = recovered_from(&first, head.digest, &new_admin);
    class.classes[0].targets.push("valve".into());
    for hostile in [adds, approves, class] {
        let refused = admit(
            state.head(),
            &recovery_of(hostile, &new_admin),
            state.counters(),
            state.recovery_floor(),
            120_000,
        )
        .unwrap_err();
        assert!(refused.to_string().contains("only the admin"), "{refused}");
    }
    // The first recovery waits its interval too, counted from the first policy (sealed at 0).
    let good = recovery_of(recovered_from(&first, head.digest, &new_admin), &new_admin);
    assert!(
        state
            .admits(&recovery_event(&good, 100))
            .unwrap_err()
            .contains("next may follow")
    );
    // Engaged and cleared: writes may go, until the recovery.
    let engage = TrustEvent::KillEngaged {
        by: "kyubi".into(),
        source: "first start".into(),
        at_ms: 1,
    };
    state.apply(&engage, 2).unwrap();
    let engaged = engaged_digest(&engage, 2);
    state
        .apply(
            &TrustEvent::KillClearSigned {
                engaged: kyubi_fs::hex::encode(&engaged),
                signature: root.sign(
                    &site(),
                    Purpose::ClearKill,
                    &clear_kill(&engaged, &head.digest),
                ),
                person: "root".into(),
                at_ms: 2,
            },
            3,
        )
        .unwrap();
    assert!(!state.writes_blocked());
    state.apply(&recovery_event(&good, 60_000), 4).unwrap();
    assert!(state.recovery_open());
    assert!(!state.kill_engaged());
    assert!(state.writes_blocked(), "an open recovery blocks writes");
    // The acknowledgement confirms the enrolled key by its fingerprint: a signature over the
    // policy alone is refused.
    let policy = state.policy_digest().unwrap();
    let fingerprint = new_admin.public().fingerprint().unwrap();
    assert_eq!(state.recovered_fingerprint(), Some(fingerprint.as_str()));
    let ack = |subject: &[u8; 32]| TrustEvent::RecoveryAcknowledged {
        signature: new_admin.sign(&site(), Purpose::AcknowledgeRecovery, subject),
        person: "new-root".into(),
        at_ms: 60_001,
    };
    assert!(state.admits(&ack(&policy)).is_err());
    state
        .apply(&ack(&acknowledge_recovery(&policy, &fingerprint)), 5)
        .unwrap();
    assert!(!state.writes_blocked());
}

#[test]
fn a_recovery_is_limited_by_the_log_clock_not_only_the_gateway_clock() {
    let (root, bea) = (SoftKey::es256("root"), SoftKey::es256("bea"));
    let (mut state, first) = sealed(&root, &bea);
    let head = state.head().unwrap().clone();
    // A record sealed late, then the gateway clock set back: the recovery waits.
    state
        .apply(
            &TrustEvent::KillEngaged {
                by: "kyubi".into(),
                source: "first start".into(),
                at_ms: 500_000,
            },
            2,
        )
        .unwrap();
    let new_admin = SoftKey::ed25519("new-root");
    let good = recovery_of(recovered_from(&first, head.digest, &new_admin), &new_admin);
    assert!(
        state
            .admits(&recovery_event(&good, 120_000))
            .unwrap_err()
            .contains("behind the log")
    );
    state.admits(&recovery_event(&good, 500_000)).unwrap();
}

/// A policy whose class `pumps` takes the front door's countersignature, two approvers needed.
fn weaker(
    root: &SoftKey,
    bea: &SoftKey,
    cy: &SoftKey,
) -> (TrustState, ring::signature::Ed25519KeyPair) {
    let front = ring::signature::Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
    let mut first = policy(&[("root", root)], &[("bea", bea), ("cy", cy)], 2);
    first.classes[0].weaker_tier = true;
    first.front_door = Some(FrontDoorKey {
        public: kyubi_fs::hex::encode(front.public_key().as_ref()),
    });
    let signed = sign_policy(first, &[root]);
    let admission = admit(None, &signed, &BTreeMap::new(), None, 0)
        .unwrap()
        .admission;
    let mut state = super::testing::trust_state();
    state
        .apply(
            &TrustEvent::Policy {
                signed,
                admission,
                at_ms: 0,
            },
            1,
        )
        .unwrap();
    (state, front)
}

fn countersigned(
    front: &ring::signature::Ed25519KeyPair,
    person: &str,
    subject: &[u8; 32],
) -> TrustEvent {
    TrustEvent::Signed {
        command: "w-1".into(),
        target: "speed".into(),
        purpose: "approve".into(),
        subject: kyubi_fs::hex::encode(subject),
        assertion: Assertion::FrontDoor(FrontDoorSignature {
            person: person.into(),
            signature: countersign(front, Purpose::Approve, subject),
        }),
        person: person.into(),
        weaker: true,
        counter: false,
        at_ms: 5,
    }
}

#[test]
fn the_front_door_counts_as_one_signer_per_command() {
    let (root, bea, cy) = (
        SoftKey::es256("root"),
        SoftKey::es256("bea"),
        SoftKey::es256("cy"),
    );
    let (mut state, front) = weaker(&root, &bea, &cy);
    let policy = state.policy_digest().unwrap();
    let subject = facts(5, &policy).digest();
    state
        .apply(&countersigned(&front, "bea", &subject), 2)
        .unwrap();
    // The front door again, naming another person: not a second approver.
    let refused = state
        .admits(&countersigned(&front, "cy", &subject))
        .unwrap_err();
    assert!(refused.contains("already counts"), "{refused}");
    // A person's own key is.
    state
        .apply(
            &TrustEvent::Signed {
                command: "w-1".into(),
                target: "speed".into(),
                purpose: "approve".into(),
                subject: kyubi_fs::hex::encode(&subject),
                assertion: Assertion::Key(cy.sign(&site(), Purpose::Approve, &subject)),
                person: "cy".into(),
                weaker: false,
                counter: true,
                at_ms: 6,
            },
            3,
        )
        .unwrap();
    assert_eq!(state.signers("w-1").len(), 2);
    // A countersignature longer than the policy's bound is refused before it is decoded.
    let mut long = countersigned(&front, "cy", &subject);
    if let TrustEvent::Signed {
        command,
        assertion: Assertion::FrontDoor(f),
        ..
    } = &mut long
    {
        *command = "w-2".into();
        f.signature = "ab".repeat(10_000);
    }
    assert!(state.admits(&long).unwrap_err().contains("longer"));
}

#[test]
fn a_signature_under_an_earlier_policy_can_be_given_again_under_the_next() {
    let (root, bea) = (SoftKey::es256("root"), SoftKey::es256("bea"));
    let (mut state, _) = sealed(&root, &bea);
    let sign = |state: &TrustState| {
        let policy = state.policy_digest().unwrap();
        let subject = facts(5, &policy).digest();
        TrustEvent::Signed {
            command: "w-1".into(),
            target: "speed".into(),
            purpose: "approve".into(),
            subject: kyubi_fs::hex::encode(&subject),
            assertion: Assertion::Key(bea.sign(&site(), Purpose::Approve, &subject)),
            person: "bea".into(),
            weaker: false,
            counter: true,
            at_ms: 5,
        }
    };
    state.apply(&sign(&state), 2).unwrap();
    assert!(state.admits(&sign(&state)).is_err(), "once per policy");
    let second = next(&policy_of(&state), state.policy_digest().unwrap());
    state
        .apply(
            &TrustEvent::Policy {
                signed: sign_policy(second, &[&root]),
                admission: Admission::Quorum,
                at_ms: 6,
            },
            3,
        )
        .unwrap();
    state.apply(&sign(&state), 4).unwrap();
    assert_eq!(state.signers("w-1").len(), 2);
}

#[test]
fn an_engage_is_named_by_its_log_position_and_clears_start_again_under_a_new_policy() {
    let (root, ada, bea) = (
        SoftKey::es256("root"),
        SoftKey::es256("ada"),
        SoftKey::es256("bea"),
    );
    let engage = TrustEvent::KillEngaged {
        by: "kyubi".into(),
        source: "file".into(),
        at_ms: 1,
    };
    assert_ne!(engaged_digest(&engage, 2), engaged_digest(&engage, 3));
    let mut first = policy(&[("root", &root), ("ada", &ada)], &[("bea", &bea)], 1);
    first.kill_clear_approvals = 2;
    let signed = sign_policy(first.clone(), &[&root]);
    let admission = admit(None, &signed, &BTreeMap::new(), None, 0)
        .unwrap()
        .admission;
    let mut state = super::testing::trust_state();
    state
        .apply(
            &TrustEvent::Policy {
                signed,
                admission,
                at_ms: 0,
            },
            1,
        )
        .unwrap();
    state.apply(&engage, 2).unwrap();
    let engaged = engaged_digest(&engage, 2);
    let policy = state.policy_digest().unwrap();
    state
        .apply(
            &TrustEvent::KillClearSigned {
                engaged: kyubi_fs::hex::encode(&engaged),
                signature: root.sign(&site(), Purpose::ClearKill, &clear_kill(&engaged, &policy)),
                person: "root".into(),
                at_ms: 2,
            },
            3,
        )
        .unwrap();
    assert_eq!(state.clearers(), 1);
    state
        .apply(
            &TrustEvent::Policy {
                signed: sign_policy(next(&first, policy), &[&root]),
                admission: Admission::Quorum,
                at_ms: 3,
            },
            4,
        )
        .unwrap();
    assert_eq!(
        state.clearers(),
        0,
        "clears made under the old policy start again"
    );
    assert!(state.kill_engaged());
}

#[test]
fn a_record_set_aside_affects_only_what_it_decided() {
    let (root, bea) = (SoftKey::es256("root"), SoftKey::es256("bea"));
    let (mut state, first) = sealed(&root, &bea);
    let engage = TrustEvent::KillEngaged {
        by: "kyubi".into(),
        source: "file".into(),
        at_ms: 1,
    };
    state.quarantine(2, Some(&engage), "does not hold");
    assert_eq!(state.quarantined().0, 1);
    assert!(
        state.broken().is_none(),
        "a record set aside breaks nothing"
    );
    let policy = TrustEvent::Policy {
        signed: sign_policy(next(&first, [7; 32]), &[&root]),
        admission: Admission::Quorum,
        at_ms: 2,
    };
    state.quarantine(3, Some(&policy), "out of sequence");
    assert!(state.broken().is_some());
    assert!(
        state.writes_blocked(),
        "nothing is known about the policy: no writes"
    );
    assert!(state.admits(&policy).is_err());
}
