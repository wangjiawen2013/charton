use crate::error::ChartonError;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use super::column::{AnyValue, ColumnVector, FromColumnVector};

/// The rows of a [`Dataset`] grouped by one or more facet fields.
///
/// Each group is keyed by the tuple of field values (in the order the fields
/// were supplied to [`Dataset::partition_by`]) and holds the row indices that
/// carry those values. Every row lands in exactly one group, and rows with a
/// null value are left out entirely.
///
/// This is the data side of faceting: a panel describes its subset as a list of
/// `(field, value)` pairs, and [`FacetPartition::row_indices`] turns that
/// description into the matching rows.
#[derive(Debug, Default, Clone)]
pub struct FacetPartition {
    /// Key = facet values in the same order as the `columns` that built it.
    /// Value = ascending row indices belonging to that key.
    groups: HashMap<Vec<String>, Vec<usize>>,
}

impl FacetPartition {
    /// Returns the rows matching `filter`, where every `(field, value)` pair
    /// must hold for a row to be included (logical AND).
    ///
    /// Returns `None` when no row matches. The values must be listed in the
    /// same order as the `columns` passed to [`Dataset::partition_by`].
    pub fn row_indices(&self, filter: &[(String, String)]) -> Option<&[usize]> {
        let key: Vec<String> = filter.iter().map(|(_, value)| value.clone()).collect();
        self.groups.get(&key).map(Vec::as_slice)
    }

    /// Returns the number of groups in the partition.
    pub fn len(&self) -> usize {
        self.groups.len()
    }

    /// Returns `true` when the partition holds no groups.
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }
}

/// Represents the result of a grouping operation, preserving the order of appearance.
pub struct GroupedIndices {
    /// - `Option<String>`: The group label (formatted string representation).
    /// - `Vec<usize>`: Original row indices.
    pub groups: Vec<(Option<String>, Vec<usize>)>,
}

#[derive(Hash, PartialEq, Eq)]
enum InternalKey {
    /// Handles i64 (Time/Datetime/Duration), i32 (Date), and raw bits of floats.
    UInt(u64),
    /// Fallback for true string columns.
    Str(String),
    /// Represents Null values across all types.
    Null,
}

#[derive(Clone, Default)]
pub struct Dataset {
    /// Maps column names to their index in the `columns` vector.
    pub(crate) schema: HashMap<String, usize>,
    /// Arc-wrapped columns for zero-copy sharing and threading safety.
    pub(crate) columns: Vec<Arc<ColumnVector>>,
    /// Total row count. Must be consistent across all columns.
    pub(crate) row_count: usize,
}

impl Dataset {
    pub fn new() -> Self {
        Self::default()
    }

    /// Internal helper to validate row length consistency.
    ///
    /// NOTE: The first non-empty column added defines the mandatory length
    /// for all subsequent columns in this Dataset.
    fn validate_len(&mut self, name: &str, incoming_len: usize) -> Result<(), ChartonError> {
        if self.columns.is_empty() {
            self.row_count = incoming_len;
            Ok(())
        } else if incoming_len != self.row_count {
            // Error contains the column name to help users identify the source of mismatch.
            Err(ChartonError::Data(format!(
                "Inconsistent column length in '{}': expected {} rows, found {}",
                name, self.row_count, incoming_len
            )))
        } else {
            Ok(())
        }
    }

    /// Returns true if the dataset has no rows.
    pub const fn is_empty(&self) -> bool {
        self.row_count == 0
    }

    /// Adds a new column to the dataset (Imperative Style).
    /// If a column with the same name already exists, it is overwritten with the new data.
    ///
    /// ### When to use:
    /// - Inside loops or conditional logic where columns are added dynamically.
    /// - When you only have a mutable reference (&mut self) to the dataset.
    pub fn add_column<S, V>(&mut self, name: S, data: V) -> Result<(), ChartonError>
    where
        S: Into<String>,
        V: Into<ColumnVector>,
    {
        let name_str = name.into();
        let vec: ColumnVector = data.into();

        // 1. Ensure the new column matches the dataset's row count (if not the first column)
        self.validate_len(&name_str, vec.len())?;

        // 2. Check if the column already exists in the schema
        if let Some(&index) = self.schema.get(&name_str) {
            // 3a. Overwrite existing column data at the stored index
            self.columns[index] = Arc::new(vec);
        } else {
            // 3b. Add as a brand new column
            let index = self.columns.len();
            self.columns.push(Arc::new(vec));
            self.schema.insert(name_str, index);
        }

        Ok(())
    }

    /// Adds a column and returns the Dataset (Fluent/Builder Style).
    ///
    /// ### When to use:
    /// - During initial setup for a clean, readable, and immutable declaration.
    /// - When passing a newly created dataset directly into other functions.
    pub fn with_column<S, V>(mut self, name: S, data: V) -> Result<Self, ChartonError>
    where
        S: Into<String>,
        V: Into<ColumnVector>,
    {
        // Reuse add_column to avoid logic duplication
        self.add_column(name, data)?;
        Ok(self)
    }

    /// Returns the number of rows in the dataset.
    pub const fn height(&self) -> usize {
        self.row_count
    }

    /// Returns the number of columns in the dataset.
    pub const fn width(&self) -> usize {
        self.columns.len()
    }

    /// Returns column names in their order of insertion.
    /// Optimized to avoid unnecessary sorting.
    pub fn get_column_names(&self) -> Vec<String> {
        // Since we know the number of columns, we pre-allocate.
        let mut names = vec![String::new(); self.columns.len()];

        for (name, &idx) in self.schema.iter() {
            // Safety: idx is guaranteed to be within bounds by add_column logic.
            if let Some(slot) = names.get_mut(idx) {
                *slot = name.clone();
            }
        }
        names
    }

    /// Creates a lightweight subset of the dataset containing only the requested columns.
    ///
    /// This is useful for quick inspection or debugging, for example:
    /// `println!("{:?}", ds.select(&["a", "b"])?);`
    pub fn select<S>(&self, names: &[S]) -> Result<Self, ChartonError>
    where
        S: AsRef<str>,
    {
        let mut subset = Self::new();
        subset.row_count = self.row_count;

        for name in names {
            let key = name.as_ref();
            let &index = self
                .schema
                .get(key)
                .ok_or_else(|| ChartonError::Data(format!("Column '{}' not found", key)))?;

            subset.columns.push(self.columns[index].clone());
            subset
                .schema
                .insert(key.to_string(), subset.columns.len() - 1);
        }

        Ok(subset)
    }

