//! The sealed log's own account: records by kind, the head (id and hash), and the chain checked
//! one record at a time from the last checked head. A broken link is held with its record id
//! and reason, never repaired; checking stops there and counting goes on. Each record costs one
//! hash comparison and one counter.
use kyubi_core::{ChainHead, Envelope, LogId, SeqId, verify, verify_from};
use kyubi_profiler::read::Feed;

/// Where the chain check stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// Nothing sealed yet.
    Empty,
    /// Every link from `from` to the head holds.
    Holds {
        /// The first record checked: 1 when the log starts at its genesis, later when older
        /// records are no longer kept (the check then starts from that record's own link).
        from: u64,
    },
    /// A record does not continue the chain.
    Broken {
        /// The first record that does not.
        at: u64,
        /// Why, in the log's own words.
        reason: String,
    },
}

/// Records of one kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindCount {
    /// The record kind, as the log names it.
    pub kind: String,
    /// Records of that kind.
    pub records: u64,
}

/// The log's account as a view shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// Records read.
    pub records: u64,
    /// By kind, most first.
    pub kinds: Vec<KindCount>,
    /// The newest record's id and hash.
    pub head: Option<(u64, String)>,
    /// The chain check.
    pub check: Check,
}

/// The account as kept between starts.
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedKept {
    records: u64,
    by_code: Vec<u64>,
    head: Option<(u64, [u8; 32])>,
    from: Option<u64>,
    broken: Option<(u64, String)>,
}

/// The log account read side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    log: LogId,
    records: u64,
    by_code: Vec<u64>,
    head: Option<ChainHead>,
    from: Option<u64>,
    broken: Option<(u64, String)>,
}

impl Kept {
    /// An empty account of `log`.
    pub fn new(log: LogId) -> Self {
        Self {
            log,
            records: 0,
            by_code: vec![0; usize::from(u8::MAX) + 1],
            head: None,
            from: None,
            broken: None,
        }
    }

    /// What a later start resumes from instead of reading the log again (audit N11).
    pub fn save(&self) -> Vec<u8> {
        let saved = SavedKept {
            records: self.records,
            by_code: self.by_code.clone(),
            head: self.head.map(|h| (h.id().get(), *h.hash().as_bytes())),
            from: self.from,
            broken: self.broken.clone(),
        };
        serde_json::to_vec(&saved).unwrap_or_default()
    }

    /// Take up what [`Kept::save`] kept. False (and nothing changed) for anything else.
    pub fn resume(&mut self, saved: &[u8]) -> bool {
        let Ok(saved) = serde_json::from_slice::<SavedKept>(saved) else {
            return false;
        };
        if saved.by_code.len() != self.by_code.len() {
            return false;
        }
        let head = match saved.head {
            Some((id, hash)) => match SeqId::new(id) {
                Ok(id) => Some(ChainHead::new(id, kyubi_core::Hash32::from_bytes(hash))),
                Err(_) => return false,
            },
            None => None,
        };
        self.records = saved.records;
        self.by_code = saved.by_code;
        self.head = head;
        self.from = saved.from;
        self.broken = saved.broken;
        true
    }

    /// The account now.
    pub fn account(&self) -> Account {
        let mut kinds: Vec<_> = (0..=u8::MAX)
            .filter_map(|code| {
                let records = self.by_code[usize::from(code)];
                if records == 0 {
                    return None;
                }
                // Named from the kinds table: the core's kinds and the owned ones alike.
                let kind = kyubi_core::Kind::Code(code).name()?.to_owned();
                Some(KindCount { kind, records })
            })
            .collect();
        kinds.sort_by(|a, b| b.records.cmp(&a.records).then_with(|| a.kind.cmp(&b.kind)));
        Account {
            records: self.records,
            kinds,
            head: self
                .head
                .map(|head| (head.id().get(), head.hash().to_string())),
            check: match (&self.broken, self.from) {
                (Some((at, reason)), _) => Check::Broken {
                    at: *at,
                    reason: reason.clone(),
                },
                (None, Some(from)) => Check::Holds { from },
                (None, None) => Check::Empty,
            },
        }
    }
}

impl Feed for Kept {
    fn feed(&mut self, envelope: &Envelope) {
        self.records += 1;
        self.by_code[usize::from(envelope.record().kind().code())] += 1;
        let id = envelope.id().get();
        if self.broken.is_none() {
            let checked = match self.head {
                Some(head) => verify_from(head, [envelope]).map(Some),
                None if id == 1 => verify(&self.log, [envelope]),
                // Older records are no longer kept: start from this record's own link.
                None => match SeqId::new(id - 1) {
                    Ok(before) => {
                        verify_from(ChainHead::new(before, *envelope.prev_hash()), [envelope])
                            .map(Some)
                    }
                    Err(e) => {
                        self.broken = Some((id, e.to_string()));
                        return;
                    }
                },
            };
            match checked {
                Ok(_) => {
                    self.from.get_or_insert(id);
                }
                Err(e) => self.broken = Some((id, e.fault.to_string())),
            }
        }
        self.head = Some(ChainHead::of(envelope));
    }
}

#[cfg(test)]
mod tests;
