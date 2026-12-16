use crate::scale::Scale;
use crate::theme::Theme;
use crate::visual::color::{ColorMap, ColorPalette, SingleColor};
use crate::visual::shape::PointShape;

/// Turns a value from 0 to 1 into a colour, shape or size.
#[derive(Debug, Clone)]
pub enum VisualMapper {
    /// Continuous color mapping for numerical data (Gradients).
    ContinuousColor { map: ColorMap },
    /// Discrete color mapping for categorical data (Palettes).
    DiscreteColor {
        palette: ColorPalette,
        /// Index of the reserved missing category in the domain, when present.
        /// That slot is painted neutral grey instead of a palette colour.
        na_index: Option<usize>,
    },
    /// Geometric shape mapping for categorical data.
    Shape {
        /// Optional list of shapes. If None, defaults to `PointShape::LEGEND_SHAPES`.
        custom_shapes: Option<Vec<PointShape>>,
    },
    /// Size mapping for numerical data (Linear Interpolation).
    Size {
        /// Tuple representing (min_size, max_size) in physical units (pixels/points).
        range: (f64, f64),
    },
}

impl VisualMapper {
    /// Creates a default color mapper based on whether the scale is discrete or continuous.
    ///
    /// Inherits the aesthetic preferences (Palette/Map) from the provided `Theme`.
    pub fn new_color_default(scale_type: &Scale, theme: &Theme) -> Self {
        match scale_type {
            Scale::Discrete => VisualMapper::DiscreteColor {
                palette: theme.palette.clone(),
                na_index: None,
            },
            _ => VisualMapper::ContinuousColor {
                map: theme.color_map,
            },
        }
    }

    /// Creates a default size mapper with a specified physical range.
    pub const fn new_size_default(min: f64, max: f64) -> Self {
        VisualMapper::Size { range: (min, max) }
    }

    /// Creates a default shape mapper using the standard geometric shapes.
    pub const fn new_shape_default() -> Self {
        VisualMapper::Shape {
            custom_shapes: None,
        }
    }

    /// Turns a value from 0 to 1 into a colour. For discrete scales,
    /// `logical_max` is the last category number.
    pub fn map_to_color(&self, norm: f64, logical_max: f64) -> SingleColor {
        match self {
            VisualMapper::ContinuousColor { map } => {
                // Interpolates within the continuous gradient
                map.get_color(norm)
            }
            VisualMapper::DiscreteColor { palette, na_index } => {
                // Maps the 0-1 norm back to a specific palette index
                let index = (norm * logical_max).round() as usize;
                if Some(index) == *na_index {
                    // ggplot2's `na.value`: a neutral grey so a missing
                    // observation stays visible but does not read as data.
                    return SingleColor::from_rgba(0.5, 0.5, 0.5, 1.0);
                }
                palette.get_color(index)
            }
            // Fallback: Returns Opaque Black if color mapping is called on a non-color mapper
            _ => SingleColor::default(),
        }
    }

    /// Marks one domain slot as the reserved missing category, so it is drawn
    /// grey rather than with a palette colour. Non-colour mappers ignore it.
    pub const fn with_na_index(mut self, index: Option<usize>) -> Self {
        if let VisualMapper::DiscreteColor { na_index, .. } = &mut self {
            *na_index = index;
        }
        self
    }

    /// Turns a value from 0 to 1 into a point shape. For discrete scales,
    /// `logical_max` is the last category number.
    pub fn map_to_shape(&self, norm: f64, logical_max: f64) -> PointShape {
        match self {
            VisualMapper::Shape { custom_shapes } => {
                let shapes = custom_shapes
                    .as_deref()
                    .unwrap_or(PointShape::LEGEND_SHAPES);

                if shapes.is_empty() {
                    return PointShape::Circle;
                }

                let index = (norm * logical_max).round() as usize;

                // Cycle through the shape list when there are more categories.
                shapes[index % shapes.len()]
            }
            _ => PointShape::Circle,
        }
    }

    /// Turns a value from 0 to 1 into a size between the configured minimum and
    /// maximum.
    pub fn map_to_size(&self, norm: f64) -> f64 {
        match self {
            VisualMapper::Size { range } => range.0 + norm * (range.1 - range.0),
            // Default size if no size mapping is specified
            _ => 5.0,
        }
    }
}