    /// Returns a reference to the [ColumnVector] wrapper.
    /// Use this when you need to inspect metadata like TimeUnit or Validity masks.
    pub fn column(&self, name: &str) -> Result<&ColumnVector, ChartonError> {
        let index = self
            .schema
            .get(name)
            .ok_or_else(|| ChartonError::Data(format!("Column '{}' not found", name)))?;
        Ok(&self.columns[*index])
    }

    /// Returns a cheap, shared handle to a column.
    ///
    /// [`Dataset::column`] borrows the column so a caller can read it. When a
    /// caller needs to keep a handle while the dataset is replaced, this returns
    /// an `Arc` clone — a reference-count bump, not a copy of every row.
    pub fn column_arc(&self, name: &str) -> Result<Arc<ColumnVector>, ChartonError> {
        let index = self
            .schema
            .get(name)
            .ok_or_else(|| ChartonError::Data(format!("Column '{}' not found", name)))?;
        Ok(self.columns[*index].clone())
    }

    /// High-performance: Returns a reference to the underlying physical data slice.
    ///
    /// ### Warning:
    /// For temporal types (Datetime, Time, Duration), this returns the raw i64 values.
    /// Use `dataset.column(name)` to check units (e.g., Nanoseconds) if needed.
    pub fn get_column<T: FromColumnVector>(&self, name: &str) -> Result<&[T], ChartonError> {
        let col = self.column(name)?; // Reuse the column() helper

        T::try_from_col(col).ok_or_else(|| {
            ChartonError::Data(format!(
                "Type mismatch: Column '{}' cannot be accessed as the requested type",
                name
            ))
        })
    }

