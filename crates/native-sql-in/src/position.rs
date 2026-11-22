//! Where each read stands: its watermark and key after the last delivered row. The host seals
//! this text in the log and gives it back after a restart; reading on from it gives exactly
//! the readings not yet delivered.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One read's position.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct At {
    /// Watermark of the last row wholly delivered, as the database wrote it.
    #[serde(rename = "w")]
    pub watermark: String,
    /// The watermark column is a number.
    #[serde(rename = "wn")]
    pub watermark_number: bool,
    /// Key of that row (ties within one watermark).
    #[serde(rename = "k")]
    pub key: String,
    /// The key column is a number.
    #[serde(rename = "kn")]
    pub key_number: bool,
    /// Readings of the next row already delivered (a batch ended inside it).
    #[serde(rename = "s", default, skip_serializing_if = "is_zero")]
    pub skip: usize,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Every read's position.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    /// Format version.
    pub v: u32,
    /// By read id.
    pub reads: BTreeMap<String, At>,
}

/// One delivered row of the current poll.
#[derive(Debug, Clone)]
pub struct Row {
    /// Its read.
    pub read: String,
    /// Its position once wholly delivered; none for a current-values read.
    pub at: Option<At>,
    /// Readings it gave.
    pub events: usize,
}

impl Position {
    /// Parse a sealed position.
    ///
    /// # Errors
    /// Not this package's position text.
    pub fn parse(text: &str) -> Result<Self, String> {
        let position: Self =
            serde_json::from_str(text).map_err(|_| "Not a SQL source position".to_owned())?;
        if position.v != 1 {
            return Err(format!("Position version {} is not known", position.v));
        }
        Ok(position)
    }
    /// The position after `delivered` readings of `rows` (in delivery order).
    pub fn after(&self, rows: &[Row], mut delivered: usize) -> Self {
        let mut next = self.clone();
        for row in rows {
            if delivered == 0 {
                break;
            }
            if delivered >= row.events {
                delivered -= row.events;
                if let Some(at) = &row.at {
                    next.reads.insert(row.read.clone(), at.clone());
                }
            } else {
                if row.at.is_some()
                    && let Some(at) = next.reads.get_mut(&row.read)
                {
                    at.skip += delivered;
                }
                delivered = 0;
            }
        }
        next
    }
    /// The text the host seals.
    ///
    /// # Errors
    /// Never in practice (plain strings and numbers).
    pub fn text(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn at(w: &str) -> At {
        At {
            watermark: w.into(),
            watermark_number: true,
            key: "m1".into(),
            key_number: false,
            skip: 0,
        }
    }

    #[test]
    fn a_batch_ending_inside_a_row_counts_what_was_delivered() {
        let start = Position {
            v: 1,
            reads: [("r".to_owned(), at("10"))].into(),
        };
        let rows = [
            Row {
                read: "r".into(),
                at: Some(at("11")),
                events: 2,
            },
            Row {
                read: "r".into(),
                at: Some(at("12")),
                events: 2,
            },
        ];
        assert_eq!(start.after(&rows, 0), start);
        assert_eq!(start.after(&rows, 2).reads["r"], at("11"));
        let inside = start.after(&rows, 3);
        assert_eq!(inside.reads["r"].watermark, "11");
        assert_eq!(inside.reads["r"].skip, 1);
        assert_eq!(start.after(&rows, 4).reads["r"], at("12"));
        let text = inside.text().unwrap();
        assert_eq!(Position::parse(&text).unwrap(), inside);
        assert!(Position::parse("17").is_err());
        assert!(Position::parse(r#"{"v":2,"reads":{}}"#).is_err());
    }

    #[test]
    fn a_resumed_partial_row_adds_to_its_skip() {
        let mut start = Position {
            v: 1,
            reads: [("r".to_owned(), at("10"))].into(),
        };
        start.reads.get_mut("r").unwrap().skip = 1;
        // The resumed row gives only its last reading; delivering none of it keeps skip 1.
        let rows = [Row {
            read: "r".into(),
            at: Some(at("11")),
            events: 1,
        }];
        assert_eq!(start.after(&rows, 0).reads["r"].skip, 1);
        assert_eq!(start.after(&rows, 1).reads["r"], at("11"));
    }
}
