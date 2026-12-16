use crate::scale::{Expansion, ResolvedScale, Scale, ScaleDomain};

/// Represents a shape encoding specification for chart elements.
///
/// The `Shape` struct defines how categorical data values map to geometric
/// symbols (e.g., Circle, Square, Triangle).
///
#[derive(Debug, Clone)]
pub struct Shape {
    // What the caller sets.
    /// The name of the data column used for shape mapping.
    pub(crate) field: String,

    /// Display name for the legend, when it differs from `field`.
    ///
    /// See [`Color::with_label`](crate::encode::color::Color::with_label).
    pub(crate) label: Option<String>,

    /// The desired scale transformation. For shapes, this is almost always `Scale::Discrete`.
    pub(crate) scale_type: Option<Scale>,

    /// An explicit list of categories or the order of shapes to be used.
    pub(crate) domain: Option<ScaleDomain>,

    /// Rules for adding padding or spacing between the discrete categories.
    pub(crate) expansion: Option<Expansion>,

    // Filled in after the scale is known.
    /// The resolved scale, shared with every layer and panel.
    pub(crate) resolved_scale: ResolvedScale,
}

impl Shape {
    /// Creates a new Shape encoding for the specified data field.
    pub fn new(field: &str) -> Self {
        Self {
            field: field.to_string(),
            label: None,
            // Shapes default to a Discrete scale logic.
            scale_type: Some(Scale::Discrete),
            domain: None,
            expansion: None,
            resolved_scale: ResolvedScale::none(),
        }
    }

    /// Overrides the legend title for this channel.
    ///
    /// See [`Color::with_label`](crate::encode::color::Color::with_label).
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Sets the desired scale type. Usually kept as Discrete for shapes.
    pub const fn with_scale(mut self, scale_type: Scale) -> Self {
        self.scale_type = Some(scale_type);
        self
    }

    /// Explicitly sets the categorical domain for the shape scale.
    ///
    /// This is used to define which categories get mapped and in what order.
    pub fn with_domain(mut self, domain: ScaleDomain) -> Self {
        self.domain = Some(domain);
        self
    }

    /// Configures the expansion padding (spacing) for the categorical axis.
    pub const fn with_expansion(mut self, expansion: Expansion) -> Self {
        self.expansion = Some(expansion);
        self
    }
}

/// Starts a shape encoding for `field`.
pub fn shape(field: &str) -> Shape {
    Shape::new(field)
}
