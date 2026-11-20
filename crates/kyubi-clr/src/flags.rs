//! Device status flags to quality as profile data: ordered bit rules, the first that matches
//! decides; no protocol's flag names or meanings live in code.
use crate::{Error, Limits};
use serde::{Deserialize, Serialize};

/// One rule: matches when any `any` bit is set and every `none` bit is clear (an omitted
/// mask does not constrain).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Bits of which at least one must be set.
    #[serde(default)]
    pub any: u32,
    /// Bits that must all be clear.
    #[serde(default)]
    pub none: u32,
    /// Quality class code (1 good, 2 uncertain, 3 bad) when this rule matches.
    pub quality: u8,
}

/// A reviewed flag table.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FlagQuality {
    /// Rules in order.
    pub quality: Vec<Rule>,
    /// Quality class code when no rule matches.
    pub otherwise: u8,
}

impl FlagQuality {
    /// Validate a reviewed table before any device value is read.
    /// # Errors
    /// Too many rules, a rule constraining nothing, or a quality code outside 1..=3.
    pub fn new(table: Self, limits: &Limits) -> Result<Self, Error> {
        limits.validate()?;
        if table.quality.len() > limits.fields {
            return Err(Error::Budget("flag rules"));
        }
        if !(1..=3).contains(&table.otherwise)
            || table
                .quality
                .iter()
                .any(|r| (r.any == 0 && r.none == 0) || !(1..=3).contains(&r.quality))
        {
            return Err(Error::Document("flag rule"));
        }
        Ok(table)
    }

    /// Quality class code for one device flag word.
    pub fn quality(&self, flags: u32) -> u8 {
        self.quality
            .iter()
            .find(|r| (r.any == 0 || flags & r.any != 0) && flags & r.none == 0)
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
        let table: FlagQuality = serde_json::from_str(
            r#"{"otherwise":1,"quality":[{"none":1,"quality":3},{"any":6,"quality":3},{"any":24,"quality":2}]}"#,
        )
        .unwrap();
        let t = FlagQuality::new(table, &limits()).unwrap();
        assert_eq!(
            [0x01, 0x00, 0x03, 0x09, 0x81].map(|f| t.quality(f)),
            [1, 3, 3, 2, 1]
        );
        for text in [
            r#"{"otherwise":0,"quality":[]}"#,
            r#"{"otherwise":1,"quality":[{"quality":3}]}"#,
            r#"{"otherwise":1,"quality":[{"any":1,"quality":4}]}"#,
            r#"{"otherwise":1,"quality":[],"x":1}"#,
        ] {
            let parsed = serde_json::from_str::<FlagQuality>(text);
            assert!(
                parsed.is_err() || FlagQuality::new(parsed.unwrap(), &limits()).is_err(),
                "{text}"
            );
        }
    }
}
