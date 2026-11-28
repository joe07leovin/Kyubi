//! The document engine's read side (owner 2026-11-21: "docs and diagrams means manuals, DEXPI,
//! P&IDs, notes"). Each reader takes a document's bytes and returns findings: what the document
//! says about the plant, with where it says it (page, element, line). A finding is evidence, a
//! proposal a person confirms; nothing here changes the model. Documents, findings and decisions
//! are sealed under this crate's own record kinds.
//!
//! Readers, strongest first: DEXPI XML ([`dexpi`]), datasheets and manuals as PDF text
//! ([`pdf`], [`datasheet`]), logbooks ([`logbook`]), P&ID text layers ([`pid`]), PLC program
//! exports ([`plc`]).

pub mod annotation;
pub mod answer;
pub mod datasheet;
pub mod declared;
pub mod dexpi;
pub mod drawing;
pub mod filing;
pub mod index;
pub mod logbook;
pub mod pdf;
pub mod pid;
pub mod plc;
pub mod program_file;
pub mod registers;
pub mod scada;
pub mod settings;
pub mod side;
pub mod store;
pub mod workbook;

use kyubi_core::{DecodeError, Decoder, Encoder};
use sha2::{Digest as _, Sha256};

pub use settings::Settings;
pub use side::{Budget, Documents, Look, RegisterProposal};

/// What kind of document it is, so the right reader takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// DEXPI (Proteus) XML: equipment, instruments and connections.
    Dexpi,
    /// A graph drawing or companion SVG.
    Drawing,
    /// A datasheet or manual as PDF.
    Datasheet,
    /// Notes or a logbook as text.
    Logbook,
    /// A P&ID as PDF.
    Pid,
    /// A Modbus register map as a table (CSV or text).
    Registers,
    /// A SCADA/HMI project export (JSON or a tag table).
    Scada,
    /// A PLC program export (IEC 61131-3 text or a vendor's XML), or an HMI export.
    Plc,
}

impl Kind {
    /// The word a kind is stored and shown as.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dexpi => "dexpi",
            Self::Drawing => "drawing",
            Self::Datasheet => "datasheet",
            Self::Logbook => "logbook",
            Self::Pid => "pid",
            Self::Registers => "registers",
            Self::Scada => "scada",
            Self::Plc => "plc",
        }
    }

    /// The kind a word names.
    pub fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "dexpi" => Self::Dexpi,
            "drawing" => Self::Drawing,
            "datasheet" => Self::Datasheet,
            "logbook" => Self::Logbook,
            "pid" => Self::Pid,
            "registers" => Self::Registers,
            "scada" => Self::Scada,
            "plc" => Self::Plc,
            _ => return None,
        })
    }
}

/// How sure a reader is of a finding.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Sure {
    /// Guessed from loose text.
    Low,
    /// Read from text with a clear pattern, or checked by Ask against its page.
    Medium,
    /// Stated by a structured document (DEXPI).
    High,
}

impl Sure {
    fn code(self) -> u8 {
        match self {
            Self::Low => 0,
            Self::Medium => 1,
            Self::High => 2,
        }
    }
    fn from_code(code: u8) -> Self {
        match code {
            2 => Self::High,
            1 => Self::Medium,
            _ => Self::Low,
        }
    }
    /// The word shown for it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// Drawing coordinates in thousandths of the source unit.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct DrawingFrame {
    /// Unit as supplied by the drawing.
    pub unit: Option<String>,
    /// Direction of increasing vertical coordinates in the source.
    pub y_grows: String,
    /// Minimum x, minimum y, maximum x, maximum y.
    pub bounds: [i64; 4],
}

/// An item's location in its drawing's coordinate frame.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct DrawingPosition {
    /// Source x and y in thousandths of its unit.
    pub point: [i64; 2],
    /// Optional bounds in the same order as the frame.
    pub extent: Option<[i64; 4]>,
}

