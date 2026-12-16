use crate::TEMP_SUFFIX;
use crate::chart::Chart;
use crate::core::data::{ColumnVector, Dataset};
use crate::error::ChartonError;
use crate::mark::Mark;
use crate::transform::bin_transform::BinEdges;

impl<T: Mark> Chart<T> {
    /// Bins the x values and counts how many fall into each bin.
    pub(crate) fn transform_histogram_data(mut self) -> Result<Self, ChartonError> {
        let x_enc = self
            .encoding
            .x
            .as_ref()
            .ok_or_else(|| ChartonError::Encoding("X missing".into()))?;
        let y_enc = self
            .encoding
            .y
            .as_ref()
            .ok_or_else(|| ChartonError::Encoding("Y missing".into()))?;
        let color_enc = self.encoding.color.as_ref();

        let bin_field = x_enc.field.clone();
        let count_field = y_enc.field.clone();
        let x_col = self.data.column(&bin_field)?;

        // One binning convention for the whole engine; see `BinEdges`.
        let edges = BinEdges::new(x_col, x_enc.bins.unwrap_or(10));
        let n_bins = edges.map_or(0, |edges| edges.count());

        // Group labels and a compact group number per row, or one default group.
        let (color_labels, color_codes) = match color_enc {
            Some(c_enc) => {
                let map = self
                    .data
                    .column(&c_enc.field)?
                    .category_codes_with_missing();
                (map.labels, Some(map.codes))
            }
            None => (vec![format!("{}_default", TEMP_SUFFIX)], None),
        };
        let group_count = color_labels.len();
        let mut counts = vec![0.0_f64; n_bins * group_count];

        if let Some(edges) = edges {
            let mut row = 0usize;
            x_col.for_each_f64(|value| {
                if let Some(value) = value {
                    let bin = edges.index_of(value);
                    let group = color_codes.as_ref().map_or(0, |codes| codes[row] as usize);
                    counts[bin * group_count + group] += 1.0;
                }
                row += 1;
            });
        }

        if y_enc.normalize {
            if color_enc.is_some() {
                for group in 0..group_count {
                    let total: f64 = (0..n_bins)
                        .map(|bin| counts[bin * group_count + group])
                        .sum();
                    if total > 0.0 {
                        for bin in 0..n_bins {
                            counts[bin * group_count + group] /= total;
                        }
                    }
                }
            } else {
                let total: f64 = counts.iter().sum();
                if total > 0.0 {
                    for count in &mut counts {
                        *count /= total;
                    }
                }
            }
        }

        let total_rows = n_bins * group_count;
        let mut final_x = Vec::with_capacity(total_rows);
        let mut final_y = Vec::with_capacity(total_rows);
        let mut final_color = Vec::with_capacity(if color_enc.is_some() { total_rows } else { 0 });

        for bin in 0..n_bins {
            let middle = edges.map_or(0.0, |edges| edges.center_of(bin));
            for (group, label) in color_labels.iter().enumerate() {
                final_x.push(middle);
                final_y.push(counts[bin * group_count + group]);
                if color_enc.is_some() {
                    final_color.push(label.clone());
                }
            }
        }

        let mut new_ds = Dataset::new();
        new_ds.add_column(
            &bin_field,
            ColumnVector::Float64 {
                data: final_x,
                validity: None,
            },
        )?;
        new_ds.add_column(
            &count_field,
            ColumnVector::Float64 {
                data: final_y,
                validity: None,
            },
        )?;

        if let Some(c_enc) = color_enc {
            new_ds.add_column(
                &c_enc.field,
                ColumnVector::String {
                    data: final_color,
                    validity: None,
                },
            )?;
        }

        self.data = new_ds;
        Ok(self)
    }
}
