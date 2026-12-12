//! Bar geometry: one rectangle per row, from a baseline or a floating span.
//!
//! Each row becomes a rectangle in data space. Normally it grows from zero
//! (`y` is the top); when the encoding carries a `y2` bound the rectangle
//! *floats* between the two values instead — how a candlestick body and a
//! waterfall step are drawn. The side-by-side offset comes from
//! [`Position`], using the `sub_idx` / `groups_count` columns prepared by
//! [`Chart::transform_bar_data`](crate::chart::Chart).

use crate::Precision;
use crate::TEMP_SUFFIX;
use crate::chart::Chart;
use crate::core::context::PanelContext;
use crate::core::layer::{MarkRenderer, PathConfig, PathTopology, RenderBackend, TextConfig};
use crate::core::semantic::Element;
use crate::encode::y::StackMode;
use crate::error::ChartonError;
use crate::mark::bar::MarkBar;
use crate::position::Position;
use crate::scale::mapper::VisualMapper;
use crate::visual::color::SingleColor;
use std::collections::HashMap;

impl MarkRenderer for Chart<MarkBar> {
    fn render_marks(
        &self,
        backend: &mut dyn RenderBackend,
        context: &PanelContext,
    ) -> Result<(), ChartonError> {
        let ds = &self.data;
        let row_count = ds.height();
        if row_count == 0 {
            return Ok(());
        }

        let mark_config = self
            .mark
            .as_ref()
            .ok_or_else(|| ChartonError::Mark("MarkBar configuration is missing".into()))?;

        // --- STEP 1: Encoding & Scales ---
        let x_enc = self
            .encoding
            .x
            .as_ref()
            .ok_or(ChartonError::Encoding("X missing".into()))?;
        let y_enc = self
            .encoding
            .y
            .as_ref()
            .ok_or(ChartonError::Encoding("Y missing".into()))?;

        let x_scale = context.coord.get_x_scale();
        let y_scale = context.coord.get_y_scale();

        // A secondary `y2` makes the bar float between two values; it cannot be
        // stacked on top of its neighbours at the same time.
        let is_pie_mode = x_enc.field.is_empty();
        let hints = context.coord.layout_hints();
        let is_polar = hints.needs_interpolation;
        let needs_nightingale_sqrt = is_polar && !is_pie_mode;

        // --- STEP 2: Layout Context ---
        // Access helper columns injected by transform_bar_data
        let sub_indices = ds.column(&format!("{}_sub_idx", TEMP_SUFFIX))?.to_f64_vec();
        let group_counts = ds
            .column(&format!("{}_groups_count", TEMP_SUFFIX))?
            .to_f64_vec();
        let y_values = ds.column(&y_enc.field)?.to_f64_vec();
        let y2_values = self
            .encoding
            .y2
            .as_ref()
            .map(|e| ds.column(&e.field).map(|c| c.to_f64_vec()))
            .transpose()?;
        let is_stacked = y_enc.stack != StackMode::None && y2_values.is_none();
        let x_norms = x_scale
            .scale_type()
            .normalize_column(x_scale, ds.column(&x_enc.field)?);

        // For stacking, we still need an accumulator.
        // Because of the Cartesian Product order, we can map X labels to indices reliably.
        let x_uniques = ds.column(&x_enc.field)?.unique_values();
        let mut x_idx_map = HashMap::with_capacity(x_uniques.len());
        for (i, val) in x_uniques.iter().enumerate() {
            x_idx_map.insert(val.as_str(), i);
        }
        let mut stack_acc = vec![0.0; x_uniques.len()];

        // Visual Parameters
        let eff_width = mark_config.width.unwrap_or(hints.default_bar_width);
        let eff_spacing = mark_config.spacing.unwrap_or(hints.default_bar_spacing);
        let eff_span = mark_config.span.unwrap_or(hints.default_bar_span);
        let unit_step_norm = (x_scale.normalize(1.0) - x_scale.normalize(0.0)).abs();

        // Color Mapping
        let color_norms = context.spec.aesthetics.color.as_ref().map(|c| {
            c.scale_impl
                .scale_type()
                .normalize_column(c.scale_impl.as_ref(), ds.column(&c.field).unwrap())
        });

        // A grouped bar belongs to a series, but bars are drawn as a flat stream
        // (re-grouping them would change the draw order, and with it the visual
        // stacking). The series therefore travels on the element itself.
        let series_field = context
            .spec
            .aesthetics
            .color
            .as_ref()
            .filter(|m| {
                m.scale_impl
                    .mapper()
                    .is_some_and(|v| matches!(v, VisualMapper::DiscreteColor { .. }))
            })
            .map(|m| m.field.clone());

        let global_total = if is_pie_mode {
            y_values.iter().sum::<f64>().max(1.0)
        } else {
            1.0
        };

        // --- STEP 3: Linear Rendering Loop ---
        // No more group_by! We process rows as a flat stream.
        for idx in 0..row_count {
            let y_val = y_values[idx];
            let x_str = ds
                .get(&x_enc.field, idx)
                .to_string()
                .unwrap_or_else(|| "null".to_string());
            let sub_idx = sub_indices[idx];
            let n_groups = group_counts[idx];

            // A: Resolve Y-Bounds
            let (y_low_n, y_high_n) = if let Some(y2_vals) = &y2_values {
                // Floating bar: span the two bounds (in either order).
                let a = y_scale.normalize(y_val);
                let b = y_scale.normalize(y2_vals[idx]);
                (a.min(b), a.max(b))
            } else if is_stacked {
                let x_pos = *x_idx_map.get(x_str.as_str()).unwrap_or(&0);
                let start = stack_acc[x_pos];
                let end = start + y_val;
                stack_acc[x_pos] = end;

                if needs_nightingale_sqrt {
                    (
                        y_scale.normalize(start).sqrt(),
                        y_scale.normalize(end).sqrt(),
                    )
                } else {
                    (y_scale.normalize(start), y_scale.normalize(end))
                }
            } else {
                let n_val = y_scale.normalize(y_val);
                (
                    y_scale.normalize(0.0),
                    if needs_nightingale_sqrt {
                        n_val.sqrt()
                    } else {
                        n_val
                    },
                )
            };

            // B: Resolve X-Position using Helper Columns
            let position = Position::Dodge {
                spacing: eff_spacing,
            };
            let bar_width_data = if is_stacked || n_groups <= 1.0 {
                eff_width.min(eff_span)
            } else {
                // The position stage owns the side-by-side layout. Bars do not
                // cap their dodged width, so `max_width` is unbounded here.
                position.item_width(n_groups, eff_span, f64::INFINITY)
            };

            let bar_width_norm = bar_width_data * unit_step_norm;

            let (offset_norm, final_bar_width_norm) = if is_polar && !is_pie_mode && !is_stacked {
                (0.0, eff_span * unit_step_norm) // Rose overlay mode
            } else if !is_stacked && n_groups > 1.0 {
                // Category-step shift converted to pixels.
                let offset = position.offset(sub_idx, n_groups, bar_width_data) * unit_step_norm;
                (offset, bar_width_norm)
            } else {
                (0.0, bar_width_norm)
            };

            let x_tick_n = x_norms[idx].unwrap_or(0.0);
            let x_center_n = x_tick_n + offset_norm;
            let left_n = x_center_n - final_bar_width_norm / 2.0;
            let right_n = x_center_n + final_bar_width_norm / 2.0;

            // C: Geometric Construction (Same as before)
            let rect_path = if is_pie_mode {
                vec![
                    (y_low_n, left_n),
                    (y_low_n, right_n),
                    (y_high_n, right_n),
                    (y_high_n, left_n),
                ]
            } else {
                vec![
                    (left_n, y_low_n),
                    (left_n, y_high_n),
                    (right_n, y_high_n),
                    (right_n, y_low_n),
                ]
            };

            // Transform to pixels
            let pixel_points: Vec<(Precision, Precision)> = if hints.needs_interpolation {
                context
                    .transform_path(&rect_path, true)
                    .into_iter()
                    .map(|(px, py)| (px as Precision, py as Precision))
                    .collect()
            } else {
                rect_path
                    .iter()
                    .map(|&(nx, ny)| {
                        let (px, py) = context.coord.transform(nx, ny, &context.panel);
                        (px as Precision, py as Precision)
                    })
                    .collect()
            };

            // D: Drawing. Each bar stands for one category: annotate it with
            // that category so `[data-value="2020"]` can address it.
            let series_label = series_field
                .as_ref()
                .and_then(|field| ds.get(field, idx).to_string());
            backend.begin_element(Element::new(&x_str).with_series(series_label.as_deref()));

            let color_val = color_norms.as_ref().map(|cn| cn[idx].unwrap_or(f64::NAN));
            let final_color = self.resolve_color_from_value(color_val, context, &mark_config.color);

            backend.draw_path(PathConfig {
                fill: final_color,
                stroke: mark_config.stroke.unwrap_or(hints.default_bar_stroke),
                stroke_width: mark_config
                    .stroke_width
                    .unwrap_or(hints.default_bar_stroke_width)
                    as Precision,
                opacity: mark_config.opacity as Precision,
                dash: vec![],                    // Solid line by default
                topology: PathTopology::Complex, // Use Stencil-and-cover algorithm when using WGPU
                ..PathConfig::new(pixel_points)
            });

            // E: Labels for Pie
            if is_pie_mode {
                self.render_pie_label(
                    y_val,
                    global_total,
                    y_low_n,
                    y_high_n,
                    left_n,
                    right_n,
                    y_enc.normalize,
                    context,
                    backend,
                    mark_config.opacity as Precision,
                )?;
            }

            backend.end_element();
        }

        Ok(())
    }
}