    /// Unified high-level entry point to retrieve a dynamic scalar cell.
    pub fn get(&self, name: &str, row: usize) -> AnyValue<'_> {
        self.column(name)
            .map(|col| col.get(row))
            .unwrap_or(AnyValue::Null)
    }

    /// [WASM PREPARATION]: Zero-Allocation Data Streaming.
    /// Modifies a Float64 column in place, bypassing the standard Arc clone
    /// penalty by utilizing `Arc::get_mut` during single-threaded WASM loops.
    pub fn update_column_f64(&mut self, name: &str, new_data: &[f64]) -> Result<(), ChartonError> {
        self.validate_len(name, new_data.len())?;

        if let Some(&index) = self.schema.get(name) {
            // Attempt to acquire mutable reference (succeeds if Arc strong count is 1)
            if let Some(col) = Arc::get_mut(&mut self.columns[index]) {
                col.update_f64_data(new_data)?;
            } else {
                // Fallback: If the column is deeply shared (e.g., heavily borrowed in multi-threading),
                // we gracefully degrade to a fresh allocation.
                self.columns[index] = Arc::new(ColumnVector::Float64 {
                    data: new_data.to_vec(),
                    validity: None,
                });
            }
            Ok(())
        } else {
            Err(ChartonError::Data(format!(
                "Column '{}' not found for update",
                name
            )))
        }
    }

    /// Checks if a value at a specific row is null.
    ///
    /// This is a "safe" check that handles missing columns gracefully.
    /// It returns `true` if the column does not exist, if the row is masked
    /// as null, or if the numerical value is NaN.
    pub fn is_null(&self, name: &str, row: usize) -> bool {
        self.column(name)
            .map(|col| col.is_null(row))
            .unwrap_or(true)
    }

    /// Generates a combined bitmask for multiple columns.
    ///
    /// This is a high-performance "AND" operation across multiple validity maps.
    /// It ensures that a row is only marked as valid (1) if it is valid in ALL
    /// specified columns, including implicit NaN checks for floating-point data.
    pub fn get_combined_mask(&self, column_names: &[&str]) -> Result<Vec<u8>, ChartonError> {
        if self.row_count == 0 {
            return Ok(Vec::new());
        }

        let byte_count = self.row_count.div_ceil(8);
        let mut final_mask = vec![0xFFu8; byte_count];

        for &name in column_names {
            let col = self.column(name)?;

            // 1. Parallel Bitwise AND: Merge the existing validity masks.
            if let Some(v) = col.get_validity_mask() {
                // zip() combined with iter_mut() is highly optimized by LLVM.
                for (m, b) in final_mask.iter_mut().zip(v.iter()) {
                    *m &= *b;
                }
            }

            // 2. Implicit Nulls: Floating-point NaNs.
            // We scan data in chunks of 8 to minimize mask memory writes.
            match col {
                ColumnVector::Float64 { data, .. } => {
                    self.apply_nan_mask_f64(data, &mut final_mask);
                }
                ColumnVector::Float32 { data, .. } => {
                    self.apply_nan_mask_f32(data, &mut final_mask);
                }
                _ => {}
            }
        }

        // 3. Tail Cleanup: Zero out unused bits in the final byte.
        let remainder = self.row_count & 7; // Equal to % 8
        if remainder != 0
            && let Some(last_byte) = final_mask.last_mut()
        {
            let padding_mask = (1 << remainder) - 1;
            *last_byte &= padding_mask;
        }

        Ok(final_mask)
    }

    /// Internal helper to scan f64 slices for NaNs and update the bitmask.
    fn apply_nan_mask_f64(&self, data: &[f64], mask: &mut [u8]) {
        // Processing in chunks of 8 elements (matching 1 byte in the mask)
        data.chunks(8).enumerate().for_each(|(i, chunk)| {
            let mut nan_byte = 0xFFu8;
            for (bit_idx, val) in chunk.iter().enumerate() {
                if val.is_nan() {
                    nan_byte &= !(1 << bit_idx);
                }
            }
            // Only one memory write per 8 floats
            mask[i] &= nan_byte;
        });
    }

    /// Internal helper to scan f32 slices for NaNs and update the bitmask.
    fn apply_nan_mask_f32(&self, data: &[f32], mask: &mut [u8]) {
        data.chunks(8).enumerate().for_each(|(i, chunk)| {
            let mut nan_byte = 0xFFu8;
            for (bit_idx, val) in chunk.iter().enumerate() {
                if val.is_nan() {
                    nan_byte &= !(1 << bit_idx);
                }
            }
            mask[i] &= nan_byte;
        });
    }

    /// Performs a high-performance row selection and reordering across the entire dataset.
    /// Preserves the original column ordering and schema integrity.
    pub fn take_rows(&self, indices: &[usize]) -> Result<Self, ChartonError> {
        let h = self.height();
        let new_len = indices.len();

        // 1. Pre-validation: Ensure all indices are within bounds.
        // We do this upfront to guarantee an Atomic-like failure (all or nothing).
        for &idx in indices {
            if idx >= h {
                return Err(ChartonError::Data(format!(
                    "Index {} is out of bounds for Dataset with height {}",
                    idx, h
                )));
            }
        }

        // Taking every row in order is a no-op: share the existing columns
        // instead of rebuilding identical copies of all of them.
        if new_len == h && indices.iter().enumerate().all(|(i, &idx)| i == idx) {
            return Ok(self.clone());
        }

        // 2. Prepare the new containers with pre-allocated capacity.
        let mut new_columns = Vec::with_capacity(self.columns.len());

        // 3. Iterate by index to preserve the original column order.
        // We rebuild the names list to reconstruct the schema efficiently.
        let names = self.get_column_names();

        for name in names {
            let col_idx = self.schema[&name];
            let old_col = &self.columns[col_idx];

            // Perform the physical 'take' operation
            let new_col = old_col.take(indices);
            new_columns.push(Arc::new(new_col));
        }

        // 4. Construct the new Dataset directly to bypass redundant validations
        let mut new_schema = HashMap::with_capacity(self.columns.len());
        for (i, name) in self.get_column_names().into_iter().enumerate() {
            new_schema.insert(name, i);
        }

        Ok(Self {
            schema: new_schema,
            columns: new_columns,
            row_count: new_len,
        })
    }

    /// Partitions the row indices by the combined key of `columns`.
    ///
    /// Every distinct tuple of values across `columns` becomes one group in the
    /// returned [`FacetPartition`], holding the rows (in ascending order) that
    /// carry that tuple. It is the multi-column counterpart to
    /// [`Dataset::group_by`]: `group_by` collects a single field into ordered,
    /// labeled groups, while `partition_by` indexes several fields together for
    /// keyed lookup.
    ///
    /// Rows with a null/NaN in any of `columns` are excluded, so a group never
    /// contains a missing value.
    pub fn partition_by(&self, columns: &[&str]) -> Result<FacetPartition, ChartonError> {
        // Resolve the column references once so the row loop can index them
        // directly instead of looking names up again per row.
        let cols = columns
            .iter()
            .map(|name| self.column(name))
            .collect::<Result<Vec<_>, _>>()?;

        let mut groups: HashMap<Vec<String>, Vec<usize>> = HashMap::new();
        let mut key: Vec<String> = Vec::with_capacity(cols.len());

        for row in 0..self.row_count {
            key.clear();
            let mut valid = true;

            for col in &cols {
                match col.get(row).to_string() {
                    Some(value) => key.push(value),
                    None => {
                        valid = false;
                        break;
                    }
                }
            }

            if !valid {
                continue;
            }

            // Add the row to its existing group, or start a new one.
            if let Some(indices) = groups.get_mut(&key) {
                indices.push(row);
            } else {
                groups.insert(key.clone(), vec![row]);
            }
        }

        Ok(FacetPartition { groups })
    }

    /// Partitions the dataset by the values of `col_name`, preserving the order
    /// in which groups first appear.
    pub fn group_by(&self, col_name: Option<&str>) -> GroupedIndices {
        // 1. Resolve the grouping column.
        let vector = match col_name.and_then(|name| self.column(name).ok()) {
            Some(vector) => vector,
            // 2. No grouping column: one group holding every row.
            None => {
                return GroupedIndices {
                    groups: vec![(None, (0..self.row_count).collect())],
                };
            }
        };

        // 3. Walk the rows once, remembering each group's first appearance and
        //    the rows that belong to it. `finalize_groups` sorts by that first
        //    appearance, so the group order follows the data order.
        let mut groups_map: HashMap<InternalKey, (usize, Vec<usize>)> = HashMap::with_capacity(128);
        for i in 0..self.row_count {
            let key = self.get_internal_key(vector, i);
            groups_map
                .entry(key)
                .and_modify(|(_, indices)| indices.push(i))
                .or_insert_with(|| (i, vec![i]));
        }

        self.finalize_groups(groups_map, vector)
    }

    /// Helper to extract an InternalKey without allocating a String.
    fn get_internal_key(&self, vector: &ColumnVector, i: usize) -> InternalKey {
        // High-performance check for both explicit Nulls and implicit NaNs
        if vector.is_null(i) {
            return InternalKey::Null;
        }

        match vector {
            // Categorical uses the physical u32 key - very fast hashing.
            ColumnVector::Categorical { keys, .. } => InternalKey::UInt(keys[i] as u64),

            ColumnVector::Float64 { data, .. } => InternalKey::UInt(data[i].to_bits()),
            ColumnVector::Float32 { data, .. } => InternalKey::UInt(data[i].to_bits() as u64),
            ColumnVector::Int64 { data, .. } => InternalKey::UInt(data[i] as u64),
            ColumnVector::Int32 { data, .. } => InternalKey::UInt(data[i] as u64),
            ColumnVector::UInt32 { data, .. } => InternalKey::UInt(data[i] as u64),
            ColumnVector::UInt64 { data, .. } => InternalKey::UInt(data[i]),
            ColumnVector::Datetime { data, .. } => InternalKey::UInt(data[i] as u64),

            // Strings require cloning, which is the slowest path.
            ColumnVector::String { data, .. } => InternalKey::Str(data[i].clone()),
            _ => InternalKey::Null,
        }
    }

    /// Finalizes groups by converting InternalKeys back to Option<String>
    /// and sorting by the first-seen index to preserve input order.
    fn finalize_groups(
        &self,
        groups_map: HashMap<InternalKey, (usize, Vec<usize>)>,
        vector: &ColumnVector,
    ) -> GroupedIndices {
        // 1. Convert HashMap to Vec for sorting.
        let mut sorted_groups: Vec<(InternalKey, (usize, Vec<usize>))> =
            groups_map.into_iter().collect();

        // 2. Sort groups based on their first appearance to maintain stability.
        sorted_groups.sort_by_key(|(_, (first_idx, _))| *first_idx);

        // 3. Transform InternalKey back to human-readable Option<String>.
        let groups = sorted_groups
            .into_iter()
            .map(|(key, (_, mut indices))| {
                let label = match key {
                    InternalKey::UInt(val) => match vector {
                        // For Categorical, we pull the string from the dictionary.
                        ColumnVector::Categorical { values, .. } => {
                            values.get(val as usize).cloned()
                        }
                        // For other numeric types, we format as string.
                        _ => Some(val.to_string()),
                    },
                    InternalKey::Str(s) => Some(s),
                    InternalKey::Null => None,
                };

                // Sort row indices for better memory locality during subsequent "take" operations.
                indices.sort_unstable();
                (label, indices)
            })
            .collect();

        GroupedIndices { groups }
    }

    /// Constructs a Dataset from a slice of Apache Arrow RecordBatches.
    ///
    /// This method is designed for general-purpose Arrow compatibility (e.g., data
    /// from Parquet files, databases, or Arrow Flight). It automatically
    /// concatenates fragmented chunks into unified arrays before conversion.
    ///
    /// # Implementation Note
    /// While optimized with Arrow's bitwise concatenation kernel, this method
    /// may involve significant memory copying for very large datasets. For
    /// Polars-originated data, prefer `from_arrays` via the `load_polars_df!` macro.
    #[cfg(feature = "arrow")]
    pub fn from_record_batches(
        batches: &[crate::arrow::record_batch::RecordBatch],
    ) -> Result<Self, ChartonError> {
        if batches.is_empty() {
            return Ok(Self::new());
        }

        // All batches in a stream must share the same schema.
        let schema = batches[0].schema();
        let mut dataset = Self::new();

        // Process columns one by one to keep memory access patterns predictable.
        for (i, field) in schema.fields().iter().enumerate() {
            // 1. Gather all chunks (RecordBatches) for the current column.
            let column_arrays: Vec<&dyn crate::arrow::array::Array> =
                batches.iter().map(|b| b.column(i).as_ref()).collect();

            // 2. Unify fragmented chunks into a single contiguous Arrow array.
            // This is a physical memory copy operation (Concatenation).
            let merged_array = crate::arrow::compute::concat(&column_arrays)
                .map_err(|e| ChartonError::Data(format!("Arrow concat error: {}", e)))?;

            // 3. Perform type-specific conversion to Charton's internal format.
            let column_vector = ColumnVector::from_arrow(merged_array.as_ref())?;

            dataset.add_column(field.name(), column_vector)?;
        }

        Ok(dataset)
    }

    /// EAGER: Returns a new Dataset containing the first `n` rows.
    /// This creates a shallow copy where ColumnVectors are sliced and re-wrapped in Arc.
    pub fn head(&self, n: usize) -> Self {
        let actual_n = n.min(self.row_count);
        self.slice(0, actual_n)
    }

    /// EAGER: Returns a new Dataset containing the last `n` rows.
    /// Useful for extracting the most recent entries in a dataset.
    pub fn tail(&self, n: usize) -> Self {
        let actual_n = n.min(self.row_count);
        let offset = self.row_count - actual_n;
        self.slice(offset, actual_n)
    }

    /// Creates a new owned Dataset from a sub-range of the current one.
    /// It clones the Schema and creates new Sliced ColumnVectors.
    pub fn slice(&self, offset: usize, len: usize) -> Self {
        if len == 0 {
            return Self::new();
        }

        // Each column is sliced independently. Since we use Arc,
        // we are creating new Arcs pointing to the new sliced vectors.
        let new_columns: Vec<Arc<ColumnVector>> = self
            .columns
            .iter()
            .map(|col| Arc::new(col.slice(offset, len)))
            .collect();

        Self {
            schema: self.schema.clone(), // Shallow clone of the HashMap
            columns: new_columns,
            row_count: len,
        }
    }

    /// Internal helper to convert a specific cell value into a string for display.
    fn debug_cell(&self, col_name: &str, row: usize) -> String {
        // 1. Unified Null Check (Handles both NaN and Validity Bitmaps)
        if self.is_null(col_name, row) {
            return "null".to_string();
        }

        // 2. Resolve column index safely.
        let idx = match self.schema.get(col_name) {
            Some(&i) => i,
            None => {
                return format!("err: col '{}' not found", col_name);
            }
        };

        // 3. Format based on physical storage type
        match &*self.columns[idx] {
            // --- Boolean ---
            ColumnVector::Boolean { data, .. } => data[row].to_string(),

            // --- Floating Point (Precision clamped to 4 decimal places) ---
            ColumnVector::Float64 { data, .. } => format!("{:.4}", data[row]),
            ColumnVector::Float32 { data, .. } => format!("{:.4}", data[row]),

            // --- Integers (All widths) ---
            ColumnVector::Int8 { data, .. } => data[row].to_string(),
            ColumnVector::Int16 { data, .. } => data[row].to_string(),
            ColumnVector::Int32 { data, .. } => data[row].to_string(),
            ColumnVector::Int64 { data, .. } => data[row].to_string(),
            ColumnVector::UInt32 { data, .. } => data[row].to_string(),
            ColumnVector::UInt64 { data, .. } => data[row].to_string(),

            // --- Categorical & Strings ---
            ColumnVector::Categorical { keys, values, .. } => {
                let key = keys[row] as usize;
                values
                    .get(key)
                    .map(|s| s.as_str())
                    .unwrap_or("err_key")
                    .to_string()
            }
            ColumnVector::String { data, .. } => data[row].to_string(),

            // --- Temporal Types ---

            // Date: i32 days since Epoch
            ColumnVector::Date { data, .. } => {
                use time::{Duration, OffsetDateTime};
                let unix_epoch = OffsetDateTime::UNIX_EPOCH;
                let date = unix_epoch + Duration::days(data[row] as i64);
                date.date().to_string()
            }

            // Datetime: i64 since Epoch with specific precision
            ColumnVector::Datetime { data, .. } => {
                use time::{OffsetDateTime, format_description::well_known::Rfc3339};

                // Convert various units to Nanoseconds using i128 to avoid overflow.
                // i64 seconds * 1e9 safely fits in i128.
                let timestamp_nanos = data[row] as i128;

                OffsetDateTime::from_unix_timestamp_nanos(timestamp_nanos)
                    .ok()
                    .and_then(|dt| dt.format(&Rfc3339).ok())
                    .unwrap_or_else(|| "out_of_range_datetime".to_string())
            }

            // Duration: Physical count of units
            ColumnVector::Duration { data, .. } => data[row].to_string(),

            // Time: i64 nanoseconds since midnight
            ColumnVector::Time { data, .. } => {
                use time::Time;
                // Use rem_euclid to handle potential negative offsets safely
                let nanos_in_day = (data[row] % 86_400_000_000_000).unsigned_abs() as u32;
                Time::from_hms_nano(0, 0, 0, nanos_in_day)
                    .map(|t| t.to_string())
                    .unwrap_or_else(|_| "err_time".to_string())
            }
        }
    }

    /// Internal rendering engine that formats a specific range of rows as a table.
    /// This implementation includes a Polars-style type row (e.g., (str), (f64))
    /// below each column header for better data inspection.
    fn render_to_format(
        &self,
        f: &mut fmt::Formatter<'_>,
        offset: usize,
        len: usize,
    ) -> fmt::Result {
        // 1. Boundary Check: Ensure we don't scan past the end of the dataset
        let actual_len = len.min(self.row_count.saturating_sub(offset));
        let end_index = offset + actual_len;

        writeln!(
            f,
            "Dataset View: rows {}..{} (Total {} rows)",
            offset, end_index, self.row_count
        )?;

        if actual_len == 0 && self.row_count > 0 && offset >= self.row_count {
            return writeln!(f, "Empty view (offset out of bounds)");
        }

        // 2. Sort column names based on their insertion order (index in schema)
        let mut names: Vec<_> = self.schema.keys().collect();
        names.sort_by_key(|name| self.schema.get(*name).expect("Schema integrity error"));

        if names.is_empty() {
            return Ok(());
        }

        // ======================== Core Fix: Calculate per-column width (Polars-style) ========================
        let mut column_widths = Vec::new();
        for name in &names {
            // Length of the column header name
            let name_len = name.chars().count();

            // Length of the data type label, e.g., (str), (f64)
            let dtype = self
                .column(name)
                .map(|col| col.dtype_name())
                .unwrap_or("unknown");
            let type_label = format!("({})", dtype);
            let type_len = type_label.chars().count();

            // Find the longest string representation in the current data window
            let mut max_data_len = 0;
            for row in offset..end_index {
                let cell = self.debug_cell(name, row);
                let len = cell.chars().count();
                if len > max_data_len {
                    max_data_len = len;
                }
            }

            // Final column width = MAX(header, dtype, data)
            let width = *[name_len, type_len, max_data_len].iter().max().unwrap();
            column_widths.push(width);
        }

        // ======================== Print Header Row ========================
        for (i, (name, &width)) in names.iter().zip(&column_widths).enumerate() {
            if i > 0 {
                write!(f, "| ")?;
            }
            write!(f, "{:<width$}", name, width = width)?;
        }
        writeln!(f)?;

        // ======================== Print Data Type Row ========================
        for (i, (name, &width)) in names.iter().zip(&column_widths).enumerate() {
            if i > 0 {
                write!(f, "| ")?;
            }
            let dtype = self
                .column(name)
                .map(|col| col.dtype_name())
                .unwrap_or("unknown");
            let type_label = format!("({})", dtype);
            write!(f, "{:<width$}", type_label, width = width)?;
        }
        writeln!(f)?;

        // ======================== Print Separator Line ========================
        let total_sep: usize = column_widths.iter().sum::<usize>() + 2 * (names.len() - 1);
        writeln!(f, "{}", "-".repeat(total_sep))?;

        // ======================== Print Data Rows ========================
        for row in offset..end_index {
            for (i, (name, &width)) in names.iter().zip(&column_widths).enumerate() {
                if i > 0 {
                    write!(f, "| ")?;
                }
                let cell = self.debug_cell(name, row);
                write!(f, "{:<width$}", cell, width = width)?;
            }
            writeln!(f)?;
        }

        Ok(())
    }

    /// Returns a lightweight [DatasetView] for a specific range.
    /// Used internally for printing or quick data inspection without allocations.
    pub fn view(&self, offset: usize, len: usize) -> DatasetView<'_> {
        let safe_len = if offset >= self.row_count {
            0
        } else {
            len.min(self.row_count - offset)
        };

        DatasetView {
            ds: self,
            offset,
            len: safe_len,
        }
    }
}

