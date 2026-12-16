use crate::scale::ScaleTrait;
use std::sync::Arc;

/// One visual property's mapping: which data field it reads and how values turn
/// into colours, shapes or sizes.
#[derive(Debug, Clone)]
pub struct AestheticMapping {
    /// The data field this mapping reads.
    pub field: String,

    /// Title of the legend built from this mapping. When `None`, the field name
    /// is used instead. It is kept separate from `field`, which is the name of
    /// the data column that the marks read.
    pub title: Option<String>,

    /// Turns a data value into a number from 0 to 1.
    pub scale_impl: Arc<dyn ScaleTrait>,
}

/// The colour, shape and size mappings shared by every layer so the same data
/// value looks the same across the chart.
pub struct GlobalAesthetics {
    /// Colour mapping.
    pub color: Option<AestheticMapping>,
    /// Shape mapping.
    pub shape: Option<AestheticMapping>,
    /// Size mapping.
    pub size: Option<AestheticMapping>,
}

impl GlobalAesthetics {
    /// Builds the shared mappings after the scales are resolved.
    pub const fn new(
        color: Option<AestheticMapping>,
        shape: Option<AestheticMapping>,
        size: Option<AestheticMapping>,
    ) -> Self {
        Self { color, shape, size }
    }
}
