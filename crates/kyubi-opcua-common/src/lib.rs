//! OPC UA node addresses, written with their namespace URI (ADR 0008).
//!
//! A channel's address must not depend on the server's namespace order, so
//! it names the namespace by URI (`nsu=<uri>;<id>`), never by index
//! (`ns=<n>`). Namespace 0, the OPC UA standard namespace, is written without
//! a prefix (`i=85`). The index is looked up on every new session.
//!
//! Each address has one canonical spelling. It becomes the channel's
//! `ChannelAddress` and so part of its `ChannelId`; two spellings of the same
//! node must give the same id.

use std::fmt;
use std::str::FromStr;

/// The URI of OPC UA namespace 0.
pub const STANDARD_NAMESPACE_URI: &str = "http://opcfoundation.org/UA/";

/// The namespace of a node.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Namespace {
    /// Namespace 0, the OPC UA standard namespace.
    Standard,
    /// Any other namespace, by its URI.
    Uri(String),
}

/// The identifier of a node within its namespace.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Identifier {
    /// `i=<u32>`.
    Numeric(u32),
    /// `s=<text>`, case-sensitive, never empty.
    String(String),
    /// `g=<guid>`, kept in lowercase.
    Guid(String),
    /// `b=<base64>`, an opaque byte string.
    Opaque(String),
}

/// A node, named by namespace URI and identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeAddress {
    namespace: Namespace,
    identifier: Identifier,
}

/// Why a node address was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NodeAddressError {
    /// Nothing was given.
    #[error("the node address is empty")]
    Empty,
    /// A namespace index was used instead of a URI.
    #[error(
        "namespace indexes (`ns=`) can change when the server restarts; name the namespace by URI (`nsu=<uri>;...`), or omit it for namespace 0"
    )]
    NamespaceIndex,
    /// `nsu=` with no URI.
    #[error("the namespace URI after `nsu=` is empty")]
    EmptyNamespaceUri,
    /// `nsu=<uri>` with no `;<identifier>` after it.
    #[error("missing `;<identifier>` after the namespace URI")]
    MissingIdentifier,
    /// The identifier does not start with `i=`, `s=`, `g=` or `b=`.
    #[error("the identifier must start with `i=`, `s=`, `g=` or `b=`")]
    UnknownIdentifierType,
    /// `i=` not followed by a decimal `u32`.
    #[error("a numeric identifier must be a decimal number from 0 to 4294967295")]
    InvalidNumeric,
    /// `s=` with nothing after it.
    #[error("a string identifier must not be empty")]
    EmptyString,
    /// `g=` not followed by a GUID.
    #[error("a GUID identifier must look like 09087e75-8e5e-499b-954f-f2a9603db28a")]
    InvalidGuid,
    /// `b=` not followed by base64.
    #[error("an opaque identifier must be non-empty, padded base64")]
    InvalidOpaque,
}

impl NodeAddress {
    /// The node's namespace.
    pub fn namespace(&self) -> &Namespace {
        &self.namespace
    }

    /// The node's identifier.
    pub fn identifier(&self) -> &Identifier {
        &self.identifier
    }
}

impl FromStr for NodeAddress {
    type Err = NodeAddressError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.is_empty() {
            return Err(NodeAddressError::Empty);
        }
        if text.starts_with("ns=") {
            return Err(NodeAddressError::NamespaceIndex);
        }
        let (namespace, id) = match text.strip_prefix("nsu=") {
            // OPC UA percent-encodes `;` inside a namespace URI, so the first
            // `;` ends it.
            Some(rest) => {
                let (uri, id) = rest
                    .split_once(';')
                    .ok_or(NodeAddressError::MissingIdentifier)?;
                let namespace = match uri {
                    "" => return Err(NodeAddressError::EmptyNamespaceUri),
                    STANDARD_NAMESPACE_URI => Namespace::Standard,
                    uri => Namespace::Uri(uri.to_owned()),
                };
                (namespace, id)
            }
            None => (Namespace::Standard, text),
        };
        Ok(Self {
            namespace,
            identifier: parse_identifier(id)?,
        })
    }
}

fn parse_identifier(text: &str) -> Result<Identifier, NodeAddressError> {
    let Some((kind, value)) = text.split_once('=') else {
        return Err(NodeAddressError::UnknownIdentifierType);
    };
    match kind {
        "i" => {
            let digits_only = !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
            match value.parse() {
                Ok(n) if digits_only => Ok(Identifier::Numeric(n)),
                _ => Err(NodeAddressError::InvalidNumeric),
            }
        }
        "s" if value.is_empty() => Err(NodeAddressError::EmptyString),
        "s" => Ok(Identifier::String(value.to_owned())),
        "g" if is_guid(value) => Ok(Identifier::Guid(value.to_ascii_lowercase())),
        "g" => Err(NodeAddressError::InvalidGuid),
        "b" if is_base64(value) => Ok(Identifier::Opaque(value.to_owned())),
        "b" => Err(NodeAddressError::InvalidOpaque),
        _ => Err(NodeAddressError::UnknownIdentifierType),
    }
}

