//! Browse: find the Variables under a root and suggest a channel for each
//! (ADR 0008, "Browse").
//!
//! Walks forward hierarchical references level by level from the root,
//! following continuation points with `BrowseNext` and releasing them if it
//! stops early. Objects and Variables are expanded; Variables are returned.
//! Properties (`HasProperty`, such as `EURange`) describe a node rather than
//! measure anything and are skipped. Each Variable's `DataType` and
//! `ValueRank` are then read to suggest an encoding.
//!
//! Uses only `Browse`, `BrowseNext` and `Read`. Browsing never subscribes.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::num::{NonZeroU32, NonZeroUsize};
use std::time::Duration;

use kyubi_core::{DeviceId, PayloadEncoding};
use opcua::types::{
    AttributeId, BrowseDescription, BrowseDirection, BrowseResult, BrowseResultMask, ByteString,
    DataValue, NodeClass, NodeId, ReadValueId, ReferenceDescription, ReferenceTypeId, StatusCode,
    TimestampsToReturn, Variant,
};

use super::config::Browse;
use super::node::{Namespaces, NodeAddress, UnaddressableNode, UnknownNamespace};
use super::session::{ReadOnlySession, SessionError};

/// How browsing pages its requests. The defaults keep each response well
/// under the client's message limit (5 chunks of 64 KiB): 20 nodes × 100
/// references of about 70 bytes is about 140 KB. Continuation points
/// fetch the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrowseOptions {
    /// References asked for per node and request; more come through
    /// continuation points.
    pub references_per_node: NonZeroU32,
    /// Nodes per `Browse` or `Read` request.
    pub nodes_per_request: NonZeroUsize,
    /// Leave out every node of namespace 0 below the root (the `Server` object and the rest of
    /// the standard address space), with everything under it.
    pub exclude_namespace_zero: bool,
}

impl Default for BrowseOptions {
    fn default() -> Self {
        super::ReadLimits::default().browse_options()
    }
}

/// A Variable's `ValueRank`: `-1` scalar, `0` or more dimensions an array,
/// other negative values "scalar or array".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueRank(pub i32);

impl ValueRank {
    /// The rank of a scalar.
    pub const SCALAR: Self = Self(-1);

    /// Whether every value is a scalar.
    pub fn is_scalar(self) -> bool {
        self == Self::SCALAR
    }
}

/// One Variable found, with the channel suggested for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowsedVariable {
    /// Exact optional source Description attribute.
    pub comment: Option<String>,
    /// The node, in `nsu=` form.
    pub node: NodeAddress,
    /// Browse names from below the root down to the Variable.
    pub path: Vec<String>,
    /// The browse name of the `HasTypeDefinition` of its parent Object, if the parent has one
    /// that is not a plain `FolderType` or `BaseObjectType`.
    pub parent_type: Option<String>,
    /// The name of its `DataType`, or its node id if the name is unknown.
    pub data_type: String,
    /// Its `ValueRank`.
    pub value_rank: ValueRank,
    /// The encoding suggested from the two (ADR 0008, "Mapping").
    pub suggested: PayloadEncoding,
}

/// A limit that ended browsing early.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitReached {
    /// Nodes at `max_depth` that could have children were not expanded.
    Depth {
        /// How many.
        not_expanded: usize,
    },
    /// `max_nodes` nodes were found; the rest was not looked at.
    Nodes,
}

/// A node left out of the result, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    /// The node as the server named it.
    pub node: String,
    /// Why.
    pub reason: SkipReason,
}

/// Why a node was left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    /// It has no `nsu=` address.
    Unaddressable(UnaddressableNode),
    /// The server refused to browse it.
    BrowseFailed(StatusCode),
    /// Its `DataType` or `ValueRank` could not be read.
    AttributesUnreadable(StatusCode),
}

impl fmt::Display for SkipReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unaddressable(why) => write!(f, "{why}"),
            Self::BrowseFailed(status) => write!(f, "browsing it failed: {status}"),
            Self::AttributesUnreadable(status) => {
                write!(f, "its DataType or ValueRank could not be read: {status}")
            }
        }
    }
}

