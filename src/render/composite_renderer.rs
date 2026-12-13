//! Composite marks: the four that draw through a primitive renderer.
//!
//! `mark_density`, `mark_violin`, `mark_contour` and `mark_density_2d` are
//! recipes: a statistic has already rewritten the table into the `(x, y,
//! path_group)` (or `(x, y, density)`) columns that an ordinary mark draws. All
//! the mark itself contributes is its style, so each one copies that style onto
//! the primitive and hands over the same rows — an area, a polygon, an open path
//! and a rectangle respectively. That is why these marks have no drawing code:
//! a composite that drew its own vertices would be a second implementation of a
//! primitive that already exists.

use crate::chart::Chart;
use crate::core::context::PanelContext;
use crate::core::layer::{MarkRenderer, RenderBackend};
use crate::error::ChartonError;
use crate::mark::area::MarkArea;
use crate::mark::contour::MarkContour;
use crate::mark::density::MarkDensity;
use crate::mark::density_2d::MarkDensity2D;
use crate::mark::path::MarkPath;
use crate::mark::polygon::MarkPolygon;
use crate::mark::rect::MarkRect;
use crate::mark::violin::MarkViolin;

impl MarkRenderer for Chart<MarkDensity> {
    fn render_marks(
        &self,
        backend: &mut dyn RenderBackend,
        context: &PanelContext,
    ) -> Result<(), ChartonError> {
        let mark = self.mark.as_ref().ok_or_else(|| missing("density"))?;

        let area = MarkArea::new()
            .with_color(mark.color)
            .with_opacity(mark.opacity)
            .with_stroke(mark.stroke)
            .with_stroke_width(mark.stroke_width)
            .with_dash(mark.dash.clone());

        self.redraw_as(area).render_marks(backend, context)
    }
}

impl MarkRenderer for Chart<MarkDensity2D> {
    fn render_marks(
        &self,
        backend: &mut dyn RenderBackend,
        context: &PanelContext,
    ) -> Result<(), ChartonError> {
        let mark = self.mark.as_ref().ok_or_else(|| missing("density_2d"))?;

        let rect = MarkRect::new()
            .with_color(mark.color)
            .with_opacity(mark.opacity)
            .with_stroke(mark.stroke)
            .with_stroke_width(mark.stroke_width)
            .with_cell_padding(mark.cell_padding);

        self.redraw_as(rect).render_marks(backend, context)
    }
}

impl MarkRenderer for Chart<MarkContour> {
    fn render_marks(
        &self,
        backend: &mut dyn RenderBackend,
        context: &PanelContext,
    ) -> Result<(), ChartonError> {
        let mark = self.mark.as_ref().ok_or_else(|| missing("contour"))?;

        // An iso-line is an open path: stroked, never closed and never filled.
        let path = MarkPath::new()
            .with_stroke(mark.stroke)
            .with_stroke_width(mark.stroke_width)
            .with_opacity(mark.opacity)
            .with_dash(mark.dash.clone());

        self.redraw_as(path).render_marks(backend, context)
    }
}

impl MarkRenderer for Chart<MarkViolin> {
    fn render_marks(
        &self,
        backend: &mut dyn RenderBackend,
        context: &PanelContext,
    ) -> Result<(), ChartonError> {
        let mark = self.mark.as_ref().ok_or_else(|| missing("violin"))?;

        let polygon = MarkPolygon::new()
            .with_fill(mark.color)
            .with_opacity(mark.opacity)
            .with_stroke(mark.stroke)
            .with_stroke_width(mark.stroke_width);

        self.redraw_as(polygon).render_marks(backend, context)
    }
}

/// A chart whose mark type names a mark always holds one; this is the bug that
/// would mean a layer was built without its mark.
fn missing(mark: &str) -> ChartonError {
    ChartonError::Mark(format!("{mark} mark configuration is missing"))
}
