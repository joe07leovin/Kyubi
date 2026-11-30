//! Writes and signed approvals through the real engine's door port. Who may ask, approve and
//! sign comes from the signed approval policy sealed in the gateway's write log (never a list in
//! the gateway's settings); every request, approval, refusal, policy change and kill-switch
//! clear is a security key's signature over exactly the facts the gateway checks, verified here
//! before anything is left and carried to the gateway's inbox. Keys are software keys that sign
//! as a roaming FIDO2 key does.
use super::*;
use kyubi_adapter_contract::adapter_write::{Assertion, InboxCommand, KeySignature};
use kyubi_command_contract::command::{CommandAudit, CommandContext, CommandId, CommandRequest};
use kyubi_command_contract::request_digest::RequestFacts;
use kyubi_security::approval::digest::{Purpose, challenge, clear_kill};
use kyubi_security::approval::policy::{
    ApprovalPolicy, Person, Recovery, SignedPolicy, TargetClass, admit,
};
use kyubi_security::approval::testing::{self as soft, GOOD_FLAGS, SoftKey};
use kyubi_security::approval::trust::{TrustEvent, TrustRecord};
use kyubi_security::approval::webauthn::encode;
use std::sync::atomic::{AtomicU32, Ordering};

const POLICY: &str = "5eed000000000000000000000000000000000000000000000000000000000001";
const EDGE: &str = "edge-test";

/// The people of the sealed policy: ann asks and is the admin, bea approves.
struct Keys {
    ann: SoftKey,
    bea: SoftKey,
}

fn keys() -> Keys {
    Keys {
        ann: SoftKey::es256("ann-key"),
        bea: SoftKey::ed25519("bea-key"),
    }
}

fn recovery() -> Recovery {
    Recovery {
        public: "11".repeat(32),
        salt: "22".repeat(16),
        rounds: 1,
        min_interval_ms: 1,
    }
}

fn first_policy(keys: &Keys) -> ApprovalPolicy {
    ApprovalPolicy {
        version: 1,
        previous: "00".repeat(32),
        site: soft::site(),
        people: vec![
            Person {
                name: "ann".into(),
                keys: vec![keys.ann.key()],
                admin: true,
                requests: true,
                approves: vec![],
            },
            Person {
                name: "bea".into(),
                keys: vec![keys.bea.key()],
                admin: false,
                requests: false,
                approves: vec!["plant-writes".into()],
            },
        ],
        quorum: 1,
        classes: vec![TargetClass {
            name: "plant-writes".into(),
            targets: vec!["speed-sp".into()],
            approvers: 1,
            weaker_tier: false,
        }],
        owners: vec![kyubi_security::approval::policy::PointOwner {
            target: "speed-sp".into(),
            owner: kyubi_security::approval::policy::Owner::Kyubi,
            behaviours: Vec::new(),
        }],
        unsigned_requesters: vec!["rule-hot-tank".into()],
        kill_clear_approvals: 1,
        recovery: recovery(),
        front_door: None,
        limits: soft::limits(),
    }
}

/// A box with a gateway (one point, its policy file and inbox), its gateway policy in force.
fn gateway_box(dir: &Path, inbox: bool) -> (PathBuf, PathBuf, PathBuf) {
    let config = stored_prefill(dir);
    let write_dir = dir.join("gateway-write");
    let mut screens = include_str!("../../../config/screens.toml")
        .replace("gateway = \"\"", "gateway = \"gateway.toml\"");
    if inbox {
        screens = screens.replace("write_inbox = \"\"", "write_inbox = \"inbox\"");
    }
    std::fs::write(config.parent().unwrap().join("screens.toml"), screens).unwrap();
    let approval = dir.join("approval-policy.json");
    std::fs::write(
        config.parent().unwrap().join("gateway.toml"),
        format!(
            "edge = \"{EDGE}\"\nwrite_dir = {:?}\napproval_policy = {:?}\n[[points]]\nalias = \"speed-sp\"\ndevice = \"pump-1\"\nendpoint = \"127.0.0.1:1883\"\naddress = \"pump-1/speed_sp\"\nunit = \"rpm\"\nminimum = -100\nmaximum = 100\nmax_step = 10\nttl_ms = 600000\nobservation_age_ms = 60000\nwrite_timeout_ms = 5000\nconfirmation_timeout_ms = 5000\n",
            write_dir.display().to_string(),
            approval.display().to_string()
        ),
    )
    .unwrap();
    let policies = write_dir.with_extension("policies");
    std::fs::create_dir_all(&policies).unwrap();
    std::fs::write(policies.join("current"), POLICY).unwrap();
    let folder = config.parent().unwrap().join("inbox");
    std::fs::create_dir_all(&folder).unwrap();
    (config, folder, approval)
}

/// Seal `records` in the gateway's write log, as the gateway does.
async fn seal(dir: &Path, records: Vec<Record>) {
    let write_dir = dir.join("gateway-write");
    std::fs::create_dir_all(&write_dir).unwrap();
    let cfg = WalConfig::builder(
        &write_dir,
        LogId::write(kyubi_core::EdgeId::new(EDGE).unwrap()),
        LogMode::Sealing,
        Arc::new(kyubi_collector::log_view::NoAlarms),
    )
    .plaintext("test fixture")
    .build()
    .unwrap();
    let mut wal = WalWriter::<Sealing>::open(cfg).await.unwrap();
    wal.append(records).await.unwrap();
    wal.close().await.unwrap();
}

fn trust(event: TrustEvent) -> Record {
    Record::of(&TrustRecord(event)).unwrap()
}

fn admitted(signed: SignedPolicy) -> TrustEvent {
    let fingerprints = signed
        .policy
        .people
        .iter()
        .filter(|p| p.admin)
        .flat_map(|p| &p.keys)
        .map(|k| k.public.fingerprint().unwrap())
        .collect();
    TrustEvent::Policy {
        signed,
        admission: kyubi_security::approval::policy::Admission::FirstUse { fingerprints },
        at_ms: AT - 10_000,
    }
}

/// The waiting request consumer-a's rule left, as the gateway sealed it.
fn waiting_request() -> CommandRequest {
    CommandRequest::new(
        CommandId::new("w-1").unwrap(),
        kyubi_core::SourceChannel {
            device: kyubi_core::DeviceId::new("pump-1").unwrap(),
            adapter: "fixture-write".into(),
            address: kyubi_core::ChannelAddress::new("pump-1/speed_sp").unwrap(),
            encoding: kyubi_core::PayloadEncoding::I16Be,
        },
        -5,
        CommandContext {
            by: kyubi_core::ActorId::new("rule-hot-tank").unwrap(),
            issued_at: TimestampMs::new(AT - 1_000),
            received_at: TimestampMs::new(AT - 1_000),
            expires_at: TimestampMs::new(AT + 60_000),
            reason: "slow down for the change-over".into(),
            policy: kyubi_core::Hash32::from_bytes([7; 32]),
        },
    )
    .unwrap()
}

