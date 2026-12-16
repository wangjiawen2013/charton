/// Represents a secondary Y-axis encoding specification (Y2).
///
/// `Y2` is typically used for visual marks that require two vertical coordinates,
/// such as the baseline of an Area chart, the second endpoint of a Rule,
/// or the "start" value of a Bar.
///
#[derive(Debug, Clone)]
pub struct Y2 {
    // What the caller sets.
    /// The name of the data column to be mapped to the secondary vertical position.
    pub(crate) field: String,
    // Filled in after the scale is known.
}

impl Y2 {
    /// Creates a new Y2 encoding for the specified data field.
    pub fn new(field: &str) -> Self {
        Self {
            field: field.to_string(),
        }
    }
}

/// Starts a secondary y encoding for `field`.
pub fn y2(field: &str) -> Y2 {
    Y2::new(field)
}
