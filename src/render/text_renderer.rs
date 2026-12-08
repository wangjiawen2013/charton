use crate::Precision;
use crate::chart::Chart;
use crate::core::context::PanelContext;
use crate::core::layer::{MarkRenderer, RenderBackend, TextConfig};
use crate::core::utils::IntoParallelizable;
use crate::error::ChartonError;
use crate::mark::text::MarkText;
use crate::visual::color::SingleColor;

#[cfg(feature = "parallel")]
use rayon::prelude::*;

// ============================================================================
// MARK RENDERING (Text implementation)
// ============================================================================

impl MarkRenderer for Chart<MarkText> {
    /// Renders text marks by mapping data points to text elements in the backend.
    /// Uses row-based parallel processing for optimal performance.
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

        // --- STEP 1: SPECIFICATION VALIDATION ---
        let x_enc = self
            .encoding
            .x
            .as_ref()
            .ok_or_else(|| ChartonError::Encoding("X encoding is missing".into()))?;
        let y_enc = self
            .encoding
            .y
            .as_ref()
            .ok_or_else(|| ChartonError::Encoding("Y encoding is missing".into()))?;
        let mark_config = self
            .mark
            .as_ref()
            .ok_or_else(|| ChartonError::Mark("MarkText configuration is missing".into()))?;

        // --- STEP 2: POSITION & AESTHETIC NORMALIZATION ---
        let x_scale = context.coord.get_x_scale();
        let y_scale = context.coord.get_y_scale();

        // Vectorized normalization of primary coordinates
        let x_norms = x_scale
            .scale_type()
            .normalize_column(x_scale, df_source.column(&x_enc.field)?);
        let y_norms = y_scale
            .scale_type()
            .normalize_column(y_scale, df_source.column(&y_enc.field)?);

        // Pre-normalize color aesthetics if mapping exists
        let color_norms = context.spec.aesthetics.color.as_ref().and_then(|m| {
            let s = m.scale_impl.as_ref();
            let col = df_source.column(&m.field).ok()?;
            Some(s.scale_type().normalize_column(s, col))
        });

        // Resolved once, outside the loop: `column` hashes the field name, and a
        // hash per label is a hash per row.
        let text_col = self
            .encoding
            .text
            .as_ref()
            .map(|text_enc| df_source.column(&text_enc.field));

        // --- STEP 3: PARALLEL PROCESSING ---
        // We process rows independently to handle high-density text labels efficiently.
        let render_configs: Vec<TextConfig> = (0..row_count)
            .maybe_into_par_iter()
            .filter_map(|i| {
                // Extract normalized coordinates
                let x_n = x_norms[i]?;
                let y_n = y_norms[i]?;

                // 1. Position: Transform normalized [0,1] to screen pixel space
                let (px, py) = context.coord.transform(x_n, y_n, &context.panel);

                // 2. Aesthetic Resolution: Resolve color using data mapping or fallback
                let fill = self.resolve_color_from_value(
                    color_norms.as_ref().map(|n| n[i].unwrap_or(f64::NAN)),
                    context,
                    &mark_config.color,
                );

                // 3. Text Content Resolution:
                // Prioritize data field from encoding, fallback to static mark text.
                let content = match &text_col {
                    Some(col) => col
                        .as_ref()
                        .ok()?
                        .get(i)
                        .to_string()
                        .unwrap_or_default()
                        .to_string(),
                    None => mark_config.text.clone(),
                };

                Some(TextConfig {
                    x: px as Precision,
                    y: py as Precision,
                    text: content,
                    font_size: mark_config.font_size as Precision,
                    font_family: mark_config.font_family.clone(),
                    color: fill,
                    text_anchor: mark_config.text_anchor.to_string(),
                    dominant_baseline: "middle".to_string(), // Common default for data point labels
                    font_weight: mark_config.font_weight.to_string(),
                    font_style: mark_config.font_style.to_string(),
                    opacity: mark_config.opacity as Precision,
                    angle: 0.0, // Data labels are horizontal by default
                })
            })
            .collect();

        // --- STEP 4: SEQUENTIAL DRAW DISPATCH ---
        // Dispatch draw calls to the backend in deterministic data order.
        for config in render_configs {
            backend.draw_text(config)?;
        }

        Ok(())
    }
}

impl Chart<MarkText> {
    /// Re-using the optimized color resolution logic.
    fn resolve_color_from_value(
        &self,
        val: Option<f64>,
        context: &PanelContext,
        fallback: &SingleColor,
    ) -> SingleColor {
        crate::render::resolve_color(val, context, fallback)
    }
}
