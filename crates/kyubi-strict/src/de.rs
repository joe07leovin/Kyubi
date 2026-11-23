//! Reading the model into the file's own types: a value is text until its field asks for a
//! number or a flag; then the text must be one, said with where it was written.
use crate::node::{Node, Value};
use crate::{At, Refused};
use serde::de::{self, DeserializeSeed, IntoDeserializer, MapAccess, SeqAccess, Visitor};

impl de::Error for Refused {
    fn custom<T: std::fmt::Display>(message: T) -> Self {
        Refused::new(message.to_string(), None)
    }
}

/// Deserializes one node.
pub(crate) struct Reader<'a>(pub(crate) &'a Node);

fn here(at: Option<At>) -> impl FnOnce(Refused) -> Refused {
    move |mut e| {
        if e.at.is_none() {
            e.at = at;
        }
        e
    }
}

impl<'a> Reader<'a> {
    fn text(&self, wanted: &str) -> Result<&'a str, Refused> {
        match &self.0.value {
            Value::Text(t) => Ok(t),
            Value::Empty => Err(Refused::new(
                format!("expected {wanted}, found nothing"),
                self.0.at,
            )),
            Value::List(_) => Err(Refused::new(
                format!("expected {wanted}, found a list"),
                self.0.at,
            )),
            Value::Table(_) => Err(Refused::new(
                format!("expected {wanted}, found a table"),
                self.0.at,
            )),
        }
    }

    fn number<T: std::str::FromStr>(&self, wanted: &str) -> Result<T, Refused> {
        let text = self.text(wanted)?;
        let plain = text.replace('_', "");
        let plain = plain.strip_prefix('+').unwrap_or(&plain);
        plain
            .parse::<T>()
            .map_err(|_| Refused::new(format!("expected {wanted}, found {text:?}"), self.0.at))
    }
}

macro_rules! numbers {
    ($($method:ident $visit:ident $t:ty, $what:expr;)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
            let n: $t = self.number($what)?;
            visitor.$visit(n).map_err(here(self.0.at))
        }
    )*};
}