/// A lightweight view of a Dataset, typically created via `head()` or `tail()`.
/// This struct is public so it can be used in type signatures,
/// but its fields remain private to ensure data integrity.
pub struct DatasetView<'a> {
    pub(crate) ds: &'a Dataset,
    pub(crate) offset: usize,
    pub(crate) len: usize,
}

impl<'a> std::fmt::Debug for DatasetView<'a> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.ds.render_to_format(f, self.offset, self.len)
    }
}

impl fmt::Debug for Dataset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Just print a 10-row view
        self.view(0, 10).fmt(f)?;

        if self.row_count > 10 {
            writeln!(f, "... and {} more rows", self.row_count - 10)?;
        }
        Ok(())
    }
}

// --- ToDataset Ingestion Trait ---

pub trait ToDataset {
    fn to_dataset(self) -> Result<Dataset, ChartonError>;
}

impl<I, S, V> ToDataset for I
where
    I: IntoIterator<Item = (S, V)>,
    S: Into<String>,
    V: Into<ColumnVector>,
{
    fn to_dataset(self) -> Result<Dataset, ChartonError> {
        let mut ds = Dataset::new();
        for (name, data) in self {
            ds.add_column(name, data)?;
        }
        Ok(ds)
    }
}

/// Identity conversion for an already-constructed Dataset.
impl ToDataset for Dataset {
    #[inline]
    fn to_dataset(self) -> Result<Dataset, ChartonError> {
        Ok(self)
    }
}

