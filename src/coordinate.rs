pub mod cartesian;
pub mod geo;
pub mod polar;

use crate::core::axis::PanelAxes;
use crate::core::layer::RenderBackend;
use crate::error::ChartonError;
use crate::scale::{ExplicitTick, ScaleTrait};
use crate::theme::Theme;
use crate::visual::color::SingleColor;
use std::sync::Arc;

#[derive(Debug, Clone, Copy)]
pub struct AxisVisibility {
    pub show_x: bool,
    pub show_y: bool,
}

/// A simple rectangle representing a physical area on the canvas.
/// This defines where the coordinate system is allowed to draw.
#[derive(Debug, Clone, Copy)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// Describes the layout preferences and geometric behaviors of a coordinate system.
///
/// Different coordinate systems (Cartesian, Polar, Geo) require different
/// default settings for marks like bars to look "correct" out of the box.
pub struct CoordLayout {
    /// Default stroke color for bars in this coordinate system.
    pub default_bar_stroke: SingleColor,

    /// Default stroke width for bars in this coordinate system.
    pub default_bar_stroke_width: f64,

    /// Suggested relative width for a single bar (0.0 to 1.0).
    pub default_bar_width: f64,

    /// Suggested relative spacing between bars in a group (0.0 to 1.0).
    /// Typically 0.1 for Cartesian dodge, 0.0 for Polar.
    pub default_bar_spacing: f64,

    /// Suggested total span of a bar group (0.0 to 1.0).
    /// Defines the maximum coverage within a discrete category step.
    pub default_bar_span: f64,

    /// Whether the coordinate system distorts straight lines into curves.
    /// When true, the renderer should prefer path-based drawing over simple primitives.
    pub needs_interpolation: bool,
}

/// The core interface for all coordinate systems in Charton.
///
/// A coordinate system turns positions inside a chart panel into screen positions.
/// 1. Mapping normalized data [0, 1] into screen pixels.
/// 2. Defining the shape of the plotting area (Cartesian, Polar, etc.).
/// 3. Providing metadata for rendering axes and grids.
pub trait CoordinateTrait: Send + Sync {
    /// Draws the coordinate system's axes and titles.
    ///
    /// Each coordinate system reflects its own geometry: Cartesian and Geo
    /// share the straight-axis pipeline (`render::axis_renderer`), polar draws
    /// a ring. Axis titles come from the coordinate system itself
    /// ([`CoordinateTrait::get_x_label`] / [`CoordinateTrait::get_y_label`]),
    /// so there is one owner for them instead of a copy passed alongside the
    /// data scales.
    fn render_axes(
        &self,
        svg: &mut dyn RenderBackend,
        theme: &Theme,
        panel: &Rect,
        x_explicit: Option<&[ExplicitTick]>,
        y_explicit: Option<&[ExplicitTick]>,
        visibility: AxisVisibility,
    ) -> Result<(), ChartonError>;

    /// Renders the coordinate system's background grid.
    fn render_grid_lines(
        &self,
        backend: &mut dyn RenderBackend,
        theme: &Theme,
        panel: &Rect,
        x_explicit: Option<&[ExplicitTick]>,
        y_explicit: Option<&[ExplicitTick]>,
    ) -> Result<(), ChartonError>;

    /// Resolves the rectangular panel's two value axes once so grid and axes
    /// can share the same ticks. Non-rectangular systems return `None` and keep
    /// their own axis pipeline.
    fn rect_panel_axes<'a>(
        &'a self,
        _panel: &'a Rect,
        _x_explicit: Option<&'a [ExplicitTick]>,
        _y_explicit: Option<&'a [ExplicitTick]>,
        _theme: &'a Theme,
    ) -> Option<PanelAxes<'a>> {
        None
    }

    /// Draws the axes using a previously resolved pair of panel axes.
    fn render_axes_with(
        &self,
        svg: &mut dyn RenderBackend,
        theme: &Theme,
        panel: &Rect,
        visibility: AxisVisibility,
        _axes: &PanelAxes<'_>,
    ) -> Result<(), ChartonError> {
        self.render_axes(svg, theme, panel, None, None, visibility)
    }

    /// Draws the background grid using a previously resolved pair of panel axes.
    fn render_grid_lines_with(
        &self,
        backend: &mut dyn RenderBackend,
        theme: &Theme,
        panel: &Rect,
        _axes: &PanelAxes<'_>,
    ) -> Result<(), ChartonError> {
        self.render_grid_lines(backend, theme, panel, None, None)
    }

    /// Turns a point in unit coordinates (0..1 on both axes) into a pixel
    /// position inside `panel`.
    fn transform(&self, x_norm: f64, y_norm: f64, panel: &Rect) -> (f64, f64);

    /// Turns a sequence of unit points into pixel points inside `panel`. The
    /// default maps each point directly. Curved systems such as polar override
    /// this to add points along a bend.
    fn transform_path(
        &self,
        points: &[(f64, f64)],
        is_closed: bool,
        panel: &Rect,
    ) -> Vec<(f64, f64)> {
        let _ = is_closed;
        points
            .iter()
            .map(|(x, y)| self.transform(*x, *y, panel))
            .collect()
    }

    /// Returns a shared pointer (Arc) to the X scale.
    /// Essential for "injecting" the scale into layers.
    fn get_x_arc(&self) -> Arc<dyn ScaleTrait>;

    /// Returns a shared pointer (Arc) to the Y scale.
    fn get_y_arc(&self) -> Arc<dyn ScaleTrait>;

    /// Borrowed version for quick access during rendering.
    /// Get the scale for the first dimension (e.g., X).
    fn get_x_scale(&self) -> &dyn ScaleTrait;

    /// Borrowed version for quick access during rendering.
    /// Get the scale for the second dimension (e.g., Y).
    fn get_y_scale(&self) -> &dyn ScaleTrait;

    /// Returns the label for the X axis.
    fn get_x_label(&self) -> &str;

    /// Returns the label for the Y axis.
    fn get_y_label(&self) -> &str;

    /// Returns whether the X and Y logical axes are swapped.
    /// Default is false for systems that don't support flipping.
    fn is_flipped(&self) -> bool {
        false
    }

    /// Returns the layout hints for this coordinate system.
    /// Default implementation provides Cartesian-friendly defaults.
    fn layout_hints(&self) -> CoordLayout;
}

/// Supported coordinate systems for the chart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CoordSystem {
    /// Standard 2D Cartesian coordinates (X and Y axes).
    #[default]
    Cartesian2D,
    /// Polar coordinates (Radius and Angle).
    Polar,
    /// Geographic coordinates (Longitude and Latitude) with map projections.
    Geo,
}