/// One thing a document says about the plant.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct Finding {
    /// Source element identifier within the document version.
    #[serde(default)]
    pub item: Option<String>,
    /// Source element identifier at the other end of a connection.
    #[serde(default)]
    pub other_item: Option<String>,
    /// Status supplied by the document, independent of reader confidence.
    #[serde(default)]
    pub status: Option<String>,
    /// Source drawing frame.
    #[serde(default)]
    pub frame: Option<Box<DrawingFrame>>,
    /// Source item location.
    #[serde(default)]
    pub position: Option<Box<DrawingPosition>>,
    /// The name the source gives the item beside its tag ("Water clarifier"), when it gives
    /// one that is not the tag itself. Only on the statement that says what the item is.
    #[serde(default)]
    pub name: Option<String>,
    /// For a statement that ties two items: the tie in the source's own words, exactly as
    /// written (an element name, an association type). Which kind of link that is comes from
    /// the dictionary's sources, never from this crate. None for every other statement.
    #[serde(default)]
    pub relation: Option<String>,
    /// What it is: `machine`, `instrument`, `connection`, `type`, `range`, `alarm`, `unit`,
    /// `event`, `tag`, `annotation`.
    pub kind: String,
    /// What it is about (a tag such as P-101).
    pub subject: String,
    /// What it says (a class, a range with its unit, the other end of a connection, an event).
    pub value: String,
    /// Page (1-based) for paged documents, line for text, 0 for XML.
    pub page: u32,
    /// Where on the page or in the document (an element id, a line, a position).
    pub place: String,
    /// How sure.
    pub sure: Sure,
    /// Which reader found it: `dexpi`, `rules`, `ask`, `logbook`, `pid`, `annotation`.
    pub how: String,
}

/// A document's identity: the SHA-256 of its bytes, hex. The same bytes are one version.
pub fn version(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    kyubi_fs::hex::encode(&digest)
}

/// Why a document is refused: always with a reason, never a crash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

fn refused(why: impl Into<String>) -> Refused {
    Refused(why.into())
}

/// The document engine's sealed records: named kinds, owned here.
#[derive(Debug, Clone, PartialEq)]
pub enum DocumentRecord {
    /// A document kept: its name, kind, version, size and pages.
    DocumentKept {
        /// The name people know it by (its file name).
        name: String,
        /// Its kind.
        kind: Kind,
        /// SHA-256 of its bytes.
        version: String,
        /// Its size.
        bytes: u64,
        /// Pages (1 for unpaged documents).
        pages: u32,
        /// When it was kept.
        at_ms: i64,
        /// How many evidence records follow it: the version is shown once all of them are
        /// sealed, so a version sealed in several batches is never seen half sealed. `None` in
        /// a log written before (kind version 1): shown at once, its evidence as it comes.
        evidence: Option<u32>,
    },
    /// One finding of a kept document version.
    DocumentEvidence {
        /// The document version it was found in.
        version: String,
        /// The finding.
        finding: Finding,
    },
    /// A person's decision on a document version's findings.
    DocumentDecision {
        /// The document version.
        version: String,
        /// Confirmed (true) as evidence, or declined.
        confirmed: bool,
        /// Who decided.
        by: String,
        /// When.
        at_ms: i64,
        /// How many findings the decision covers.
        findings: u32,
    },
    /// A document version linked to a place of the model or a kind (`machine:P-101`,
    /// `area:Pumping`, `site:A1`, `kind:datasheet`); folders are views over these links.
    DocumentLinked {
        /// The document version.
        version: String,
        /// What it is linked to.
        to: String,
        /// Who linked it.
        by: String,
        /// When.
        at_ms: i64,
    },
    /// A person's decision on one register a document proposed (its finding's line).
    RegisterDecision {
        /// The document version.
        version: String,
        /// The finding's line (its `page`).
        line: u32,
        /// `confirm`, `decline` or `change`.
        action: String,
        /// The point's name as decided.
        name: String,
        /// The point as decided, in the finding's form (`holding/2/uint16 scale 0.1 unit A`).
        point: String,
        /// Who decided.
        by: String,
        /// When.
        at_ms: i64,
    },
    /// The confirmed registers kept as a device-profile pack (the map, never values).
    RegisterPackKept {
        /// The pack's name.
        name: String,
        /// The pack, strict TOML.
        pack: String,
        /// Who kept it.
        by: String,
        /// When.
        at_ms: i64,
    },
    /// An item of a confirmed document version that no machine of the plant was matched to:
    /// it is in the model because the document says so ([`declared`]). Never edited; a later
    /// one with the same id supersedes it, a `DeclarationClosed` ends it.
    ItemDeclared(declared::Declaration),
    /// A declaration ended: its source was withdrawn, or its item was given to a machine.
    DeclarationClosed {
        /// The declaration.
        id: String,
        /// The document version it was open under.
        version: String,
        /// Who made the change that closed it.
        by: String,
        /// When.
        at_ms: i64,
    },
}

