//! Security against `opc-plc` (ADR 0008, "Security"): SignAndEncrypt with
//! the strongest policy, server certificates never trusted automatically,
//! and each kind of bad server certificate refused with a typed error.
//!
//! Each test has its own certificate store and client certificate. The
//! shared container's certificate names `localhost` and `127.0.0.1`; the
//! wrong-host test gets a container whose certificate does not.

// Test-only file: a failed fixture or Docker step should fail the test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use futures_core::Stream as _;
use kyubi_connectors::SystemClock;
use kyubi_connectors::opcua::{
    OpcUaDevice, OpcUaSource, ReadOnlySession, SessionError, create_client_certificate,
    verify_server_certificate,
};
use kyubi_core::testing::RecordingAlarms;
use kyubi_core::{
    AlarmKind, AlarmSite, DeviceId, EdgeId, LogId, PayloadEncoding, RunId, Severity, Source,
};
use opcua::crypto::SecurityPolicy;
use opcua::types::{ApplicationDescription, ByteString, EndpointDescription, MessageSecurityMode};
use support::opc_plc::{self, OpcPlc};
use support::session::Connected;

const STEP_UP: &str = "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp";

fn edge() -> EdgeId {
    EdgeId::new("edge-test").unwrap()
}

/// A device that connects to `plc` with SignAndEncrypt and the strongest
/// policy it offers, with its certificate store in `pki` and a new client
/// certificate there.
fn secured_device(plc: &OpcPlc, pki: &Path) -> OpcUaDevice {
    let device = OpcUaDevice::builder("opc-plc", format!("opc.tcp://{}", plc.addr()))
        .secured_strongest(true, pki)
        .reconnect(Duration::from_millis(200), Duration::from_secs(1))
        .channel(STEP_UP, PayloadEncoding::U32Be)
        .build()
        .unwrap();
    create_client_certificate(&device, &edge(), 30, false).unwrap();
    device
}

/// Connects once and returns the error; panics if it connects.
async fn refused(device: &OpcUaDevice) -> SessionError {
    match ReadOnlySession::connect(device, &edge()).await {
        Ok(_) => panic!("connected, but the server certificate should be refused"),
        Err(e) => e,
    }
}

/// The certificate in `rejected/`, after an untrusted connect.
async fn rejected_certificate(device: &OpcUaDevice) -> PathBuf {
    match refused(device).await {
        SessionError::ServerCertificateUntrusted { file, .. } => {
            assert!(file.is_file(), "{} is not there", file.display());
            assert_eq!(file.parent().unwrap().file_name().unwrap(), "rejected");
            file
        }
        other => panic!("expected ServerCertificateUntrusted, got {other:?}"),
    }
}