/// `8-4-4-4-12` hexadecimal digits.
fn is_guid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(g, len)| g.len() == len && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Non-empty standard base64 with padding.
fn is_base64(text: &str) -> bool {
    let body = text.trim_end_matches('=');
    let padding = text.len() - body.len();
    !text.is_empty()
        && text.len().is_multiple_of(4)
        && padding <= 2
        && body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

impl fmt::Display for NodeAddress {
    /// The canonical spelling.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Namespace::Uri(uri) = &self.namespace {
            write!(f, "nsu={uri};")?;
        }
        match &self.identifier {
            Identifier::Numeric(n) => write!(f, "i={n}"),
            Identifier::String(s) => write!(f, "s={s}"),
            Identifier::Guid(g) => write!(f, "g={g}"),
            Identifier::Opaque(b) => write!(f, "b={b}"),
        }
    }
}

/// A server's `NamespaceArray`, read on each new session: the URI of each
/// namespace index (ADR 0008, "Addresses").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Namespaces(Vec<String>);

/// An address whose namespace URI the server does not list.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the server has no namespace {uri}")]
pub struct UnknownNamespace {
    /// The URI looked for.
    pub uri: String,
}

/// Why a node the server named has no address in `nsu=` form.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UnaddressableNode {
    /// Its namespace index is not in the namespace array.
    #[error("namespace index {0} is not in the server's namespace array")]
    UnknownIndex(u16),
    /// It lives on another server.
    #[error("the node is on another server (server index {0})")]
    OtherServer(u32),
    /// Its identifier cannot be written as an address: an empty string or
    /// byte string.
    #[error("the node has an empty identifier")]
    EmptyIdentifier,
}

impl Namespaces {
    /// The array as the server returned it; index 0 is the standard
    /// namespace.
    pub fn new(uris: Vec<String>) -> Self {
        Self(uris)
    }

    /// The node id of `address` on this server: its namespace URI replaced by
    /// the index the server uses now.
    pub fn node_id(&self, address: &NodeAddress) -> Result<opcua_types::NodeId, UnknownNamespace> {
        let index = match &address.namespace {
            Namespace::Standard => 0,
            Namespace::Uri(uri) => self
                .index_of(uri)
                .ok_or_else(|| UnknownNamespace { uri: uri.clone() })?,
        };
        use opcua_types::{ByteString, Guid, NodeId};
        Ok(match &address.identifier {
            Identifier::Numeric(n) => NodeId::new(index, *n),
            Identifier::String(s) => NodeId::new(index, s.as_str()),
            // Both checked when the address was parsed.
            Identifier::Guid(g) => NodeId::new(index, g.parse::<Guid>().unwrap_or_default()),
            Identifier::Opaque(b) => {
                NodeId::new(index, ByteString::from_base64(b).unwrap_or_default())
            }
        })
    }

    /// The address of a node the server named, in its canonical spelling.
    pub fn address(&self, node: &opcua_types::NodeId) -> Result<NodeAddress, UnaddressableNode> {
        use opcua_types::Identifier as Id;
        let namespace = match node.namespace {
            0 => Namespace::Standard,
            index => match self.0.get(usize::from(index)) {
                Some(uri) if uri == STANDARD_NAMESPACE_URI => Namespace::Standard,
                Some(uri) => Namespace::Uri(uri.clone()),
                None => return Err(UnaddressableNode::UnknownIndex(index)),
            },
        };
        let identifier = match &node.identifier {
            Id::Numeric(n) => Identifier::Numeric(*n),
            Id::String(s) if s.is_null() || s.is_empty() => {
                return Err(UnaddressableNode::EmptyIdentifier);
            }
            Id::String(s) => Identifier::String(s.as_ref().to_owned()),
            Id::Guid(g) => Identifier::Guid(g.to_string().to_ascii_lowercase()),
            Id::ByteString(b) if b.is_null_or_empty() => {
                return Err(UnaddressableNode::EmptyIdentifier);
            }
            Id::ByteString(b) => Identifier::Opaque(b.as_base64()),
        };
        Ok(NodeAddress {
            namespace,
            identifier,
        })
    }

