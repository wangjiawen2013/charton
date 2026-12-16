/// Represents a text encoding specification.
///
/// The `Text` struct defines how data values should be mapped to textual content
/// in a chart. It is primarily used by `Text` marks to display labels,
/// annotations, or categorical information directly on the visualization.
///
#[derive(Clone, Debug)]
pub struct Text {
    // What the caller sets.
    /// The name of the data column to be used for text content.
    pub(crate) field: String,
    // Filled in after the scale is known.
}

impl Text {
    /// Creates a new text encoding for a specific data field.
    pub fn new(field: &str) -> Self {
        Self {
            field: field.to_string(),
        }
    }
}

/// Starts a text encoding for `field`.
pub fn text(field: &str) -> Text {
    Text::new(field)
}