/// Identify conversion for a reference of a Dataset.
impl ToDataset for &Dataset {
    #[inline]
    fn to_dataset(self) -> Result<Dataset, ChartonError> {
        // Since it uses Arc internally, this clone only increments the reference count and is extremely fast.
        Ok(self.clone())
    }
}

/// A lightweight accessor to fetch values from a specific row in a Dataset.
///
/// It is designed to be created frequently inside loops, providing a clean
/// interface for closures while maintaining high performance.
#[derive(Copy, Clone)]
pub struct RowAccessor<'a> {
    ds: &'a Dataset,
    current_row: usize,
}

impl<'a> RowAccessor<'a> {
    /// Creates a new RowAccessor for a specific row.
    pub const fn new(ds: &'a Dataset, row: usize) -> Self {
        Self {
            ds,
            current_row: row,
        }
    }

    /// Fetches a numeric value from the specified field.
    /// Returns None if the column doesn't exist or the value is Null.
    #[inline]
    pub fn val(&self, field: &str) -> Option<f64> {
        self.ds.get(field, self.current_row).to_f64()
    }

    /// Fetches a string value from the specified field.
    /// Returns None if the column doesn't exist or the value is Null.
    #[inline]
    pub fn str(&self, field: &str) -> Option<String> {
        self.ds.get(field, self.current_row).to_string()
    }

