//! The four marks that reuse a simpler mark to draw.
//!
//! `density`, `violin`, `contour` and `density_2d` first turn the data into
//! rows for an ordinary mark, then copy their style onto that mark: an area, a
//! polygon, an open path or a rectangle. They have no drawing code of their own,
//! so each shape is drawn in only one place.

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
