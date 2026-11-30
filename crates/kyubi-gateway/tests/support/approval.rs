//! The people's security keys for the gateway's tests (hole 63): a signed approval policy, and
//! each request, approval, refusal and kill-switch clear signed the way a browser signs it.
#![allow(dead_code, clippy::unwrap_used)]
use kyubi_adapter_contract::adapter_write::Assertion;
use kyubi_command_contract::request_digest::RequestFacts;
use kyubi_core::PayloadEncoding;
use kyubi_security::approval::digest::{Purpose, clear_kill};
use kyubi_security::approval::policy::{
    ApprovalPolicy, Owner, Person, PointOwner, Recovery, SignedPolicy, TargetClass,
};
use kyubi_security::approval::testing::{SoftKey, limits, sign_policy, site};
use serde_json::{Value, json};
use std::path::Path;

/// The site's people: an admin, two approvers and a person who asks with a key.
pub struct Keys {
    pub admin: SoftKey,
    pub approver: SoftKey,
    pub cy: SoftKey,
    pub ann: SoftKey,
}
impl Keys {
    pub fn new() -> Self {
        Self {
            admin: SoftKey::es256("admin-key"),
            approver: SoftKey::es256("approver-key"),
            cy: SoftKey::ed25519("cy-key"),
            ann: SoftKey::es256("ann-key"),
        }
    }
    /// The key of `person`.
    pub fn of(&self, person: &str) -> &SoftKey {
        match person {
            "admin" => &self.admin,
            "approver" => &self.approver,
            "cy" => &self.cy,
            "ann" => &self.ann,
            other => panic!("no key for {other}"),
        }
    }
}

/// One class: its name, targets and approvers needed.
pub struct Class<'a> {
    pub name: &'a str,
    pub targets: &'a [&'a str],
    pub approvers: u32,
}

/// The first policy: `admin` signs; `approves` says who approves which class; `requester` asks
/// unsigned (a program); `ann` asks with her key.
pub fn first(keys: &Keys, classes: &[Class<'_>], approves: &[(&str, &[&str])]) -> ApprovalPolicy {
    let person = |name: &str, key: &SoftKey, admin: bool, requests: bool| Person {
        name: name.into(),
        keys: vec![key.key()],
        admin,
        requests,
        approves: approves
            .iter()
            .find(|(who, _)| *who == name)
            .map(|(_, c)| c.iter().map(|s| (*s).to_owned()).collect())
            .unwrap_or_default(),
    };
    ApprovalPolicy {
        version: 1,
        previous: kyubi_fs::hex::encode(&[0; 32]),
        site: site(),
        people: vec![
            person("admin", &keys.admin, true, false),
            person("approver", &keys.approver, false, false),
            person("cy", &keys.cy, false, false),
            person("ann", &keys.ann, false, true),
        ],
        quorum: 1,
        classes: classes
            .iter()
            .map(|c| TargetClass {
                name: c.name.into(),
                targets: c.targets.iter().map(|t| (*t).to_owned()).collect(),
                approvers: c.approvers,
                weaker_tier: false,
            })
            .collect(),
        owners: classes
            .iter()
            .flat_map(|c| c.targets)
            .map(|t| PointOwner {
                target: (*t).to_owned(),
                owner: Owner::Kyubi,
                behaviours: Vec::new(),
            })
            .collect(),
        unsigned_requesters: vec!["requester".into()],
        kill_clear_approvals: 1,
        recovery: Recovery {
            // Not used here: recovery is checked in the approval module's own tests.
            public: kyubi_fs::hex::encode(&[4; 32]),
            salt: kyubi_fs::hex::encode(b"walk"),
            rounds: 1,
            min_interval_ms: 60_000,
        },
        front_door: None,
        limits: limits(),
    }
}

/// The next version of `policy`, changed by `change`, signed by the admin.
pub fn next(
    keys: &Keys,
    policy: &ApprovalPolicy,
    change: impl FnOnce(&mut ApprovalPolicy),
) -> SignedPolicy {
    let mut next = policy.clone();
    next.version += 1;
    next.previous = kyubi_fs::hex::encode(&policy.digest().unwrap());
    change(&mut next);
    sign_policy(next, &[&keys.admin])
}

/// Write a signed policy file.
pub fn write(path: &Path, signed: &SignedPolicy) {
    std::fs::write(path, serde_json::to_vec_pretty(signed).unwrap()).unwrap();
}

/// `policy` signed by the admin, written at `path`.
pub fn write_first(keys: &Keys, path: &Path, policy: &ApprovalPolicy) {
    write(path, &sign_policy(policy.clone(), &[&keys.admin]));
}

/// The digest a person signs for a request body as the gateway seals it.
pub fn subject(
    body: &Value,
    by: &str,
    encoding: PayloadEncoding,
    unit: &str,
    approval: &ApprovalPolicy,
) -> [u8; 32] {
    let raw = match body.get("value").and_then(Value::as_f64) {
        Some(v) => kyubi_command_contract::command::value::from_number(encoding, v).unwrap(),
        None => 0,
    };
    let parameters = body
        .get("parameters")
        .map(|p| serde_json::to_vec(p).unwrap())
        .unwrap_or_default();
    let gateway: [u8; 32] = kyubi_fs::hex::decode(body["policy_digest"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    RequestFacts {
        id: body["id"].as_str().unwrap(),
        target: body["target"].as_str().unwrap(),
        encoding: encoding.name(),
        value: raw,
        parameters: &parameters,
        unit,
        by,
        issued_at_ms: body["issued_at_ms"].as_i64().unwrap(),
        expires_at_ms: body["expires_at_ms"].as_i64().unwrap(),
        gateway_policy: &gateway,
        approval_policy: &approval.digest().unwrap(),
    }
    .digest()
}

/// `body` with `key`'s signature for `purpose` over `subject`, as a transport carries it.
pub fn signed(body: Value, key: &SoftKey, purpose: Purpose, subject: &[u8; 32]) -> Value {
    json!({"body": body, "assertion": Assertion::Key(key.sign(&site(), purpose, subject))})
}

/// The engage record a clear must name, from the gateway's last kill line in `log`.
pub fn engaged(log: &str) -> Option<String> {
    log.lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|l| l.get("kill").is_some())
        .and_then(|l| l["record"].as_str().map(str::to_owned))
}

/// Whether the gateway's last kill line says clear.
pub fn kill_clear(log: &str) -> bool {
    log.lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|l| l.get("kill").is_some())
        .is_some_and(|l| l["kill"] == "clear")
}

/// The admin's signed clear of the engage `engaged` under `approval`.
pub fn clear(keys: &Keys, engaged: &str, approval: &ApprovalPolicy) -> Value {
    let record: [u8; 32] = kyubi_fs::hex::decode(engaged).unwrap().try_into().unwrap();
    let subject = clear_kill(&record, &approval.digest().unwrap());
    json!({"body": {"engaged": engaged},
        "assertion": Assertion::Key(keys.admin.sign(&site(), Purpose::ClearKill, &subject))})
}
