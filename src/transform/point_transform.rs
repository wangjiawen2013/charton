use crate::TEMP_SUFFIX;
use crate::chart::Chart;
use crate::core::data::ColumnVector;
use crate::error::ChartonError;
use crate::mark::Mark;
use crate::scale::Scale;
use std::collections::HashMap;

impl<T: Mark> Chart<T> {
    /// Adds the lane columns a categorical point layout needs: each point's
    /// group number, the number of groups in its category, and a running count
    /// of nearby points. Continuous x axes need none of these.
    pub(crate) fn transform_point_data(mut self) -> Result<Self, ChartonError> {
        let x_enc = self.encoding.x.as_ref().ok_or_else(|| {
            ChartonError::Encoding("X encoding is required for transformation".into())
        })?;

        let x_field = &x_enc.field;

        let x_scale_type = x_enc.scale_type.as_ref().ok_or_else(|| {
            ChartonError::Internal(
                "Scale type must be resolved prior to data transformation".into(),
            )
        })?;

        if matches!(x_scale_type, Scale::Linear | Scale::Log | Scale::Temporal) {
            return Ok(self);
        }

        let color_field = match &self.encoding.color {
            Some(c) => &c.field,
            None => return Ok(self),
        };

        if color_field == x_field {
            return Ok(self);
        }

        let x_col = self.data.column(x_field)?;
        let color_col = self.data.column(color_field)?;

        let x_categories = x_col.category_codes_dropping_missing();
        let color_categories = color_col.category_codes_with_missing();
        let missing_x_code = x_categories
            .labels
            .iter()
            .position(|label| label == "null")
            .map_or(x_categories.labels.len() as u32, |index| index as u32);

        let row_count = self.data.height();
        let total_groups = color_categories.labels.len() as f64;

        let mut final_sub_idx = Vec::with_capacity(row_count);
        let mut final_groups_count = Vec::with_capacity(row_count);
        let mut final_swarm_idx = Vec::with_capacity(row_count);

        let mut group_counters: HashMap<(u32, u32), usize> = HashMap::new();

        for i in 0..row_count {
            let x_code = match x_categories.codes[i] {
                u32::MAX => missing_x_code,
                code => code,
            };
            let c_idx = color_categories.codes[i];

            final_sub_idx.push(c_idx as f64);

            final_groups_count.push(total_groups);

            let b_idx = group_counters.entry((x_code, c_idx)).or_insert(0);
            final_swarm_idx.push(*b_idx as f64);
            *b_idx += 1;
        }

        self.data.add_column(
            format!("{}_sub_idx", TEMP_SUFFIX),
            ColumnVector::Float64 {
                data: final_sub_idx,
                validity: None,
            },
        )?;
        self.data.add_column(
            format!("{}_groups_count", TEMP_SUFFIX),
            ColumnVector::Float64 {
                data: final_groups_count,
                validity: None,
            },
        )?;
        self.data.add_column(
            format!("{}_swarm_local_idx", TEMP_SUFFIX),
            ColumnVector::Float64 {
                data: final_swarm_idx,
                validity: None,
            },
        )?;

        Ok(self)
    }
}
