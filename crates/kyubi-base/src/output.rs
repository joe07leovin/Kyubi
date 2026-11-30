//! Kyubi's own output: a writer that never fails and never stops the program (hole 57).
//!
//! A full disk under the service's output file once made a log line panic ("failed printing to
//! stderr") and stopped Kyubi with live readings in flight. Here every line is handed to the
//! output stream; when the stream refuses it (no space, a closed pipe) the line waits in memory
//! up to a byte bound (oldest dropped and counted beyond that) and goes out, after a line saying
//! how many were dropped, once the stream takes writes again. The writer always reports success
//! to `tracing`, and the subscriber's own error printing is off, so nothing here can panic.
//! When the output is a regular file (a launchd `StandardErrorPath`, a `file:` journal-less
//! unit, a redirect) it is kept within a size bound: past it the file is emptied and a line says
//! so, so a quiet disk is never filled by Kyubi's own words.
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Write};
use std::sync::{Arc, Mutex, PoisonError};

use kyubi_adapter_contract::configuration::LoggingPolicy;

/// Where lines go: the process's standard error, or a test's writer.
pub enum Sink {
    /// The output is a regular file, written through its own handle and kept within the bound.
    File(File),
    /// Any other stream (a terminal, a pipe, the journal's socket).
    Stream(Box<dyn Write + Send>),
}

impl Sink {
    /// The process's standard error: a regular file is held as a file so its size is bounded.
    pub fn stderr() -> Self {
        match stderr_file() {
            Some(file) => Self::File(file),
            None => Self::Stream(Box::new(io::stderr())),
        }
    }

    fn write_line(&mut self, line: &[u8]) -> io::Result<()> {
        match self {
            Self::File(file) => file.write_all(line),
            Self::Stream(stream) => stream.write_all(line).and_then(|()| stream.flush()),
        }
    }

    /// Empty a regular file that has passed `bound`; returns whether it did.
    fn bound(&mut self, bound: u64) -> bool {
        let Self::File(file) = self else {
            return false;
        };
        if file.metadata().is_ok_and(|m| m.len() > bound) {
            // With O_APPEND (launchd, `append:`) the next write lands at the new end; without
            // it the blocks are still freed (a sparse file), so the disk is bounded either way.
            return file.set_len(0).is_ok();
        }
        false
    }
}

#[cfg(unix)]
fn stderr_file() -> Option<File> {
    use std::os::fd::AsFd;
    let file = File::from(io::stderr().as_fd().try_clone_to_owned().ok()?);
    file.metadata().ok()?.is_file().then_some(file)
}

#[cfg(windows)]
fn stderr_file() -> Option<File> {
    use std::os::windows::io::AsHandle;
    let file = File::from(io::stderr().as_handle().try_clone_to_owned().ok()?);
    file.metadata().ok()?.is_file().then_some(file)
}

#[cfg(not(any(unix, windows)))]
fn stderr_file() -> Option<File> {
    None
}

struct State {
    sink: Sink,
    pending: VecDeque<Vec<u8>>,
    pending_bytes: usize,
    dropped: u64,
}

/// The never-failing output, shared by every writer `tracing` makes.
#[derive(Clone)]
pub struct Output {
    state: Arc<Mutex<State>>,
    limit: usize,
    file_bytes: u64,
}

impl Output {
    /// An output to `sink` with the bounds of `policy`.
    pub fn new(sink: Sink, policy: &LoggingPolicy) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                sink,
                pending: VecDeque::new(),
                pending_bytes: 0,
                dropped: 0,
            })),
            limit: policy.pending_bytes.get(),
            file_bytes: policy.file_bytes.get(),
        }
    }

    /// Lines dropped so far because the output refused them and memory was full.
    pub fn dropped(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .dropped
    }

    /// Bytes waiting in memory for the output.
    pub fn pending_bytes(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pending_bytes
    }

    /// Hand over one line. Never fails, never blocks on anything but the output itself.
    pub fn emit(&self, line: &[u8]) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let state = &mut *state;
        if state.sink.bound(self.file_bytes) {
            let note = format!(
                "kyubi: the output file passed {} bytes and was emptied; earlier lines are gone\n",
                self.file_bytes
            );
            let _ = state.sink.write_line(note.as_bytes());
        }
        if Self::drain(state) && state.sink.write_line(line).is_ok() {
            return;
        }
        if line.len() > self.limit {
            state.dropped = state.dropped.saturating_add(1);
            return;
        }
        while state.pending_bytes + line.len() > self.limit {
            let Some(oldest) = state.pending.pop_front() else {
                break;
            };
            state.pending_bytes -= oldest.len();
            state.dropped = state.dropped.saturating_add(1);
        }
        state.pending_bytes += line.len();
        state.pending.push_back(line.to_vec());
    }

    /// Write what waits, oldest first, after the dropped-lines note; true when nothing waits.
    fn drain(state: &mut State) -> bool {
        if state.dropped > 0 {
            let note = format!(
                "kyubi: {} lines of output could not be written and were dropped\n",
                state.dropped
            );
            if state.sink.write_line(note.as_bytes()).is_err() {
                return false;
            }
            state.dropped = 0;
        }
        while let Some(line) = state.pending.front() {
            if state.sink.write_line(line).is_err() {
                return false;
            }
            state.pending_bytes -= line.len();
            state.pending.pop_front();
        }
        true
    }

    /// A writer for one `tracing` event.
    pub fn writer(&self) -> Line {
        Line(self.clone())
    }
}

