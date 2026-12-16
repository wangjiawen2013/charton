use crate::chart::Chart;
use crate::core::data::{ColumnVector, RowAccessor};
use crate::error::ChartonError;
use crate::mark::Mark;

impl<T: Mark> Chart<T> {
    /// Adds a column whose value is computed from each row. `None` marks a
    /// missing value.
    pub fn transform_calculate<F>(mut self, as_name: &str, f: F) -> Result<Self, ChartonError>
    where
        F: Fn(RowAccessor) -> Option<f64> + Sync + Send,
    {
        let row_count = self.data.height();
        if row_count == 0 {
            return Ok(self);
        }

        let ds_ref = &self.data;

        let results: Vec<Option<f64>> = (0..row_count)
            .map(|i| f(RowAccessor::new(ds_ref, i)))
            .collect();

        let mut data = Vec::with_capacity(row_count);
        let mut validity_mask = Vec::with_capacity(row_count);
        let mut has_nulls = false;

        for res in results {
            match res {
                Some(v) => {
                    data.push(v);
                    validity_mask.push(1u8);
                }
                None => {
                    data.push(f64::NAN);
                    validity_mask.push(0u8);
                    has_nulls = true;
                }
            }
        }

        self.data.add_column(
            as_name,
            ColumnVector::Float64 {
                data,
                validity: if has_nulls { Some(validity_mask) } else { None },
            },
        )?;

        Ok(self)
    }
}