/// A box whose gateway sealed the first policy (and, when asked, a waiting request and an
/// engage of the kill switch); the ports follow its log.
fn sealed_box(dir: &Path, keys: &Keys, extra: Vec<Record>) -> (Arc<Ports>, PathBuf, PathBuf) {
    let (config, inbox, approval) = gateway_box(dir, true);
    let signed = soft::sign_policy(first_policy(keys), &[&keys.ann]);
    let mut records = vec![trust(admitted(signed))];
    records.extend(extra);
    run(seal(dir, records));
    let ports = ports(&config);
    // The read side follows the log on its own thread.
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while !writes(&ports, "ann").approvals.is_some_and(|a| a.enrolled) {
        assert!(
            std::time::Instant::now() < deadline,
            "the write log was not followed"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    (ports, inbox, approval)
}

fn writes(ports: &Ports, who: &str) -> api::WritesView {
    ports.writes(Some(who))
}

fn change(id: &str, digest: api::Digest, change: api::WriteChange) -> api::WriteChangeRequest {
    api::WriteChangeRequest {
        resource: api::WriteResource::Write,
        candidate: api::Artifact {
            id: api::Name::new(id).unwrap(),
            digest,
        },
        change,
    }
}

fn digest_of(hex: &str) -> api::Digest {
    serde_json::from_value(serde_json::json!(hex)).unwrap()
}

fn policy() -> api::Digest {
    digest_of(POLICY)
}

fn request(value: f64) -> api::WriteChange {
    api::WriteChange::Request {
        point: "speed-sp".into(),
        value: api::Number(value),
        reason: "slow down for the change-over".into(),
        replace: false,
    }
}

async fn review(
    ports: &Ports,
    who: &str,
    asked: api::WriteChangeRequest,
) -> Result<api::Review, api::Error> {
    match api::Writes::review(ports, &person(who), asked).await? {
        api::ReviewResult::Ready(review) => Ok(review),
        api::ReviewResult::Job(_) => panic!("reviews are immediate"),
    }
}

/// What the browser hands back from `navigator.credentials.get` for `signing`, signed by `key`.
fn answer(key: &SoftKey, signing: &api::Signing) -> api::KeyAnswer {
    // Above any count the policy's own signatures moved the counters to.
    static COUNT: AtomicU32 = AtomicU32::new(1_000);
    let site = soft::site();
    let raw: [u8; 32] = base64::Engine::decode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        &signing.challenge,
    )
    .unwrap()
    .try_into()
    .unwrap();
    let signed = key.sign_with(
        &site.hostname,
        &site.origin,
        "webauthn.get",
        &raw,
        GOOD_FLAGS,
        COUNT.fetch_add(1, Ordering::SeqCst),
    );
    keyed(signed)
}

fn keyed(signed: KeySignature) -> api::KeyAnswer {
    api::KeyAnswer::Signed {
        credential: signed.credential,
        authenticator_data: signed.authenticator_data,
        client_data: signed.client_data,
        signature: signed.signature,
    }
}

async fn apply(
    ports: &Ports,
    who: &str,
    review: &api::Review,
    signature: Option<api::KeyAnswer>,
) -> Result<api::Progress, api::Error> {
    let job = api::Writes::apply(
        ports,
        &person(who),
        api::Apply {
            digest: review.digest,
            approvals: vec![],
            signature,
        },
    )
    .await?;
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            match api::Jobs::progress(ports, &person(who), &job).await {
                Ok(api::Progress::Queued) => tokio::time::sleep(Duration::from_millis(10)).await,
                other => return other,
            }
        }
    })
    .await
    .expect("the change did not finish")
}

fn left(folder: &Path) -> Vec<InboxCommand> {
    let mut names: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    names.sort();
    names
        .iter()
        .map(|p| serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap())
        .collect()
}

/// The key signature an inbox command carries.
fn carried(command: &InboxCommand) -> &KeySignature {
    match &command.assertion {
        Some(Assertion::Key(signature)) => signature,
        other => panic!("not a key signature: {other:?}"),
    }
}