    /// Returns the current row index.
    pub const fn index(&self) -> usize {
        self.current_row
    }

    /// The current row as `(column name, value)` pairs, in dataset order.
    ///
    /// A `transform_calculate` callback is handed a `RowAccessor`, not the
    /// table, so this is how it reads the *whole* row — for example to forward
    /// it to an external expression evaluator.
    pub fn entries(&self) -> Vec<(String, AnyValue<'a>)> {
        self.ds
            .get_column_names()
            .into_iter()
            .map(|name| {
                let value = self.ds.get(&name, self.current_row);
                (name, value)
            })
            .collect()
    }
}

/// Represents the statistical aggregation operations available for data transformation.
///
/// This enum defines how multiple data points are collapsed into a single value
/// during the transformation phase. It is used both in simple aggregations
/// and complex window functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AggregateOp {
    /// Total sum of all valid (non-null) values in the group.
    #[default]
    Sum,
    /// Arithmetic mean (average). Result is NaN if all values are null.
    Mean,
    /// The middle value. Requires a partial sort of the group data.
    Median,
    /// The smallest value in the group.
    Min,
    /// The largest value in the group.
    Max,
    /// The total count of records (including or excluding nulls, based on implementation).
    Count,
}

impl From<&str> for AggregateOp {
    fn from(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "mean" | "avg" => Self::Mean,
            "sum" => Self::Sum,
            "min" => Self::Min,
            "max" => Self::Max,
            "count" | "n" => Self::Count,
            "median" => Self::Median,
            _ => Self::Sum,
        }
    }
}

impl AggregateOp {
    /// Native aggregation logic: Extracting and aggregating data from columns based on indices.
    ///
    /// This method performs statistical calculations directly on the provided
    /// ColumnVector using only the specified row indices.
    pub fn aggregate_by_index(&self, col: &ColumnVector, indices: &[usize]) -> f64 {
        if indices.is_empty() {
            return f64::NAN;
        }

        match self {
            AggregateOp::Count => indices.len() as f64,

            AggregateOp::Sum => {
                let mut sum = 0.0;
                let mut has_valid = false;
                for &i in indices {
                    if let Some(v) = col.get(i).to_f64() {
                        sum += v;
                        has_valid = true;
                    }
                }
                if has_valid { sum } else { f64::NAN }
            }

            AggregateOp::Mean => {
                let mut sum = 0.0;
                let mut count = 0;
                for &i in indices {
                    if let Some(v) = col.get(i).to_f64() {
                        sum += v;
                        count += 1;
                    }
                }
                if count > 0 {
                    sum / count as f64
                } else {
                    f64::NAN
                }
            }

            AggregateOp::Min => indices
                .iter()
                .filter_map(|&i| col.get(i).to_f64())
                .fold(None, |acc: Option<f64>, v| {
                    Some(acc.map_or(v, |m| m.min(v)))
                })
                .unwrap_or(f64::NAN),

            AggregateOp::Max => indices
                .iter()
                .filter_map(|&i| col.get(i).to_f64())
                .fold(None, |acc: Option<f64>, v| {
                    Some(acc.map_or(v, |m| m.max(v)))
                })
                .unwrap_or(f64::NAN),

            AggregateOp::Median => {
                let vals = self.extract_and_sort(col, indices);
                get_quantile(&vals, 0.5)
            }
        }
    }

    fn extract_and_sort(&self, col: &ColumnVector, indices: &[usize]) -> Vec<f64> {
        // Filter out NaNs and Nulls to ensure sort stability
        let mut vals: Vec<f64> = indices
            .iter()
            .filter_map(|&i| col.get(i).to_f64())
            .filter(|v| !v.is_nan())
            .collect();

        // Use total_cmp if available (Rust 1.62+) for a consistent ordering of floats
        vals.sort_unstable_by(|a, b| a.total_cmp(b));
        vals
    }
}

