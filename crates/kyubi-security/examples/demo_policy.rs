//! A signed approval policy for the loopback simulator rehearsal only (tools/command-demo): the
//! named programs may ask without a key, and one throwaway software key signs the first version
//! as its admin and is then forgotten. So nothing in the rehearsal can approve: approvals are
//! security-key signatures made in the browser and carried by the screens' inbox. Never a
//! plant's policy (built only with the `test-support` feature).
//!
//! `demo_policy <out.json> <host name> <points, comma separated> <programs, comma separated>`
#![allow(clippy::unwrap_used, clippy::expect_used)]
use kyubi_security::approval::policy::{ApprovalPolicy, Person, Recovery, TargetClass};
use kyubi_security::approval::testing::{self, SoftKey};
use kyubi_security::approval::webauthn::Site;
use ring::signature::KeyPair as _;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, host, points, programs] = args.as_slice() else {
        eprintln!("usage: demo_policy <out.json> <host name> <points,...> <programs,...>");
        std::process::exit(2);
    };
    let list = |text: &str| -> Vec<String> {
        text.split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let admin = SoftKey::es256("demo-admin-forgotten");
    let rng = ring::rand::SystemRandom::new();
    let recovery = ring::signature::Ed25519KeyPair::from_pkcs8(
        ring::signature::Ed25519KeyPair::generate_pkcs8(&rng)
            .unwrap()
            .as_ref(),
    )
    .unwrap();
    let policy = ApprovalPolicy {
        version: 1,
        previous: "00".repeat(32),
        site: Site {
            hostname: host.clone(),
            origin: format!("https://{host}"),
        },
        people: vec![Person {
            name: "demo-admin".into(),
            keys: vec![admin.key()],
            admin: true,
            requests: false,
            approves: vec!["demo-writes".into()],
        }],
        quorum: 1,
        classes: vec![TargetClass {
            name: "demo-writes".into(),
            targets: list(points),
            approvers: 1,
            weaker_tier: false,
        }],
        // The demo's points are Kyubi's to write; a site names each point's owner.
        owners: list(points)
            .into_iter()
            .map(|target| kyubi_security::approval::policy::PointOwner {
                target,
                owner: kyubi_security::approval::policy::Owner::Kyubi,
                behaviours: Vec::new(),
            })
            .collect(),
        unsigned_requesters: list(programs),
        kill_clear_approvals: 1,
        recovery: Recovery {
            public: kyubi_fs::hex::encode(recovery.public_key().as_ref()),
            salt: "00".repeat(16),
            rounds: 1,
            min_interval_ms: 86_400_000,
        },
        front_door: None,
        limits: testing::limits(),
    };
    let signed = testing::sign_policy(policy, &[&admin]);
    std::fs::write(out, serde_json::to_vec_pretty(&signed).unwrap()).unwrap();
    println!("{out}");
}