#[test]
fn a_signed_request_and_a_signed_approval_are_left_over_exactly_the_sealed_facts() {
    let dir = TempDir::new().unwrap();
    let keys = keys();
    let sealed = Record::of(&CommandAudit::requested(waiting_request())).unwrap();
    let (ports, inbox, _) = sealed_box(dir.path(), &keys, vec![sealed]);
    run(async {
        let head_policy = first_policy(&keys);
        let approval = head_policy.digest().unwrap();
        // Who may do what is the sealed policy's.
        let seen = writes(&ports, "ann");
        assert!(seen.you_request && !seen.you_approve);
        assert_eq!(seen.approvers, 1);
        assert_eq!(seen.waiting[0].unit.as_deref(), Some("rpm"));
        let seen = writes(&ports, "bea");
        assert!(!seen.you_request && seen.you_approve);
        let approvals = seen.approvals.unwrap();
        assert!(approvals.enrolled && approvals.stopped && !approvals.you_admin);
        assert_eq!(approvals.site.as_deref(), Some("kyubi.example"));

        // Ann asks: the screen shows what is signed, the key signs the request's digest.
        let asked = review(&ports, "ann", change("speed-sp", policy(), request(-5.0)))
            .await
            .unwrap();
        let signing = asked.signing.clone().unwrap();
        assert_eq!(signing.site, "kyubi.example");
        assert_eq!(signing.keys, vec![keys.ann.credential()]);
        let api::Signed::Write {
            action,
            point,
            value,
            unit,
            by,
            expires_at_ms,
            ..
        } = &signing.what
        else {
            panic!("not a write")
        };
        // The dialog shows every fact the digest covers: made again from them alone, it is the
        // digest the key signs.
        assert_eq!(
            kyubi_fs::hex::encode(&shown_digest(&signing.what)),
            signing.digest
        );
        assert_eq!(
            (
                *action,
                point.as_str(),
                *value,
                unit.as_deref(),
                by.as_str()
            ),
            (
                api::WriteAction::Request,
                "speed-sp",
                api::Number(-5.0),
                Some("rpm"),
                "ann"
            )
        );
        // Unsigned: refused, nothing left.
        assert_eq!(
            apply(&ports, "ann", &asked, None).await.err(),
            Some(api::Reason::SignatureNeeded.into())
        );
        let asked = review(&ports, "ann", change("speed-sp", policy(), request(-5.0)))
            .await
            .unwrap();
        let signing = asked.signing.clone().unwrap();
        // Signed by another person's key: refused.
        assert_eq!(
            apply(&ports, "ann", &asked, Some(answer(&keys.bea, &signing)))
                .await
                .err(),
            Some(api::Reason::SignatureRefused.into())
        );
        assert!(left(&inbox).is_empty());
        let asked = review(&ports, "ann", change("speed-sp", policy(), request(-5.0)))
            .await
            .unwrap();
        let signing = asked.signing.clone().unwrap();
        let done = apply(&ports, "ann", &asked, Some(answer(&keys.ann, &signing)))
            .await
            .unwrap();
        assert!(matches!(done, api::Progress::Complete { .. }), "{done:?}");
        let commands = left(&inbox);
        assert_eq!(commands.len(), 1);
        let body = &commands[0].body;
        assert_eq!(
            (commands[0].actor.as_str(), commands[0].action.as_str()),
            ("ann", "request")
        );
        assert_eq!(body["policy_digest"], POLICY);
        // The digest is the one the gateway computes from what it will seal.
        let gateway: [u8; 32] = kyubi_fs::hex::decode(POLICY).unwrap().try_into().unwrap();
        let facts = RequestFacts {
            id: body["id"].as_str().unwrap(),
            target: "speed-sp",
            encoding: "i16be",
            value: -5,
            parameters: &[],
            unit: "rpm",
            by: "ann",
            issued_at_ms: body["issued_at_ms"].as_i64().unwrap(),
            expires_at_ms: body["expires_at_ms"].as_i64().unwrap(),
            gateway_policy: &gateway,
            approval_policy: &approval,
        }
        .digest();
        assert_eq!(signing.digest, kyubi_fs::hex::encode(&facts));
        assert_eq!(*expires_at_ms, facts_expiry(body));
        let counters = std::collections::BTreeMap::new();
        let (who, _) = head_policy
            .check(carried(&commands[0]), Purpose::Request, &facts, &counters)
            .unwrap();
        assert_eq!(who.name, "ann");

        // Bea approves the rule's waiting request, over the sealed request's digest.
        assert_eq!(
            review(
                &ports,
                "ann",
                change(
                    "w-1",
                    policy(),
                    api::WriteChange::Approve { id: "w-1".into() }
                )
            )
            .await
            .err(),
            Some(api::Error::Forbidden)
        );
        let approving = review(
            &ports,
            "bea",
            change(
                "w-1",
                policy(),
                api::WriteChange::Approve { id: "w-1".into() },
            ),
        )
        .await
        .unwrap();
        let signing = approving.signing.clone().unwrap();
        let sealed = waiting_request();
        let subject = RequestFacts {
            id: "w-1",
            target: "speed-sp",
            encoding: "i16be",
            value: -5,
            parameters: &[],
            unit: "rpm",
            by: "rule-hot-tank",
            issued_at_ms: AT - 1_000,
            expires_at_ms: AT + 60_000,
            gateway_policy: sealed.context().policy.as_bytes(),
            approval_policy: &approval,
        }
        .digest();
        assert_eq!(signing.digest, kyubi_fs::hex::encode(&subject));
        assert_eq!(shown_digest(&signing.what), subject);
        assert_eq!(
            signing.challenge,
            encode(&challenge(Purpose::Approve, &subject))
        );
        apply(&ports, "bea", &approving, Some(answer(&keys.bea, &signing)))
            .await
            .unwrap();
        let commands = left(&inbox);
        assert_eq!(
            (commands[1].actor.as_str(), commands[1].action.as_str()),
            ("bea", "approve")
        );
        assert!(
            head_policy
                .check(carried(&commands[1]), Purpose::Approve, &subject, &counters)
                .is_ok()
        );
        // The same signature is not a refusal: its purpose is its own domain.
        assert!(
            head_policy
                .check(carried(&commands[1]), Purpose::Refuse, &subject, &counters)
                .is_err()
        );
    });
}

/// The request dialog shows the value as it is sealed and signed: on an f32 point the nearest
/// float, never the number typed.
#[test]
fn a_request_shows_the_value_as_sealed_after_its_encoding() {
    let dir = TempDir::new().unwrap();
    let keys = keys();
    let (ports, inbox, _) = sealed_box(dir.path(), &keys, vec![]);
    let gateway = inbox.parent().unwrap().join("gateway.toml");
    let text = std::fs::read_to_string(&gateway).unwrap();
    let f32_point = text.replace("unit = \"rpm\"\n", "unit = \"rpm\"\ndatatype = \"f32be\"\n");
    assert_ne!(f32_point, text);
    std::fs::write(&gateway, f32_point).unwrap();
    run(async {
        let asked = review(&ports, "ann", change("speed-sp", policy(), request(0.1)))
            .await
            .unwrap();
        let signing = asked.signing.unwrap();
        let api::Signed::Write {
            encoding, value, ..
        } = &signing.what
        else {
            panic!("not a write")
        };
        assert_eq!(encoding, "f32be");
        assert_ne!(value.0.to_bits(), 0.1_f64.to_bits());
        assert_eq!(value.0.to_bits(), f64::from(0.1_f32).to_bits());
        assert_eq!(
            kyubi_fs::hex::encode(&shown_digest(&signing.what)),
            signing.digest
        );
    });
}

fn facts_expiry(body: &serde_json::Value) -> i64 {
    body["expires_at_ms"].as_i64().unwrap()
}

/// The digest made again from nothing but what the signing dialog shows of a write.
fn shown_digest(what: &api::Signed) -> [u8; 32] {
    let api::Signed::Write {
        id,
        point,
        encoding,
        value,
        parameters,
        unit,
        by,
        issued_at_ms,
        expires_at_ms,
        gateway_policy,
        approval_policy,
        ..
    } = what
    else {
        panic!("not a write")
    };
    let hex32 =
        |text: &str| -> [u8; 32] { kyubi_fs::hex::decode(text).unwrap().try_into().unwrap() };
    let encoded = kyubi_core::PayloadEncoding::from_name(encoding).unwrap();
    // A business write seals no value (0); a device write its value in the point's encoding.
    let raw = if encoded == kyubi_core::PayloadEncoding::Json {
        0
    } else {
        kyubi_command_contract::command::value::from_number(encoded, value.0).unwrap()
    };
    let (gateway, approval) = (hex32(gateway_policy), hex32(approval_policy));
    let parameters = parameters.as_ref().map_or_else(Vec::new, unshown);
    RequestFacts {
        id,
        target: point,
        encoding,
        value: raw,
        parameters: &parameters,
        unit: unit.as_deref().unwrap_or_default(),
        by,
        issued_at_ms: *issued_at_ms,
        expires_at_ms: *expires_at_ms,
        gateway_policy: &gateway,
        approval_policy: &approval,
    }
    .digest()
}

