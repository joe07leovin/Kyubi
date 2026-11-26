use crate::{Copies, Service, WalCopies, settings::Settings};
use kyubi_core::testing::{RecordingAlarms, replay_all};
use kyubi_core::{Chain, EdgeId, Envelope, LogId, SeqId};
use kyubi_engine_api::link::{AdminReply, Administer, Administration, Link, Peer, Reply, Request};
use kyubi_engine_api::{Caller, LogName, Look, LookQuery, LookReply, Name, ReadBudget};
use kyubi_security::issue::{Identity, KeyUsages, Request as CertificateRequest};
use std::{
    num::NonZeroUsize,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    time::{Duration, UNIX_EPOCH},
};
// Fixed fixture clock inside a long-lived fixture CA. No business logic reads wall time.
const NOW: i64 = 1_794_000_000_000;
const KEY_BITS: usize = 2048;
use crate::testing::{MemoryCopies, TestClock};

#[tokio::test]
async fn health_round_trips_idle_owner_refuses_unavailable_copies_and_closed_owner() {
    use kyubi_process::health::Dependency;
    let directory = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock(AtomicI64::new(NOW)));
    let ca = identity("CN=health-root", true);
    let copies = MemoryCopies::default();
    let service = start(settings(directory.path()), clock, &ca, copies.clone()).await;
    assert!(matches!(service.health(1).await, Dependency::Ready));
    copies.available(false);
    assert!(matches!(service.health(1).await, Dependency::Unavailable));
    let reply = service
        .look(
            &caller(),
            LookQuery::Health {},
            ReadBudget {
                items: NonZeroUsize::MIN,
                bytes: NonZeroUsize::MAX,
            },
        )
        .await
        .unwrap();
    assert!(
        matches!(reply, LookReply::Health(h) if h.state == kyubi_engine_api::HealthState::Unavailable)
    );
    copies.available(true);
    assert!(matches!(service.health(1).await, Dependency::Ready));
    service.shutdown().await.unwrap();
    assert!(matches!(service.health(1).await, Dependency::Closed));
}

