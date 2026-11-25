//! The document engine as a read side for the engine bus: it takes sealed records one at a
//! time (its subscription), holds bounded state rebuilt from the log (its checkpoint is the log
//! position the follower keeps), answers a Look, and declares its budget. What to seal for a new
//! document comes from [`Documents::keep`]; the same bytes twice are one version.
use crate::{DocumentRecord, Finding, Kind, Refused, Settings, read};
use kyubi_core::Envelope;
use kyubi_profiler::read::Feed;
use std::collections::BTreeMap;

/// What the document engine holds at most, declared for the engine bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Documents kept in the read side.
    pub documents: usize,
    /// Findings kept per document.
    pub findings: usize,
    /// Largest document read at once.
    pub document_bytes: usize,
}

/// One kept document version as the Look shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// Its name.
    pub name: String,
    /// Its kind.
    pub kind: Kind,
    /// Its version (SHA-256).
    pub version: String,
    /// Pages.
    pub pages: u32,
    /// Size.
    pub bytes: u64,
    /// When it was kept.
    pub at_ms: i64,
    /// Its findings.
    pub findings: Vec<Finding>,
    /// A person's decision: confirmed or declined, by whom, when.
    pub decision: Option<(bool, String, i64)>,
    /// Machines and sites it is linked to (`machine:P-101`, `site:A1`), in order.
    pub links: Vec<String>,
}

/// The Look: kept documents, newest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    /// Documents, newest first.
    pub documents: Vec<Kept>,
    /// Documents beyond the budget, not kept here (still sealed).
    pub not_kept: u64,
}

/// Sorted document references; building an operator page does not copy every finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BorrowedLook<'a> {
    /// Documents in the same newest-first order as the owned view.
    pub documents: Vec<&'a Kept>,
    /// Versions outside the read-side budget, still present in the sealed log.
    pub not_kept: u64,
}

/// The document engine's read side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Documents {
    budget: Budget,
    kept: BTreeMap<String, Kept>,
    not_kept: u64,
    /// Register decisions by (version, line): the latest.
    registers: BTreeMap<(String, u32), Decided>,
    /// Packs kept from confirmed registers, by name: the latest.
    packs: BTreeMap<String, String>,
}

/// A register decision: action, name, point, by, at.
type Decided = (String, String, String, String, i64);

/// One register a document proposed, with what a person decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterProposal {
    /// `<version>.<line>`.
    pub id: String,
    /// The point's name.
    pub name: String,
    /// The point (`holding/2/uint16 scale 0.1 unit A`).
    pub point: String,
    /// The document's name.
    pub document: String,
    /// Where in it.
    pub place: String,
    /// `proposed`, `confirmed`, `changed` or `declined`.
    pub state: String,
}

impl Documents {
    /// An empty read side within these settings.
    pub fn new(settings: &Settings) -> Self {
        Self {
            budget: Budget {
                documents: settings.documents,
                findings: settings.findings,
                document_bytes: settings.document_bytes,
            },
            kept: BTreeMap::new(),
            not_kept: 0,
            registers: BTreeMap::new(),
            packs: BTreeMap::new(),
        }
    }

