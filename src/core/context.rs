use crate::coordinate::{CoordinateTrait, Rect};
use crate::core::aesthetics::GlobalAesthetics;
use crate::theme::Theme;
use std::sync::Arc;

/// The settings every panel of a chart draws with: the shared visual scales and
/// the theme.
pub struct ChartSpec<'a> {
    /// The shared colour, shape and size scales.
    pub aesthetics: &'a GlobalAesthetics,
    /// Fonts, line styles, spacing and other visual defaults.
    pub theme: &'a Theme,
}

/// Everything one mark needs to draw inside a panel.
pub struct PanelContext<'a> {
    /// The settings shared by the whole chart.
    pub spec: &'a ChartSpec<'a>,
    /// The coordinate system of this panel.
    pub coord: Arc<dyn CoordinateTrait>,
    /// The pixel rectangle of this panel on the canvas.
    pub panel: Rect,
}

impl<'a> PanelContext<'a> {
    pub fn new(spec: &'a ChartSpec<'a>, coord: Arc<dyn CoordinateTrait>, panel: Rect) -> Self {
        Self { spec, coord, panel }
    }

    /// Turns a point in unit coordinates (0..1 on both axes) into a pixel
    /// position in this panel.
    #[inline]
    pub fn transform(&self, x_norm: f64, y_norm: f64) -> (f64, f64) {
        self.coord.transform(x_norm, y_norm, &self.panel)
    }

    /// Turns a sequence of unit points into pixel points in this panel. Closed
    /// paths also connect the last point back to the first. Curved systems such
    /// as polar add points where a straight segment needs to bend.
    pub fn transform_path(&self, points: &[(f64, f64)], is_closed: bool) -> Vec<(f64, f64)> {
        self.coord.transform_path(points, is_closed, &self.panel)
    }

    /// The theme shared by the whole chart.
    pub const fn theme(&self) -> &Theme {
        self.spec.theme
    }

    /// The colour, shape and size scales shared by the whole chart.
    pub const fn aesthetics(&self) -> &GlobalAesthetics {
        self.spec.aesthetics
    }
}