#[tokio::test]
async fn failed_registry_stays_diagnosable_but_refuses_more_requests() {
    use kyubi_process::health::Dependency;
    let directory = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock(AtomicI64::new(NOW)));
    let ca = identity("CN=failed-registry-root", true);
    let service = start(
        settings(directory.path()),
        clock,
        &ca,
        MemoryCopies::default(),
    )
    .await;
    let db = rusqlite::Connection::open(directory.path().join("registry.sqlite")).unwrap();
    let mode: String = db
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();
    eprintln!("Secondary fixture connection journal mode: {mode}");
    // Match the live registry's captured journal mode. A second DELETE-mode
    // connection cannot remove the journal held by the TRUNCATE owner on Windows.
    db.pragma_update(None, "journal_mode", "TRUNCATE").unwrap();
    db.execute_batch("CREATE TRIGGER refuse_fixture_save BEFORE UPDATE ON registry BEGIN SELECT RAISE(ABORT, 'fixture storage failure'); END;").unwrap();
    assert!(
        service
            .administer(
                &caller(),
                Administration::Invite {
                    site: Name::new("plant-a").unwrap()
                }
            )
            .await
            .is_err()
    );
    assert!(matches!(service.health(1).await, Dependency::Unavailable));
    assert!(
        service
            .administer(
                &caller(),
                Administration::Invite {
                    site: Name::new("plant-b").unwrap()
                }
            )
            .await
            .is_err()
    );
    // The current owner remains available for diagnosis/shutdown, not for a blind retry.
    assert!(matches!(service.health(1).await, Dependency::Unavailable));
    service.shutdown().await.unwrap();
    let bytes: Vec<u8> = db
        .query_row("SELECT document FROM registry WHERE id=1", [], |r| r.get(0))
        .unwrap();
    let state: crate::registry::State = serde_json::from_slice(&bytes).unwrap();
    assert!(state.invitations.is_empty());
    assert!(state.decisions.is_empty());
}
fn identity(name: &str, ca: bool) -> Identity {
    Identity::issue(
        &CertificateRequest {
            subject: name,
            not_before: UNIX_EPOCH + Duration::from_secs(1_577_836_800),
            not_after: UNIX_EPOCH + Duration::from_secs(1_893_456_000),
            serial: 0,
            ca,
            key_usage: if ca {
                KeyUsages::KeyCertSign.into()
            } else {
                KeyUsages::DigitalSignature.into()
            },
            extended: &[],
            dns: &[],
            ips: &[],
            uris: &[],
        },
        KEY_BITS,
        None,
    )
    .unwrap()
}
fn settings(path: &std::path::Path) -> Settings {
    #[derive(serde::Deserialize)]
    struct Seed {
        engine: Settings,
    }
    let mut settings: Settings = toml::from_str::<Seed>(include_str!("../../../config/nexo.toml"))
        .unwrap()
        .engine;
    settings.directory = path.to_owned();
    settings
}
fn caller() -> Caller {
    Caller {
        person: Some(Name::new("operator-one").unwrap()),
        role: Some(Name::new("operator").unwrap()),
    }
}
async fn start(
    settings: Settings,
    clock: Arc<TestClock>,
    ca: &Identity,
    copies: MemoryCopies,
) -> Arc<Service> {
    let authority = Identity::from_pem(
        ca.certificate_pem().unwrap().as_bytes(),
        &ca.private_key_pem().unwrap(),
    )
    .unwrap();
    Service::start(settings, clock, authority, Box::new(copies))
        .await
        .unwrap()
}
async fn enrol(
    service: &Service,
    box_id: &str,
    site_id: &str,
    boundary: u64,
) -> (Peer, LogName, Name) {
    let site = Name::new(site_id).unwrap();
    let log = LogName(LogId::raw(EdgeId::new(box_id).unwrap()));
    let AdminReply::Invitation { code, .. } = service
        .administer(&caller(), Administration::Invite { site: site.clone() })
        .await
        .unwrap()
    else {
        panic!("invitation expected")
    };
    let box_key = identity(&format!("CN={box_id}"), false);
    let csr = box_key.request_der().unwrap();
    let request = Request::Enrol {
        code: code.clone(),
        log: log.clone(),
        valid_from: boundary,
        request: csr,
    };
    let Reply::Pending {
        request: digest, ..
    } = service
        .exchange(Peer { certificate: None }, request.clone())
        .await
        .unwrap()
    else {
        panic!("pending expected")
    };
    assert!(
        service
            .exchange(Peer { certificate: None }, request)
            .await
            .is_err()
    );
    assert!(
        service
            .exchange(
                Peer {
                    certificate: Some("not-approved".into())
                },
                Request::Hello {
                    log: log.clone(),
                    site: site.clone()
                }
            )
            .await
            .is_err()
    );
    service
        .administer(
            &caller(),
            Administration::Approve {
                request: digest.clone(),
            },
        )
        .await
        .unwrap();
    let Reply::Certificate {
        certificate,
        site: approved,
        valid_from,
    } = service
        .exchange(
            Peer { certificate: None },
            Request::Certificate { request: digest },
        )
        .await
        .unwrap()
    else {
        panic!("certificate expected")
    };
    assert_eq!(site, approved);
    assert_eq!(boundary, valid_from);
    (
        Peer {
            certificate: Some(kyubi_security::fingerprint(&certificate)),
        },
        log,
        site,
    )
}
fn batch(chain: &mut Chain, site: &Name, start: u64, len: u64) -> Vec<Envelope> {
    (start..start + len)
        .map(|n| {
            chain
                .append_at_site(
                    kyubi_context_contract::testing::reading(NOW, n as i64, true),
                    Some(&EdgeId::new(site.as_str()).unwrap()),
                )
                .unwrap()
        })
        .collect()
}
fn request(log: &LogName, site: &Name, rows: &[Envelope]) -> Request {
    Request::Import {
        log: log.clone(),
        site: site.clone(),
        envelopes: rows.iter().map(Envelope::to_wire).collect(),
    }
}
async fn sites(service: &Service) -> Vec<kyubi_engine_api::sites::Site> {
    let limit = NonZeroUsize::new(100).unwrap();
    let LookReply::Sites(page) = service
        .look(
            &caller(),
            LookQuery::Sites { after: None, limit },
            ReadBudget {
                items: limit,
                bytes: NonZeroUsize::new(65536).unwrap(),
            },
        )
        .await
        .unwrap()
    else {
        panic!("sites expected")
    };
    page.items
}
#[tokio::test(flavor = "multi_thread")]
async fn three_sites_100000_each_arrive_once_in_order_through_verified_import() {
    // Brief's load target. Batches use the configured delivery capacity.
    const RECORDS_PER_SITE: u64 = 100_000;
    let directory = tempfile::tempdir().unwrap();
    let settings = settings(directory.path());
    let clock = Arc::new(TestClock(AtomicI64::new(NOW)));
    let copies = MemoryCopies::default();
    let ca = identity("CN=Test CA", true);
    let service = start(settings.clone(), clock, &ca, copies.clone()).await;
    let mut boxes = Vec::new();
    for n in 0..3 {
        let (peer, log, site) =
            enrol(&service, &format!("box-{n}"), &format!("plant-{n}"), 1).await;
        boxes.push((peer, log.clone(), site, Chain::new(log.0)));
    }
    for from in (0..RECORDS_PER_SITE).step_by(settings.batch_records.get()) {
        for (peer, log, site, chain) in &mut boxes {
            let count = (settings.batch_records.get() as u64).min(RECORDS_PER_SITE - from);
            let rows = batch(chain, site, from, count);
            let reply = service
                .exchange(peer.clone(), request(log, site, &rows))
                .await
                .unwrap();
            assert!(matches!(reply, Reply::Confirmed { sequence, .. } if sequence == from+count));
            // Lost confirmations resend the same tail, without appending a duplicate.
            if from % (settings.batch_records.get() as u64 * 97) == 0 {
                service
                    .exchange(peer.clone(), request(log, site, &rows))
                    .await
                    .unwrap();
            }
        }
    }
    let logs = copies.logs.lock().await;
    for (_, log, _, chain) in &boxes {
        let copy = &logs[&log.0];
        let rows = replay_all(copy, SeqId::FIRST).await;
        assert_eq!(rows.len(), RECORDS_PER_SITE as usize);
        assert_eq!(kyubi_core::verify(&log.0, &rows).unwrap(), chain.head());
    }
    drop(logs);
    assert!(
        sites(&service)
            .await
            .iter()
            .all(|s| s.head.as_ref().unwrap().sequence == RECORDS_PER_SITE)
    );
    service.shutdown().await.unwrap();
}
#[tokio::test(flavor = "multi_thread")]
async fn hostile_batches_revocation_and_one_time_enrolment_are_refused_and_recorded() {
    let directory = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock(AtomicI64::new(NOW)));
    let copies = MemoryCopies::default();
    let ca = identity("CN=Test CA", true);
    let service = start(settings(directory.path()), clock, &ca, copies.clone()).await;
    let (peer, log, site) = enrol(&service, "box-a", "plant-a", 1).await;
    let mut chain = Chain::new(log.0.clone());
    let first = batch(&mut chain, &site, 0, 2);
    let second = batch(&mut chain, &site, 2, 2);
    service
        .exchange(peer.clone(), request(&log, &site, &first))
        .await
        .unwrap();
    service
        .exchange(peer.clone(), request(&log, &site, &second))
        .await
        .unwrap();
    let before = sites(&service).await[0].head.clone();
    assert!(
        service
            .exchange(peer.clone(), request(&log, &site, &first))
            .await
            .is_err()
    );
    let mut changed = second[1].to_wire();
    *changed.last_mut().unwrap() ^= 1;
    assert!(
        service
            .exchange(
                peer.clone(),
                Request::Import {
                    log: log.clone(),
                    site: site.clone(),
                    envelopes: vec![changed]
                }
            )
            .await
            .is_err()
    );
    assert!(
        service
            .exchange(
                peer.clone(),
                request(&log, &Name::new("plant-b").unwrap(), &second)
            )
            .await
            .is_err()
    );
    assert!(
        service
            .exchange(
                Peer {
                    certificate: Some("forged".into())
                },
                request(&log, &site, &second)
            )
            .await
            .is_err()
    );
    let skipped = batch(&mut chain, &site, 4, 2);
    assert!(
        service
            .exchange(peer.clone(), request(&log, &site, &skipped[1..]))
            .await
            .is_err()
    );
    let foreign = Envelope::seal_at_site(
        second[1].id(),
        *second[1].prev_hash(),
        kyubi_context_contract::testing::reading(NOW, 999, true),
        EdgeId::new(site.as_str()).unwrap(),
    );
    assert!(
        service
            .exchange(peer.clone(), request(&log, &site, &[foreign]))
            .await
            .is_err()
    );
    assert_eq!(sites(&service).await[0].head, before);
    service
        .administer(&caller(), Administration::Revoke { log: log.clone() })
        .await
        .unwrap();
    assert!(
        service
            .exchange(peer, request(&log, &site, &second))
            .await
            .is_err()
    );
    let status = &sites(&service).await[0];
    assert!(status.revoked);
    assert_eq!(status.refusals, 6);
    service.shutdown().await.unwrap();
    let db = rusqlite::Connection::open(directory.path().join("registry.sqlite")).unwrap();
    let bytes: Vec<u8> = db
        .query_row("SELECT document FROM registry WHERE id=1", [], |r| r.get(0))
        .unwrap();
    let state: crate::registry::State = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(state.decisions.len(), 3);
    assert_eq!(state.decisions[1].who, Name::new("operator-one").unwrap());
    assert_eq!(state.decisions[1].at, NOW);
    assert!(state.refusals >= 9);
}
#[tokio::test(flavor = "multi_thread")]
async fn restart_mid_batch_and_month_of_contacts_keep_one_bounded_site_state() {
    let directory = tempfile::tempdir().unwrap();
    let settings = settings(directory.path());
    let clock = Arc::new(TestClock(AtomicI64::new(NOW)));
    let copies = MemoryCopies::default();
    let ca = identity("CN=Test CA", true);
    let service = start(settings.clone(), clock.clone(), &ca, copies.clone()).await;
    let (peer, log, site) = enrol(&service, "box-a", "plant-a", 3).await;
    let mut chain = Chain::new(log.0.clone());
    let old: Vec<_> = (0..2)
        .map(|n| {
            chain
                .append(kyubi_context_contract::testing::reading(NOW, n, true))
                .unwrap()
        })
        .collect();
    service
        .exchange(peer.clone(), request(&log, &site, &old))
        .await
        .unwrap();
    let new = batch(&mut chain, &site, 2, 2);
    copies
        .logs
        .lock()
        .await
        .get_mut(&log.0)
        .unwrap()
        .fail_next_import_after(1);
    assert!(
        service
            .exchange(peer.clone(), request(&log, &site, &new))
            .await
            .is_err()
    );
    service.shutdown().await.unwrap();
    let service = start(settings, clock.clone(), &ca, copies.clone()).await;
    service
        .exchange(peer.clone(), request(&log, &site, &new))
        .await
        .unwrap();
    service
        .exchange(peer.clone(), request(&log, &site, &new))
        .await
        .unwrap();
    for hour in 0..(31 * 24) {
        clock.0.store(NOW + hour * 3_600_000, Ordering::SeqCst);
        service
            .exchange(
                peer.clone(),
                Request::Hello {
                    log: log.clone(),
                    site: site.clone(),
                },
            )
            .await
            .unwrap();
    }
    let statuses = sites(&service).await;
    assert_eq!(statuses.len(), 1);
    assert_eq!(statuses[0].head.as_ref().unwrap().sequence, 4);
    assert!(statuses[0].delay_ms.unwrap() > 30 * 24 * 3_600_000);
    assert_eq!(copies.logs.lock().await.len(), 1);
    service.shutdown().await.unwrap();
    let db = rusqlite::Connection::open(directory.path().join("registry.sqlite")).unwrap();
    let bytes: Vec<u8> = db
        .query_row("SELECT document FROM registry WHERE id=1", [], |r| r.get(0))
        .unwrap();
    let state: crate::registry::State = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(state.enrolments.len(), 1);
    assert_eq!(state.decisions.len(), 2);
    assert!(state.invitations.is_empty());
}
#[tokio::test]
async fn wal_copy_preserves_site_chain_through_restart() {
    let directory = tempfile::tempdir().unwrap();
    let settings = settings(directory.path());
    let clock = Arc::new(TestClock(AtomicI64::new(NOW)));
    let log = LogId::raw(EdgeId::new("box-real").unwrap());
    let site = Name::new("plant-real").unwrap();
    let mut chain = Chain::new(log.clone());
    let rows = batch(&mut chain, &site, 0, 8);
    let mut copies = WalCopies::new(
        settings.clone(),
        clock.clone(),
        Arc::new(RecordingAlarms::new()),
    );
    // Actual storage guard remains active: cloud overlay refusal is reported by test name.
    copies.import(&log, rows.clone()).await.unwrap();
    copies.health(1).await.unwrap();
    assert!(copies.health(u64::MAX).await.is_err());
    // Observing exhausted capacity never changes the sealed chain.
    assert_eq!(copies.head(&log).await.unwrap(), chain.head());
    copies.close().await.unwrap();
    let mut copies = WalCopies::new(settings, clock, Arc::new(RecordingAlarms::new()));
    assert_eq!(copies.head(&log).await.unwrap(), chain.head());
    assert_eq!(copies.import(&log, rows).await.unwrap().already_present, 8);
    copies.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn invitation_expiry_and_full_decision_quota_preserve_existing_audit() {
    let directory = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock(AtomicI64::new(NOW)));
    let mut policy = settings(directory.path());
    policy.pending = NonZeroUsize::MIN;
    policy.decisions = NonZeroUsize::new(2).unwrap();
    let expiry = policy.invitation_ms.get() as i64;
    let ca = identity("CN=Quota CA", true);
    let service = start(policy, clock.clone(), &ca, MemoryCopies::default()).await;
    let site = Name::new("plant-quota").unwrap();
    let AdminReply::Invitation { code, .. } = service
        .administer(&caller(), Administration::Invite { site: site.clone() })
        .await
        .unwrap()
    else {
        panic!("invitation expected")
    };
    assert!(
        service
            .administer(&caller(), Administration::Invite { site: site.clone() })
            .await
            .is_err()
    );
    clock.0.store(NOW + expiry, Ordering::SeqCst);
    assert!(
        service
            .exchange(
                Peer { certificate: None },
                Request::Enrol {
                    code: code.clone(),
                    log: LogName(LogId::raw(EdgeId::new("quota-box").unwrap())),
                    valid_from: 1,
                    request: vec![]
                }
            )
            .await
            .is_err()
    );
    service
        .administer(&caller(), Administration::Invite { site: site.clone() })
        .await
        .unwrap();
    assert!(
        service
            .administer(&caller(), Administration::Invite { site })
            .await
            .is_err()
    );
    service.shutdown().await.unwrap();
    let path = directory.path().join("registry.sqlite");
    tokio::task::spawn_blocking(move || {
        let db = rusqlite::Connection::open(path).unwrap();
        let bytes: Vec<u8> = db
            .query_row("SELECT document FROM registry WHERE id=1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains(&code));
        let state: crate::registry::State = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(state.invitations.len(), 1);
        assert_eq!(state.decisions.len(), 2);
        assert_eq!(state.decisions[0].who, caller().person.unwrap());
        assert_eq!(state.decisions[0].at, NOW);
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_started_right_after_shutdown_finds_its_registry_free() {
    // The stop is answered only once the registry and its lock are gone: a restart right
    // after shutdown never finds the lock held by the old service.
    let directory = tempfile::tempdir().unwrap();
    let settings = settings(directory.path());
    let clock = Arc::new(TestClock(AtomicI64::new(NOW)));
    let copies = MemoryCopies::default();
    let ca = identity("CN=Test CA", true);
    // A busy machine (as when test programs run side by side) widens any gap between the
    // answer and the release.
    let busy = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let spinners: Vec<_> = (0..8)
        .map(|_| {
            let busy = busy.clone();
            std::thread::spawn(move || {
                while busy.load(std::sync::atomic::Ordering::Relaxed) {
                    std::hint::spin_loop();
                }
            })
        })
        .collect();
    for _ in 0..300 {
        let service = start(settings.clone(), clock.clone(), &ca, copies.clone()).await;
        service.shutdown().await.unwrap();
    }
    busy.store(false, std::sync::atomic::Ordering::Relaxed);
    for spinner in spinners {
        spinner.join().unwrap();
    }
}
