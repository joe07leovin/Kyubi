//! Engineering measurement metadata, independent of hierarchy.
use crate::ValueError;
use std::fmt;

/// An engineering range: both ends finite and `min <= max`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineeringRange {
    min: f64,
    max: f64,
}

impl EngineeringRange {
    /// Creates a range. Fails if an end is not finite or `min` is above `max`.
    ///
    /// # Errors
    /// An end is non-finite or `min` exceeds `max`.
    pub fn new(min: f64, max: f64) -> Result<Self, ValueError> {
        if min.is_finite() && max.is_finite() && min <= max {
            Ok(Self { min, max })
        } else {
            Err(ValueError::InvalidRange {
                min: min.to_string(),
                max: max.to_string(),
            })
        }
    }

    /// The lower end.
    pub fn min(&self) -> f64 {
        self.min
    }

    /// The upper end.
    pub fn max(&self) -> f64 {
        self.max
    }
}

/// A unit of measure as free text, for example `degC`, `bar`, `m3/h`: 1 to 32 characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnitOfMeasure(String);

impl UnitOfMeasure {
    /// The longest accepted text, in characters.
    pub const MAX_CHARS: usize = 32;

    /// Creates a unit of measure. Fails if empty or longer than [`Self::MAX_CHARS`].
    ///
    /// # Errors
    /// The unit text is empty or longer than `Self::MAX_CHARS` characters.
    pub fn new(value: impl Into<String>) -> Result<Self, ValueError> {
        let value = value.into();
        let chars = value.chars().count();
        if (1..=Self::MAX_CHARS).contains(&chars) {
            Ok(Self(value))
        } else {
            Err(ValueError::InvalidUnitOfMeasure { value })
        }
    }

    /// Returns the text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for UnitOfMeasure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A UCUM code is printable ASCII without spaces, with balanced `()`, `[]` and `{}`.
pub fn ucum_well_formed(code: &str) -> bool {
    let mut stack = Vec::new();
    for c in code.chars() {
        if !c.is_ascii_graphic() {
            return false;
        }
        match c {
            '(' | '[' | '{' => stack.push(c),
            ')' | ']' | '}' => {
                let open = match c {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                if stack.pop() != Some(open) {
                    return false;
                }
            }
            _ => {}
        }
    }
    stack.is_empty()
}
