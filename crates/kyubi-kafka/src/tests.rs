#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_core::testing::{sample_log, sealed_chain};
use rdkafka::{mocking::MockCluster, producer::Producer as _};
use std::time::Duration;

#[tokio::test]
async fn broker_outage_keeps_the_declared_window_outstanding_until_confirmation() {
    // No confirmations can race the queue observation: the broker is down.
    // Exercise both the serial budget and a non-default concurrent budget.
    for window in [1_usize, 3] {
        let cluster = MockCluster::new(1).unwrap();
        cluster.create_topic("evidence", 1, 1).unwrap();
        let declaration = declaration().unwrap();
        let mut settings = SetupDraft {
            adapter: declaration.id,
            values: declaration
                .fields
                .iter()
                .map(|field| (field.id.clone(), field.default.clone().unwrap_or_default()))
                .collect(),
        };
        settings.values.extend([
            ("brokers".into(), cluster.bootstrap_servers()),
            ("topic".into(), "evidence".into()),
            ("security_protocol".into(), "plaintext".into()),
        ]);
        let mut policy = policy().unwrap();
        policy.in_flight = window.try_into().unwrap();
        policy.ack_timeout_ms = 5000.try_into().unwrap();
        let mut backend = Producer::new(policy);
        let log = sample_log();
        backend
            .open(log.clone(), settings, vec![], CredentialValues::new())
            .await
            .unwrap();
        let observer = backend.producer.as_ref().unwrap().clone();
        cluster.broker_down(1).unwrap();
        let mut delivery = Box::pin(backend.deliver(sealed_chain(&log, 6)));
        assert!(
            futures_util::poll!(&mut delivery).is_pending(),
            "a down broker cannot confirm a batch"
        );
        assert_eq!(
            usize::try_from(observer.in_flight_count()).unwrap(),
            window,
            "admit the entire window, and no more, before waiting for a broker round-trip"
        );
        cluster.broker_up(1).unwrap();
        let through = tokio::time::timeout(Duration::from_secs(10), delivery)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(through.get(), 6);
        backend.close().await.unwrap();
    }
}
