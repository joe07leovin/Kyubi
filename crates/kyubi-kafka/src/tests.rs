#![allow(clippy::unwrap_used)]
use super::*;
use kyubi_core::testing::{sample_log, sealed_chain};
use rdkafka::mocking::MockCluster;
use std::time::Duration;

#[tokio::test(start_paused = true)]
async fn queue_full_after_confirmation_keeps_order_and_window() {
    use std::{cell::RefCell, rc::Rc};
    for window in [1_usize, 3] {
        let mut policy = policy().unwrap();
        policy.in_flight = window.try_into().unwrap();
        // The fake holds each slot for N admission attempts after confirmation.
        let state = Rc::new(RefCell::new((0_usize, 0_usize, Vec::new(), Vec::new())));
        let records: Vec<_> = (0..window * 3).collect();
        deliver_window(records.clone(), &policy, |record| {
            let mut current = state.borrow_mut();
            if current.1 > 0 {
                current.1 -= 1;
                return Err((Error::Detail("local queue full".into()), true));
            }
            current.0 += 1;
            assert!(current.0 <= window);
            current.2.push(*record);
            let state = state.clone();
            let record = *record;
            Ok(async move {
                let mut current = state.borrow_mut();
                current.0 -= 1;
                current.1 = window;
                current.3.push(record);
                Ok(())
            })
        })
        .await
        .unwrap();
        let current = state.borrow();
        assert_eq!(current.0, 0);
        assert_eq!(current.2, records);
        assert_eq!(current.3, records);
    }
}

#[tokio::test(start_paused = true)]
async fn queue_full_deadline_preserves_cause_without_confirmation() {
    let policy = policy().unwrap();
    let started = tokio::time::Instant::now();
    let error = deliver_window(vec![()], &policy, |_| {
        Err::<std::future::Ready<Result<(), Error>>, _>((
            Error::Detail("local queue full".into()),
            true,
        ))
    })
    .await
    .unwrap_err();
    assert!(matches!(error, Error::Detail(ref cause) if cause == "local queue full"));
    assert_eq!(
        started.elapsed(),
        Duration::from_millis(policy.ack_timeout_ms.get().div_ceil(2))
    );
}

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