/// Native aggregation logic: Linear interpolation quantile calculation.
pub fn get_quantile(sorted_data: &[f64], q: f64) -> f64 {
    let len = sorted_data.len();
    if len == 0 {
        return f64::NAN;
    }
    let pos = q * (len - 1) as f64;
    let base = pos.floor() as usize;
    let fract = pos - base as f64;

    if base + 1 < len {
        sorted_data[base] + fract * (sorted_data[base + 1] - sorted_data[base])
    } else {
        sorted_data[base]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::data::IntoColumn;

    /// Cloning a dataset must share its columns, not copy the row data. This is
    /// what keeps the per-panel statistic snapshot cheap.
    #[test]
    fn dataset_clone_shares_columns() {
        let ds = Dataset::new()
            .with_column("x", vec![1.0, 2.0, 3.0])
            .unwrap();

        let handle = ds.column_arc("x").unwrap();
        assert_eq!(Arc::strong_count(&handle), 2, "dataset + handle");

        let clone = ds.clone();
        assert_eq!(
            Arc::strong_count(&handle),
            3,
            "clone shares the same column"
        );
        assert_eq!(clone.row_count, 3);
        assert_eq!(clone.height(), 3);
    }

    /// `labels_with_missing` keeps observations with a missing non-positional
    /// value by adding one `"NA"` level, always placed last, and the per-row
    /// `label_with_missing` agrees with it.
    #[test]
    fn labels_with_missing_appends_na_last() {
        // Rows: b, null, a.
        let with_null = ColumnVector::String {
            data: vec!["b".into(), "ignored".into(), "a".into()],
            validity: Some(vec![0b101]),
        };
        assert!(with_null.has_null());
        assert_eq!(with_null.labels_with_missing(), vec!["b", "a", "NA"]);

        // No nulls: unchanged, and the helper reports no missing values.
        let clean = ColumnVector::String {
            data: vec!["b".into(), "a".into()],
            validity: None,
        };
        assert!(!clean.has_null());
        assert_eq!(clean.labels_with_missing(), vec!["b", "a"]);

        // A literal "NA" value is moved to the last slot, not duplicated.
        let literal = ColumnVector::String {
            data: vec!["NA".into(), "a".into()],
            validity: None,
        };
        assert_eq!(literal.labels_with_missing(), vec!["a", "NA"]);

        // `label_with_missing` agrees with the label set.
        assert_eq!(with_null.label_with_missing(1), "NA");
    }

    /// `type_prototype` keeps the metadata a transform restores and drops the
    /// row data, so restoring a type never copies the whole column.
    #[test]
    fn type_prototype_keeps_metadata_and_drops_data() {
        let categorical = ColumnVector::from_categorical(
            vec![0, 1],
            vec!["a".to_string(), "b".to_string()],
            None,
        );

        match categorical.type_prototype() {
            ColumnVector::Categorical { keys, values, .. } => {
                assert!(keys.is_empty(), "row data must be dropped");
                assert_eq!(values, vec!["a".to_string(), "b".to_string()]);
            }
            other => panic!("expected a categorical prototype, got {other:?}"),
        }
    }

    /// Taking every row in order can share the existing columns.
    #[test]
    fn take_rows_identity_shares_columns() {
        let ds = Dataset::new()
            .with_column("x", vec![1.0, 2.0, 3.0])
            .unwrap();
        let handle = ds.column_arc("x").unwrap();

        let same = ds.take_rows(&[0, 1, 2]).unwrap();
        assert_eq!(
            Arc::strong_count(&handle),
            3,
            "identity take shares columns"
        );
        assert_eq!(same.height(), 3);
    }

    #[test]
    fn test_partition_by_matches_facet_keys() {
        let ds = Dataset::new()
            .with_column("g", vec!["a", "b", "a", "b", "a"])
            .unwrap()
            .with_column("h", vec![1i64, 1, 2, 1, 2])
            .unwrap()
            .with_column("v", vec![10.0, 20.0, 30.0, 40.0, 50.0])
            .unwrap();

        let partition = ds.partition_by(&["g", "h"]).unwrap();

        let key = |g: &str, h: &str| {
            vec![
                ("g".to_string(), g.to_string()),
                ("h".to_string(), h.to_string()),
            ]
        };

        assert_eq!(
            partition.row_indices(&key("a", "1")),
            Some([0usize].as_slice())
        );
        assert_eq!(
            partition.row_indices(&key("a", "2")),
            Some([2usize, 4].as_slice())
        );
        assert_eq!(
            partition.row_indices(&key("b", "1")),
            Some([1usize, 3].as_slice())
        );
        // A key that never appears in the data yields no rows.
        assert!(partition.row_indices(&key("z", "1")).is_none());
        assert_eq!(partition.len(), 3);

        // Nulls in a key column are excluded from every group.
        let ds_null = Dataset::new()
            .with_column(
                "g",
                vec![Some("a".to_string()), None, Some("a".to_string())],
            )
            .unwrap();
        let partition = ds_null.partition_by(&["g"]).unwrap();
        let a = vec![("g".to_string(), "a".to_string())];
        assert_eq!(partition.row_indices(&a), Some([0usize, 2].as_slice()));
    }
    #[test]
    fn test_dataset_construction_methods() {
        use time::macros::datetime;

        // --- Method 1: Manual Fluent Construction ---
        // Ideal for scenarios where columns are added dynamically during data processing logic.
        let mut ds_manual = Dataset::new();

        // Ingesting raw primitives (assuming they implement IntoColumnVector)
        ds_manual.add_column("id", vec![1i64, 2, 3]).unwrap();

        // Ingesting data with optional values (None will be tracked in the validity bitmap)
        ds_manual
            .add_column("value", vec![Some(10.1), None, Some(30.3)])
            .unwrap();

        assert_eq!(ds_manual.row_count, 3);
        assert!(ds_manual.is_null("value", 1)); // Row 1 should be identified as Null

        // --- Method 2: Automatic Conversion from Tuple Vectors ---
        // This is the most idiomatic way to perform bulk ingestion from key-value pairs.
        let raw_data = vec![
            (
                "name",
                vec![Some("A".to_string()), Some("B".to_string())].into_column(),
            ),
            ("score", vec![100i64, 200i64].into_column()),
        ];

        // Using the ToDataset trait to convert the collection into a structured Dataset
        let ds_from_tuples = raw_data
            .to_dataset()
            .expect("Should convert from tuples successfully");

        assert_eq!(ds_from_tuples.row_count, 2);
        assert_eq!(ds_from_tuples.get("name", 0).to_string().unwrap(), "A");

        // --- Method 3: Complex Mixed-Type Construction ---
        // Verifies that diverse types (DateTime, f32, Strings) coexist within the same Dataset
        // via a unified interface.
        let complex_data = vec![
            (
                "timestamp",
                vec![
                    datetime!(2026-03-30 00:00 UTC),
                    datetime!(2026-03-31 00:00 UTC),
                ]
                .into_column(),
            ),
            ("f32_val", vec![1.1f32, 2.2f32].into_column()),
            ("tags", vec![Some("heavy".to_string()), None].into_column()),
        ];

        let ds_complex = complex_data
            .to_dataset()
            .expect("Should handle heterogeneous types");

        assert_eq!(ds_complex.row_count, 2);
        // Ensure the timestamp is correctly stored and recognized as non-null
        assert!(!ds_complex.is_null("timestamp", 0));
        // Ensure the string 'None' was correctly mapped to the validity bitmap
        assert!(ds_complex.is_null("tags", 1));

        // Print output to verify the Debug implementation with mixed types
        println!("\n--- Construction Method 3 Output ---");
        println!("{:?}", ds_complex);

        // --- Method 4: Pure Functional / Fluent Construction ---
        // Best for static configurations or building datasets without 'mut' variables.
        // It demonstrates how ownership moves through each 'with_column' call.
        let ds_fluent = Dataset::new()
            .with_column("x", vec![10.0, 20.0, 30.0])
            .unwrap()
            .with_column("y", vec![Some(100i64), None, Some(300i64)])
            .unwrap()
            .with_column("category", vec!["A", "B", "C"])
            .unwrap();

        assert_eq!(ds_fluent.row_count, 3);
        assert_eq!(ds_fluent.width(), 3);

        // Verify that even without 'mut', the data is correctly ingested
        assert!(ds_fluent.is_null("y", 1)); // The 'None' value
        assert!(!ds_fluent.is_null("x", 1)); // The float value (20.0) is valid

        println!("\n--- Construction Method 4 (Fluent) Output ---");
        println!("{:?}", ds_fluent);
    }

    #[test]
    fn test_get_column_and_nan_handling() {
        let mut ds = Dataset::new();
        // Ingest data with a NaN value
        let prices = vec![10.5, f64::NAN, 30.2];
        ds.add_column("price", prices).unwrap();

        // Successfully retrieve as f64 slice
        let col = ds.get_column::<f64>("price").expect("Column should exist");
        assert_eq!(col.len(), 3);
        assert_eq!(col[0], 10.5);
        assert!(col[1].is_nan()); // Verify NaN is preserved

        // Verify type safety: requesting as i64 should fail
        let wrong_type = ds.get_column::<i64>("price");
        assert!(wrong_type.is_err());
    }

    #[test]
    fn test_get_value_with_bitmaps() {
        let mut ds = Dataset::new();
        // row 0: Some, row 1: None, row 2: Some
        let ids = vec![Some(100), None, Some(300)];
        ds.add_column("id", ids).unwrap();

        // Check row 0 (Valid)
        assert_eq!(ds.get("id", 0).to_f64().unwrap(), 100.0);
        assert!(!ds.is_null("id", 0));

        // Check row 1 (Null)
        // Note: get_value still returns a reference to the underlying data (likely 0),
        // so is_null is the authoritative way to check validity.
        assert!(ds.is_null("id", 1));

        // Check row 2 (Valid)
        assert_eq!(ds.get("id", 2).to_f64().unwrap(), 300.0);

        // Check out-of-bounds column
        assert!(ds.is_null("non_existent", 0));
    }

    #[test]
    fn test_dataset_display_and_truncation() {
        let mut ds = Dataset::new();

        // Add various types including long strings and dates
        ds.add_column("id", vec![Some(1), Some(2)]).unwrap();
        ds.add_column("city", vec![Some("San Francisco"), None])
            .unwrap();
        ds.add_column("value", vec![1.234567, 8.9]).unwrap();

        // The output should show aligned columns, 'null' for None,
        // and truncated string for "San Francisco" -> "San Fra..."
        println!("\n--- Dataset Debug Output ---");
        println!("{:?}", ds);
        println!("----------------------------");

        assert_eq!(ds.row_count, 2);
    }

    /// This module only exists and compiles when the "arrow" feature is active.
    #[cfg(feature = "arrow")]
    mod arrow_tests {
        use super::*;
        use crate::arrow::array::{
            Float64Array, Int64Array, StringArray, TimestampMillisecondArray,
        };

        #[test]
        fn test_arrow_ingestion() {
            // 1. Float64 with Nulls (validity mask is preserved)
            let f64_array = Float64Array::from(vec![Some(1.1), None, Some(3.3)]);
            let col_f64 = ColumnVector::from_arrow(&f64_array).expect("F64 ingestion failed");

            if let ColumnVector::Float64 { data, validity } = col_f64 {
                assert_eq!(data[0], 1.1);
                assert_eq!(data[2], 3.3);
                let mask = validity.expect("Validity mask should exist");
                // LSB-first: [Valid, Invalid, Valid] => 0b101
                assert_eq!(mask[0] & 0b111, 0b101);
            } else {
                panic!("expected Float64 column");
            }

            // 2. Int64 with Nulls (Bitmask verification)
            let i64_array = Int64Array::from(vec![Some(10), None, Some(30)]);
            let col_i64 = ColumnVector::from_arrow(&i64_array).expect("I64 ingestion failed");

            if let ColumnVector::Int64 { data, validity } = col_i64 {
                assert_eq!(data, vec![10, 0, 30]); // Default 0 for nulls
                let mask = validity.expect("Validity mask should exist");
                assert_eq!(mask[0] & 0b111, 0b101);
            } else {
                panic!("expected Int64 column");
            }

            // 3. StringArray
            let str_array = StringArray::from(vec![Some("Charton"), None, Some("Rust")]);
            let col_str = ColumnVector::from_arrow(&str_array).expect("String ingestion failed");

            if let ColumnVector::String { data, validity } = col_str {
                assert_eq!(data[0], "Charton");
                assert_eq!(data[1], ""); // Standard empty filler
                assert_eq!(data[2], "Rust");
                assert!(validity.is_some());
            } else {
                panic!("expected String column");
            }

            // 4. Timestamp (Millisecond) is normalized to nanoseconds.
            // 1_711_872_000_000 ms = 2024-03-31T08:00:00Z
            let ts_array = TimestampMillisecondArray::from(vec![Some(1_711_872_000_000), None]);
            let col_ts = ColumnVector::from_arrow(&ts_array).expect("Timestamp ingestion failed");

            if let ColumnVector::Datetime { data, validity, .. } = col_ts {
                assert_eq!(data[0], 1_711_872_000_000_000_000);
                assert!(validity.expect("Mask missing")[0] & 0b11 == 0b01);
            } else {
                panic!("expected Datetime column");
            }
        }

        #[test]
        fn test_arrow_empty_array() {
            let empty_f64 = Float64Array::from(Vec::<f64>::new());
            let col = ColumnVector::from_arrow(&empty_f64).unwrap();
            assert_eq!(col.len(), 0);
        }
    }
}
