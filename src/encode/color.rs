use crate::core::data::AggregateOp;
use crate::scale::{Expansion, ResolvedScale, Scale, ScaleDomain};

/// Represents a color encoding specification for chart elements.
///
/// The `Color` struct defines how data values are mapped to visual colors.
/// It supports both continuous mappings (gradients) and discrete mappings (palettes).
///
#[derive(Debug, Clone)]
pub struct Color {
    // What the caller sets.
    /// The name of the data column used for color encoding.
    pub(crate) field: String,

    /// Display name for the legend, when it differs from `field`.
    ///
    /// Composite marks use this to keep the original column's name on the
    /// legend after rewriting the channel. A `with_color_label` on the finished
    /// chart still takes priority.
    pub(crate) label: Option<String>,

    /// Statistical operation to apply to the data (e.g., Sum, Mean).
    /// Defaults to `AggregateOp::Sum`.
    pub(crate) aggregate: AggregateOp,

    /// The desired scale transformation (e.g., Linear, Discrete, Log).
    pub(crate) scale_type: Option<Scale>,

    /// An explicit data domain for color mapping.
    pub(crate) domain: Option<ScaleDomain>,

    /// Rules for adding padding or buffer to the ends of the color scale domain.
    pub(crate) expansion: Option<Expansion>,

    // Filled in after the scale is known.
    /// The resolved scale, shared with every layer and panel.
    pub(crate) resolved_scale: ResolvedScale,
}

impl Color {
    /// Creates a new Color encoding for the specified data field.
    pub fn new(field: &str) -> Self {
        Self {
            field: field.to_string(),
            label: None,
            aggregate: AggregateOp::default(), // Defaults to Sum
            scale_type: None,
            domain: None,
            expansion: None,
            resolved_scale: ResolvedScale::none(),
        }
    }

    /// Overrides the legend title for this channel.
    ///
    /// By default the legend is titled with the data field name; this sets a
    /// display name instead. A `with_color_label` on the finished chart has the
    /// final say.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn with_aggregate<A: Into<AggregateOp>>(mut self, op: A) -> Self {
        self.aggregate = op.into();
        self
    }

    /// Explicitly sets the scale type for color mapping (e.g., Linear, Log).
    pub const fn with_scale(mut self, scale_type: Scale) -> Self {
        self.scale_type = Some(scale_type);
        self
    }

    /// Sets an explicit domain (limits) for the color scale.
    pub fn with_domain(mut self, domain: ScaleDomain) -> Self {
        self.domain = Some(domain);
        self
    }

    /// Configures the expansion padding for the color scale.
    pub const fn with_expansion(mut self, expansion: Expansion) -> Self {
        self.expansion = Some(expansion);
        self
    }
}

/// Starts a colour encoding for `field`.
pub fn color(field: &str) -> Color {
    Color::new(field)
}