/// What browsing found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowseReport {
    /// Where browsing started.
    pub root: NodeAddress,
    /// The Variables, level by level; within a level in their parents'
    /// order, then the server's.
    pub variables: Vec<BrowsedVariable>,
    /// Objects and Variables found, the root not counted.
    pub nodes_found: usize,
    /// The limits that ended browsing early, if any.
    pub limits_reached: Vec<LimitReached>,
    /// Nodes left out.
    pub skipped: Vec<Skipped>,
}

/// Why browsing failed as a whole.
#[derive(Debug, thiserror::Error)]
pub enum BrowseError {
    /// A service call failed.
    #[error(transparent)]
    Session(#[from] SessionError),
    /// The root's namespace is not on the server.
    #[error("the browse root's namespace is unknown: {0}")]
    RootNamespace(#[from] UnknownNamespace),
    /// The server refused to browse the root.
    #[error("the server refused to browse the root {root}: {status}")]
    Root {
        /// The configured root.
        root: String,
        /// The server's answer.
        status: StatusCode,
    },
}

/// What browsing asks the server to return per reference: its type, the
/// target's node class and browse name. The node id always comes back.
const RESULT_FIELDS: u32 = BrowseResultMask::ReferenceTypeId as u32
    | BrowseResultMask::NodeClass as u32
    | BrowseResultMask::BrowseName as u32
    | BrowseResultMask::TypeDefinition as u32;

/// `HasProperty`: the references browsing does not follow.
const HAS_PROPERTY: u32 = 46;

/// Browses `session` from `browse.root`, within its limits.
pub async fn browse(
    session: &ReadOnlySession,
    browse: &Browse,
    options: BrowseOptions,
) -> Result<BrowseReport, BrowseError> {
    let namespaces = session.namespaces().await?;
    let root = namespaces.node_id(&browse.root)?;
    let mut walk = Walk {
        session,
        namespaces: &namespaces,
        options,
        max_nodes: usize::try_from(browse.max_nodes.get()).unwrap_or(usize::MAX),
        seen: HashSet::from([root.clone()]),
        found: Vec::new(),
        nodes_found: 0,
        skipped: Vec::new(),
        full: false,
    };
    let mut limits_reached = Vec::new();
    let mut level = vec![Parent {
        node: root,
        path: Vec::new(),
        type_definition: None,
    }];
    let max_depth = usize::try_from(browse.max_depth.get()).unwrap_or(usize::MAX);
    for depth in 0.. {
        if level.is_empty() {
            break;
        }
        if depth == max_depth {
            limits_reached.push(LimitReached::Depth {
                not_expanded: level.len(),
            });
            break;
        }
        let next = walk.expand(&level, depth == 0, &browse.root).await?;
        if walk.full {
            limits_reached.push(LimitReached::Nodes);
            break;
        }
        level = next;
    }
    let Walk {
        found,
        nodes_found,
        mut skipped,
        ..
    } = walk;
    let variables = describe(session, &namespaces, found, options, &mut skipped).await?;
    Ok(BrowseReport {
        root: browse.root.clone(),
        variables,
        nodes_found,
        limits_reached,
        skipped,
    })
}

/// A node to expand, with the browse names that led to it.
struct Parent {
    node: NodeId,
    path: Vec<String>,
    /// Its `HasTypeDefinition` target, if the server returned one.
    type_definition: Option<NodeId>,
}

/// A Variable found, before its attributes are read.
struct Found {
    node: NodeId,
    address: NodeAddress,
    path: Vec<String>,
    /// The type definition of the parent Object.
    parent_type: Option<NodeId>,
}

struct Walk<'a> {
    session: &'a ReadOnlySession,
    namespaces: &'a Namespaces,
    options: BrowseOptions,
    max_nodes: usize,
    seen: HashSet<NodeId>,
    found: Vec<Found>,
    nodes_found: usize,
    skipped: Vec<Skipped>,
    /// `max_nodes` reached: stop.
    full: bool,
}

/// A node found under a parent: to expand next, and a Variable to report.
type Child = (Parent, Option<Found>);

impl Walk<'_> {
    /// Browses one level; returns the next. Children are kept in parent
    /// order, then server order, however the responses were paged.
    async fn expand(
        &mut self,
        level: &[Parent],
        is_root: bool,
        root: &NodeAddress,
    ) -> Result<Vec<Parent>, BrowseError> {
        let mut children: Vec<Vec<Child>> = level.iter().map(|_| Vec::new()).collect();
        let indexes: Vec<usize> = (0..level.len()).collect();
        for batch in indexes.chunks(self.options.nodes_per_request.get()) {
            let request: Vec<BrowseDescription> = batch
                .iter()
                .map(|&i| BrowseDescription {
                    node_id: level[i].node.clone(),
                    browse_direction: BrowseDirection::Forward,
                    reference_type_id: ReferenceTypeId::HierarchicalReferences.into(),
                    include_subtypes: true,
                    node_class_mask: NodeClass::Object as u32 | NodeClass::Variable as u32,
                    result_mask: RESULT_FIELDS,
                })
                .collect();
            let results = self
                .session
                .browse(&request, self.options.references_per_node.get())
                .await?;
            if is_root
                && let Some(result) = results.first()
                && result.status_code.is_bad()
            {
                return Err(BrowseError::Root {
                    root: root.to_string(),
                    status: result.status_code,
                });
            }
            let mut pending = self.take(level, batch.iter().copied().zip(results), &mut children);
            while !pending.is_empty() {
                let points: Vec<ByteString> = pending.iter().map(|(_, cp)| cp.clone()).collect();
                if self.full {
                    // Stopping early: let the server free them.
                    self.session.browse_next(true, &points).await?;
                    break;
                }
                let results = self.session.browse_next(false, &points).await?;
                let parents = pending.iter().map(|(i, _)| *i);
                pending = self.take(level, parents.zip(results), &mut children);
            }
            if self.full {
                break;
            }
        }
        let mut next = Vec::new();
        for (parent, found) in children.into_iter().flatten() {
            self.found.extend(found);
            next.push(parent);
        }
        Ok(next)
    }

