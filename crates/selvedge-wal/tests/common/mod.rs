//! Helpers shared by the integration tests.

#![allow(dead_code, clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

/// One log event captured during a test.
#[derive(Debug)]
pub struct Event {
    pub level: tracing::Level,
    pub message: String,
    pub fields: std::collections::HashMap<String, String>,
}

struct Capture(Arc<Mutex<Vec<Event>>>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Capture {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        struct Visit(std::collections::HashMap<String, String>);
        impl tracing::field::Visit for Visit {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0.insert(field.name().into(), format!("{value:?}"));
            }
            fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
                self.0.insert(field.name().into(), value.into());
            }
        }
        let mut visit = Visit(Default::default());
        event.record(&mut visit);
        let message = visit.0.remove("message").unwrap_or_default();
        self.0.lock().unwrap().push(Event {
            level: *event.metadata().level(),
            message,
            fields: visit.0,
        });
    }
}

pub fn capture<T>(f: impl FnOnce() -> T) -> (T, Vec<Event>) {
    use tracing_subscriber::layer::SubscriberExt;
    // A callsite first reached on another test thread, while no subscriber
    // was interested, can cache "never" and drop this thread's event
    // (tracing-core registration race). An interested global subscriber
    // stops new "never" entries, and the rebuild clears any cached before it.
    global_events();
    let events = Arc::new(Mutex::new(Vec::new()));
    let subscriber = tracing_subscriber::registry().with(Capture(events.clone()));
    let out = tracing::subscriber::with_default(subscriber, || {
        tracing::callsite::rebuild_interest_cache();
        f()
    });
    let events = std::mem::take(&mut *events.lock().unwrap());
    (out, events)
}

/// Captures events from every thread of this test binary, for code that logs
/// on Tokio's blocking pool. Installed once; filter by a field unique to the
/// test, such as the WAL directory.
pub fn global_events() -> Arc<Mutex<Vec<Event>>> {
    use std::sync::OnceLock;
    use tracing_subscriber::layer::SubscriberExt;
    static EVENTS: OnceLock<Arc<Mutex<Vec<Event>>>> = OnceLock::new();
    EVENTS
        .get_or_init(|| {
            let events = Arc::new(Mutex::new(Vec::new()));
            let subscriber = tracing_subscriber::registry().with(Capture(events.clone()));
            tracing::subscriber::set_global_default(subscriber).unwrap();
            events
        })
        .clone()
}