    /// The address of a node a reference points to. A reference may name
    /// the namespace by URI itself.
    pub fn expanded_address(
        &self,
        node: &opcua_types::ExpandedNodeId,
    ) -> Result<NodeAddress, UnaddressableNode> {
        if node.server_index != 0 {
            return Err(UnaddressableNode::OtherServer(node.server_index));
        }
        if node.namespace_uri.is_null() || node.namespace_uri.is_empty() {
            return self.address(&node.node_id);
        }
        // The URI names the namespace; the index in the node id is not used.
        let mut address = self.address(&opcua_types::NodeId {
            namespace: 0,
            ..node.node_id.clone()
        })?;
        address.namespace = match node.namespace_uri.as_ref() {
            STANDARD_NAMESPACE_URI => Namespace::Standard,
            uri => Namespace::Uri(uri.to_owned()),
        };
        Ok(address)
    }

    /// The node id a reference points to, on this server.
    pub fn expanded_node_id(
        &self,
        node: &opcua_types::ExpandedNodeId,
    ) -> Result<opcua_types::NodeId, UnaddressableNode> {
        if node.namespace_uri.is_null() || node.namespace_uri.is_empty() {
            if node.server_index != 0 {
                return Err(UnaddressableNode::OtherServer(node.server_index));
            }
            return Ok(node.node_id.clone());
        }
        let address = self.expanded_address(node)?;
        self.node_id(&address)
            .map_err(|_| UnaddressableNode::UnknownIndex(node.node_id.namespace))
    }