impl<'de> de::Deserializer<'de> for Reader<'_> {
    type Error = Refused;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        // No type asked for: text stays text.
        let at = self.0.at;
        match &self.0.value {
            Value::Text(t) => visitor.visit_str(t),
            Value::Empty => visitor.visit_unit(),
            Value::List(items) => visitor.visit_seq(Items {
                items: items.iter(),
            }),
            Value::Table(entries) => visitor.visit_map(Entries {
                entries: entries.iter(),
                value: None,
            }),
        }
        .map_err(here(at))
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        let flag = match self.text("true or false")? {
            "true" => true,
            "false" => false,
            other => {
                return Err(Refused::new(
                    format!("expected true or false, found {other:?}"),
                    self.0.at,
                ));
            }
        };
        visitor.visit_bool(flag).map_err(here(self.0.at))
    }

    numbers! {
        deserialize_i8 visit_i8 i8, "a whole number";
        deserialize_i16 visit_i16 i16, "a whole number";
        deserialize_i32 visit_i32 i32, "a whole number";
        deserialize_i64 visit_i64 i64, "a whole number";
        deserialize_i128 visit_i128 i128, "a whole number";
        deserialize_u8 visit_u8 u8, "a whole number of at least 0";
        deserialize_u16 visit_u16 u16, "a whole number of at least 0";
        deserialize_u32 visit_u32 u32, "a whole number of at least 0";
        deserialize_u64 visit_u64 u64, "a whole number of at least 0";
        deserialize_u128 visit_u128 u128, "a whole number of at least 0";
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        self.deserialize_f64(visitor)
    }

    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        let n: f64 = self.number("a number")?;
        if !n.is_finite() {
            return Err(Refused::new("expected a finite number", self.0.at));
        }
        visitor.visit_f64(n).map_err(here(self.0.at))
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        self.deserialize_str(visitor)
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        let text = self.text("text")?;
        visitor.visit_str(text).map_err(here(self.0.at))
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        self.deserialize_str(visitor)
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        self.deserialize_str(visitor)
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        self.deserialize_str(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        match self.0.value {
            Value::Empty => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        match self.0.value {
            Value::Empty => visitor.visit_unit(),
            _ => Err(Refused::new("expected nothing here", self.0.at)),
        }
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Refused> {
        self.deserialize_unit(visitor)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Refused> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        match &self.0.value {
            Value::List(items) => visitor
                .visit_seq(Items {
                    items: items.iter(),
                })
                .map_err(here(self.0.at)),
            _ => Err(Refused::new("expected a list", self.0.at)),
        }
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, _: usize, visitor: V) -> Result<V::Value, Refused> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: usize,
        visitor: V,
    ) -> Result<V::Value, Refused> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        match &self.0.value {
            Value::Table(entries) => visitor
                .visit_map(Entries {
                    entries: entries.iter(),
                    value: None,
                })
                .map_err(here(self.0.at)),
            Value::Empty => visitor.visit_map(Entries {
                entries: [].iter(),
                value: None,
            }),
            _ => Err(Refused::new("expected a table", self.0.at)),
        }
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Refused> {
        self.deserialize_map(visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Refused> {
        match &self.0.value {
            Value::Text(t) => visitor
                .visit_enum(t.as_str().into_deserializer())
                .map_err(|e: Refused| Refused::new(e.message, self.0.at)),
            Value::Table(entries) if entries.len() == 1 => visitor
                .visit_enum(Variant {
                    name: &entries[0].0,
                    value: &entries[0].1,
                })
                .map_err(here(self.0.at)),
            _ => Err(Refused::new("expected one of the named choices", self.0.at)),
        }
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        self.deserialize_str(visitor)
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_unit()
    }
}

struct Items<'a> {
    items: std::slice::Iter<'a, Node>,
}

impl<'de> SeqAccess<'de> for Items<'_> {
    type Error = Refused;
    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Refused> {
        self.items
            .next()
            .map(|n| seed.deserialize(Reader(n)))
            .transpose()
    }
}

struct Entries<'a> {
    entries: std::slice::Iter<'a, (String, Node)>,
    value: Option<&'a Node>,
}

impl<'de> MapAccess<'de> for Entries<'_> {
    type Error = Refused;
    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Refused> {
        let Some((key, value)) = self.entries.next() else {
            return Ok(None);
        };
        self.value = Some(value);
        seed.deserialize(key.as_str().into_deserializer())
            .map(Some)
            .map_err(|e: Refused| Refused::new(e.message, value.at))
    }
    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Refused> {
        let value = self
            .value
            .take()
            .ok_or_else(|| Refused::new("a key without a value", None))?;
        seed.deserialize(Reader(value))
    }
}

struct Variant<'a> {
    name: &'a str,
    value: &'a Node,
}

impl<'de, 'a> de::EnumAccess<'de> for Variant<'a> {
    type Error = Refused;
    type Variant = Reader<'a>;
    fn variant_seed<V: DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, Reader<'a>), Refused> {
        let name = seed
            .deserialize(self.name.into_deserializer())
            .map_err(|e: Refused| Refused::new(e.message, self.value.at))?;
        Ok((name, Reader(self.value)))
    }
}

impl<'de> de::VariantAccess<'de> for Reader<'_> {
    type Error = Refused;
    fn unit_variant(self) -> Result<(), Refused> {
        Ok(())
    }
    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Refused> {
        seed.deserialize(self)
    }
    fn tuple_variant<V: Visitor<'de>>(self, _: usize, visitor: V) -> Result<V::Value, Refused> {
        de::Deserializer::deserialize_seq(self, visitor)
    }
    fn struct_variant<V: Visitor<'de>>(
        self,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Refused> {
        de::Deserializer::deserialize_map(self, visitor)
    }
}