    /// Takes in one response, results by parent index: records what it
    /// found, and returns the continuation points still open, with their
    /// parent.
    fn take(
        &mut self,
        level: &[Parent],
        results: impl IntoIterator<Item = (usize, BrowseResult)>,
        children: &mut [Vec<Child>],
    ) -> Vec<(usize, ByteString)> {
        let mut pending = Vec::new();
        for (i, result) in results {
            if result.status_code.is_bad() {
                self.skip(&level[i].node, SkipReason::BrowseFailed(result.status_code));
                continue;
            }
            for reference in result.references.into_iter().flatten() {
                if self.full {
                    break;
                }
                children[i].extend(self.reference(&level[i], reference));
            }
            if !result.continuation_point.is_null_or_empty() {
                pending.push((i, result.continuation_point));
            }
        }
        pending
    }

    /// A node a reference leads to, if it is new and within the limit.
    fn reference(&mut self, parent: &Parent, reference: ReferenceDescription) -> Option<Child> {
        if reference.reference_type_id == NodeId::new(0, HAS_PROPERTY) {
            return None;
        }
        if self.options.exclude_namespace_zero && reference.node_id.node_id.namespace == 0 {
            return None;
        }
        let expandable = matches!(
            reference.node_class,
            NodeClass::Object | NodeClass::Variable
        );
        if !expandable {
            return None;
        }
        let node = match self.namespaces.expanded_node_id(&reference.node_id) {
            Ok(node) => node,
            Err(why) => {
                self.skip(&reference.node_id.node_id, SkipReason::Unaddressable(why));
                return None;
            }
        };
        if self.seen.contains(&node) {
            return None;
        }
        if self.nodes_found == self.max_nodes {
            self.full = true;
            return None;
        }
        self.seen.insert(node.clone());
        self.nodes_found += 1;
        let mut path = parent.path.clone();
        path.push(reference.browse_name.name.to_string());
        let found = if reference.node_class == NodeClass::Variable {
            match self.namespaces.address(&node) {
                Ok(address) => Some(Found {
                    node: node.clone(),
                    address,
                    path: path.clone(),
                    parent_type: parent.type_definition.clone(),
                }),
                Err(why) => {
                    self.skip(&node, SkipReason::Unaddressable(why));
                    None
                }
            }
        } else {
            None
        };
        let type_definition = (reference.node_class == NodeClass::Object)
            .then_some(reference.type_definition.node_id)
            .filter(|t| !t.is_null());
        Some((
            Parent {
                node,
                path,
                type_definition,
            },
            found,
        ))
    }

