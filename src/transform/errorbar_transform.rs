use crate::TEMP_SUFFIX;
use crate::chart::Chart;
use crate::core::data::{ColumnVector, Dataset};
use crate::error::ChartonError;
use crate::mark::Mark;
use std::collections::HashMap;

impl<T: Mark> Chart<T> {
    #[allow(clippy::type_complexity)]
    pub(crate) fn transform_errorbar_data(mut self) -> Result<Self, ChartonError> {
        let x_field = &self.encoding.x.as_ref().unwrap().field;
        let y_field = &self.encoding.y.as_ref().unwrap().field;
        let color_enc_opt = self.encoding.color.as_ref();

        // Standardized temporary column names for the error boundaries
        let y_min_col = format!("{}_{}_min", TEMP_SUFFIX, y_field);
        let y_max_col = format!("{}_{}_max", TEMP_SUFFIX, y_field);

        // Determine if we are grouping by Color (Aesthetics)
        let group_by_color = if let Some(ce) = color_enc_opt {
            &ce.field != x_field
        } else {
            false
        };
        let color_field = color_enc_opt.map(|ce| &ce.field);

        let x_col = self.data.column(x_field)?;
        let y_col = self.data.column(y_field)?;
        let x_categories = x_col.category_codes_dropping_missing();
        let color_categories = if group_by_color {
            color_field
                .map(|cf| self.data.column(cf).map(|col| col.category_codes_with_missing()))
                .transpose()?
        } else {
            None
        };
        let y_values = y_col.to_f64_options();

        let mut group_map: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
        let row_count = self.data.height();
        for i in 0..row_count {
            // Positional x drops a missing row; colour keeps it as the reserved
            // grey "NA" level so no valid observation is lost.
            let x_code = x_categories.codes[i];
            if x_code == u32::MAX {
                continue;
            }
            let c_code = color_categories.as_ref().map_or(0, |map| map.codes[i]);
            group_map.entry((x_code, c_code)).or_default().push(i);
        }

        let aggregated_results: HashMap<(u32, u32), (f64, f64, f64)> = group_map
            .iter()
            .map(|(key, indices)| {
                let mut sum = 0.0;
                let mut valid_count = 0;
                let mut vals = Vec::with_capacity(indices.len());

                for &idx in indices {
                    if let Some(v) = y_values[idx] {
                        sum += v;
                        vals.push(v);
                        valid_count += 1;
                    }
                }

                if valid_count == 0 {
                    return (*key, (f64::NAN, f64::NAN, f64::NAN));
                }

                let mean = sum / valid_count as f64;

                // Calculate Sample Standard Deviation (ddof=1)
                let std = if valid_count > 1 {
                    let variance = vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>()
                        / (valid_count - 1) as f64;
                    variance.sqrt()
                } else {
                    0.0
                };

                (*key, (mean, mean - std, mean + std))
            })
            .collect();

        let x_uniques = x_categories.labels;
        let c_uniques = color_categories
            .as_ref()
            .map(|map| map.labels.clone())
            .unwrap_or_default();

        let mut final_x = Vec::new();
        let mut final_y = Vec::new();
        let mut final_ymin = Vec::new();
        let mut final_ymax = Vec::new();
        let mut final_color = Vec::new();
        let mut final_sub_idx = Vec::new();
        let mut final_groups_count = Vec::new();

        let total_groups = if group_by_color { c_uniques.len() } else { 1 } as f64;

        for (x_idx, x) in x_uniques.iter().enumerate() {
            if group_by_color {
                for (c_idx, c) in c_uniques.iter().enumerate() {
                    let stats = aggregated_results
                        .get(&(x_idx as u32, c_idx as u32))
                        .copied()
                        .unwrap_or((f64::NAN, f64::NAN, f64::NAN));

                    final_x.push(x.clone());
                    final_color.push(c.clone());
                    final_y.push(stats.0);
                    final_ymin.push(stats.1);
                    final_ymax.push(stats.2);
                    final_sub_idx.push(c_idx as f64);
                    final_groups_count.push(total_groups);
                }
            } else {
                let stats = aggregated_results
                    .get(&(x_idx as u32, 0))
                    .copied()
                    .unwrap_or((f64::NAN, f64::NAN, f64::NAN));

                final_x.push(x.clone());
                final_y.push(stats.0);
                final_ymin.push(stats.1);
                final_ymax.push(stats.2);
                final_sub_idx.push(0.0);
                final_groups_count.push(1.0);
            }
        }

        let mut new_ds = Dataset::new();

        // 1. Add primary axis (X) as String (or preserve Categorical if necessary)
        new_ds.add_column(
            x_field,
            ColumnVector::String {
                data: final_x,
                validity: None,
            },
        )?;

        // 2. Add statistical Y columns using the new Float64 variant
        // Since gap filling uses f64::NAN, we don't necessarily need a validity mask here
        // unless your renderer strictly requires it for NANs.
        new_ds.add_column(
            y_field,
            ColumnVector::Float64 {
                data: final_y,
                validity: None,
            },
        )?;
        new_ds.add_column(
            &y_min_col,
            ColumnVector::Float64 {
                data: final_ymin,
                validity: None,
            },
        )?;
        new_ds.add_column(
            &y_max_col,
            ColumnVector::Float64 {
                data: final_ymax,
                validity: None,
            },
        )?;

        // 3. Add Color aesthetic column
        if group_by_color {
            new_ds.add_column(
                color_field.unwrap(),
                ColumnVector::String {
                    data: final_color,
                    validity: None,
                },
            )?;
        }

        // 4. Add Dodging helper columns (Updated to Float64)
        new_ds.add_column(
            format!("{}_sub_idx", TEMP_SUFFIX),
            ColumnVector::Float64 {
                data: final_sub_idx,
                validity: None,
            },
        )?;
        new_ds.add_column(
            format!("{}_groups_count", TEMP_SUFFIX),
            ColumnVector::Float64 {
                data: final_groups_count,
                validity: None,
            },
        )?;

        self.data = new_ds;
        Ok(self)
    }
}