/// Moves a rejected certificate to `trusted/`, as an operator would.
fn trust(rejected: &Path, pki: &Path) {
    let trusted = pki.join("trusted").join(rejected.file_name().unwrap());
    std::fs::rename(rejected, trusted).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn sign_and_encrypt_connects_once_the_server_certificate_is_trusted() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let pki = tempfile::tempdir().unwrap();
    let device = secured_device(plc, pki.path());

    // Never trusted automatically: stored in rejected/, typed error.
    let rejected = rejected_certificate(&device).await;
    // Still refused while it stays there.
    assert!(matches!(
        refused(&device).await,
        SessionError::ServerCertificateUntrusted { .. }
    ));

    trust(&rejected, pki.path());
    let connected = Connected::new(&device, || plc.logs()).await;
    // A Read over the encrypted channel: the namespace array, which
    // resolves the channel's node.
    let namespaces = connected.session.namespaces().await.unwrap();
    assert!(namespaces.node_id(&STEP_UP.parse().unwrap()).is_ok());
    connected.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn a_rejected_server_certificate_raises_one_critical_alarm_per_device() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let pki = tempfile::tempdir().unwrap();
    let device = secured_device(plc, pki.path());
    let alarms = RecordingAlarms::new();
    let mut connector = OpcUaSource::new(
        device.clone(),
        edge(),
        RunId::new(1),
        Arc::new(SystemClock::new()),
        Arc::new(alarms.clone()),
    );

    // The first attempt is reported to the caller...
    assert!(connector.connect().await.is_err());
    // ...and run keeps trying (every 200 ms to 1 s) without raising again.
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let mut stream = connector.run(Box::pin(async move {
        let _ = stopped.await;
    }));
    let drain = async {
        let mut errors = 0;
        while let Some(item) =
            std::future::poll_fn(|cx| std::pin::Pin::new(&mut stream).poll_next(cx)).await
        {
            if item.is_err() {
                errors += 1;
            }
        }
        errors
    };
    let stopper = async {
        tokio::time::sleep(Duration::from_secs(3)).await;
        stop.send(()).unwrap();
    };
    let (errors, ()) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::join!(drain, stopper)
    })
    .await
    .unwrap();
    assert!(errors >= 1, "run reports the rejection");

    let raised = alarms.alarms();
    assert_eq!(raised.len(), 1, "{raised:?}");
    let alarm = &raised[0];
    assert_eq!(alarm.severity(), Severity::Critical);
    assert_eq!(
        alarm.location,
        AlarmSite::Device {
            log: LogId::raw(edge()),
            device: DeviceId::new("opc-plc").unwrap(),
        }
    );
    match &alarm.kind {
        AlarmKind::ServerCertificateRejected { thumbprint, file } => {
            assert!(!thumbprint.is_empty());
            assert!(Path::new(file.as_str()).is_file(), "{file}");
            assert!(file.contains("rejected"), "{file}");
        }
        other => panic!("expected ServerCertificateRejected, got {other:?}"),
    }
}