/// The sealed bytes back from what is shown: the hex decoded, the text unescaped.
fn unshown(shown: &api::SealedBytes) -> Vec<u8> {
    match shown {
        api::SealedBytes::Hex(hex) => kyubi_fs::hex::decode(hex).unwrap(),
        api::SealedBytes::Text(text) => {
            let mut out = String::new();
            let mut chars = text.chars();
            while let Some(c) = chars.next() {
                if c != '\\' {
                    out.push(c);
                    continue;
                }
                match chars.next().unwrap() {
                    '\\' => out.push('\\'),
                    'u' => {
                        assert_eq!(chars.next(), Some('{'));
                        let code: String = chars.by_ref().take_while(|c| *c != '}').collect();
                        out.push(char::from_u32(u32::from_str_radix(&code, 16).unwrap()).unwrap());
                    }
                    other => panic!("not an escape: {other}"),
                }
            }
            out.into_bytes()
        }
    }
}

/// Fields are shown with their form: text with control and bidirectional characters escaped,
/// bytes that are not text in hex; what is shown is exactly what is signed.
#[test]
fn sealed_fields_show_text_escaped_or_bytes_in_hex() {
    use crate::front_door::approvals::sealed_bytes;
    let tricky = "qty\u{202e}04\u{2066}\n\u{0}\\u{41}".as_bytes();
    let shown = sealed_bytes(tricky);
    assert_eq!(
        shown,
        api::SealedBytes::Text(r"qty\u{202e}04\u{2066}\u{000a}\u{0000}\\u{41}".into())
    );
    let api::SealedBytes::Text(text) = &shown else {
        panic!("not text")
    };
    assert!(
        !text
            .chars()
            .any(|c| c.is_control() || ('\u{202a}'..='\u{2069}').contains(&c))
    );
    assert_eq!(unshown(&shown), tricky);
    let bytes = [0xff, 0x00, 0x41];
    assert_eq!(sealed_bytes(&bytes), api::SealedBytes::Hex("ff0041".into()));
    assert_eq!(unshown(&sealed_bytes(&bytes)), bytes);
    assert_eq!(
        serde_json::to_value(sealed_bytes(b"ok")).unwrap(),
        serde_json::json!({"form": "text", "shown": "ok"})
    );
}

/// Zero-width characters and the line and paragraph separators are escaped too: nothing in a
/// signed field is invisible or breaks its line.
#[test]
fn sealed_fields_escape_zero_width_and_separators() {
    use crate::front_door::approvals::sealed_bytes;
    let hidden = [
        '\u{200b}', '\u{200c}', '\u{200d}', '\u{2060}', '\u{feff}', '\u{2028}', '\u{2029}',
    ];
    for c in hidden {
        let sealed = format!("a{c}b");
        let shown = sealed_bytes(sealed.as_bytes());
        assert_eq!(
            shown,
            api::SealedBytes::Text(format!("a\\u{{{:04x}}}b", u32::from(c))),
            "U+{:04X} is shown escaped",
            u32::from(c)
        );
        assert_eq!(unshown(&shown), sealed.as_bytes());
    }
}

/// A business write's signing dialog shows its fields exactly as sealed: the parameters the
/// digest covers, so a person never signs fields they were not shown.
#[test]
fn a_business_write_shows_the_fields_its_digest_covers() {
    let gateway = [7; 32];
    let approval = [8; 32];
    let parameters = br#"{"order":"PO-17","qty":"40","site":"north"}"#;
    let facts = RequestFacts {
        id: "w-9",
        target: "work-order",
        encoding: "json",
        value: 0,
        parameters,
        unit: "",
        by: "rule-hot-tank",
        issued_at_ms: AT - 1_000,
        expires_at_ms: AT + 60_000,
        gateway_policy: &gateway,
        approval_policy: &approval,
    };
    let shown = crate::front_door::approvals::signed_write(
        api::WriteAction::Approve,
        &facts,
        api::Number(0.0),
    );
    let api::Signed::Write {
        parameters: fields, ..
    } = &shown
    else {
        panic!("not a write")
    };
    assert_eq!(
        fields.as_ref().map(unshown).as_deref(),
        Some(&parameters[..])
    );
    assert_eq!(shown_digest(&shown), facts.digest());
    // Another field than the one shown is another digest.
    let other = RequestFacts {
        parameters: br#"{"order":"PO-17","qty":"400","site":"north"}"#,
        ..facts
    };
    assert_ne!(shown_digest(&shown), other.digest());
}

