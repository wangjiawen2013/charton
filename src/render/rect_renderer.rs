use crate::Precision;
use crate::chart::Chart;
use crate::core::context::PanelContext;
use crate::core::layer::{MarkRenderer, RectPlacement, RenderBackend};
use crate::error::ChartonError;
use crate::mark::rect::MarkRect;
use crate::render::run_emitter::{RectRunEmitter, ShapeStyle};

impl MarkRenderer for Chart<MarkRect> {
    /// Draws one rectangle per row, in row order.
    fn render_marks(
        &self,
        backend: &mut dyn RenderBackend,
        context: &PanelContext,
    ) -> Result<(), ChartonError> {
        let df_source = &self.data;
        let row_count = df_source.height();

        if row_count == 0 {
            return Ok(());
        }

        let x_enc = self
            .encoding
            .x
            .as_ref()
            .ok_or_else(|| ChartonError::Encoding("X-axis encoding is missing".into()))?;
        let y_enc = self
            .encoding
            .y
            .as_ref()
            .ok_or_else(|| ChartonError::Encoding("Y-axis encoding is missing".into()))?;
        let mark_config = self
            .mark
            .as_ref()
            .ok_or_else(|| ChartonError::Mark("MarkRect configuration is missing".into()))?;

        // Vectorized normalization: maps raw data values to a [0, 1] logical space
        let x_scale = context.coord.get_x_scale();
        let y_scale = context.coord.get_y_scale();

        let x_norms = x_scale
            .scale_type()
            .normalize_column(x_scale, df_source.column(&x_enc.field)?);
        let y_norms = y_scale
            .scale_type()
            .normalize_column(y_scale, df_source.column(&y_enc.field)?);

        // Pre-normalize color aesthetics (Essential for continuous Heatmap gradients)
        let color_norms = context.spec.aesthetics.color.as_ref().and_then(|m| {
            let s = m.scale_impl.as_ref();
            let col = df_source.column(&m.field).ok()?;
            Some(s.scale_type().normalize_column(s, col))
        });

        // Determine the fixed pixel dimensions of a single tile based on bin configuration
        let (rect_width, rect_height) = self.calculate_rect_size(context);

        // Stream the tiles through one rectangle run emitter. Sequential
        // submission keeps the drawing order identical to the data order.
        let mut emitter: RectRunEmitter<'static> = RectRunEmitter::new();
        let pad = mark_config.cell_padding;
        let width = (rect_width + 2.0 * pad) as Precision;
        let height = (rect_height + 2.0 * pad) as Precision;
        let stroke = mark_config.stroke;
        let stroke_width = mark_config.stroke_width as Precision;
        let opacity = mark_config.opacity as Precision;
        for i in 0..row_count {
            let (Some(x_n), Some(y_n)) = (x_norms[i], y_norms[i]) else {
                continue;
            };
            let (px, py) = context.coord.transform(x_n, y_n, &context.panel);
            let fill = crate::render::resolve_color(
                color_norms.as_ref().map(|n| n[i].unwrap_or(f64::NAN)),
                context,
                &mark_config.color,
            );
            emitter.push(
                backend,
                ShapeStyle::new(fill, stroke, stroke_width, opacity),
                RectPlacement {
                    x: (px - rect_width / 2.0 - pad) as Precision,
                    y: (py - rect_height / 2.0 - pad) as Precision,
                    width,
                    height,
                },
                None,
            );
        }
        emitter.flush(backend);

        Ok(())
    }
}

impl Chart<MarkRect> {
    /// Calculates the pixel dimensions for a single rectangle tile based on bin counts.
    fn calculate_rect_size(&self, context: &PanelContext) -> (f64, f64) {
        let x_bins = self.encoding.x.as_ref().and_then(|e| e.bins).unwrap_or(1);
        let y_bins = self.encoding.y.as_ref().and_then(|e| e.bins).unwrap_or(1);

        // Logical step in normalized [0.0, 1.0] space
        let x_step = 1.0 / (x_bins as f64);
        let y_step = 1.0 / (y_bins as f64);

        // Transform logical delta into pixel delta
        let (p0_x, p0_y) = context.coord.transform(0.0, 0.0, &context.panel);
        let (p1_x, p1_y) = context.coord.transform(x_step, y_step, &context.panel);

        ((p1_x - p0_x).abs(), (p1_y - p0_y).abs())
    }
}
