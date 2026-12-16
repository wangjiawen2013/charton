//! Bar layout: aggregate the rows, then decide each bar's lane and span.
//!
//! `transform_bar_data` prepares the table the bar renderer draws. It:
//!
//! 1. aggregates `y` per `(x, colour)` cell (a sum by default);
//! 2. solves the side-by-side lanes — how many bars share a category and which
//!    lane each row occupies — into the `sub_idx` / `groups_count` columns;
//! 3. carries a secondary `y2` measure through, so a bar can *float* between
//!    `y` and `y2` (a candlestick body, a waterfall step) instead of growing
//!    from zero. With `y2` present, colour is an attribute, not a lane: there is
//!    no Cartesian product and no dodging.
//!
//! The lane *arithmetic* lives in [`crate::position::Position`]; this transform
//! only decides which lane each row belongs to.

use crate::TEMP_SUFFIX;
use crate::chart::Chart;
use crate::core::data::{ColumnVector, Dataset};
use crate::encode::y::StackMode;
use crate::error::ChartonError;
use crate::mark::Mark;
use std::collections::HashMap;

impl<T: Mark> Chart<T> {
    /// Aggregates, lays out the lanes and carries the floating `y2` bound.
    pub(crate) fn transform_bar_data(mut self) -> Result<Self, ChartonError> {
        let y_enc = self
            .encoding
            .y
            .as_mut()
            .ok_or_else(|| ChartonError::Encoding("Y encoding missing".into()))?;
        let agg_op = y_enc.aggregate;
        let x_enc = self
            .encoding
            .x
            .as_ref()
            .ok_or_else(|| ChartonError::Encoding("X encoding missing".into()))?;
        let color_enc_opt = self.encoding.color.as_ref();

        let mut x_field = x_enc.field.clone();
        let y_field = y_enc.field.clone();
        // A secondary measure turns the bar into a *floating* bar spanning
        // `y → y2` (a candlestick body, a waterfall step) instead of growing
        // from the baseline.
        let y2_field = self.encoding.y2.as_ref().map(|e| e.field.clone());

        // Check for Pie mode (empty X field)
        let is_pie = x_field.is_empty();
        if is_pie {
            y_enc.stack = StackMode::Stacked;
            x_field = format!("{}_virtual_root__", TEMP_SUFFIX);
        }

        let color_field = color_enc_opt.map(|ce| &ce.field);
        let has_grouping_color = if let Some(cf) = color_field {
            cf != &x_field
        } else {
            false
        };

        // Capture prototypes for categorical restoration. Only the type metadata
        // is copied, never the row data. Both columns are resolved here, once:
        // looking a field up by name inside the loop would hash the name on
        // every row.
        let x_col = if is_pie {
            None
        } else {
            Some(self.data.column(&x_field)?)
        };
        let x_col_proto = x_col.as_ref().map(|col| col.type_prototype());
        let c_col = match color_field {
            Some(cf) if has_grouping_color => Some(self.data.column(cf)?),
            _ => None,
        };
        let c_col_proto = c_col.as_ref().map(|col| col.type_prototype());

        let row_count = self.data.height();
        let (x_codes, x_labels) = if is_pie {
            (vec![0u32; row_count], vec!["all".to_string()])
        } else {
            let map = x_col
                .as_ref()
                .expect("non-pie bar has an x column")
                .category_codes_dropping_missing();
            (map.codes, map.labels)
        };
        let (c_codes, c_labels) = match (&c_col, has_grouping_color) {
            (Some(col), true) => {
                let map = col.category_codes_with_missing();
                (Some(map.codes), map.labels)
            }
            _ => (None, Vec::new()),
        };

        let mut group_map: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
        for i in 0..row_count {
            // Positional x drops a missing row; colour keeps it as the reserved
            // grey "NA" level so no valid observation is lost.
            let x_code = x_codes[i];
            if x_code == u32::MAX {
                continue;
            }
            let c_code = c_codes.as_ref().map_or(0, |codes| codes[i]);
            group_map.entry((x_code, c_code)).or_default().push(i);
        }

        let y_col = self.data.column(&y_field)?;
        let y_values = y_col.to_f64_options();
        let mut lookup: HashMap<(u32, u32), f64> = group_map
            .iter()
            .map(|(key, indices)| (*key, agg_op.aggregate_selected(&y_values, indices)))
            .collect();

        // Aggregate the secondary measure over the same cells, without the
        // stacking/normalisation that applies to the primary one.
        let y2_lookup = if let Some(field) = &y2_field {
            let col = self.data.column(field)?;
            let values = col.to_f64_options();
            Some(
                group_map
                    .iter()
                    .map(|(key, indices)| (*key, agg_op.aggregate_selected(&values, indices)))
                    .collect::<HashMap<_, _>>(),
            )
        } else {
            None
        };

        if y_enc.normalize || y_enc.stack == StackMode::Normalize {
            let mut x_sums = vec![0.0_f64; x_labels.len()];
            for ((x, _), value) in &lookup {
                x_sums[*x as usize] += *value;
            }
            for ((x, _), value) in lookup.iter_mut() {
                let sum = x_sums[*x as usize];
                *value = if sum != 0.0 { *value / sum } else { 0.0 };
            }
        }

        let mut final_x = Vec::new();
        let mut final_y = Vec::new();
        let mut final_y2 = Vec::new();
        let mut final_color = Vec::new();
        // Lane helpers. A normal grouped bar dodges inside its category; a
        // floating bar is alone, so it always reports one lane.
        let mut f_groups_count = Vec::new();
        let mut f_sub_idx = Vec::new();

        let floating = y2_field.is_some();
        let y2_of = |key: &(u32, u32)| match &y2_lookup {
            Some(map) => map.get(key).copied().unwrap_or(f64::NAN),
            None => f64::NAN,
        };

        if floating {
            // A floating bar spans `y` to `y2` on one row. Colour stays an
            // attribute of that row, so there is no dodging.
            if has_grouping_color {
                for (x_idx, x) in x_labels.iter().enumerate() {
                    for (c_idx, c) in c_labels.iter().enumerate() {
                        let key = (x_idx as u32, c_idx as u32);
                        if let Some(val) = lookup.get(&key).copied() {
                            final_x.push(x.clone());
                            final_y.push(val);
                            final_y2.push(y2_of(&key));
                            final_color.push(c.clone());
                            f_groups_count.push(1.0);
                            f_sub_idx.push(0.0);
                        }
                    }
                }
            } else {
                for (x_idx, x) in x_labels.iter().enumerate() {
                    let key = (x_idx as u32, 0);
                    if let Some(val) = lookup.get(&key).copied() {
                        final_x.push(x.clone());
                        final_y.push(val);
                        final_y2.push(y2_of(&key));
                        f_groups_count.push(1.0);
                        f_sub_idx.push(0.0);
                    }
                }
            }
        } else if has_grouping_color {
            for (x_idx, x) in x_labels.iter().enumerate() {
                for (j, c) in c_labels.iter().enumerate() {
                    let key = (x_idx as u32, j as u32);
                    let val = lookup.get(&key).copied().unwrap_or(0.0);
                    final_x.push(x.clone());
                    final_color.push(c.clone());
                    final_y.push(val);
                    final_y2.push(y2_of(&key));
                    f_groups_count.push(c_labels.len() as f64);
                    f_sub_idx.push(j as f64);
                }
            }
        } else {
            for (x_idx, x) in x_labels.iter().enumerate() {
                let key = (x_idx as u32, 0);
                let val = lookup.get(&key).copied().unwrap_or(0.0);
                final_x.push(x.clone());
                final_y.push(val);
                final_y2.push(y2_of(&key));
                f_groups_count.push(1.0);
                f_sub_idx.push(0.0);
            }
        }

        let mut new_ds = Dataset::new();

        // X column, keeping its original categorical type when it had one.
        if is_pie {
            new_ds.add_column(
                "",
                ColumnVector::String {
                    data: final_x,
                    validity: None,
                },
            )?;
        } else {
            let x_cv = match x_col_proto {
                Some(ColumnVector::Categorical { values, .. }) => {
                    let val_map: HashMap<&str, u32> = values
                        .iter()
                        .enumerate()
                        .map(|(idx, s)| (s.as_str(), idx as u32))
                        .collect();
                    let keys = final_x
                        .iter()
                        .map(|s| *val_map.get(s.as_str()).unwrap_or(&0))
                        .collect();
                    ColumnVector::Categorical {
                        keys,
                        values,
                        validity: None,
                    }
                }
                _ => ColumnVector::String {
                    data: final_x,
                    validity: None,
                },
            };
            new_ds.add_column(&x_field, x_cv)?;
        }

        // Colour column, also keeping a categorical type when present.
        if has_grouping_color {
            let c_cv = match c_col_proto {
                Some(ColumnVector::Categorical { values, .. }) => {
                    let val_map: HashMap<&str, u32> = values
                        .iter()
                        .enumerate()
                        .map(|(idx, s)| (s.as_str(), idx as u32))
                        .collect();
                    let keys = final_color
                        .iter()
                        .map(|s| *val_map.get(s.as_str()).unwrap_or(&0))
                        .collect();
                    ColumnVector::Categorical {
                        keys,
                        values,
                        validity: None,
                    }
                }
                _ => ColumnVector::String {
                    data: final_color,
                    validity: None,
                },
            };
            new_ds.add_column(color_field.unwrap(), c_cv)?;
        }

        // Y values are always floats after aggregation.
        new_ds.add_column(
            &y_field,
            ColumnVector::Float64 {
                data: final_y,
                validity: None,
            },
        )?;

        // A floating bar keeps its secondary bound so the renderer can span it.
        if let Some(field) = &y2_field {
            new_ds.add_column(
                field,
                ColumnVector::Float64 {
                    data: final_y2,
                    validity: None,
                },
            )?;
        }

        // Lane helpers used by the renderer.
        new_ds.add_column(
            format!("{}_groups_count", TEMP_SUFFIX),
            ColumnVector::Float64 {
                data: f_groups_count,
                validity: None,
            },
        )?;
        new_ds.add_column(
            format!("{}_sub_idx", TEMP_SUFFIX),
            ColumnVector::Float64 {
                data: f_sub_idx,
                validity: None,
            },
        )?;

        self.data = new_ds;
        Ok(self)
    }
}