/// One event's writer: every write is handed over whole and reported as written.
pub struct Line(Output);

impl Write for Line {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.emit(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Install the program's subscriber over `output`: `info` or `warn` and up, coloured when the
/// terminal takes it, with the subscriber's own error printing off (it would panic on the
/// same full disk).
pub fn install(output: Output, info: bool, ansi: bool) {
    let subscriber = subscriber(output, info, ansi);
    let _ = tracing::subscriber::set_global_default(subscriber);
}

/// The subscriber [`install`] sets, for a caller that scopes it.
pub fn subscriber(
    output: Output,
    info: bool,
    ansi: bool,
) -> impl tracing::Subscriber + Send + Sync {
    tracing_subscriber::fmt()
        .with_writer(move || output.writer())
        .with_max_level(if info {
            tracing::Level::INFO
        } else {
            tracing::Level::WARN
        })
        .with_ansi(ansi)
        .log_internal_errors(false)
        .finish()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// A stream that refuses every write with "no space" while `full` is set.
    struct Disk {
        full: Arc<AtomicBool>,
        written: Arc<Mutex<Vec<u8>>>,
    }
    impl Write for Disk {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.full.load(Ordering::SeqCst) {
                return Err(io::Error::from(io::ErrorKind::StorageFull));
            }
            self.written.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn policy(pending: usize, file: u64) -> LoggingPolicy {
        LoggingPolicy {
            pending_bytes: pending.try_into().unwrap(),
            file_bytes: file.try_into().unwrap(),
            repeat_ms: 1.try_into().unwrap(),
        }
    }

    #[test]
    fn a_full_output_keeps_a_bounded_tail_and_says_what_it_dropped_when_it_recovers() {
        let full = Arc::new(AtomicBool::new(true));
        let written = Arc::new(Mutex::new(Vec::new()));
        let output = Output::new(
            Sink::Stream(Box::new(Disk {
                full: full.clone(),
                written: written.clone(),
            })),
            &policy(40, 1 << 20),
        );
        for n in 0..10 {
            output.emit(format!("line {n}\n").as_bytes());
        }
        assert!(output.pending_bytes() <= 40);
        assert_eq!(output.dropped(), 5, "five 7-byte lines fit in 40 bytes");
        full.store(false, Ordering::SeqCst);
        output.emit(b"line 10\n");
        let text = String::from_utf8(written.lock().unwrap().clone()).unwrap();
        assert_eq!(
            text,
            "kyubi: 5 lines of output could not be written and were dropped\n\
             line 5\nline 6\nline 7\nline 8\nline 9\nline 10\n"
        );
        assert_eq!((output.dropped(), output.pending_bytes()), (0, 0));
    }

    /// The crash of 2026-11-29: the seal task logs its append retries while the output disk is
    /// full. The installed subscriber writes each event through [`Output::writer`]; that writer
    /// takes every line without an error (so the subscriber has nothing to print or panic on),
    /// and the task keeps running with a bounded tail.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_seal_task_keeps_running_while_the_output_says_no_space() {
        let full = Arc::new(AtomicBool::new(true));
        let output = Output::new(
            Sink::Stream(Box::new(Disk {
                full,
                written: Arc::default(),
            })),
            &policy(4096, 1 << 20),
        );
        let events = output.clone();
        let task = tokio::spawn(async move {
            for attempt in 0..2000u32 {
                let line = format!(
                    "ERROR attempt={attempt} cannot store 1024 records: disk full; trying again\n"
                );
                let mut writer = events.writer();
                assert_eq!(writer.write(line.as_bytes()).unwrap(), line.len());
                writer.flush().unwrap();
                tokio::task::yield_now().await;
            }
            "still running"
        });
        assert_eq!(task.await.unwrap(), "still running");
        assert!(output.dropped() > 0 && output.pending_bytes() <= 4096);
    }

    #[test]
    fn a_regular_file_output_stays_within_its_bound() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kyubi.log");
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .unwrap();
        let output = Output::new(Sink::File(file), &policy(4096, 1000));
        for n in 0..1000 {
            output.emit(format!("reading {n:06} sealed\n").as_bytes());
        }
        let len = std::fs::metadata(&path).unwrap().len();
        assert!(len <= 1000 + 200, "{len} bytes");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("was emptied"), "{text}");
        assert!(text.ends_with("reading 000999 sealed\n"), "{text}");
    }
}
