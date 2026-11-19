//! Iterative validation rejects duplicate JSON fields before typed profile loading.
use crate::Error;
use serde::{
    Deserialize, Deserializer,
    de::{Error as _, MapAccess, Visitor},
};
use serde_json::value::RawValue;
use std::collections::BTreeSet;
struct Object<'a>(Vec<&'a RawValue>);
impl<'de> Deserialize<'de> for Object<'de> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Fields;
        impl<'de> Visitor<'de> for Fields {
            type Value = Object<'de>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("object with unique fields")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut seen = BTreeSet::new();
                let mut values = Vec::new();
                while let Some(key) = map.next_key::<String>()? {
                    if !seen.insert(key) {
                        return Err(A::Error::custom("duplicate JSON field"));
                    }
                    values.push(map.next_value()?);
                }
                Ok(Object(values))
            }
        }
        d.deserialize_map(Fields)
    }
}
pub(crate) fn bounded(raw: &RawValue, depth: usize, fields: usize) -> Result<(), Error> {
    let mut pending = vec![(raw, 0)];
    while let Some((value, level)) = pending.pop() {
        let children = match value.get().as_bytes().first() {
            Some(b'{') => serde_json::from_str::<Object<'_>>(value.get())?.0,
            Some(b'[') => serde_json::from_str::<Vec<&RawValue>>(value.get())?,
            _ => continue,
        };
        if level >= depth {
            return Err(Error::Budget("JSON depth"));
        }
        if children.len() > fields {
            return Err(Error::Budget("JSON fields"));
        }
        pending.extend(children.into_iter().map(|v| (v, level + 1)));
    }
    Ok(())
}
