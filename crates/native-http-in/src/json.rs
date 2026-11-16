//! Exact posted values and the adapter's existing payload spelling; no global number feature.
use serde::{
    Serialize, Serializer,
    ser::{SerializeMap, SerializeSeq},
};
use serde_json::value::RawValue;
use std::collections::BTreeMap;

/// A JSON value with the same sorted keys and compact representation as Value, but numbers
/// remain literal slices. Exact-number ownership stays here, outside tagged configuration.
pub(crate) struct Exact<'a>(pub(crate) &'a RawValue);
impl Exact<'_> {
    /// Refuse excess container depth before descending further; raw slices need not allocate
    /// a parsed scalar tree, so they must use the caller's admission bound explicitly.
    pub(crate) fn within_depth(&self, limit: usize) -> Result<bool, serde_json::Error> {
        match self.0.get().as_bytes().first() {
            Some(b'{' | b'[') if limit == 0 => Ok(false),
            Some(b'{') => serde_json::from_str::<BTreeMap<String, &RawValue>>(self.0.get())?
                .values()
                .try_fold(true, |within, v| {
                    Ok(within && Exact(v).within_depth(limit - 1)?)
                }),
            Some(b'[') => serde_json::from_str::<Vec<&RawValue>>(self.0.get())?
                .iter()
                .try_fold(true, |within, v| {
                    Ok(within && Exact(v).within_depth(limit - 1)?)
                }),
            Some(b'"') => serde_json::from_str::<String>(self.0.get()).map(|_| true),
            _ => Ok(true),
        }
    }
}
impl Serialize for Exact<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::Error as _;
        match self.0.get().as_bytes().first() {
            Some(b'{') => {
                let fields: BTreeMap<String, &RawValue> =
                    serde_json::from_str(self.0.get()).map_err(S::Error::custom)?;
                let mut map = serializer.serialize_map(Some(fields.len()))?;
                for (key, value) in fields {
                    map.serialize_entry(&key, &Exact(value))?;
                }
                map.end()
            }
            Some(b'[') => {
                let values: Vec<&RawValue> =
                    serde_json::from_str(self.0.get()).map_err(S::Error::custom)?;
                let mut seq = serializer.serialize_seq(Some(values.len()))?;
                for value in values {
                    seq.serialize_element(&Exact(value))?;
                }
                seq.end()
            }
            Some(b'"') => serde_json::from_str::<String>(self.0.get())
                .map_err(S::Error::custom)?
                .serialize(serializer),
            _ => {
                // Keep the previous arbitrary-precision Value wire spelling: lowercase e,
                // explicit exponent sign, with every mantissa/exponent digit unchanged.
                if matches!(self.0.get().as_bytes().first(), Some(b'-' | b'0'..=b'9'))
                    && let Some((mantissa, exponent)) = self.0.get().split_once(['e', 'E'])
                {
                    let sign = if exponent.starts_with(['+', '-']) {
                        ""
                    } else {
                        "+"
                    };
                    let number = RawValue::from_string(format!("{mantissa}e{sign}{exponent}"))
                        .map_err(S::Error::custom)?;
                    number.serialize(serializer)
                } else {
                    self.0.serialize(serializer)
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kyubi_process::json::select;
    #[test]
    fn exact_numbers_keep_the_previous_compact_sorted_shape_without_global_features() {
        let input = r#" {"z": [1e1000, -0.0, 123456789012345678901234567890], "a":"\u0061"} "#;
        let raw: &RawValue = serde_json::from_str(input).unwrap();
        assert!(Exact(raw).within_depth(2).unwrap());
        assert!(!Exact(raw).within_depth(1).unwrap());
        assert_eq!(
            serde_json::to_string(&Exact(raw)).unwrap(),
            r#"{"a":"a","z":[1e+1000,-0.0,123456789012345678901234567890]}"#
        );
        assert_eq!(
            select(raw, &["z".into(), "2".into()]).unwrap().get(),
            "123456789012345678901234567890"
        );
        assert!(select(raw, &["z".into(), "02".into()]).is_none());
        assert!(select(raw, &["missing".into()]).is_none());
    }
    #[test]
    fn exponent_spelling_matches_the_previous_number_codec_without_rounding() {
        for (input, expected) in [
            ("1E3", "1e+3"),
            ("-1e00", "-1e+00"),
            ("1.20E-05", "1.20e-05"),
            ("-0", "-0"),
            ("1e+09", "1e+09"),
        ] {
            let raw: &RawValue = serde_json::from_str(input).unwrap();
            assert_eq!(serde_json::to_string(&Exact(raw)).unwrap(), expected);
        }
    }
    #[test]
    fn scalar_words_are_not_number_exponents() {
        for text in ["true", "false", "null", r#""text""#, "0"] {
            let raw: &RawValue = serde_json::from_str(text).unwrap();
            assert_eq!(serde_json::to_string(&Exact(raw)).unwrap(), text);
        }
    }
    #[test]
    fn hostile_deep_raw_json_is_refused_before_recursing_beyond_admission() {
        let hostile = format!("{}0{}", "[".repeat(4096), "]".repeat(4096));
        let raw: &RawValue = serde_json::from_str(&hostile).unwrap();
        assert!(!Exact(raw).within_depth(8).unwrap());
    }
}