#[test]
fn a_new_key_is_a_policy_change_in_force_only_once_an_admin_signed_it() {
    let dir = TempDir::new().unwrap();
    let keys = keys();
    let carl = SoftKey::es256("carl-key");
    let (ports, inbox, approval_file) = sealed_box(dir.path(), &keys, vec![]);
    run(async {
        let head = first_policy(&keys);
        let in_force = digest_of(&kyubi_fs::hex::encode(&head.digest().unwrap()));
        // Carl has no key yet: he cannot ask, and asking needs a key.
        assert_eq!(
            review(&ports, "carl", change("speed-sp", policy(), request(1.0)))
                .await
                .err(),
            Some(api::Error::Forbidden)
        );
        let register = |approves: Vec<String>| {
            change(
                "approvals",
                in_force,
                api::WriteChange::RegisterKey {
                    requests: false,
                    approves,
                    recovery: None,
                },
            )
        };
        // A class the policy does not have is refused; a recovery key after the first admin too.
        assert_eq!(
            review(&ports, "carl", register(vec!["other".into()]))
                .await
                .err(),
            Some(api::Error::InvalidRequest)
        );
        let asked = review(&ports, "carl", register(vec!["plant-writes".into()]))
            .await
            .unwrap();
        let signing = asked.signing.clone().unwrap();
        assert_eq!(signing.register.as_ref().unwrap().name, "carl");
        assert!(signing.keys.is_empty());
        let raw: [u8; 32] = kyubi_fs::hex::decode(&signing.digest)
            .unwrap()
            .try_into()
            .unwrap();
        // A key answering another challenge is not taken.
        let (object, client) = carl.register(&soft::site(), &[9; 32], false);
        let wrong = api::KeyAnswer::Registered {
            credential: carl.credential(),
            attestation: encode(&object),
            client_data: encode(&client),
        };
        assert_eq!(
            apply(&ports, "carl", &asked, Some(wrong)).await.err(),
            Some(api::Reason::KeyNotTaken.into())
        );
        let asked = review(&ports, "carl", register(vec!["plant-writes".into()]))
            .await
            .unwrap();
        let signing = asked.signing.clone().unwrap();
        let raw2: [u8; 32] = kyubi_fs::hex::decode(&signing.digest)
            .unwrap()
            .try_into()
            .unwrap();
        assert_ne!(raw, raw2, "each registration has its own challenge");
        let (object, client) = carl.register(&soft::site(), &raw2, false);
        apply(
            &ports,
            "carl",
            &asked,
            Some(api::KeyAnswer::Registered {
                credential: carl.credential(),
                attestation: encode(&object),
                client_data: encode(&client),
            }),
        )
        .await
        .unwrap();
        // Waiting, not in force: nothing reached the gateway yet.
        assert!(!approval_file.exists());
        let proposal = writes(&ports, "ann").approvals.unwrap().proposal.unwrap();
        assert_eq!(
            (proposal.version, proposal.needed, proposal.first),
            (2, 1, false)
        );
        assert!(
            matches!(&proposal.changes[0], api::PolicyChange::AddKey { person, .. } if person == "carl")
        );
        assert!(!writes(&ports, "carl").you_approve);
        let sign = change(
            "approvals",
            digest_of(&proposal.digest),
            api::WriteChange::SignPolicy {},
        );
        // Only an admin signs it.
        assert_eq!(
            review(&ports, "carl", sign.clone()).await.err(),
            Some(api::Error::Forbidden)
        );
        assert_eq!(
            review(&ports, "bea", sign.clone()).await.err(),
            Some(api::Error::Forbidden)
        );
        let signing_review = review(&ports, "ann", sign).await.unwrap();
        let signing = signing_review.signing.clone().unwrap();
        assert!(matches!(
            signing.what,
            api::Signed::Policy { version: 2, .. }
        ));
        apply(
            &ports,
            "ann",
            &signing_review,
            Some(answer(&keys.ann, &signing)),
        )
        .await
        .unwrap();
        // Handed to the gateway's policy file, which the gateway would take: exactly the next
        // version, signed by the quorum of the version in force.
        let handed: SignedPolicy =
            serde_json::from_slice(&std::fs::read(&approval_file).unwrap()).unwrap();
        let mut state = kyubi_security::approval::testing::trust_state();
        state
            .apply(
                &admitted(soft::sign_policy(first_policy(&keys), &[&keys.ann])),
                1,
            )
            .unwrap();
        let taken = admit(state.head(), &handed, state.counters(), None, AT).unwrap();
        assert_eq!(
            taken.admission,
            kyubi_security::approval::policy::Admission::Quorum
        );
        let carl_in = handed.policy.person("carl").unwrap();
        assert_eq!(carl_in.approves, vec!["plant-writes".to_owned()]);
        assert!(!carl_in.admin && !carl_in.requests);
        assert!(
            writes(&ports, "ann")
                .approvals
                .unwrap()
                .proposal
                .unwrap()
                .handed
        );
        assert!(left(&inbox).is_empty());
    });
}

