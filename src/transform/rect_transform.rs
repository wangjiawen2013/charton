use crate::chart::Chart;
use crate::core::data::{ColumnVector, Dataset};
use crate::error::ChartonError;
use crate::mark::Mark;
use crate::scale::Scale;
use crate::transform::bin_transform::BinEdges;
use std::collections::{HashMap, HashSet};

impl<T: Mark> Chart<T> {
    /// Handles grouping, binning, and aggregation for Rect/Heatmap marks.
    ///
    /// Key Behaviors:
    /// 1. **Sparse Data**: Does NOT fill missing (X, Y) combinations with 0.
    ///    Only coordinates present in the source data are generated.
    /// 2. **Stable Order**: Uses the dataset's internal discovery logic to ensure
    ///    categorical axes respect the data's natural order.
    /// 3. **Type Safety**: Binned continuous data is cast back to Float64 for proper scaling.
    pub(crate) fn transform_rect_data(mut self) -> Result<Self, ChartonError> {
        let x_enc = self
            .encoding
            .x
            .as_ref()
            .ok_or_else(|| ChartonError::Encoding("X encoding missing".into()))?;
        let y_enc = self
            .encoding
            .y
            .as_ref()
            .ok_or_else(|| ChartonError::Encoding("Y encoding missing".into()))?;
        let color_enc = self
            .encoding
            .color
            .as_ref()
            .ok_or_else(|| ChartonError::Encoding("Color encoding missing".into()))?;

        let x_col = self.data.column(&x_enc.field)?;
        let y_col = self.data.column(&y_enc.field)?;
        let color_col = self.data.column(&color_enc.field)?;

        // Determine if axes are discrete to decide between Categorical grouping or Binning
        let x_is_discrete = matches!(x_enc.scale_type.as_ref().unwrap(), Scale::Discrete);
        let y_is_discrete = matches!(y_enc.scale_type.as_ref().unwrap(), Scale::Discrete);

        // One binning convention for the whole engine; see `BinEdges`.
        let x_edges = if x_is_discrete {
            None
        } else {
            BinEdges::new(x_col, x_enc.bins.unwrap_or(10))
        };
        let y_edges = if y_is_discrete {
            None
        } else {
            BinEdges::new(y_col, y_enc.bins.unwrap_or(10))
        };

        let row_count = self.data.height();

        let (x_codes, x_labels) = match x_edges {
            Some(edges) => {
                let mut codes = vec![u32::MAX; row_count];
                let mut row = 0usize;
                x_col.for_each_f64(|value| {
                    if let Some(value) = value {
                        codes[row] = edges.index_of(value) as u32;
                    }
                    row += 1;
                });
                let labels = (0..edges.count())
                    .map(|index| edges.center_of(index).to_string())
                    .collect();
                (codes, labels)
            }
            None => {
                let map = x_col.category_codes_dropping_missing();
                (map.codes, map.labels)
            }
        };
        let (y_codes, y_labels) = match y_edges {
            Some(edges) => {
                let mut codes = vec![u32::MAX; row_count];
                let mut row = 0usize;
                y_col.for_each_f64(|value| {
                    if let Some(value) = value {
                        codes[row] = edges.index_of(value) as u32;
                    }
                    row += 1;
                });
                let labels = (0..edges.count())
                    .map(|index| edges.center_of(index).to_string())
                    .collect();
                (codes, labels)
            }
            None => {
                let map = y_col.category_codes_dropping_missing();
                (map.codes, map.labels)
            }
        };

        let mut groups: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
        let mut appearance_order: Vec<(u32, u32)> = Vec::new();
        let mut seen_coords = HashSet::new();

        for i in 0..row_count {
            // A missing x or y coordinate drops the cell (Vega-Lite/ggplot2),
            // rather than landing in the first bin or a "null" level.
            let (x_code, y_code) = (x_codes[i], y_codes[i]);
            if x_code == u32::MAX || y_code == u32::MAX {
                continue;
            }
            let coord = (x_code, y_code);
            if seen_coords.insert(coord) {
                appearance_order.push(coord);
            }
            groups.entry(coord).or_default().push(i);
        }

        let mut final_x = Vec::with_capacity(appearance_order.len());
        let mut final_y = Vec::with_capacity(appearance_order.len());
        let mut final_color = Vec::with_capacity(appearance_order.len());

        let agg_op = color_enc.aggregate;
        let color_values = color_col.to_f64_options();

        for coord in appearance_order {
            if let Some(indices) = groups.get(&coord) {
                let aggregated_val = agg_op.aggregate_selected(&color_values, indices);
                final_x.push(x_labels[coord.0 as usize].clone());
                final_y.push(y_labels[coord.1 as usize].clone());
                final_color.push(aggregated_val);
            }
        }

        let mut new_ds = Dataset::new();

        // Internal helper to cast string keys back to Float64 for numeric/binned scales
        let cast_vec = |labels: Vec<String>, is_discrete: bool, binned: bool| -> ColumnVector {
            if !is_discrete || binned {
                let data = labels
                    .iter()
                    .map(|s| s.parse::<f64>().unwrap_or(0.0))
                    .collect();
                // Migrated to Float64 variant with validity: None
                ColumnVector::Float64 {
                    data,
                    validity: None,
                }
            } else {
                ColumnVector::String {
                    data: labels,
                    validity: None,
                }
            }
        };

        new_ds.add_column(
            &x_enc.field,
            cast_vec(final_x, x_is_discrete, x_edges.is_some()),
        )?;
        new_ds.add_column(
            &y_enc.field,
            cast_vec(final_y, y_is_discrete, y_edges.is_some()),
        )?;

        // The color column is always numeric (f64) after aggregation.
        // Migrated to Float64 variant.
        new_ds.add_column(
            &color_enc.field,
            ColumnVector::Float64 {
                data: final_color,
                validity: None,
            },
        )?;

        self.data = new_ds;
        Ok(self)
    }
}
