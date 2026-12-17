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
use crate::core::layer::{
    MarkRenderer, PathConfig, PathTopology, RectConfig, RectPlacement, RenderBackend, TextConfig,
};
use crate::core::semantic::Element;
use crate::encode::y::StackMode;
use crate::error::ChartonError;
use crate::mark::bar::MarkBar;
use crate::position::Position;
use crate::render::run_emitter::{RectRunEmitter, ShapeStyle};
use crate::scale::mapper::VisualMapper;
use crate::visual::color::SingleColor;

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

        // For stacking, we still need an accumulator. The transformed bar table
        // stores one row per x category, so the category code is the x index.
        let x_categories = ds.column(&x_enc.field)?.category_codes_dropping_missing();
        let mut stack_acc = vec![0.0; x_categories.labels.len()];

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

        // Element labels borrow from the category lists for the whole loop so a
        // rectangle run can carry per-bar identities without allocating one
        // string per bar inside the draw loop.
        let series_labels: Option<Vec<Option<String>>> = series_field.as_ref().map(|field| {
            (0..row_count)
                .map(|idx| ds.get(field, idx).to_string())
                .collect()
        });
        let mut rect_emitter: RectRunEmitter<'_> = RectRunEmitter::new();

        // Draw rows in their original order so overlapping bars keep their
        // z-order.
        for idx in 0..row_count {
            let y_val = y_values[idx];
            let x_code = x_categories.codes[idx];
            let x_str = if x_code == u32::MAX {
                "null"
            } else {
                x_categories.labels[x_code as usize].as_str()
            };
            let sub_idx = sub_indices[idx];
            let n_groups = group_counts[idx];

            // Resolve the bar's vertical span in normalized coordinates.
            let (y_low_n, y_high_n) = if let Some(y2_vals) = &y2_values {
                // Floating bar: span the two bounds (in either order).
                let a = y_scale.normalize(y_val);
                let b = y_scale.normalize(y2_vals[idx]);
                (a.min(b), a.max(b))
            } else if is_stacked {
                let x_pos = if x_code == u32::MAX {
                    0
                } else {
                    x_code as usize
                };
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

            // Resolve the bar's horizontal lane and width.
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

            let series_label = series_labels
                .as_ref()
                .and_then(|labels| labels[idx].as_deref());
            let element = Element::new(x_str).with_series(series_label);

            let color_val = color_norms.as_ref().map(|cn| cn[idx].unwrap_or(f64::NAN));
            let final_color = crate::render::resolve_color(color_val, context, &mark_config.color);
            let stroke = mark_config.stroke.unwrap_or(hints.default_bar_stroke);
            let stroke_width = mark_config
                .stroke_width
                .unwrap_or(hints.default_bar_stroke_width)
                as Precision;
            let opacity = mark_config.opacity as Precision;
            let style = ShapeStyle::new(final_color, stroke, stroke_width, opacity);

            if hints.needs_interpolation || is_pie_mode {
                // Path-based geometry and pie labels need their own element
                // scope, so flush the pending rectangle run first to keep the
                // drawing order unchanged.
                rect_emitter.flush(backend);
                backend.begin_element(element);
                if hints.needs_interpolation {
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
                    let pixel_points: Vec<(Precision, Precision)> = context
                        .transform_path(&rect_path, true)
                        .into_iter()
                        .map(|(px, py)| (px as Precision, py as Precision))
                        .collect();
                    backend.draw_path(PathConfig {
                        fill: final_color,
                        stroke,
                        stroke_width,
                        opacity,
                        dash: vec![],
                        topology: PathTopology::Complex,
                        ..PathConfig::new(pixel_points)
                    });
                } else {
                    let (x1, y1) = context.coord.transform(left_n, y_low_n, &context.panel);
                    let (x2, y2) = context.coord.transform(right_n, y_high_n, &context.panel);
                    backend.draw_rect(RectConfig {
                        x: x1.min(x2) as Precision,
                        y: y1.min(y2) as Precision,
                        width: (x1 - x2).abs() as Precision,
                        height: (y1 - y2).abs() as Precision,
                        fill: final_color,
                        stroke,
                        stroke_width,
                        opacity,
                    });
                }

                // Pie charts print percentage labels inside each slice.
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
                        opacity,
                    )?;
                }

                backend.end_element();
            } else {
                let (x1, y1) = context.coord.transform(left_n, y_low_n, &context.panel);
                let (x2, y2) = context.coord.transform(right_n, y_high_n, &context.panel);
                rect_emitter.push(
                    backend,
                    style,
                    RectPlacement {
                        x: x1.min(x2) as Precision,
                        y: y1.min(y2) as Precision,
                        width: (x1 - x2).abs() as Precision,
                        height: (y1 - y2).abs() as Precision,
                    },
                    Some(element),
                );
            }
        }
        rect_emitter.flush(backend);

        Ok(())
    }
}

impl Chart<MarkBar> {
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