/// Hole 63 review: what an admin signs is the change itself. The dialog's changes are computed
/// from the waiting version against the sealed head when it is shown, never kept beside it, so
/// a change built on another waiting change shows both, and the file holds no list to trust.
#[test]
fn a_policy_change_shows_every_change_against_the_sealed_head() {
    let dir = TempDir::new().unwrap();
    let keys = keys();
    let (carl, dan) = (SoftKey::es256("carl-key"), SoftKey::ed25519("dan-key"));
    let (ports, _inbox, _approval) = sealed_box(dir.path(), &keys, vec![]);
    run(async {
        let head = first_policy(&keys);
        let in_force = digest_of(&kyubi_fs::hex::encode(&head.digest().unwrap()));
        enrol(
            &ports,
            in_force,
            "carl",
            &carl,
            false,
            vec!["plant-writes".into()],
        )
        .await;
        enrol(&ports, in_force, "dan", &dan, true, vec![]).await;
        let fingerprint = |key: &SoftKey| key.public().fingerprint().unwrap();
        let expected = vec![
            api::PolicyChange::AddKey {
                person: "carl".into(),
                fingerprint: fingerprint(&carl),
            },
            api::PolicyChange::Roles {
                person: "carl".into(),
                admin: false,
                requests: false,
                approves: vec!["plant-writes".into()],
            },
            api::PolicyChange::AddKey {
                person: "dan".into(),
                fingerprint: fingerprint(&dan),
            },
            api::PolicyChange::Roles {
                person: "dan".into(),
                admin: false,
                requests: true,
                approves: vec![],
            },
        ];
        let proposal = writes(&ports, "ann").approvals.unwrap().proposal.unwrap();
        assert_eq!(proposal.version, 2);
        assert_eq!(proposal.changes, expected);
        // The admin's dialog lists both people's changes.
        let signing = review(
            &ports,
            "ann",
            change(
                "approvals",
                digest_of(&proposal.digest),
                api::WriteChange::SignPolicy {},
            ),
        )
        .await
        .unwrap()
        .signing
        .unwrap();
        assert_eq!(
            signing.what,
            api::Signed::Policy {
                version: 2,
                changes: expected
            }
        );
        // The proposal file holds the version and its signatures, no list of changes.
        let kept: serde_json::Value = serde_json::from_slice(
            &std::fs::read(
                kyubi_collector::state::dir(&ports.config).join("approval-proposal.json"),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(kept.get("changes").is_none(), "{kept}");
    });
}

/// `who` registers `key` with the roles asked: the next version waits for an admin.
async fn enrol(
    ports: &Ports,
    in_force: api::Digest,
    who: &str,
    key: &SoftKey,
    requests: bool,
    approves: Vec<String>,
) {
    let asked = review(
        ports,
        who,
        change(
            "approvals",
            in_force,
            api::WriteChange::RegisterKey {
                requests,
                approves,
                recovery: None,
            },
        ),
    )
    .await
    .unwrap();
    let raw: [u8; 32] = kyubi_fs::hex::decode(&asked.signing.as_ref().unwrap().digest)
        .unwrap()
        .try_into()
        .unwrap();
    let (object, client) = key.register(&soft::site(), &raw, false);
    apply(
        ports,
        who,
        &asked,
        Some(api::KeyAnswer::Registered {
            credential: key.credential(),
            attestation: encode(&object),
            client_data: encode(&client),
        }),
    )
    .await
    .unwrap();
}

/// The changes of a version against the sealed head: every key, role and class added, changed
/// or removed, and any other part of the policy set.
#[test]
fn policy_changes_name_every_key_role_class_and_setting_changed() {
    let keys = keys();
    let head = first_policy(&keys);
    let mut next = head.clone();
    next.version = 2;
    next.people.retain(|p| p.name != "bea");
    next.people[0].keys = vec![SoftKey::es256("ann-new").key()];
    next.people[0].approves = vec!["valves".into()];
    next.classes[0].approvers = 2;
    next.classes.push(TargetClass {
        name: "valves".into(),
        targets: vec!["valve-1".into()],
        approvers: 1,
        weaker_tier: false,
    });
    next.kill_clear_approvals = 2;
    let changes = crate::front_door::approvals::policy_changes(Some(&head), &next);
    let kinds: Vec<_> = changes
        .iter()
        .map(|c| {
            serde_json::to_value(c).unwrap()["change"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "add_key",
            "remove_key",
            "roles",
            "remove_person",
            "class",
            "class",
            "setting"
        ]
    );
    assert!(changes.contains(&api::PolicyChange::Setting {
        name: "kill_clear_approvals".into(),
        value: "2".into()
    }));
    // Nothing changed: nothing listed.
    assert!(crate::front_door::approvals::policy_changes(Some(&head), &head).is_empty());
}

#[test]
fn the_first_admin_enrols_with_the_recovery_key_and_signs_the_first_version_on_first_use() {
    let dir = TempDir::new().unwrap();
    let ann = SoftKey::es256("ann-first");
    let (config, _, approval_file) = gateway_box(dir.path(), true);
    let ports = ports(&config);
    run(async {
        let enrol = |recovery: Option<&str>| {
            change(
                "approvals",
                digest_of(&"00".repeat(32)),
                api::WriteChange::RegisterKey {
                    requests: true,
                    approves: vec!["plant-writes".into()],
                    recovery: recovery.map(|r| api::SecretText(r.into())),
                },
            )
        };
        // No site name yet: nothing to sign for.
        assert_eq!(
            review(&ports, "ann", enrol(Some("K7QF-2M9X-VR4D-8HTL-PW3C")))
                .await
                .err(),
            Some(api::Reason::NoSiteName.into())
        );
        let site = soft::site();
        std::fs::write(
            config.parent().unwrap().join("site-name.toml"),
            toml::to_string(&site).unwrap(),
        )
        .unwrap();
        // The view shows the class the first version would make, before anyone enrolled.
        let before = writes(&ports, "ann").approvals.unwrap();
        assert!(!before.enrolled);
        assert_eq!(before.classes[0].points, vec!["speed-sp".to_owned()]);
        // The site's recovery key, as the first run gave it.
        let state = kyubi_collector::state::dir(&config);
        let issued = kyubi_security::keys::StoreKeys::new(state.join("secrets"));
        let typed = kyubi_security::keys::KeyProvider::issue_recovery(&issued)
            .unwrap()
            .grouped();
        assert_eq!(
            review(&ports, "ann", enrol(None)).await.err(),
            Some(api::Reason::RecoveryKeyWrong.into())
        );
        assert_eq!(
            review(&ports, "ann", enrol(Some("0000-0000-0000-0000-0000")))
                .await
                .err(),
            Some(api::Reason::RecoveryKeyWrong.into())
        );
        let asked = review(&ports, "ann", enrol(Some(&typed))).await.unwrap();
        let raw: [u8; 32] = kyubi_fs::hex::decode(&asked.signing.as_ref().unwrap().digest)
            .unwrap()
            .try_into()
            .unwrap();
        // A synced passkey (backup eligible) is refused.
        let (object, client) = ann.register_with(&site, &raw, false, 0x4D, &[]);
        assert_eq!(
            apply(
                &ports,
                "ann",
                &asked,
                Some(api::KeyAnswer::Registered {
                    credential: ann.credential(),
                    attestation: encode(&object),
                    client_data: encode(&client),
                })
            )
            .await
            .err(),
            Some(api::Reason::KeyNotTaken.into())
        );
        let asked = review(&ports, "ann", enrol(Some(&typed))).await.unwrap();
        let raw: [u8; 32] = kyubi_fs::hex::decode(&asked.signing.as_ref().unwrap().digest)
            .unwrap()
            .try_into()
            .unwrap();
        let (object, client) = ann.register(&site, &raw, true);
        apply(
            &ports,
            "ann",
            &asked,
            Some(api::KeyAnswer::Registered {
                credential: ann.credential(),
                attestation: encode(&object),
                client_data: encode(&client),
            }),
        )
        .await
        .unwrap();
        let proposal = writes(&ports, "ann").approvals.unwrap().proposal.unwrap();
        assert!(proposal.first && proposal.version == 1);
        // The fingerprint the screen shows is the key's own.
        assert!(
            matches!(&proposal.changes[0], api::PolicyChange::AddKey { fingerprint, .. }
            if *fingerprint == ann.public().fingerprint().unwrap())
        );
        let sign = review(
            &ports,
            "ann",
            change(
                "approvals",
                digest_of(&proposal.digest),
                api::WriteChange::SignPolicy {},
            ),
        )
        .await
        .unwrap();
        let signing = sign.signing.clone().unwrap();
        apply(&ports, "ann", &sign, Some(answer(&ann, &signing)))
            .await
            .unwrap();
        let handed: SignedPolicy =
            serde_json::from_slice(&std::fs::read(&approval_file).unwrap()).unwrap();
        let taken = admit(None, &handed, &std::collections::BTreeMap::new(), None, AT).unwrap();
        assert!(matches!(
            taken.admission,
            kyubi_security::approval::policy::Admission::FirstUse { .. }
        ));
        let first = handed.policy.person("ann").unwrap();
        assert!(first.admin && first.requests);
        // The recovery key's public half is the one derived from the typed key; the key itself
        // is nowhere in the policy.
        let derived = kyubi_security::keys::recovery_signing_key(
            &typed,
            &kyubi_fs::hex::decode(&handed.policy.recovery.salt).unwrap(),
            std::num::NonZeroU32::new(handed.policy.recovery.rounds).unwrap(),
        )
        .unwrap();
        assert_eq!(
            handed.policy.recovery.public,
            kyubi_fs::hex::encode(ring::signature::KeyPair::public_key(&derived).as_ref())
        );
        let text = std::fs::read_to_string(&approval_file).unwrap();
        assert!(!text.contains(&typed.replace('-', "")) && !text.contains(&typed));
    });
}

/// A key swapped under the same credential id is a change a signer must see: the old key
/// removed and the new one added, by fingerprint.
#[test]
fn a_key_swapped_under_the_same_credential_id_is_shown() {
    let keys = keys();
    let head = first_policy(&keys);
    let mut next = head.clone();
    next.version = 2;
    let old = head.people[0].keys[0].clone();
    let swapped = kyubi_security::approval::policy::Key {
        credential: old.credential.clone(),
        public: SoftKey::es256("another-key").key().public,
    };
    assert_ne!(swapped.public, old.public);
    next.people[0].keys = vec![swapped.clone()];
    let changes = crate::front_door::approvals::policy_changes(Some(&head), &next);
    assert_eq!(
        changes,
        [
            api::PolicyChange::AddKey {
                person: "ann".into(),
                fingerprint: swapped.public.fingerprint().unwrap(),
            },
            api::PolicyChange::RemoveKey {
                person: "ann".into(),
                fingerprint: old.public.fingerprint().unwrap(),
            },
        ]
    );
}

#[test]
fn the_kill_switch_is_cleared_only_by_an_admins_signature_over_the_engage_in_force() {
    let dir = TempDir::new().unwrap();
    let keys = keys();
    let engage = TrustEvent::KillEngaged {
        by: "gateway".into(),
        source: "first start".into(),
        at_ms: AT - 5_000,
    };
    let (ports, inbox, _) = sealed_box(dir.path(), &keys, vec![trust(engage.clone())]);
    run(async {
        let head = first_policy(&keys);
        let in_force = digest_of(&kyubi_fs::hex::encode(&head.digest().unwrap()));
        let clear = change("approvals", in_force, api::WriteChange::ClearKill {});
        assert_eq!(
            review(&ports, "bea", clear.clone()).await.err(),
            Some(api::Error::Forbidden)
        );
        let reviewed = review(&ports, "ann", clear).await.unwrap();
        let signing = reviewed.signing.clone().unwrap();
        apply(&ports, "ann", &reviewed, Some(answer(&keys.ann, &signing)))
            .await
            .unwrap();
        let commands = left(&inbox);
        assert_eq!(commands[0].action, "clear-kill");
        let engaged = kyubi_security::approval::trust::engaged_digest(&engage, 2);
        assert_eq!(commands[0].body["engaged"], kyubi_fs::hex::encode(&engaged));
        // The gateway's own check of the record it would seal holds.
        let mut state = kyubi_security::approval::testing::trust_state();
        state
            .apply(
                &admitted(soft::sign_policy(first_policy(&keys), &[&keys.ann])),
                1,
            )
            .unwrap();
        state.apply(&engage, 2).unwrap();
        let sealed = TrustEvent::KillClearSigned {
            engaged: kyubi_fs::hex::encode(&engaged),
            signature: carried(&commands[0]).clone(),
            person: "ann".into(),
            at_ms: AT,
        };
        assert_eq!(state.admits(&sealed), Ok(()));
        assert_eq!(
            signing.digest,
            kyubi_fs::hex::encode(&clear_kill(&engaged, &head.digest().unwrap()))
        );
        // A view seen before the policy changed is refused.
        assert_eq!(
            review(
                &ports,
                "ann",
                change(
                    "approvals",
                    digest_of(&"ab".repeat(32)),
                    api::WriteChange::ClearKill {}
                )
            )
            .await
            .err(),
            Some(api::Error::Conflict)
        );
    });
}

#[test]
fn a_policy_record_that_does_not_hold_breaks_the_trust_and_signs_nothing() {
    let dir = TempDir::new().unwrap();
    let keys = keys();
    let (config, _, _) = gateway_box(dir.path(), true);
    // A policy "signed" by a stranger's key: the record does not hold when read back.
    let stranger = SoftKey::es256("stranger");
    let forged = soft::sign_policy(first_policy(&keys), &[&stranger]);
    run(seal(dir.path(), vec![trust(admitted(forged))]));
    let ports = ports(&config);
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while !writes(&ports, "ann")
        .approvals
        .is_some_and(|a| a.broken.is_some())
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the write log was not followed"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    run(async {
        let seen = writes(&ports, "ann");
        assert!(!seen.you_request && !seen.you_approve);
        let approvals = seen.approvals.unwrap();
        assert!(approvals.broken.is_some() && approvals.writes_blocked && !approvals.enrolled);
        assert_eq!(
            review(&ports, "ann", change("speed-sp", policy(), request(1.0)))
                .await
                .err(),
            Some(api::Error::Unavailable)
        );
    });
}

#[test]
fn without_an_inbox_or_a_running_gateway_writes_cannot_be_asked_for() {
    let dir = TempDir::new().unwrap();
    let (config, _, _) = gateway_box(dir.path(), false);
    let no_inbox = ports(&config);
    run(async {
        assert_eq!(
            api::Writes::review(
                no_inbox.as_ref(),
                &person("ann"),
                change("speed-sp", policy(), request(1.0))
            )
            .await
            .err(),
            Some(api::Error::Unsupported)
        );
    });
    let dir = TempDir::new().unwrap();
    let (config, _, _) = gateway_box(dir.path(), true);
    std::fs::remove_file(dir.path().join("gateway-write.policies/current")).unwrap();
    let stopped = ports(&config);
    run(async {
        assert_eq!(
            api::Writes::review(
                stopped.as_ref(),
                &person("ann"),
                change("speed-sp", policy(), request(1.0))
            )
            .await
            .err(),
            Some(api::Error::Unavailable)
        );
    });
}

#[test]
fn a_held_point_shows_both_values_and_is_released_by_one_signed_approval_of_its_class() {
    let dir = TempDir::new().unwrap();
    let keys = keys();
    let held = TrustEvent::Held {
        target: "speed-sp".into(),
        kyubi: Some(40),
        other: 55,
        seen_at_ms: AT - 2_000,
        source: "source log record 12".into(),
        copied: None,
        at_ms: AT - 1_000,
    };
    let (ports, inbox, _) = sealed_box(dir.path(), &keys, vec![trust(held.clone())]);
    run(async {
        let hold = TrustState::hold_digest_of(&held, 2);
        let seen = writes(&ports, "bea");
        let shown = &seen.holds[0];
        assert_eq!(
            (
                shown.point.as_str(),
                shown.kyubi,
                shown.other,
                shown.seen_at_ms
            ),
            (
                "speed-sp",
                Some(api::Number(40.0)),
                api::Number(55.0),
                AT - 2_000
            )
        );
        assert_eq!(shown.source, "source log record 12");
        assert_eq!(shown.hold, kyubi_fs::hex::encode(&hold));
        assert!(shown.you_release);
        assert!(
            !writes(&ports, "ann").holds[0].you_release,
            "ann approves no class"
        );
        let head = first_policy(&keys);
        let in_force = digest_of(&kyubi_fs::hex::encode(&head.digest().unwrap()));
        let release = |hold: String| {
            change(
                "approvals",
                in_force,
                api::WriteChange::Release {
                    point: "speed-sp".into(),
                    hold,
                },
            )
        };
        // Someone the policy does not let approve the point, or a hold not the one in force.
        assert_eq!(
            review(&ports, "ann", release(kyubi_fs::hex::encode(&hold)))
                .await
                .err(),
            Some(api::Error::Forbidden)
        );
        assert_eq!(
            review(&ports, "bea", release("ab".repeat(32))).await.err(),
            Some(api::Error::Conflict)
        );
        let reviewed = review(&ports, "bea", release(kyubi_fs::hex::encode(&hold)))
            .await
            .unwrap();
        let signing = reviewed.signing.clone().unwrap();
        assert!(matches!(
            &signing.what,
            api::Signed::Release { point, other, .. } if point == "speed-sp" && *other == api::Number(55.0)
        ));
        // A signature by another key than bea's is refused here before it is handed over.
        assert!(
            apply(&ports, "bea", &reviewed, Some(answer(&keys.ann, &signing)))
                .await
                .is_err()
        );
        let reviewed = review(&ports, "bea", release(kyubi_fs::hex::encode(&hold)))
            .await
            .unwrap();
        let signing = reviewed.signing.clone().unwrap();
        apply(&ports, "bea", &reviewed, Some(answer(&keys.bea, &signing)))
            .await
            .unwrap();
        let commands = left(&inbox);
        assert_eq!(commands[0].action, "release");
        assert_eq!(commands[0].body["hold"], kyubi_fs::hex::encode(&hold));
        // The gateway's own check of the ownership record it would seal holds.
        let mut state = kyubi_security::approval::testing::trust_state();
        state
            .apply(
                &admitted(soft::sign_policy(first_policy(&keys), &[&keys.ann])),
                1,
            )
            .unwrap();
        state.apply(&held, 2).unwrap();
        let sealed = TrustEvent::ReleaseSigned {
            target: "speed-sp".into(),
            hold: kyubi_fs::hex::encode(&hold),
            signature: carried(&commands[0]).clone(),
            person: "bea".into(),
            at_ms: AT,
        };
        assert_eq!(state.admits(&sealed), Ok(()));
    });
}

#[test]
fn a_point_shows_its_commissioning_and_an_approver_commissions_it_with_their_key() {
    use kyubi_security::approval::ownership::CommissionResult;
    let dir = TempDir::new().unwrap();
    let keys = keys();
    let head = first_policy(&keys);
    let policy = head.digest().unwrap();
    let signed = TrustEvent::CommissionSigned {
        target: "speed-sp".into(),
        signature: keys.bea.sign(
            &soft::site(),
            Purpose::Commission,
            &kyubi_security::approval::digest::commission("speed-sp", 0, &policy),
        ),
        person: "bea".into(),
        at_ms: AT - 3_000,
    };
    let done = TrustEvent::Commissioned {
        target: "speed-sp".into(),
        result: CommissionResult::NotProven,
        words: "the controller took a deliberately stale write (0/9), or did not say it refused: not proven"
            .into(),
        copied: None,
        at_ms: AT - 2_000,
    };
    let (ports, inbox, _) = sealed_box(dir.path(), &keys, vec![trust(signed.clone()), trust(done)]);
    run(async {
        // Shown as not proven, with the gateway's words and who commissioned it.
        let seen = writes(&ports, "bea");
        let fence = seen.points[0].fence.clone().unwrap();
        assert!(!fence.proven);
        assert!(fence.words.contains("not proven"));
        assert_eq!((fence.by.as_str(), fence.at_ms), ("bea", AT - 2_000));
        assert!(seen.points[0].you_commission);
        assert!(
            !writes(&ports, "ann").points[0].you_commission,
            "ann approves no class"
        );
        let in_force = digest_of(&kyubi_fs::hex::encode(&policy));
        let ask = |point: &str| {
            change(
                "approvals",
                in_force,
                api::WriteChange::Commission {
                    point: point.into(),
                },
            )
        };
        assert_eq!(
            review(&ports, "ann", ask("speed-sp")).await.err(),
            Some(api::Error::Forbidden)
        );
        assert_eq!(
            review(&ports, "bea", ask("nowhere")).await.err(),
            Some(api::Error::NotFound)
        );
        let reviewed = review(&ports, "bea", ask("speed-sp")).await.unwrap();
        let signing = reviewed.signing.clone().unwrap();
        assert!(matches!(
            &signing.what,
            api::Signed::Commission { point } if point == "speed-sp"
        ));
        // Another key than bea's is refused before anything is handed over.
        assert!(
            apply(&ports, "bea", &reviewed, Some(answer(&keys.ann, &signing)))
                .await
                .is_err()
        );
        let reviewed = review(&ports, "bea", ask("speed-sp")).await.unwrap();
        let signing = reviewed.signing.clone().unwrap();
        apply(&ports, "bea", &reviewed, Some(answer(&keys.bea, &signing)))
            .await
            .unwrap();
        let commands = left(&inbox);
        assert_eq!(commands[0].action, "commission");
        assert_eq!(commands[0].body["target"], "speed-sp");
        // The gateway's own check of what it would seal holds: the next round, signed once.
        let mut state = kyubi_security::approval::testing::trust_state();
        state
            .apply(
                &admitted(soft::sign_policy(first_policy(&keys), &[&keys.ann])),
                1,
            )
            .unwrap();
        assert_eq!(state.admits(&signed), Ok(()));
        state.apply(&signed, 2).unwrap();
        let sealed = TrustEvent::CommissionSigned {
            target: "speed-sp".into(),
            signature: carried(&commands[0]).clone(),
            person: "bea".into(),
            at_ms: AT,
        };
        assert_eq!(state.admits(&sealed), Ok(()));
    });
}
