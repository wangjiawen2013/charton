use super::{AxisVisibility, CoordLayout, CoordinateTrait, Rect};
use crate::core::layer::RenderBackend;
use crate::error::ChartonError;
use crate::scale::{ExplicitTick, ScaleTrait};
use crate::theme::Theme;
use crate::visual::color::SingleColor;
use std::sync::Arc;

/// A 2D Cartesian coordinate system.
///
/// It maps normalized scale values [0, 1] onto a rectangular plane.
/// This implementation handles axis swapping (coord_flip) and
/// the translation from mathematical space to screen space.
pub struct Cartesian2D {
    pub x_scale: Arc<dyn ScaleTrait>,
    pub y_scale: Arc<dyn ScaleTrait>,
    /// Stores field names. During faceting, this ensures the coordinate
    /// system identifies its corresponding raw data columns.
    pub x_field: String,
    pub y_field: String,
    /// If true, the X and Y axes are swapped (equivalent to ggplot2's coord_flip).
    /// Data X maps to physical Height, Data Y maps to physical Width.
    pub flipped: bool,
}

impl Cartesian2D {
    /// Creates a new Cartesian system from two boxed scales.
    pub fn new(
        x_scale: Arc<dyn ScaleTrait>,
        y_scale: Arc<dyn ScaleTrait>,
        x_field: String,
        y_field: String,
        flipped: bool,
    ) -> Self {
        Self {
            x_scale,
            y_scale,
            x_field,
            y_field,
            flipped,
        }
    }
}

impl CoordinateTrait for Cartesian2D {
    fn render_axes(
        &self,
        backend: &mut dyn RenderBackend,
        theme: &Theme,
        panel: &Rect,
        x_explicit: Option<&[ExplicitTick]>,
        y_explicit: Option<&[ExplicitTick]>,
        visibility: AxisVisibility,
    ) -> Result<(), ChartonError> {
        crate::render::axis_renderer::render_axes(
            backend, theme, panel, self, x_explicit, y_explicit, visibility,
        )
    }

    /// Renders the coordinate system's background grid.
    fn render_grid_lines(
        &self,
        backend: &mut dyn RenderBackend,
        theme: &Theme,
        panel: &Rect,
        x_explicit: Option<&[ExplicitTick]>,
        y_explicit: Option<&[ExplicitTick]>,
    ) -> Result<(), ChartonError> {
        crate::render::axis_renderer::render_grid(
            backend, theme, panel, self, x_explicit, y_explicit,
        )
    }

    fn rect_panel_axes<'a>(
        &'a self,
        panel: &'a Rect,
        x_explicit: Option<&'a [ExplicitTick]>,
        y_explicit: Option<&'a [ExplicitTick]>,
        theme: &'a Theme,
    ) -> Option<crate::core::axis::PanelAxes<'a>> {
        Some(crate::core::axis::PanelAxes::new(
            self, panel, x_explicit, y_explicit, theme,
        ))
    }

    fn render_axes_with(
        &self,
        backend: &mut dyn RenderBackend,
        theme: &Theme,
        panel: &Rect,
        visibility: AxisVisibility,
        axes: &crate::core::axis::PanelAxes<'_>,
    ) -> Result<(), ChartonError> {
        crate::render::axis_renderer::render_axes_with(backend, theme, panel, axes, visibility)
    }

    fn render_grid_lines_with(
        &self,
        backend: &mut dyn RenderBackend,
        theme: &Theme,
        panel: &Rect,
        axes: &crate::core::axis::PanelAxes<'_>,
    ) -> Result<(), ChartonError> {
        crate::render::axis_renderer::render_grid_with(backend, theme, panel, axes)
    }

    /// Transforms logical data coordinates [0, 1] into physical screen pixels.
    /// Use this for rendering Mark geometries; for Axis rendering, calculate positions
    /// directly from the panel boundaries to ensure the visual frame remains fixed.
    ///
    /// Following standard screen coordinates:
    /// - X increases from Left to Right.
    /// - Y increases from Top to Bottom (so we invert the normalized Y).
    fn transform(&self, x_norm: f64, y_norm: f64, panel: &Rect) -> (f64, f64) {
        let (mut x_p, mut y_p) = (x_norm, y_norm);

        // 1. Handle axis swapping (coord_flip)
        if self.flipped {
            std::mem::swap(&mut x_p, &mut y_p);
        }

        // 2. Map normalized ratio to physical pixels within the panel
        // x_pixel = panel_left + (ratio * panel_width)
        let final_x = panel.x + (x_p * panel.width);

        // 3. Invert Y-axis: 0.0 (min) should be at the bottom of the panel,
        // 1.0 (max) should be at the top.
        let final_y = panel.y + ((1.0 - y_p) * panel.height);

        (final_x, final_y)
    }

    // Arc retrieval methods
    fn get_x_arc(&self) -> Arc<dyn ScaleTrait> {
        // This clones the pointer, giving the caller shared ownership
        self.x_scale.clone()
    }

    fn get_y_arc(&self) -> Arc<dyn ScaleTrait> {
        self.y_scale.clone()
    }

    /// Standard methods for quick access during rendering.
    fn get_x_scale(&self) -> &dyn ScaleTrait {
        self.x_scale.as_ref()
    }

    fn get_y_scale(&self) -> &dyn ScaleTrait {
        self.y_scale.as_ref()
    }

    fn get_x_label(&self) -> &str {
        &self.x_field
    }

    fn get_y_label(&self) -> &str {
        &self.y_field
    }

    fn is_flipped(&self) -> bool {
        self.flipped
    }

    /// Returns layout hints optimized for rectangular grids.
    fn layout_hints(&self) -> CoordLayout {
        CoordLayout {
            default_bar_stroke: SingleColor::literal("black"),

            default_bar_stroke_width: 1.0,
            // Bars occupy 50% of the available slot width by default.
            default_bar_width: 0.5,

            // Bars tile their group with no gap; the outline/point marks
            // (box, violin, point) use `Position::DEFAULT_DODGE_SPACING` instead.
            default_bar_spacing: 0.0,

            // The entire group covers 70% of the categorical band.
            default_bar_span: 0.7,

            // Cartesian systems map straight lines to straight lines;
            // no extra points are needed between vertices.
            needs_interpolation: false,
        }
    }
}
