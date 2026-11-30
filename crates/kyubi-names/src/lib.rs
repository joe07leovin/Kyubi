//! Shared extraction mechanics and existing Browse transport. No vendor formats,
//! context inference, file writes, second protocol or reader-owned approvals.
#[cfg(feature = "test-support")]
pub mod conformance;
pub mod profile;
pub mod xml;
use kyubi_adapter_contract::{
    adapter::*,
    adapter_capabilities::{BrowseIssue, DiscoveredChannel, DiscoveryHints, SourceNames},
    adapter_source::*,
    connection_setup::SetupAdapter,
};
use kyubi_source_process::server::{Backend, ReplyBudget, RequestContext};
use std::num::NonZeroUsize;
/// Immutable wire namespace for document-supplied addresses, never a live driver.
pub const NAMESPACE: &str = "source-names";
/// Explicit package-owned extraction bounds.
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// UTF-8 document bytes, also bounded by the host request frame.
    pub document_bytes: NonZeroUsize,
    /// Maximum extracted entries, including explicitly omitted declarations.
    pub rows: NonZeroUsize,
    /// XML element nesting budget.
    pub xml_depth: NonZeroUsize,
    /// XML node allocation budget.
    pub xml_nodes: NonZeroUsize,
    /// Native server workers.
    pub runtime_threads: NonZeroUsize,
}
/// All extracted points and explicit omissions; original content stays in evidence.
#[derive(Default)]
pub struct Extracted {
    /// Source-authored labels only.
    pub points: Vec<DiscoveredChannel>,
    /// Declarations without a usable address, never silently dropped.
    pub issues: Vec<BrowseIssue>,
}
/// An adapter parser never receives filesystem, network or approval capabilities.
pub type Extract = fn(&str, Limits) -> Result<Extracted, SourceFailure>;
/// Build an explicitly literal name; empty names remain empty.
pub fn point(
    address: String,
    name: String,
    names: SourceNames,
) -> Result<DiscoveredChannel, SourceFailure> {
    kyubi_core::ChannelAddress::new(&address).map_err(|_| SourceFailure::MalformedDocument)?;
    Ok(DiscoveredChannel {
        channel: WireChannel {
            protocol: WireProtocol {
                namespace: NAMESPACE.into(),
            },
            address,
            encoding: "json".into(),
            settings: Default::default(),
        },
        display_name: name.clone(),
        path: names
            .origin
            .iter()
            .cloned()
            .chain(std::iter::once(name.clone()))
            .collect(),
        name,
        properties: Default::default(),
        hints: DiscoveryHints {
            names: Some(names),
            ..Default::default()
        },
    })
}
/// Optional data-owned column positions for a tab-separated export. There is no
/// guessed header, column order, delimiter or interpretation of field contents.
#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Columns {
    /// Required exact address column.
    pub address: usize,
    /// Optional exact source name column.
    pub name: Option<usize>,
    /// Optional exact comment column.
    pub comment: Option<usize>,
    /// Optional exact data-type column.
    pub data_type: Option<usize>,
    /// Optional exact engineering-unit column.
    pub unit: Option<usize>,
    /// Optional uninterpreted scaling column.
    pub scaling: Option<usize>,
    /// Optional explicit sort column.
    pub sort: Option<usize>,
    /// Optional program/screen column.
    pub origin: Option<usize>,
}
/// One shared delimited parser, used by the template and a documented reader.
pub fn tabbed(text: &str, columns: Columns, limits: Limits) -> Result<Extracted, SourceFailure> {
    if text.len() > limits.document_bytes.get() {
        return Err(SourceFailure::Budget);
    }
    let mut result = Extracted::default();
    for line in text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .lines()
        .filter(|line| !line.is_empty())
    {
        if result.points.len() + result.issues.len() >= limits.rows.get() {
            return Err(SourceFailure::Budget);
        }
        let values: Vec<_> = line.split('\t').collect();
        let get = |position: Option<usize>| -> Result<Option<String>, SourceFailure> {
            position
                .map(|p| {
                    values
                        .get(p)
                        .map(|s| s.to_string())
                        .ok_or(SourceFailure::MalformedDocument)
                })
                .transpose()
        };
        let address = get(Some(columns.address))?.ok_or(SourceFailure::MalformedDocument)?;
        let name = get(columns.name)?.unwrap_or_default();
        let optional = |column| get(column).map(|value| value.filter(|s| !s.is_empty()));
        let names = SourceNames {
            comment: optional(columns.comment)?,
            data_type: optional(columns.data_type)?,
            unit: optional(columns.unit)?,
            scaling: optional(columns.scaling)?,
            sort: optional(columns.sort)?,
            origin: optional(columns.origin)?,
        };
        if address.is_empty() {
            result.issues.push(BrowseIssue {
                resource: name,
                address: None,
                reason: "Source declaration has no assigned address; retained in original document"
                    .into(),
            });
        } else {
            result.points.push(point(address, name, names)?);
        }
    }
    Ok(result)
}
/// Standard inventory using the existing source-v3 Browse protocol, with no
/// current-value or subscription capability. A document reader cannot collect.
pub fn manifest(
    setup: SetupAdapter,
    path: String,
    sha256: String,
    bytes: u64,
    version: &str,
) -> Result<AdapterManifest, String> {
    let mut manifest = AdapterManifest::native(
        setup,
        PackageFile {
            path,
            sha256,
            bytes,
        },
        version,
        "source-v3",
        ResourceKind::Names,
    )
    .map_err(|error| error.to_string())?;
    manifest.protocols = vec![NAMESPACE.into()];
    manifest.capabilities = vec![ReadCapability::Browse];
    if let EntryPoint::Native { arguments, .. } = &mut manifest.entry {
        *arguments = [
            "--request-bytes",
            "{request_bytes}",
            "--reply-bytes",
            "{response_bytes}",
            "--json-depth",
            "{json_depth}",
        ]
        .map(Into::into)
        .into();
    }
    Ok(manifest)
}
struct Reader {
    setup: SetupAdapter,
    version: String,
    limits: Limits,
    extract: Extract,
    opened: Option<Extracted>,
}
#[async_trait::async_trait]
impl Backend for Reader {
    async fn handle(
        &mut self,
        operation: SourceOperation,
        context: RequestContext,
    ) -> SourceResult {
        let result = (|| -> Result<SourceResult, SourceFailure> {
            match operation {
                SourceOperation::Describe {} => Ok(SourceResult::Described {
                    id: self.setup.id.clone(),
                    version: self.version.clone(),
                    capabilities: vec![ReadCapability::Browse],
                    protocols: vec![WireProtocol {
                        namespace: NAMESPACE.into(),
                    }],
                    credentials: vec![],
                }),
                SourceOperation::Open {
                    settings,
                    purpose,
                    channels,
                    ..
                } => {
                    if purpose != SourcePurpose::Browse || !channels.is_empty() {
                        return Err(SourceFailure::Unsupported);
                    }
                    let document: String = serde_json::from_str(
                        settings
                            .values
                            .get("document")
                            .ok_or(SourceFailure::Configuration)?,
                    )
                    .map_err(|_| SourceFailure::MalformedDocument)?;
                    if document.len() > self.limits.document_bytes.get() {
                        return Err(SourceFailure::Budget);
                    }
                    self.setup
                        .validate_draft_details(&settings)
                        .map_err(|_| SourceFailure::Configuration)?;
                    self.opened = Some((self.extract)(&document, self.limits)?);
                    Ok(SourceResult::Opened {
                        link: kyubi_adapter_contract::operations::LinkState::Up,
                    })
                }
                SourceOperation::Browse { cursor, limit } => {
                    let data = self.opened.as_ref().ok_or(SourceFailure::Configuration)?;
                    let start = cursor
                        .as_deref()
                        .unwrap_or("0")
                        .parse::<usize>()
                        .map_err(|_| SourceFailure::Configuration)?;
                    if start > data.points.len() || limit == 0 {
                        return Err(SourceFailure::Configuration);
                    }
                    let empty = SourceResult::Browsed {
                        channels: vec![],
                        names: vec![],
                        issues: data.issues.clone(),
                        next: Some(usize::MAX.to_string()),
                        complete: false,
                    };
                    let mut budget = ReplyBudget::new(context, empty)?;
                    let mut names = Vec::new();
                    for point in data.points.iter().skip(start).take(limit) {
                        if !budget.admit_pair(&point.channel, point) {
                            break;
                        }
                        names.push(point.clone());
                    }
                    if names.is_empty() && start < data.points.len() {
                        return Err(SourceFailure::Budget);
                    }
                    let end = start + names.len();
                    let next = (end < data.points.len()).then(|| end.to_string());
                    Ok(SourceResult::Browsed {
                        channels: names.iter().map(|p| p.channel.clone()).collect(),
                        names,
                        issues: data.issues.clone(),
                        complete: next.is_none(),
                        next,
                    })
                }
                SourceOperation::Close {} => {
                    self.opened = None;
                    Ok(SourceResult::Closed {})
                }
                _ => Err(SourceFailure::Unsupported),
            }
        })();
        result.unwrap_or_else(|reason| SourceResult::Failed { reason })
    }
    async fn shutdown(&mut self) -> Result<(), SourceFailure> {
        self.opened = None;
        Ok(())
    }
}
/// Shared entry point. All four packages only supply declarations and extraction.
pub fn main(
    setup: SetupAdapter,
    version: &str,
    limits: Limits,
    extract: Extract,
) -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = (|| -> Result<(), String> {
        if args.first().is_some_and(|s| s == "--package-manifest") && args.len() == 4 {
            let manifest = manifest(
                setup,
                args[1].clone(),
                args[2].clone(),
                args[3].parse().map_err(|_| "Invalid artifact length")?,
                version,
            )?;
            print!("{}", toml::to_string(&manifest).map_err(|e| e.to_string())?);
            return Ok(());
        }
        let frame = kyubi_source_process::server::arguments(&args)?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(limits.runtime_threads.get())
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        runtime
            .block_on(kyubi_source_process::server::serve(
                tokio::io::stdin(),
                tokio::io::stdout(),
                &mut Reader {
                    setup,
                    version: version.into(),
                    limits,
                    extract,
                    opened: None,
                },
                frame,
            ))
            .map_err(|e| e.to_string())
    })();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(cause) => {
            let _ = std::io::Write::write_fmt(
                &mut std::io::stderr(),
                format_args!(
                    "{cause}
"
                ),
            );
            std::process::ExitCode::FAILURE
        }
    }
}

/// Shared runtime document loader.
pub use kyubi_process::data;