    fn skip(&mut self, node: &NodeId, reason: SkipReason) {
        self.skipped.push(Skipped {
            node: node.to_string(),
            reason,
        });
    }
}

fn read_value(node_id: NodeId, attribute: AttributeId) -> ReadValueId {
    ReadValueId {
        node_id,
        attribute_id: attribute as u32,
        ..Default::default()
    }
}

/// Reads each Variable's `DataType` and `ValueRank` and suggests its
/// encoding.
async fn describe(
    session: &ReadOnlySession,
    namespaces: &Namespaces,
    found: Vec<Found>,
    options: BrowseOptions,
    skipped: &mut Vec<Skipped>,
) -> Result<Vec<BrowsedVariable>, BrowseError> {
    let mut typed = Vec::with_capacity(found.len());
    let attributes = [
        AttributeId::DataType,
        AttributeId::ValueRank,
        AttributeId::Description,
    ];
    for batch in found.chunks(options.nodes_per_request.get()) {
        let request: Vec<ReadValueId> = batch
            .iter()
            .flat_map(|f| {
                attributes
                    .iter()
                    .map(move |attribute| read_value(f.node.clone(), *attribute))
            })
            .collect();
        let values = session
            .read(&request, TimestampsToReturn::Neither, Duration::ZERO)
            .await?;
        for (found, pair) in batch.iter().zip(values.chunks(attributes.len())) {
            match pair {
                [
                    DataValue {
                        value: Some(Variant::NodeId(data_type)),
                        ..
                    },
                    DataValue {
                        value: Some(Variant::Int32(rank)),
                        ..
                    },
                    description,
                ] => {
                    let comment = match description {
                        DataValue {
                            value: Some(Variant::LocalizedText(text)),
                            status,
                            ..
                        } if status.is_none_or(|s| !s.is_bad()) => text.text.value().clone(),
                        _ => None,
                    };
                    typed.push((found, (**data_type).clone(), ValueRank(*rank), comment));
                }
                _ => {
                    let status = pair
                        .iter()
                        .filter_map(|v| v.status)
                        .find(|s| s.is_bad())
                        .unwrap_or(StatusCode::BadTypeMismatch);
                    skipped.push(Skipped {
                        node: found.address.to_string(),
                        reason: SkipReason::AttributesUnreadable(status),
                    });
                }
            }
        }
    }
    let data_types: Vec<NodeId> = typed
        .iter()
        .map(|(_, t, _, _)| t.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let names = data_type_names(session, &data_types, options).await?;
    let parent_types: Vec<NodeId> = typed
        .iter()
        .filter_map(|(f, _, _, _)| f.parent_type.clone())
        .filter(|t| !is_plain_type(t))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let type_names = data_type_names(session, &parent_types, options).await?;
    let mut encodings = HashMap::new();
    for data_type in &data_types {
        type_encoding(session, data_type, &mut encodings).await?;
    }
    Ok(typed
        .into_iter()
        .map(|(found, data_type, value_rank, comment)| {
            let encoding = encodings
                .get(&data_type)
                .copied()
                .unwrap_or(PayloadEncoding::Bytes);
            BrowsedVariable {
                comment,
                node: found.address.clone(),
                path: found.path.clone(),
                parent_type: found
                    .parent_type
                    .as_ref()
                    .and_then(|t| type_names.get(t).cloned()),
                data_type: names.get(&data_type).cloned().unwrap_or_else(|| {
                    namespaces
                        .address(&data_type)
                        .map_or_else(|_| data_type.to_string(), |a| a.to_string())
                }),
                value_rank,
                suggested: suggest(encoding, value_rank),
            }
        })
        .collect())
}

/// `FolderType` (`i=61`) and `BaseObjectType` (`i=58`): organizing nodes that say nothing about
/// what the parent is.
fn is_plain_type(node: &NodeId) -> bool {
    *node == NodeId::new(0, 61) || *node == NodeId::new(0, 58)
}

/// The `BrowseName` of each node given (data types, type definitions).
async fn data_type_names(
    session: &ReadOnlySession,
    data_types: &[NodeId],
    options: BrowseOptions,
) -> Result<HashMap<NodeId, String>, BrowseError> {
    let mut names = HashMap::new();
    for batch in data_types.chunks(options.nodes_per_request.get()) {
        let request: Vec<ReadValueId> = batch
            .iter()
            .map(|t| read_value(t.clone(), AttributeId::BrowseName))
            .collect();
        let values = session
            .read(&request, TimestampsToReturn::Neither, Duration::ZERO)
            .await?;
        for (data_type, value) in batch.iter().zip(values) {
            if let Some(Variant::QualifiedName(name)) = value.value {
                names.insert(data_type.clone(), name.name.to_string());
            }
        }
    }
    Ok(names)
}

/// The encoding for values of `data_type`: its own if it is a built-in
/// type, otherwise its nearest built-in supertype's, found by browsing
/// `HasSubtype` backwards. `Bytes` if there is none.
async fn type_encoding(
    session: &ReadOnlySession,
    data_type: &NodeId,
    cache: &mut HashMap<NodeId, PayloadEncoding>,
) -> Result<PayloadEncoding, BrowseError> {
    let mut current = data_type.clone();
    for _ in 0..session.read_limits().browse_supertype_depth.get() {
        if let Some(encoding) = cache
            .get(&current)
            .copied()
            .or_else(|| builtin_encoding(&current))
        {
            cache.insert(data_type.clone(), encoding);
            return Ok(encoding);
        }
        let results = session
            .browse(
                &[BrowseDescription {
                    node_id: current.clone(),
                    browse_direction: BrowseDirection::Inverse,
                    reference_type_id: ReferenceTypeId::HasSubtype.into(),
                    include_subtypes: false,
                    node_class_mask: NodeClass::DataType as u32,
                    result_mask: RESULT_FIELDS,
                }],
                1,
            )
            .await?;
        let Some(result) = results.into_iter().next() else {
            break;
        };
        if !result.continuation_point.is_null_or_empty() {
            // A type has one supertype; nothing more is needed.
            session
                .browse_next(true, &[result.continuation_point])
                .await?;
        }
        match result.references.into_iter().flatten().next() {
            Some(supertype) => current = supertype.node_id.node_id,
            None => break,
        }
    }
    cache.insert(data_type.clone(), PayloadEncoding::Bytes);
    Ok(PayloadEncoding::Bytes)
}

/// The encoding of a built-in data type of namespace 0, or `None` for a
/// type whose supertype decides. Abstract and structured types, whose
/// values vary, are `Bytes`.
fn builtin_encoding(data_type: &NodeId) -> Option<PayloadEncoding> {
    use PayloadEncoding as E;
    use opcua::types::DataTypeId as T;
    if data_type.namespace != 0 {
        return None;
    }
    let opcua::types::Identifier::Numeric(id) = data_type.identifier else {
        return None;
    };
    let id = T::try_from(id).ok()?;
    Some(match id {
        T::Boolean => E::Bool,
        T::SByte => E::I8,
        T::Byte => E::U8,
        T::Int16 => E::I16Be,
        T::UInt16 => E::U16Be,
        T::Int32 => E::I32Be,
        T::UInt32 => E::U32Be,
        T::Int64 => E::I64Be,
        T::UInt64 => E::U64Be,
        T::Float => E::F32Be,
        T::Double => E::F64Be,
        T::String => E::Utf8,
        T::ByteString => E::Bytes,
        // Enumeration values arrive as Int32.
        T::Enumeration => E::I32Be,
        T::DateTime
        | T::Guid
        | T::XmlElement
        | T::NodeId
        | T::ExpandedNodeId
        | T::StatusCode
        | T::QualifiedName
        | T::LocalizedText
        | T::Structure
        | T::DataValue
        | T::BaseDataType
        | T::DiagnosticInfo
        | T::Number
        | T::Integer
        | T::UInteger
        | T::Decimal => E::Bytes,
        _ => return None,
    })
}

/// The suggestion for a Variable: its type's encoding for scalars,
/// `Bytes` for arrays and "scalar or array".
fn suggest(type_encoding: PayloadEncoding, rank: ValueRank) -> PayloadEncoding {
    if rank.is_scalar() {
        type_encoding
    } else {
        PayloadEncoding::Bytes
    }
}

impl BrowseReport {
    /// A `channels.toml` snippet with one `[[opcua.device.channel]]` per
    /// Variable, to review and paste under the device. Comments say where
    /// each Variable is and what type it has, and whether browsing stopped
    /// early.
    pub fn channels_toml(&self, device: &DeviceId) -> String {
        let mut out = String::new();
        let line = |out: &mut String, text: &str| {
            out.push_str(&comment(text));
            out.push('\n');
        };
        line(
            &mut out,
            &format!(
                "{} variables under {} on device {device} ({} nodes found).",
                self.variables.len(),
                self.root,
                self.nodes_found
            ),
        );
        for limit in &self.limits_reached {
            line(
                &mut out,
                &match limit {
                    LimitReached::Depth { not_expanded } => format!(
                        "Stopped at max_depth: {not_expanded} nodes at that depth were not expanded."
                    ),
                    LimitReached::Nodes => {
                        "Stopped at max_nodes: the rest of the address space was not browsed."
                            .to_owned()
                    }
                },
            );
        }
        if !self.skipped.is_empty() {
            line(
                &mut out,
                &format!("{} nodes were left out:", self.skipped.len()),
            );
            for skipped in &self.skipped {
                line(&mut out, &format!("  {}: {}", skipped.node, skipped.reason));
            }
        }
        line(
            &mut out,
            &format!(
                "Review, keep what you need, and paste under the [[opcua.device]] with id = {}.",
                toml_string(device.as_str())
            ),
        );
        line(
            &mut out,
            "Encodings are suggestions from each DataType and ValueRank.",
        );
        for variable in &self.variables {
            out.push_str("\n[[opcua.device.channel]]\n");
            line(
                &mut out,
                &format!("{}: {}", variable.path.join("/"), variable.data_type),
            );
            out.push_str(&format!(
                "node = {}\nencoding = {}\n",
                toml_string(&variable.node.to_string()),
                toml_string(variable.suggested.name())
            ));
        }
        out
    }
}

/// A one-line TOML comment; control characters become spaces.
fn comment(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    format!("# {clean}")
}

/// A TOML basic string.
fn toml_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use opcua::types::DataTypeId;

    use super::*;

    fn ns0(id: DataTypeId) -> NodeId {
        id.into()
    }

    #[test]
    fn built_in_types_have_the_mapping_tables_encoding() {
        use PayloadEncoding as E;
        for (id, encoding) in [
            (DataTypeId::Boolean, E::Bool),
            (DataTypeId::SByte, E::I8),
            (DataTypeId::Byte, E::U8),
            (DataTypeId::Int16, E::I16Be),
            (DataTypeId::UInt16, E::U16Be),
            (DataTypeId::Int32, E::I32Be),
            (DataTypeId::UInt32, E::U32Be),
            (DataTypeId::Int64, E::I64Be),
            (DataTypeId::UInt64, E::U64Be),
            (DataTypeId::Float, E::F32Be),
            (DataTypeId::Double, E::F64Be),
            (DataTypeId::String, E::Utf8),
            (DataTypeId::ByteString, E::Bytes),
            (DataTypeId::Enumeration, E::I32Be),
            (DataTypeId::DateTime, E::Bytes),
            (DataTypeId::LocalizedText, E::Bytes),
            (DataTypeId::Structure, E::Bytes),
            (DataTypeId::BaseDataType, E::Bytes),
            (DataTypeId::Number, E::Bytes),
        ] {
            assert_eq!(builtin_encoding(&ns0(id)), Some(encoding), "{id:?}");
        }
    }

    #[test]
    fn derived_and_server_types_are_decided_by_their_supertype() {
        // Duration is a Double, UtcTime a DateTime: neither is listed.
        assert_eq!(builtin_encoding(&ns0(DataTypeId::Duration)), None);
        assert_eq!(builtin_encoding(&ns0(DataTypeId::UtcTime)), None);
        assert_eq!(builtin_encoding(&NodeId::new(2, 1u32)), None);
        assert_eq!(builtin_encoding(&NodeId::new(0, "Boolean")), None);
    }

    #[test]
    fn arrays_are_suggested_as_opc_ua_binary() {
        use PayloadEncoding as E;
        assert_eq!(suggest(E::U32Be, ValueRank::SCALAR), E::U32Be);
        for rank in [0, 1, 2, -2, -3] {
            assert_eq!(suggest(E::U32Be, ValueRank(rank)), E::Bytes);
        }
    }

    fn report() -> BrowseReport {
        let variable = |node: &str, path: &[&str], data_type: &str, encoding| BrowsedVariable {
            comment: None,
            node: node.parse().unwrap(),
            path: path.iter().map(|s| (*s).to_owned()).collect(),
            parent_type: None,
            data_type: data_type.to_owned(),
            value_rank: ValueRank::SCALAR,
            suggested: encoding,
        };
        BrowseReport {
            root: "i=85".parse().unwrap(),
            variables: vec![
                variable(
                    "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp",
                    &["OpcPlc", "Telemetry", "Basic", "StepUp"],
                    "UInt32",
                    PayloadEncoding::U32Be,
                ),
                variable(
                    "nsu=urn:odd;s=Quote\"Back\\slash\nnewline",
                    &["Odd\nName"],
                    "Boolean",
                    PayloadEncoding::Bool,
                ),
            ],
            nodes_found: 7,
            limits_reached: vec![LimitReached::Depth { not_expanded: 3 }],
            skipped: vec![Skipped {
                node: "ns=5;s=x".into(),
                reason: SkipReason::Unaddressable(UnaddressableNode::UnknownIndex(5)),
            }],
        }
    }

    #[test]
    fn the_snippet_looks_like_the_example_file() {
        let device = DeviceId::new("opc-plc").unwrap();
        let text = report().channels_toml(&device);
        assert!(
            text.contains(
                "\n[[opcua.device.channel]]\n\
                 # OpcPlc/Telemetry/Basic/StepUp: UInt32\n\
                 node = \"nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp\"\n\
                 encoding = \"u32be\"\n"
            ),
            "{text}"
        );
        assert!(text.contains("Stopped at max_depth: 3 nodes"), "{text}");
        assert!(text.contains("# Odd Name: Boolean"), "{text}");
        // Every line outside the tables is a comment.
        for line in text.lines() {
            assert!(
                line.is_empty()
                    || line.starts_with('#')
                    || line.starts_with("[[")
                    || line.starts_with("node = ")
                    || line.starts_with("encoding = "),
                "{line:?}"
            );
        }
    }

    #[test]
    fn the_snippet_is_valid_config_for_the_device() {
        let device = DeviceId::new("opc-plc").unwrap();
        let snippet = report().channels_toml(&device);
        let file = format!(
            "[[opcua.device]]\nid = \"opc-plc\"\nendpoint = \"opc.tcp://localhost:50000\"\n\
             security = {{ mode = \"none\", acknowledge_insecure = true }}\n\n{snippet}"
        );
        #[derive(serde::Deserialize)]
        struct File {
            opcua: super::super::OpcUaSection,
        }
        let config = toml::from_str::<File>(&file)
            .unwrap()
            .opcua
            .validate()
            .unwrap();
        let channels = &config.devices[0].channels;
        let report = report();
        assert_eq!(channels.len(), report.variables.len());
        for (channel, variable) in channels.iter().zip(&report.variables) {
            assert_eq!(channel.node, variable.node);
            assert_eq!(channel.encoding, variable.suggested);
        }
    }
}