    /// Every register the kept documents propose, newest document first, with its decision.
    pub fn register_proposals(&self) -> Vec<RegisterProposal> {
        let mut kept: Vec<&Kept> = self.kept.values().collect();
        kept.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then(a.version.cmp(&b.version)));
        let mut out = Vec::new();
        for k in kept {
            for f in k.findings.iter().filter(|f| f.kind == "register") {
                let decided = self.registers.get(&(k.version.clone(), f.page));
                let (state, name, point) = match decided {
                    Some((action, name, point, ..)) => (
                        match action.as_str() {
                            "confirm" => "confirmed",
                            "change" => "changed",
                            _ => "declined",
                        },
                        name.clone(),
                        point.clone(),
                    ),
                    None => ("proposed", f.subject.clone(), f.value.clone()),
                };
                out.push(RegisterProposal {
                    id: format!("{}.{}", k.version, f.page),
                    name,
                    point,
                    document: k.name.clone(),
                    place: f.place.clone(),
                    state: state.into(),
                });
            }
        }
        out
    }

    /// The confirmed (and changed) registers as findings, for a pack (registers::proposed_pack).
    pub fn confirmed_registers(&self) -> Vec<crate::Finding> {
        self.register_proposals()
            .into_iter()
            .filter(|p| matches!(p.state.as_str(), "confirmed" | "changed"))
            .map(|p| crate::Finding {
                kind: "register".into(),
                subject: p.name,
                value: p.point,
                page: 0,
                place: format!("{}, {}", p.document, p.place),
                sure: crate::Sure::High,
                how: "registers".into(),
            })
            .collect()
    }

    /// The packs kept from confirmed registers: name and strict TOML.
    pub fn register_packs(&self) -> &BTreeMap<String, String> {
        &self.packs
    }

    /// Its declared budget.
    pub fn budget(&self) -> Budget {
        self.budget
    }

    /// Whether these bytes are already kept (the same version).
    pub fn has(&self, version: &str) -> bool {
        self.kept.contains_key(version)
    }

    /// One kept version.
    pub fn get(&self, version: &str) -> Option<&Kept> {
        self.kept.get(version)
    }

    /// The records to seal for a document: nothing when this version is kept already.
    ///
    /// # Errors
    /// The document is refused by its reader.
    pub fn keep(
        &self,
        name: &str,
        kind: Kind,
        bytes: &[u8],
        settings: &Settings,
        at_ms: i64,
    ) -> Result<Vec<DocumentRecord>, Refused> {
        self.keep_with(name, kind, bytes, settings, at_ms, read)
    }

    /// [`Documents::keep`] with the reader given: a workbook or a PLC program is read in a
    /// confined child.
    ///
    /// # Errors
    /// The document is refused by its reader.
    pub fn keep_with(
        &self,
        name: &str,
        kind: Kind,
        bytes: &[u8],
        settings: &Settings,
        at_ms: i64,
        reader: impl FnOnce(Kind, &[u8], &Settings) -> Result<crate::Read, Refused>,
    ) -> Result<Vec<DocumentRecord>, Refused> {
        let version = crate::version(bytes);
        if self.has(&version) {
            return Ok(vec![]);
        }
        Self::prepare_version(name, kind, bytes, settings, at_ms, version, reader)
    }

    /// Parse a proposed version without borrowing mutable history or an owner lock.
    /// The owner rechecks duplicate/capacity state before sealing its records.
    ///
    /// # Errors
    /// The document exceeds the captured reader policy or cannot be parsed.
    pub fn prepare(
        name: &str,
        kind: Kind,
        bytes: &[u8],
        settings: &Settings,
        at_ms: i64,
    ) -> Result<Vec<DocumentRecord>, Refused> {
        Self::prepare_with(name, kind, bytes, settings, at_ms, read)
    }

    /// [`Documents::prepare`] with the reader given (a workbook or a PLC program is read in a
    /// confined child).
    ///
    /// # Errors
    /// The document exceeds the captured reader policy or is refused by its reader.
    pub fn prepare_with(
        name: &str,
        kind: Kind,
        bytes: &[u8],
        settings: &Settings,
        at_ms: i64,
        reader: impl FnOnce(Kind, &[u8], &Settings) -> Result<crate::Read, Refused>,
    ) -> Result<Vec<DocumentRecord>, Refused> {
        Self::prepare_version(
            name,
            kind,
            bytes,
            settings,
            at_ms,
            crate::version(bytes),
            reader,
        )
    }

    fn prepare_version(
        name: &str,
        kind: Kind,
        bytes: &[u8],
        settings: &Settings,
        at_ms: i64,
        version: String,
        reader: impl FnOnce(Kind, &[u8], &Settings) -> Result<crate::Read, Refused>,
    ) -> Result<Vec<DocumentRecord>, Refused> {
        let read = reader(kind, bytes, settings)?;
        let mut records = vec![DocumentRecord::DocumentKept {
            name: name.to_owned(),
            kind,
            version: version.clone(),
            bytes: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            pages: read.pages,
            at_ms,
        }];
        records.extend(
            read.findings
                .into_iter()
                .map(|finding| DocumentRecord::DocumentEvidence {
                    version: version.clone(),
                    finding,
                }),
        );
        Ok(records)
    }

    /// Take one record (the read side's subscription to the log).
    pub fn take(&mut self, record: DocumentRecord) {
        match record {
            DocumentRecord::DocumentKept {
                name,
                kind,
                version,
                bytes,
                pages,
                at_ms,
            } => {
                if self.kept.len() >= self.budget.documents && !self.kept.contains_key(&version) {
                    self.not_kept += 1;
                    return;
                }
                self.kept.entry(version.clone()).or_insert(Kept {
                    name,
                    kind,
                    version,
                    pages,
                    bytes,
                    at_ms,
                    findings: vec![],
                    decision: None,
                    links: vec![],
                });
            }
            DocumentRecord::DocumentEvidence { version, finding } => {
                if let Some(kept) = self.kept.get_mut(&version)
                    && kept.findings.len() < self.budget.findings
                {
                    kept.findings.push(finding);
                }
            }
            DocumentRecord::DocumentDecision {
                version,
                confirmed,
                by,
                at_ms,
                ..
            } => {
                if let Some(kept) = self.kept.get_mut(&version) {
                    kept.decision = Some((confirmed, by, at_ms));
                }
            }
            DocumentRecord::RegisterDecision {
                version,
                line,
                action,
                name,
                point,
                by,
                at_ms,
            } => {
                self.registers
                    .insert((version, line), (action, name, point, by, at_ms));
            }
            DocumentRecord::RegisterPackKept { name, pack, .. } => {
                self.packs.insert(name, pack);
            }
            DocumentRecord::DocumentLinked { version, to, .. } => {
                if let Some(kept) = self.kept.get_mut(&version)
                    && !kept.links.contains(&to)
                {
                    kept.links.push(to);
                    kept.links.sort();
                }
            }
        }
    }

    /// The Look: kept documents, newest first.
    pub fn look(&self) -> Look {
        let view = self.borrowed();
        Look {
            documents: view.documents.into_iter().cloned().collect(),
            not_kept: view.not_kept,
        }
    }

    /// Borrow the sorted view while the caller holds its read guard. Copy only the fields
    /// needed for its bounded response; document text/findings remain in their owner.
    pub fn borrowed(&self) -> BorrowedLook<'_> {
        let mut documents: Vec<&Kept> = self.kept.values().collect();
        documents.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then_with(|| a.name.cmp(&b.name)));
        BorrowedLook {
            documents,
            not_kept: self.not_kept,
        }
    }

    /// A name's versions, oldest first: its history.
    pub fn history(&self, name: &str) -> Vec<&Kept> {
        let mut versions: Vec<&Kept> = self.kept.values().filter(|k| k.name == name).collect();
        versions.sort_by(|a, b| {
            a.at_ms
                .cmp(&b.at_ms)
                .then_with(|| a.version.cmp(&b.version))
        });
        versions
    }

    /// A folder: the latest version of each name linked to `to` (`machine:P-101`, `site:A1`).
    /// Folders are views over links, not paths.
    pub fn folder(&self, to: &str) -> Vec<&Kept> {
        let mut latest: BTreeMap<&str, &Kept> = BTreeMap::new();
        for kept in self
            .kept
            .values()
            .filter(|k| k.links.iter().any(|l| l == to))
        {
            let newer = latest
                .get(kept.name.as_str())
                .is_none_or(|old| (kept.at_ms, &kept.version) > (old.at_ms, &old.version));
            if newer {
                latest.insert(&kept.name, kept);
            }
        }
        latest.into_values().collect()
    }

    /// Every kept version with its kind, in version order: what a rebuild of the index reads.
    pub fn versions(&self) -> Vec<(String, Kind)> {
        self.kept
            .values()
            .map(|k| (k.version.clone(), k.kind))
            .collect()
    }

    /// The confirmed findings of every kept version: the evidence naming and the model use.
    pub fn evidence(&self) -> Vec<(&Kept, &Finding)> {
        self.kept
            .values()
            .filter(|k| k.decision.as_ref().is_some_and(|d| d.0))
            .flat_map(|k| k.findings.iter().map(move |f| (k, f)))
            .collect()
    }
}

impl Feed for Documents {
    fn feed(&mut self, envelope: &Envelope) {
        if let Some(Ok(record)) = envelope.open::<DocumentRecord>() {
            self.take(record);
        }
    }
}