fn source_field(dec: &mut Decoder<'_>, version: u32) -> Result<Option<String>, DecodeError> {
    if version < 3 {
        return Ok(None);
    }
    match dec.u8()? {
        0 => Ok(None),
        1 => Ok(Some(dec.text()?.to_owned())),
        code => Err(DecodeError::UnknownCode {
            field: "source field presence",
            code,
        }),
    }
}

fn present(dec: &mut Decoder<'_>) -> Result<bool, DecodeError> {
    match dec.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        code => Err(DecodeError::UnknownCode {
            field: "geometry presence",
            code,
        }),
    }
}

fn bounds(dec: &mut Decoder<'_>) -> Result<[i64; 4], DecodeError> {
    Ok([dec.i64()?, dec.i64()?, dec.i64()?, dec.i64()?])
}

impl kyubi_core::RecordKind for DocumentRecord {
    /// Version 2 adds the evidence count. Version 3 adds optional source IDs and evidence status. Version 4 adds drawing geometry. Version 5 adds the source's word for a tie. Version 6 adds an item's own name. Version 7 adds declared items.
    const VERSION: u32 = 7;
    const NAMES: &'static [&'static str] = &[
        "DocumentKept",
        "DocumentEvidence",
        "DocumentDecision",
        "DocumentLinked",
        "RegisterDecision",
        "RegisterPackKept",
        "ItemDeclared",
        "DeclarationClosed",
    ];
    fn name(&self) -> &'static str {
        match self {
            Self::DocumentKept { .. } => "DocumentKept",
            Self::DocumentEvidence { .. } => "DocumentEvidence",
            Self::DocumentDecision { .. } => "DocumentDecision",
            Self::DocumentLinked { .. } => "DocumentLinked",
            Self::RegisterDecision { .. } => "RegisterDecision",
            Self::RegisterPackKept { .. } => "RegisterPackKept",
            Self::ItemDeclared(_) => "ItemDeclared",
            Self::DeclarationClosed { .. } => "DeclarationClosed",
        }
    }
    fn encode_body(&self, enc: &mut Encoder) {
        match self {
            Self::DocumentKept {
                name,
                kind,
                version,
                bytes,
                pages,
                at_ms,
                evidence,
            } => {
                enc.text(name)
                    .text(kind.as_str())
                    .text(version)
                    .u64(*bytes)
                    .u32(*pages)
                    .i64(*at_ms)
                    .u32(evidence.unwrap_or(0));
            }
            Self::DocumentEvidence { version, finding } => {
                enc.text(version)
                    .text(&finding.kind)
                    .text(&finding.subject)
                    .text(&finding.value)
                    .u32(finding.page)
                    .text(&finding.place)
                    .u8(finding.sure.code())
                    .text(&finding.how);
                for field in [&finding.item, &finding.other_item, &finding.status] {
                    enc.u8(u8::from(field.is_some()));
                    if let Some(text) = field {
                        enc.text(text);
                    }
                }
                enc.u8(u8::from(finding.frame.is_some()));
                if let Some(frame) = &finding.frame {
                    enc.u8(u8::from(frame.unit.is_some()));
                    if let Some(unit) = &frame.unit {
                        enc.text(unit);
                    }
                    enc.text(&frame.y_grows);
                    for v in frame.bounds {
                        enc.i64(v);
                    }
                }
                enc.u8(u8::from(finding.position.is_some()));
                if let Some(pos) = &finding.position {
                    for v in pos.point {
                        enc.i64(v);
                    }
                    enc.u8(u8::from(pos.extent.is_some()));
                    if let Some(bounds) = pos.extent {
                        for v in bounds {
                            enc.i64(v);
                        }
                    }
                }
                enc.u8(u8::from(finding.relation.is_some()));
                if let Some(relation) = &finding.relation {
                    enc.text(relation);
                }
                enc.u8(u8::from(finding.name.is_some()));
                if let Some(name) = &finding.name {
                    enc.text(name);
                }
            }
            Self::DocumentDecision {
                version,
                confirmed,
                by,
                at_ms,
                findings,
            } => {
                enc.text(version)
                    .u8(u8::from(*confirmed))
                    .text(by)
                    .i64(*at_ms)
                    .u32(*findings);
            }
            Self::DocumentLinked {
                version,
                to,
                by,
                at_ms,
            } => {
                enc.text(version).text(to).text(by).i64(*at_ms);
            }
            Self::RegisterDecision {
                version,
                line,
                action,
                name,
                point,
                by,
                at_ms,
            } => {
                enc.text(version)
                    .u32(*line)
                    .text(action)
                    .text(name)
                    .text(point)
                    .text(by)
                    .i64(*at_ms);
            }
            Self::RegisterPackKept {
                name,
                pack,
                by,
                at_ms,
            } => {
                enc.text(name).text(pack).text(by).i64(*at_ms);
            }
            Self::ItemDeclared(declaration) => declaration.encode(enc),
            Self::DeclarationClosed {
                id,
                version,
                by,
                at_ms,
            } => {
                enc.text(id).text(version).text(by).i64(*at_ms);
            }
        }
    }
    fn decode_body(
        name: &str,
        kind_version: u32,
        dec: &mut Decoder<'_>,
    ) -> Result<Self, DecodeError> {
        Ok(match name {
            "DocumentKept" => {
                let name = dec.text()?.to_owned();
                let kind = Kind::parse(dec.text()?).ok_or(DecodeError::UnknownCode {
                    field: "document kind",
                    code: 0,
                })?;
                Self::DocumentKept {
                    name,
                    kind,
                    version: dec.text()?.to_owned(),
                    bytes: dec.u64()?,
                    pages: dec.u32()?,
                    at_ms: dec.i64()?,
                    evidence: if kind_version >= 2 {
                        Some(dec.u32()?)
                    } else {
                        None
                    },
                }
            }
            "DocumentEvidence" => Self::DocumentEvidence {
                version: dec.text()?.to_owned(),
                finding: Finding {
                    kind: dec.text()?.to_owned(),
                    subject: dec.text()?.to_owned(),
                    value: dec.text()?.to_owned(),
                    page: dec.u32()?,
                    place: dec.text()?.to_owned(),
                    sure: Sure::from_code(dec.u8()?),
                    how: dec.text()?.to_owned(),
                    item: source_field(dec, kind_version)?,
                    other_item: source_field(dec, kind_version)?,
                    status: source_field(dec, kind_version)?,
                    frame: if kind_version >= 4 && present(dec)? {
                        Some(Box::new(DrawingFrame {
                            unit: source_field(dec, kind_version)?,
                            y_grows: dec.text()?.to_owned(),
                            bounds: bounds(dec)?,
                        }))
                    } else {
                        None
                    },
                    position: if kind_version >= 4 && present(dec)? {
                        Some(Box::new(DrawingPosition {
                            point: [dec.i64()?, dec.i64()?],
                            extent: if present(dec)? {
                                Some(bounds(dec)?)
                            } else {
                                None
                            },
                        }))
                    } else {
                        None
                    },
                    relation: if kind_version >= 5 && present(dec)? {
                        Some(dec.text()?.to_owned())
                    } else {
                        None
                    },
                    name: if kind_version >= 6 && present(dec)? {
                        Some(dec.text()?.to_owned())
                    } else {
                        None
                    },
                },
            },
            "RegisterDecision" => Self::RegisterDecision {
                version: dec.text()?.to_owned(),
                line: dec.u32()?,
                action: dec.text()?.to_owned(),
                name: dec.text()?.to_owned(),
                point: dec.text()?.to_owned(),
                by: dec.text()?.to_owned(),
                at_ms: dec.i64()?,
            },
            "RegisterPackKept" => Self::RegisterPackKept {
                name: dec.text()?.to_owned(),
                pack: dec.text()?.to_owned(),
                by: dec.text()?.to_owned(),
                at_ms: dec.i64()?,
            },
            "DocumentLinked" => Self::DocumentLinked {
                version: dec.text()?.to_owned(),
                to: dec.text()?.to_owned(),
                by: dec.text()?.to_owned(),
                at_ms: dec.i64()?,
            },
            "ItemDeclared" => Self::ItemDeclared(declared::Declaration::decode(dec)?),
            "DeclarationClosed" => Self::DeclarationClosed {
                id: dec.text()?.to_owned(),
                version: dec.text()?.to_owned(),
                by: dec.text()?.to_owned(),
                at_ms: dec.i64()?,
            },
            _ => Self::DocumentDecision {
                version: dec.text()?.to_owned(),
                confirmed: dec.u8()? != 0,
                by: dec.text()?.to_owned(),
                at_ms: dec.i64()?,
                findings: dec.u32()?,
            },
        })
    }
    fn check(&self) -> Result<(), String> {
        let version = match self {
            Self::RegisterPackKept { name, pack, by, .. } => {
                if name.trim().is_empty() || by.is_empty() {
                    return Err("a kept pack has a name and who kept it".into());
                }
                kyubi_register_map::Pack::parse(pack).map_err(|e| e.0)?;
                return Ok(());
            }
            Self::RegisterDecision {
                version,
                action,
                name,
                point,
                by,
                ..
            } => {
                let address = point.split(' ').next().unwrap_or("");
                if by.is_empty()
                    || name.trim().is_empty()
                    || !matches!(action.as_str(), "confirm" | "decline" | "change")
                    || !kyubi_register_map::valid_address(address)
                {
                    return Err(
                        "a register decision names who, what, and a register address".into(),
                    );
                }
                version
            }
            Self::DocumentKept { version, name, .. } => {
                if name.is_empty() {
                    return Err("a kept document has a name".into());
                }
                version
            }
            Self::DocumentEvidence { version, finding } => {
                if finding.kind.is_empty() || finding.subject.is_empty() {
                    return Err("a finding names what it is and what it is about".into());
                }
                version
            }
            Self::DocumentDecision { version, by, .. } => {
                if by.is_empty() {
                    return Err("a decision names who made it".into());
                }
                version
            }
            Self::DocumentLinked {
                version, to, by, ..
            } => {
                // A folder: a model level (`site`, `area`, `machine`, the schema's own) or a
                // document `kind`, then what it names.
                let well_formed = to.len() <= 256
                    && !to.chars().any(char::is_control)
                    && to.split_once(':').is_some_and(|(k, n)| {
                        !k.is_empty()
                            && k.bytes().all(|b| {
                                b.is_ascii_lowercase()
                                    || b.is_ascii_digit()
                                    || b == b'-'
                                    || b == b'_'
                            })
                            && !n.trim().is_empty()
                    });
                if by.is_empty() || !well_formed {
                    return Err("a link names who made it and a level:… or kind:… folder".into());
                }
                version
            }
            Self::ItemDeclared(declaration) => {
                declaration.check()?;
                &declaration.version
            }
            Self::DeclarationClosed {
                id, version, by, ..
            } => {
                if !declared::is_id(id) || by.is_empty() {
                    return Err("a closed declaration names the declaration and who".into());
                }
                version
            }
        };
        if version.len() != 64 || !version.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("a document version is a SHA-256".into());
        }
        Ok(())
    }
}

