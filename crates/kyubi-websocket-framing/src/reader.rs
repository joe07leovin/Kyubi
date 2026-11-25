//! A changing subscription across connections. The shared policy decides when to retry.
use crate::{Error, Result};
use crate::{
    Event,
    subscription::{Changes, Session},
};
use std::io::{Read, Write};

/// Run a single configured channel until cancelled, the retry policy stops, or delivery fails.
/// The open callback creates a fresh authenticated session and sends its subscription.
/// The retry callback enforces the shared backoff and can decline a permanent failure.
pub fn collect<S: Read + Write>(
    mut open: impl FnMut() -> Result<Session<S>>,
    mut retry: impl FnMut(&Error) -> Result<()>,
    mut running: impl FnMut() -> bool,
    mut report_loss: impl FnMut(&Error) -> Result<()>,
    mut accept: impl FnMut(&Event) -> Result<()>,
) -> Result<()> {
    let mut changes = Changes::default();
    let mut down = false;
    while running() {
        let failure = match open() {
            Err(error) => error,
            Ok(mut session) => loop {
                if !running() {
                    return Ok(());
                }
                match session.poll() {
                    Ok(Some(event)) => {
                        // The first value after an outage must recover the sealed gap,
                        // even when its payload matches the last pre-outage observation.
                        if down {
                            changes = Changes::default();
                        }
                        changes.deliver(event, &mut accept)?;
                        down = false;
                    }
                    Ok(None) => {}
                    Err(error) => break error,
                }
            },
        };
        if !down {
            report_loss(&failure)?;
            down = true;
        }
        retry(&failure)?;
    }
    Ok(())
}
