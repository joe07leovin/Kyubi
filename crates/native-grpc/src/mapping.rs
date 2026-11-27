//! Convert a dynamic protobuf response through Kyubi's existing profile interpreter.
use crate::Result;
use kyubi_clr::profile::{Language, Model, Wire};
use prost_reflect::DynamicMessage;

/// Map a unary or streamed message at the route declared by the site.
pub fn decode(
    message: &DynamicMessage,
    route: &str,
    language: &dyn Language,
) -> Result<Vec<Model>> {
    let bytes = json(message)?;
    let wire = Wire {
        path: route.to_owned(),
        bytes,
    };
    Ok(language.decode_all(&wire)?)
}

/// Serialize a reading, retaining protobuf scalar defaults for mapping.
pub fn json(message: &DynamicMessage) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    message.serialize_with_options(
        &mut serde_json::Serializer::new(&mut bytes),
        &prost_reflect::SerializeOptions::new().skip_default_fields(false),
    )?;
    Ok(bytes)
}