/// Not against `opc-plc`: it replaces a supplied certificate that expires
/// within a minute or more with one of its own, so it cannot present an
/// expired one (ADR 0008, finding 19). This runs the check every secured
/// connect runs, on a real expired certificate, trusted, offered as a
/// server's endpoint would offer it.
#[test]
fn a_trusted_certificate_that_has_expired_is_refused() {
    const URI: &str = "urn:OpcPlc:plc-expired";
    let pki = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(pki.path().join("rejected")).unwrap();
    let hour = Duration::from_secs(3600);
    let now = SystemTime::now();
    let offered = |cert: &support::certs::ServerCertificate| {
        // Trusted, under the name the library looks for.
        let x509 = opcua::crypto::X509::from_der(&cert.der).unwrap();
        let name = opcua::crypto::CertificateStore::cert_file_name(&x509);
        let trusted = pki.path().join("trusted");
        std::fs::create_dir_all(&trusted).unwrap();
        std::fs::write(trusted.join(name), &cert.der).unwrap();
        EndpointDescription {
            security_mode: MessageSecurityMode::SignAndEncrypt,
            security_policy_uri: SecurityPolicy::Aes256Sha256RsaPss.to_uri().into(),
            server_certificate: ByteString::from(cert.der.clone()),
            server: ApplicationDescription {
                application_uri: URI.into(),
                ..Default::default()
            },
            ..Default::default()
        }
    };

    // Valid now: accepted, so only the dates differ below.
    let valid = support::certs::server_certificate(files.path(), URI, now - hour, now + hour);
    verify_server_certificate(pki.path(), &offered(&valid), "127.0.0.1").unwrap();

    let expired = support::certs::server_certificate(files.path(), URI, now - 2 * hour, now - hour);
    match verify_server_certificate(pki.path(), &offered(&expired), "127.0.0.1") {
        Err(SessionError::ServerCertificateExpired {
            thumbprint,
            not_before,
            not_after,
        }) => {
            assert_eq!(thumbprint, expired.thumbprint);
            assert!(not_before < not_after, "{not_before} {not_after}");
        }
        other => panic!("expected ServerCertificateExpired, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn a_trusted_certificate_for_another_host_is_refused() {
    let _limit = support::limit::time_limit();
    // Its certificate names only the container's own host name, not
    // 127.0.0.1, which the device connects to.
    let Some(plc) = opc_plc::private_with(&[], &[]) else {
        return;
    };
    let pki = tempfile::tempdir().unwrap();
    let device = secured_device(&plc, pki.path());
    let rejected = rejected_certificate(&device).await;
    trust(&rejected, pki.path());
    match refused(&device).await {
        SessionError::ServerCertificateHostname { host, thumbprint } => {
            assert_eq!(host, "127.0.0.1");
            assert!(!thumbprint.is_empty());
        }
        other => panic!("expected ServerCertificateHostname, got {other:?}"),
    }
}

/// The certificate-expiry check must run even when the stream never pauses:
/// a consumer slower than the server leaves readings waiting at every turn
/// of the session loop, and the check still comes first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker opc-plc; run python tools/checks.py tests docker"]
async fn a_busy_stream_does_not_delay_the_client_certificate_expiry() {
    let _limit = support::limit::time_limit();
    let Some(plc) = opc_plc::shared() else {
        return;
    };
    let pki = tempfile::tempdir().unwrap();
    let mut builder = OpcUaDevice::builder("opc-plc", format!("opc.tcp://{}", plc.addr()))
        .secured_strongest(true, pki.path())
        .publishing_interval(Duration::from_millis(50))
        .reconnect(Duration::from_millis(200), Duration::from_secs(1));
    for node in ["StepUp", "RandomSignedInt32", "RandomUnsignedInt32"] {
        builder = builder.channel(
            format!("nsu=http://microsoft.com/Opc/OpcPlc/;s={node}"),
            PayloadEncoding::U32Be,
        );
    }
    let device = builder.build().unwrap();
    create_client_certificate(&device, &edge(), 30, false).unwrap();
    trust(&rejected_certificate(&device).await, pki.path());

    // A certificate that expires a few seconds after the session opens.
    let now = SystemTime::now();
    let expiry = now + Duration::from_secs(15);
    support::certs::client_certificate(
        pki.path(),
        &kyubi_connectors::opcua::application_uri(&device, &edge()),
        now - Duration::from_secs(3600),
        expiry,
    );
    let alarms = RecordingAlarms::new();
    let mut connector = OpcUaSource::new(
        device,
        edge(),
        RunId::new(1),
        Arc::new(SystemClock::new()),
        Arc::new(alarms.clone()),
    );
    connector.connect().await.unwrap();
    let mut stream = connector.run(Box::pin(std::future::pending::<()>()));
    // The consumer reads 2.5 items a second; the server sends about 30.
    let consume = async {
        while let Some(_item) =
            std::future::poll_fn(|cx| std::pin::Pin::new(&mut stream).poll_next(cx)).await
        {
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    };
    let watch = async {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
        while !alarms
            .alarms()
            .iter()
            .any(|a| matches!(a.kind, AlarmKind::ClientCertificateExpired { .. }))
            && tokio::time::Instant::now() < deadline
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    // The watch ends the test; the backlog is not drained.
    tokio::select! {
        () = consume => panic!("the stream ended"),
        () = watch => {}
    }

    let raised = alarms.alarms();
    let alarm = raised
        .iter()
        .find(|a| matches!(a.kind, AlarmKind::ClientCertificateExpired { .. }))
        .unwrap_or_else(|| panic!("no expiry alarm: {raised:?}"));
    let expiry_ms = i64::try_from(
        expiry
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap();
    let late = alarm.raised_at.get() - expiry_ms;
    // The certificate's own clock has whole seconds: allow for them.
    assert!(
        (-1_000..=2_000).contains(&late),
        "the session was closed {late} ms after the certificate expired"
    );
}
