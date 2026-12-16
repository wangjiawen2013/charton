use crate::error::ChartonError;
use crate::scale::{Expansion, ResolvedScale, Scale, ScaleDomain};

/// Represents a size encoding specification for chart elements.
///
/// The `Size` struct defines how data values should be mapped to the dimensions
/// of marks, such as the radius of a bubble in a scatter plot or the thickness
/// of a line.
///
#[derive(Debug, Clone)]
pub struct Size {
    // What the caller sets.
    /// The name of the data column used for size mapping.
    pub(crate) field: String,

    /// Display name for the legend, when it differs from `field`.
    ///
    /// See [`Color::with_label`](crate::encode::color::Color::with_label).
    pub(crate) label: Option<String>,

    /// The scale type for size mapping (e.g., Linear, Log).
    /// Defaults to `Scale::Linear`. Note: `Scale::Discrete` is typically disallowed.
    pub(crate) scale_type: Option<Scale>,

    /// An explicit user-defined data range for size mapping.
    pub(crate) domain: Option<ScaleDomain>,

    /// Rules for adding padding or buffer to the ends of the size domain.
    pub(crate) expansion: Option<Expansion>,

    // Filled in after the scale is known.
    /// The resolved scale, shared with every layer and panel.
    pub(crate) resolved_scale: ResolvedScale,
}

impl Size {
    /// Creates a new Size encoding for the specified data field.
    pub fn new(field: &str) -> Self {
        Self {
            field: field.to_string(),
            label: None,
            scale_type: Some(Scale::Linear),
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

    /// Sets the scale type for the size encoding (e.g., Linear, Log, Sqrt).
    ///
    /// # Errors
    /// Returns `ChartonError::Scale` if `Scale::Discrete` is provided, as size
    /// is semantically intended for continuous or ordered data.
    pub fn with_scale(mut self, scale_type: Scale) -> Result<Self, ChartonError> {
        if matches!(scale_type, Scale::Discrete) {
            return Err(ChartonError::Scale(
                "Size encoding cannot use Scale::Discrete as size requires continuous data"
                    .to_string(),
            ));
        }
        self.scale_type = Some(scale_type);
        Ok(self)
    }

    /// Explicitly sets the data domain for the size scale.
    pub fn with_domain(mut self, domain: ScaleDomain) -> Self {
        self.domain = Some(domain);
        self
    }

    /// Configures the expansion padding for the size scale.
    pub const fn with_expansion(mut self, expansion: Expansion) -> Self {
        self.expansion = Some(expansion);
        self
    }
}

/// Starts a size encoding for `field`.
pub fn size(field: &str) -> Size {
    Size::new(field)
}
