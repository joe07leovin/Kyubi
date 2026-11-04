//! Opt-in log output for investigating a test: with `SELVEDGE_TEST_LOG`
//! set, events at DEBUG and above from Selvedge and from the library's
//! subscription and session code are printed to standard error, with the
//! time. Unset, nothing is installed.

use std::sync::Once;
use std::time::Instant;

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};

/// The variable that turns the output on.
pub const VARIABLE: &str = "SELVEDGE_TEST_LOG";

/// Installs the printer once per test binary, if asked for.
pub fn init() {
    static INIT: Once = Once::new();
    if std::env::var_os(VARIABLE).is_none() {
        return;
    }
    INIT.call_once(|| {
        let _ = tracing::subscriber::set_global_default(Printer {
            started: Instant::now(),
        });
    });
}

struct Printer {
    started: Instant,
}

fn wanted(metadata: &Metadata<'_>) -> bool {
    *metadata.level() <= Level::DEBUG
        && (metadata.target().starts_with("selvedge")
            || metadata.target().starts_with("opcua_client::session"))
}

impl Subscriber for Printer {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.is_span() || wanted(metadata)
    }
    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn event(&self, event: &Event<'_>) {
        struct Fields(String);
        impl Visit for Fields {
            fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
                if field.name() == "message" {
                    self.0.insert_str(0, &format!("{value:?} "));
                } else {
                    self.0.push_str(&format!("{}={value:?} ", field.name()));
                }
            }
        }
        if !wanted(event.metadata()) {
            return;
        }
        let mut fields = Fields(String::new());
        event.record(&mut fields);
        eprintln!(
            "[{:>8.3}s {} {}] {}",
            self.started.elapsed().as_secs_f64(),
            event.metadata().level(),
            event.metadata().target(),
            fields.0
        );
    }
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}