    /// The first index with this URI.
    fn index_of(&self, uri: &str) -> Option<u16> {
        let index = self.0.iter().position(|u| u == uri)?;
        u16::try_from(index).ok()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn parse(text: &str) -> Result<NodeAddress, NodeAddressError> {
        text.parse()
    }

    fn canonical(text: &str) -> String {
        parse(text).unwrap().to_string()
    }

    #[test]
    fn accepts_each_identifier_type() {
        let uri = "nsu=http://microsoft.com/Opc/OpcPlc/;";
        for id in [
            "i=1002",
            "s=StepUp",
            "g=09087e75-8e5e-499b-954f-f2a9603db28a",
            "b=AAECAw==",
        ] {
            assert_eq!(canonical(&format!("{uri}{id}")), format!("{uri}{id}"));
            assert_eq!(canonical(id), id, "namespace 0");
        }
    }

    #[test]
    fn spellings_of_the_same_node_are_one_address() {
        assert_eq!(canonical("nsu=http://opcfoundation.org/UA/;i=85"), "i=85");
        assert_eq!(canonical("i=0085"), "i=85");
        assert_eq!(
            canonical("g=09087E75-8E5E-499B-954F-F2A9603DB28A"),
            "g=09087e75-8e5e-499b-954f-f2a9603db28a"
        );
    }

    #[test]
    fn string_identifiers_keep_case_and_any_characters() {
        let text = "nsu=urn:plc;s=Tank1.Level;raw=yes";
        let node = parse(text).unwrap();
        assert_eq!(node.namespace(), &Namespace::Uri("urn:plc".into()));
        assert_eq!(
            node.identifier(),
            &Identifier::String("Tank1.Level;raw=yes".into())
        );
        assert_ne!(canonical("s=Level"), canonical("s=level"));
    }

    #[test]
    fn namespace_indexes_are_refused() {
        assert_eq!(
            parse("ns=3;s=StepUp"),
            Err(NodeAddressError::NamespaceIndex)
        );
        assert_eq!(parse("ns=0;i=85"), Err(NodeAddressError::NamespaceIndex));
    }

    #[test]
    fn malformed_addresses_are_refused_with_a_reason() {
        use NodeAddressError::*;
        for (text, error) in [
            ("", Empty),
            ("nsu=;i=1", EmptyNamespaceUri),
            ("nsu=urn:plc", MissingIdentifier),
            ("x=1", UnknownIdentifierType),
            ("StepUp", UnknownIdentifierType),
            ("i=", InvalidNumeric),
            ("i=-1", InvalidNumeric),
            ("i=+1", InvalidNumeric),
            ("i=4294967296", InvalidNumeric),
            ("s=", EmptyString),
            ("g=not-a-guid", InvalidGuid),
            ("g=09087e75-8e5e-499b-954f-f2a9603db28", InvalidGuid),
            ("b=", InvalidOpaque),
            ("b=AAECA", InvalidOpaque),
            ("b=AA*=", InvalidOpaque),
        ] {
            assert_eq!(parse(text), Err(error), "{text:?}");
        }
    }

    proptest! {
        #[test]
        fn canonical_form_parses_back_to_itself(
            uri in proptest::option::of("[a-z]{1,8}:[a-zA-Z0-9/._-]{1,20}"),
            id in prop_oneof![
                any::<u32>().prop_map(|n| format!("i={n}")),
                "s=[ -~]{1,20}",
                "g=[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}",
            ],
        ) {
            let text = match uri {
                Some(uri) => format!("nsu={uri};{id}"),
                None => id,
            };
            let node = parse(&text).unwrap();
            let again = parse(&node.to_string()).unwrap();
            prop_assert_eq!(&again, &node);
            prop_assert_eq!(again.to_string(), node.to_string());
        }
    }

    fn plc_namespaces() -> Namespaces {
        Namespaces::new(vec![
            STANDARD_NAMESPACE_URI.into(),
            "urn:server".into(),
            "http://microsoft.com/Opc/OpcPlc/".into(),
        ])
    }

    #[test]
    fn addresses_resolve_to_the_index_the_server_uses_now() {
        use opcua_types::NodeId;
        let address = parse("nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp").unwrap();
        assert_eq!(
            plc_namespaces().node_id(&address).unwrap(),
            NodeId::new(2, "StepUp")
        );
        // The same server restarted with another namespace ahead of it.
        let shifted = Namespaces::new(vec![
            STANDARD_NAMESPACE_URI.into(),
            "urn:server".into(),
            "urn:added".into(),
            "http://microsoft.com/Opc/OpcPlc/".into(),
        ]);
        assert_eq!(shifted.node_id(&address).unwrap(), NodeId::new(3, "StepUp"));
        assert_eq!(
            plc_namespaces().node_id(&parse("i=85").unwrap()).unwrap(),
            NodeId::new(0, 85u32)
        );
        assert_eq!(
            plc_namespaces().node_id(&parse("nsu=urn:gone;i=1").unwrap()),
            Err(UnknownNamespace {
                uri: "urn:gone".into()
            })
        );
    }

    #[test]
    fn node_ids_become_canonical_addresses_and_back() {
        use opcua_types::{ByteString, Guid, NodeId};
        let ns = plc_namespaces();
        let guid: Guid = "09087E75-8E5E-499B-954F-F2A9603DB28A".parse().unwrap();
        for (node, text) in [
            (NodeId::new(0, 85u32), "i=85"),
            (
                NodeId::new(2, "StepUp"),
                "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp",
            ),
            (
                NodeId::new(1, guid),
                "nsu=urn:server;g=09087e75-8e5e-499b-954f-f2a9603db28a",
            ),
            (
                NodeId::new(1, ByteString::from(vec![1u8, 2, 255])),
                "nsu=urn:server;b=AQL/",
            ),
        ] {
            let address = ns.address(&node).unwrap();
            assert_eq!(address.to_string(), text);
            assert_eq!(address, parse(text).unwrap());
            assert_eq!(ns.node_id(&address).unwrap(), node);
        }
    }

    #[test]
    fn nodes_without_an_address_are_refused_with_a_reason() {
        use opcua_types::{ExpandedNodeId, NodeId};
        let ns = plc_namespaces();
        assert_eq!(
            ns.address(&NodeId::new(9, 1u32)),
            Err(UnaddressableNode::UnknownIndex(9))
        );
        assert_eq!(
            ns.address(&NodeId::new(1, "")),
            Err(UnaddressableNode::EmptyIdentifier)
        );
        let remote = ExpandedNodeId {
            server_index: 2,
            ..ExpandedNodeId::new(NodeId::new(0, 85u32))
        };
        assert_eq!(
            ns.expanded_address(&remote),
            Err(UnaddressableNode::OtherServer(2))
        );
    }

    #[test]
    fn a_reference_may_name_the_namespace_by_uri() {
        use opcua_types::{ExpandedNodeId, NodeId};
        let ns = plc_namespaces();
        let by_uri = ExpandedNodeId {
            namespace_uri: "http://microsoft.com/Opc/OpcPlc/".into(),
            ..ExpandedNodeId::new(NodeId::new(0, "StepUp"))
        };
        assert_eq!(
            ns.expanded_address(&by_uri).unwrap().to_string(),
            "nsu=http://microsoft.com/Opc/OpcPlc/;s=StepUp"
        );
        assert_eq!(
            ns.expanded_node_id(&by_uri).unwrap(),
            NodeId::new(2, "StepUp")
        );
    }
}

/// Validated native SDK limits shared by read and isolated write adapters.
/// Enable `native-sdk` only for consumers of that SDK; address-only users stay independent.
#[cfg(feature = "native-sdk")]
pub mod native_sdk;

/// Pure operating settings for the separately launched native command driver.
#[cfg(feature = "native-sdk")]
pub mod write_settings;

#[cfg(feature = "native-sdk")]
pub mod secure;
