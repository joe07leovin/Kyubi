//! Common native source invocation; package implementations supply no hidden budgets.
use super::Limits;
use std::{collections::BTreeMap, num::NonZeroUsize};
/// Decode the three explicitly supplied frame budgets.
pub fn arguments(args: &[String]) -> Result<Limits, String> {
    if args.len() != 6 {
        return Err("Expected three frame budgets".into());
    }
    let mut values = BTreeMap::new();
    for pair in args.as_chunks::<2>().0 {
        if values
            .insert(
                pair[0].as_str(),
                pair[1]
                    .parse::<NonZeroUsize>()
                    .map_err(|_| "Invalid frame budget")?,
            )
            .is_some()
        {
            return Err("Duplicate frame budget".into());
        }
    }
    if values.len() != 3 {
        return Err("Invalid frame budgets".into());
    }
    Ok(Limits {
        request_bytes: *values
            .get("--request-bytes")
            .ok_or("Missing request budget")?,
        reply_bytes: *values.get("--reply-bytes").ok_or("Missing reply budget")?,
        json_depth: *values.get("--json-depth").ok_or("Missing depth budget")?,
    })
}