/// The owners of this crate's kinds, for a reader built by the composition root.
pub fn owners() -> Vec<Box<dyn kyubi_core::KindOwner>> {
    vec![kyubi_core::kinds::owner::<DocumentRecord>()]
}

/// Read one document of a known kind into findings, within the settings' bounds. Datasheets
/// here use the rules only; Ask extraction is [`datasheet::ask`].
///
/// # Errors
/// The document is too large or not of its kind.
pub fn read(kind: Kind, bytes: &[u8], settings: &Settings) -> Result<Read, Refused> {
    if bytes.len() > settings.document_bytes {
        return Err(refused("the document is larger than document_bytes"));
    }
    let (pages, findings) = match kind {
        Kind::Dexpi => (1, dexpi::read(bytes, settings)?),
        Kind::Drawing => drawing::read(bytes, settings)?,
        Kind::Datasheet => {
            let pages = pdf::pages(bytes, settings)?;
            let mut findings = datasheet::rules(&pages);
            // A manual's register tables, page by page.
            for (i, page) in pages.iter().enumerate() {
                let n = u32::try_from(i + 1).unwrap_or(u32::MAX);
                findings.extend(registers::read(
                    &page.text,
                    n,
                    "registers",
                    settings.findings,
                )?);
            }
            findings.extend(annotation::read(&pages, settings)?);
            (pages.len(), findings)
        }
        Kind::Logbook => (1, logbook::read(bytes, settings)?),
        Kind::Scada => (1, scada::read(bytes, settings)?),
        Kind::Registers if workbook::is_workbook(bytes) => {
            (1, workbook::registers(bytes, settings)?)
        }
        Kind::Registers => {
            let text = std::str::from_utf8(bytes)
                .map_err(|_| refused("a register table is UTF-8 text"))?;
            if text.lines().count() > settings.lines {
                return Err(refused("the table has more lines than lines allows"));
            }
            (1, registers::read(text, 0, "registers", settings.findings)?)
        }
        Kind::Plc => (1, plc::read("", bytes, settings)?),
        Kind::Pid => {
            let pages = pdf::pages(bytes, settings)?;
            let mut findings = pid::read(&pages, settings)?;
            findings.extend(annotation::read(&pages, settings)?);
            (pages.len(), findings)
        }
    };
    Read::of(pages, findings, settings)
}

/// A document read: its pages and findings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    /// Pages (1 for unpaged documents).
    pub pages: u32,
    /// What it says, in order.
    pub findings: Vec<Finding>,
}

impl Read {
    /// A document's pages and findings, in order, each once, within the settings' bound.
    ///
    /// # Errors
    /// More findings than the settings allow.
    pub fn of(
        pages: usize,
        mut findings: Vec<Finding>,
        settings: &Settings,
    ) -> Result<Self, Refused> {
        findings.sort();
        findings.dedup();
        if findings.len() > settings.findings {
            return Err(refused(
                "the document holds more findings than findings allows",
            ));
        }
        Ok(Self {
            pages: u32::try_from(pages).unwrap_or(u32::MAX),
            findings,
        })
    }
}

#[cfg(test)]
mod foundation_tests;
#[cfg(test)]
mod tests;
