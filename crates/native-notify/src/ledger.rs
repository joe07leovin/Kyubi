//! The sent-ledger: one line per action id this output finished with (sent, expired,
//! retracted), appended and synced before the batch is confirmed, so a request redelivered
//! after a restart is not sent again. Capped: past the cap the oldest entries are dropped
//! (the file is rewritten through a temporary file and a rename).
use std::collections::{HashSet, VecDeque};
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// The ledger of one output on one log.
#[derive(Debug)]
pub struct Ledger {
    path: PathBuf,
    cap: usize,
    order: VecDeque<String>,
    known: HashSet<String>,
}

impl Ledger {
    /// Open (or start) the ledger at `path`, keeping at most `cap` entries.
    ///
    /// # Errors
    /// The file cannot be read.
    pub fn open(path: &Path, cap: usize) -> std::io::Result<Self> {
        let mut ledger = Self {
            path: path.to_owned(),
            cap: cap.max(1),
            order: VecDeque::new(),
            known: HashSet::new(),
        };
        match std::fs::read_to_string(path) {
            Ok(text) => {
                for line in text.lines() {
                    if let Some(id) = line.split_whitespace().next() {
                        ledger.remember(id);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        Ok(ledger)
    }

    fn remember(&mut self, id: &str) {
        if self.known.insert(id.to_owned()) {
            self.order.push_back(id.to_owned());
        }
        while self.order.len() > self.cap {
            if let Some(old) = self.order.pop_front() {
                self.known.remove(&old);
            }
        }
    }

    /// Whether this action is already finished with.
    pub fn has(&self, id: &str) -> bool {
        self.known.contains(id)
    }

    /// Record an action as finished (`how`: sent, expired, retracted), synced to disk.
    ///
    /// # Errors
    /// The file cannot be written or synced.
    pub fn record(&mut self, id: &str, how: &str) -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        writeln!(file, "{id} {how}")?;
        file.sync_all()?;
        self.remember(id);
        if self.order.len() == self.cap && self.file_lines()? > self.cap.saturating_mul(2) {
            self.compact()?;
        }
        Ok(())
    }

    fn file_lines(&self) -> std::io::Result<usize> {
        Ok(std::fs::read_to_string(&self.path)?.lines().count())
    }

    fn compact(&self) -> std::io::Result<()> {
        let temporary = self.path.with_extension("ledger.new");
        {
            let mut file = std::fs::File::create(&temporary)?;
            for id in &self.order {
                writeln!(file, "{id} kept")?;
            }
            file.sync_all()?;
        }
        std::fs::rename(&temporary, &self.path)
    }

    /// Entries kept.
    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// No entry kept.
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
}
