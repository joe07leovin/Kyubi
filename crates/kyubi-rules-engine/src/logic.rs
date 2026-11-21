//! Kleene logic and completeness, independent of expression evaluation order.
use kyubi_rules_contract::rules::Truth;

/// Logical negation preserves unknown.
pub fn not(value: Truth) -> Truth {
    match value {
        Truth::True => Truth::False,
        Truth::False => Truth::True,
        Truth::Unknown => Truth::Unknown,
    }
}
/// Conjunction is decided by a known false even when another operand is unavailable.
pub fn and(left: Truth, right: Truth) -> Truth {
    match (left, right) {
        (Truth::False, _) | (_, Truth::False) => Truth::False,
        (Truth::True, Truth::True) => Truth::True,
        _ => Truth::Unknown,
    }
}
/// Disjunction is decided by a known true even when another operand is unavailable.
pub fn or(left: Truth, right: Truth) -> Truth {
    match (left, right) {
        (Truth::True, _) | (_, Truth::True) => Truth::True,
        (Truth::False, Truth::False) => Truth::False,
        _ => Truth::Unknown,
    }
}
/// Exclusive disjunction requires both operands known.
pub fn xor(left: Truth, right: Truth) -> Truth {
    match (left, right) {
        (Truth::Unknown, _) | (_, Truth::Unknown) => Truth::Unknown,
        (a, b) if a == b => Truth::False,
        _ => Truth::True,
    }
}
/// A threshold is unknown exactly when unknown members could change the answer.
pub fn at_least(required: usize, values: impl IntoIterator<Item = Truth>) -> Truth {
    let (mut known, mut unknown) = (0usize, 0usize);
    for value in values {
        match value {
            Truth::True => known = known.saturating_add(1),
            Truth::Unknown => unknown = unknown.saturating_add(1),
            Truth::False => {}
        }
    }
    if known >= required {
        Truth::True
    } else if known.saturating_add(unknown) < required {
        Truth::False
    } else {
        Truth::Unknown
    }
}
