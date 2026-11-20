//! Device status text to quality as profile data: ordered exact-text rules over the fields a
//! language names, the first that matches decides; no protocol's words live in code.
use crate::{Error, Limits};
use serde::{Deserialize, Serialize};

/// One rule: matches when the named field is present and exactly equals `equals`.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Field name, as the language that consults the table spells its fields.
    pub field: String,
    /// Exact text, compared byte for byte.
    pub equals: String,
    /// Quality class code (1 good, 2 uncertain, 3 bad) when this rule matches.
    pub quality: u8,
}

/// A reviewed label table.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LabelQuality {
    /// Rules in order.
    pub quality: Vec<Rule>,
    /// Quality class code when no rule matches.
    pub otherwise: u8,
}

impl LabelQuality {
    /// Validate a reviewed table before any device value is read.
    /// # Errors
    /// Too many or oversized rules, an empty field or text, or a quality code outside 1..=3.
    pub fn new(table: Self, limits: &Limits) -> Result<Self, Error> {
        limits.validate()?;
        if table.quality.len() > limits.fields {
            return Err(Error::Budget("label rules"));
        }
        if !(1..=3).contains(&table.otherwise)
            || table.quality.iter().any(|r| {
                r.field.is_empty()
                    || r.equals.is_empty()
                    || r.field.len() + r.equals.len() > limits.text_bytes
                    || r.field
                        .chars()
                        .chain(r.equals.chars())
                        .any(char::is_control)
                    || !(1..=3).contains(&r.quality)
            })
        {
            return Err(Error::Document("label rule"));
        }
        Ok(table)
    }

    /// Quality class code for one value whose fields `field` looks up.
    pub fn quality<'a>(&self, field: impl Fn(&str) -> Option<&'a str>) -> u8 {
        self.quality
            .iter()
            .find(|r| field(&r.field) == Some(r.equals.as_str()))
            .map_or(self.otherwise, |r| r.quality)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn limits() -> Limits {
        serde_json::from_str(include_str!("../../../config/translation/limits.json")).unwrap()
    }

    #[test]
    fn first_matching_rule_decides_and_hostile_tables_are_refused() {
        let table: LabelQuality = serde_json::from_str(
            r#"{"otherwise":1,"quality":[{"field":"a","equals":"X","quality":3},{"field":"b","equals":"Y","quality":2},{"field":"b","equals":"Z","quality":3}]}"#,
        )
        .unwrap();
        let t = LabelQuality::new(table, &limits()).unwrap();
        let q = |a: Option<&'static str>, b: Option<&'static str>| {
            t.quality(|f| match f {
                "a" => a,
                "b" => b,
                _ => None,
            })
        };
        assert_eq!(q(Some("X"), Some("Y")), 3);
        assert_eq!(q(Some("x"), Some("Y")), 2);
        assert_eq!(q(None, Some("Z")), 3);
        assert_eq!(q(None, None), 1);
        let long = "x".repeat(limits().text_bytes);
        for text in [
            r#"{"otherwise":0,"quality":[]}"#.to_owned(),
            r#"{"otherwise":1,"quality":[{"field":"","equals":"X","quality":3}]}"#.to_owned(),
            r#"{"otherwise":1,"quality":[{"field":"a","equals":"","quality":3}]}"#.to_owned(),
            r#"{"otherwise":1,"quality":[{"field":"a","equals":"X","quality":4}]}"#.to_owned(),
            r#"{"otherwise":1,"quality":[{"field":"a","equals":"X\n","quality":3}]}"#.to_owned(),
            format!(
                r#"{{"otherwise":1,"quality":[{{"field":"a","equals":"{long}","quality":3}}]}}"#
            ),
            r#"{"otherwise":1,"quality":[],"x":1}"#.to_owned(),
        ] {
            let parsed = serde_json::from_str::<LabelQuality>(&text);
            assert!(
                parsed.is_err() || LabelQuality::new(parsed.unwrap(), &limits()).is_err(),
                "{text}"
            );
        }
    }
}
