use crate::TEMP_SUFFIX;
use crate::chart::Chart;
use crate::core::data::{ColumnVector, Dataset, MISSING_CATEGORY};
use crate::core::utils::IntoParallelizable;
use crate::error::ChartonError;
use crate::mark::Mark;
use std::collections::HashMap;

#[cfg(feature = "parallel")]
use rayon::prelude::*;

impl<T: Mark> Chart<T> {
    #[allow(clippy::type_complexity)]
    pub(crate) fn transform_errorbar_data(mut self) -> Result<Self, ChartonError> {
        // --- STEP 1: Extract Encoding Context ---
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

        // --- STEP 2: Unified Grouping ---
        let mut group_map: HashMap<(String, Option<String>), Vec<usize>> = HashMap::new();
        let x_col = self.data.column(x_field)?;
        let y_col = self.data.column(y_field)?;

        let row_count = self.data.height();
        for i in 0..row_count {
            // Positional x drops a missing row; colour keeps it as the reserved
            // grey "NA" level so no valid observation is lost.
            let Some(x_val) = x_col.get(i).to_string() else {
                continue;
            };
            let c_val = if group_by_color {
                color_field.map(|cf| {
                    self.data
                        .get(cf, i)
                        .to_string()
                        .unwrap_or_else(|| MISSING_CATEGORY.to_string())
                })
            } else {
                None
            };
            group_map.entry((x_val, c_val)).or_default().push(i);
        }

        // --- STEP 3: Parallel Aggregation ---
        let groups: Vec<((String, Option<String>), Vec<usize>)> = group_map.into_iter().collect();

        let aggregated_results: Vec<((String, Option<String>), (f64, f64, f64))> = groups
            .maybe_into_par_iter()
            .map(|(key, indices)| {
                let mut sum = 0.0;
                let mut valid_count = 0;
                let mut vals = Vec::with_capacity(indices.len());

                for idx in indices {
                    if let Some(v) = y_col.get(idx).to_f64() {
                        sum += v;
                        vals.push(v);
                        valid_count += 1;
                    }
                }

                if valid_count == 0 {
                    return (key, (f64::NAN, f64::NAN, f64::NAN));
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

                (key, (mean, mean - std, mean + std))
            })
            .collect();

        // --- STEP 4: Cartesian Product & Gap Filling ---
        let lookup: HashMap<(String, Option<String>), (f64, f64, f64)> =
            aggregated_results.into_iter().collect();

        let x_uniques = self.data.column(x_field)?.unique_values();
        let c_uniques = if group_by_color {
            self.data
                .column(color_field.unwrap())?
                .labels_with_missing()
        } else {
            vec![]
        };

        let mut final_x = Vec::new();
        let mut final_y = Vec::new();
        let mut final_ymin = Vec::new();
        let mut final_ymax = Vec::new();
        let mut final_color = Vec::new();
        let mut final_sub_idx = Vec::new();
        let mut final_groups_count = Vec::new();

        let total_groups = if group_by_color { c_uniques.len() } else { 1 } as f64;

        for x in &x_uniques {
            if group_by_color {
                for (c_idx, c) in c_uniques.iter().enumerate() {
                    let key = (x.clone(), Some(c.clone()));
                    let stats = lookup
                        .get(&key)
                        .cloned()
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
                let key = (x.clone(), None);
                let stats = lookup
                    .get(&key)
                    .cloned()
                    .unwrap_or((f64::NAN, f64::NAN, f64::NAN));

                final_x.push(x.clone());
                final_y.push(stats.0);
                final_ymin.push(stats.1);
                final_ymax.push(stats.2);
                final_sub_idx.push(0.0);
                final_groups_count.push(1.0);
            }
        }

        // --- STEP 5: Rebuild Dataset ---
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
