//! Making a caller's schema fit constrained decoding. A provider that forces its output into a
//! schema (the Messages API's structured output, a local server's grammar) accepts fewer JSON
//! Schema keywords than a checker does. The copy sent to the provider drops the ones it does
//! not take; the caller's checker still enforces every one of them on the answer.

use serde_json::Value;

/// Numeric, length, count and pattern limits: not accepted by constrained decoding.
const UNSUPPORTED_KEYWORDS: [&str; 13] = [
    "maxProperties",
    "minProperties",
    "minLength",
    "maxLength",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "multipleOf",
    "minItems",
    "maxItems",
    "uniqueItems",
    "pattern",
];

/// Constrained decoding takes no structural keywords beside `anyOf`; "these fields AND one
/// of these shapes" is the same as each shape carrying the fields too, so move them in.
fn distribute_into_choices(map: &mut serde_json::Map<String, Value>) {
    const SIBLINGS: [&str; 4] = ["type", "properties", "required", "additionalProperties"];
    if !map.contains_key("anyOf") || !SIBLINGS.iter().any(|key| map.contains_key(*key)) {
        return;
    }
    let shared: Vec<(String, Value)> = SIBLINGS
        .iter()
        .filter_map(|key| map.remove(*key).map(|value| ((*key).to_owned(), value)))
        .collect();
    let Some(Value::Array(choices)) = map.get_mut("anyOf") else {
        return;
    };
    for choice in choices {
        let Some(branch) = choice.as_object_mut() else {
            continue;
        };
        for (key, value) in &shared {
            match (key.as_str(), branch.get_mut(key), value) {
                ("properties", Some(Value::Object(own)), Value::Object(common)) => {
                    for (name, schema) in common {
                        own.entry(name.clone()).or_insert_with(|| schema.clone());
                    }
                }
                ("required", Some(Value::Array(own)), Value::Array(common)) => {
                    for name in common {
                        if !own.contains(name) {
                            own.push(name.clone());
                        }
                    }
                }
                (_, Some(_), _) => {}
                (_, None, _) => {
                    branch.insert(key.clone(), value.clone());
                }
            }
        }
    }
}

/// The copy of `schema` for constrained decoding: unsupported limits dropped, `oneOf` as
/// `anyOf` (exactly-one is the checker's), shared fields moved into each choice.
pub fn for_constrained_decoding(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for keyword in UNSUPPORTED_KEYWORDS {
                map.remove(keyword);
            }
            if let Some(choices) = map.remove("oneOf") {
                map.insert("anyOf".into(), choices);
            }
            distribute_into_choices(map);
            for child in map.values_mut() {
                for_constrained_decoding(child);
            }
        }
        Value::Array(items) => {
            for child in items {
                for_constrained_decoding(child);
            }
        }
        _ => {}
    }
}
