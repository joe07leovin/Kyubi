//! OPC UA on the shared translation port: one `DataValue` in OPC UA Binary, at its node's
//! canonical address, decodes into the value model every reader seals from.
//!
//! The node-to-channel mapping is site data already (the configured nodes, by namespace URI,
//! resolved to the server's index at each connect); the built-in type table is OPC UA's own
//! (Part 6) and stays in this language.
use super::{
    NodeAddress,
    mapping::{data_value, model},
};
use kyubi_clr::{
    Error, Limits,
    profile::{Capability, Language, Model, Wire},
};
use kyubi_core::Hash32;
use opcua::types::{BinaryDecodable, BinaryEncodable, ContextOwned, DataValue};

/// The OPC UA `DataValue` language, bounded by deployment limits.
#[derive(Debug)]
pub struct DataValueLanguage {
    limits: Limits,
}

impl DataValueLanguage {
    /// A language bounded by `limits`.
    /// # Errors
    /// A zero limit.
    pub fn new(limits: Limits) -> Result<Self, Error> {
        limits.validate()?;
        Ok(Self { limits })
    }

    fn key(&self, path: &str) -> Result<String, Error> {
        if path.len() > self.limits.text_bytes {
            return Err(Error::Budget("node address bytes"));
        }
        let node: NodeAddress = path
            .parse()
            .map_err(|_| Error::Wire("path is not a node address"))?;
        let canonical = node.to_string();
        if canonical != path {
            return Err(Error::Wire("node address is not in canonical form"));
        }
        Ok(canonical)
    }
}

impl Language for DataValueLanguage {
    fn digest(&self) -> Hash32 {
        kyubi_clr::digest(b"opcua-datavalue-binary/1")
    }
    fn capability(&self) -> Capability {
        Capability::Both
    }
    fn fidelity(&self) -> &'static str {
        "semantic round trip: built-in scalar values, the full status code and the source time to the millisecond are exact; any other value is kept as its OPC UA Binary bytes and encodes back as a ByteString; server timestamps and picoseconds are not kept"
    }
    fn decode(&self, wire: &Wire) -> Result<Model, Error> {
        if wire.bytes.len() > self.limits.message_bytes {
            return Err(Error::Budget("message bytes"));
        }
        let key = self.key(&wire.path)?;
        let ctx = ContextOwned::default();
        let mut rest = wire.bytes.as_slice();
        let value = DataValue::decode(&mut rest, &ctx.context())
            .map_err(|_| Error::Wire("not an OPC UA Binary DataValue"))?;
        if !rest.is_empty() {
            return Err(Error::Wire("bytes after the DataValue"));
        }
        let model = model(&value, key, &ctx.context()).map_err(|e| match e {
            super::MappingError::Model(e) => e,
            super::MappingError::Encode(_) => Error::Wire("value cannot be re-encoded"),
        })?;
        if model.value.get().len() > self.limits.message_bytes {
            return Err(Error::Budget("value bytes"));
        }
        Ok(model)
    }
    fn encode(&self, model: &Model) -> Result<Wire, Error> {
        let path = self.key(&model.key)?;
        let ctx = ContextOwned::default();
        let value = data_value(model)?;
        let mut bytes = Vec::with_capacity(value.byte_len(&ctx.context()));
        value
            .encode(&mut bytes, &ctx.context())
            .map_err(|_| Error::Wire("value cannot be encoded"))?;
        if bytes.len() > self.limits.message_bytes {
            return Err(Error::Budget("encoded bytes"));
        }
        Ok(Wire { path, bytes })
    }
}