impl Chart<MarkBar> {
    fn resolve_color_from_value(
        &self,
        val: Option<f64>,
        context: &PanelContext,
        fallback: &SingleColor,
    ) -> SingleColor {
        crate::render::resolve_color(val, context, fallback)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_pie_label(
        &self,
        y_val: f64,
        total: f64,
        y_low_n: f64,
        y_high_n: f64,
        left_n: f64,
        right_n: f64,
        is_normalized: bool,
        context: &PanelContext,
        backend: &mut dyn RenderBackend,
        opacity: f32,
    ) -> Result<(), ChartonError> {
        let percentage = if is_normalized {
            y_val * 100.0
        } else {
            (y_val / total) * 100.0
        };

        if percentage > 3.0 {
            let label_text = format!("{:.1}%", percentage);
            let mid_angle_n = (y_low_n + y_high_n) / 2.0;
            let mid_radius_n = (left_n + right_n) / 2.0;
            let (lx, ly) = context
                .coord
                .transform(mid_angle_n, mid_radius_n, &context.panel);
            let theme = &context.spec.theme;

            backend.draw_text(TextConfig {
                x: lx as Precision,
                y: ly as Precision,
                text: label_text,
                font_size: (theme.tick_label_size - 1.0) as Precision,
                font_family: theme.tick_label_family.clone(),
                color: SingleColor::literal("white"),
                text_anchor: "middle".into(),
                dominant_baseline: "middle".into(),
                font_weight: "bold".into(),
                font_style: "normal".to_string(),
                opacity: opacity as Precision,
                angle: 0.0,
            })?;
        }

        Ok(())
    }
}
