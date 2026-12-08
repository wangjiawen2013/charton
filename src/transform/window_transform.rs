//! Window functions: rank, row number, cumulative distribution and running totals.
//!
//! A window function reads a row's position inside a group and adds a column,
//! instead of collapsing the rows. `transform_window` partitions the table by
//! one or more fields with [`WindowTransform::with_groupbys`] and supports:
//!
//! * `Rank` / `RowNumber` — position in the sorted order;
//! * `CumeDist` — the cumulative distribution (an ECDF step curve);
//! * `CumulativeSum` — a running total.
//!
//! `Rank`, `RowNumber` and `CumeDist` sort each group by the field's value;
//! `CumulativeSum` does **not**, it accumulates in the group's row order. Sort
//! the data first when a particular order matters (a waterfall's steps, a
//! running balance).
//!
//! `CumeDist` is the one operation that changes the row count: each group gains
//! a start and an end row so the step curve reaches the axis edges. The others
//! keep the original rows and leave null inputs as null.

use crate::chart::Chart;
use crate::core::data::{ColumnVector, Dataset};
use crate::error::ChartonError;
use crate::mark::Mark;
use std::collections::HashMap;

/// Window-specific operations for computing window functions
///
/// These operations are used in window transformations to calculate
/// various statistics and rankings within sliding windows of data.
/// They correspond to window functions commonly found in SQL and data analysis.
#[derive(Debug, Clone)]
pub enum WindowOnlyOp {
    // Window-specific operations(see https://altair-viz.github.io/user_guide/generated/core/altair.WindowFieldDef.html#altair.WindowFieldDef)
    RowNumber,
    /// Assigns a rank to each data object based on its position in the sorted order
    /// Tied values receive the same rank, but the next rank is skipped
    Rank,
    /// Assigns a rank to each data object based on its position in the sorted order
    /// Tied values receive the same rank, and the next rank continues sequentially
    DenseRank,
    /// Calculates the relative rank of each data object as a percentage in the sorted order
    PercentRank,
    /// Calculates the cumulative distribution of data objects within a group
    CumeDist,
    /// Running total of the field, accumulated in the group's row order.
    ///
    /// Unlike `Rank`/`CumeDist`, this does **not** sort: the result is the
    /// cumulative sum of the rows as they appear. Sort the data first when a
    /// particular order is required (a waterfall's steps, a running balance).
    CumulativeSum,
    /// Divides data objects into N buckets based on their sorted order
    Ntile(u32), // With parameter
    /// Returns the value of the data object that is at a specified offset prior to the current object
    Lag(Option<u32>), // With optional parameter
    /// Returns the value of the data object that is at a specified offset after the current object
    Lead(Option<u32>), // With optional parameter
    /// Returns the first value in the window frame
    FirstValue,
    /// Returns the last value in the window frame
    LastValue,
    /// Returns the value of the nth data object in the window frame
    NthValue(u32), // With parameter
}

impl WindowOnlyOp {
    const fn as_str(&self) -> &'static str {
        match self {
            WindowOnlyOp::RowNumber => "row_number",
            WindowOnlyOp::Rank => "rank",
            WindowOnlyOp::DenseRank => "dense_rank",
            WindowOnlyOp::PercentRank => "percent_rank",
            WindowOnlyOp::CumeDist => "cume_dist",
            WindowOnlyOp::CumulativeSum => "cumulative_sum",
            WindowOnlyOp::Ntile(_) => "ntile",
            WindowOnlyOp::Lag(_) => "lag",
            WindowOnlyOp::Lead(_) => "lead",
            WindowOnlyOp::FirstValue => "first_value",
            WindowOnlyOp::LastValue => "last_value",
            WindowOnlyOp::NthValue(_) => "nth_value",
        }
    }
}

impl std::fmt::Display for WindowOnlyOp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// Definition of a window field operation
///
/// This struct specifies which field to operate on, what window operation to apply,
/// and what to name the resulting column.
#[derive(Debug, Clone)]
pub struct WindowFieldDef {
    /// The data field for which to compute the window function
    pub field: String,
    /// The window operation to apply
    pub op: WindowOnlyOp,
    /// The output name for the window operation
    pub as_: String,
}

impl WindowFieldDef {
    /// Creates a new `WindowFieldDef` instance
    ///
    /// # Parameters
    /// * `field` - The name of the data field to apply the window operation to
    /// * `op` - The window operation to apply
    /// * `as_` - The name for the output column that will contain the result of the window operation
    ///
    /// # Returns
    /// A new `WindowFieldDef` instance with the specified parameters
    ///
    /// # Example
    /// ```rust,ignore
    /// let window_field = WindowFieldDef::new("sales", WindowOnlyOp::Rank, "sales_rank");
    /// ```
    pub fn new(field: &str, op: WindowOnlyOp, as_: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            op,
            as_: as_.into(),
        }
    }
}

/// Configuration parameters for window transformation
///
/// This struct encapsulates all the settings needed to perform window operations
/// on data, including the window field definition, frame specification, grouping,
/// and various options for output formatting.
#[derive(Debug, Clone)]
pub struct WindowTransform {
    /// The definition of the fields in the window, and what calculations to use
    pub window: WindowFieldDef,
    /// A frame specification as a two-element array indicating how the sliding window should proceed
    pub frame: [Option<f64>; 2],
    /// The data fields for partitioning the data objects into separate windows.
    /// Empty means "one window over the whole table".
    pub groupby: Vec<String>,
    /// Indicates if the sliding window frame should ignore peer values
    pub ignore_peers: bool,
    /// If true, normalize the cumulative frequency to the range `[0, 1]` in each group
    pub normalize: bool,
}

impl WindowTransform {
    /// Create a new WindowTransform with the specified window operation
    ///
    /// # Parameters
    /// * `window` - The window field definition specifying the field, operation, and output name
    ///
    /// # Returns
    /// A new `WindowTransform` instance with default settings:
    /// - Frame: [None, Some(0.0)] (unbounded preceding to current row)
    /// - No grouping
    /// - ignore_peers: false
    /// - normalize: false
    ///
    /// # Example
    /// ```rust,ignore
    /// let window_field = WindowFieldDef::new("value", WindowOnlyOp::Rank, "value_rank");
    /// let window_transform = WindowTransform::new(window_field);
    /// ```
    pub const fn new(window: WindowFieldDef) -> Self {
        Self {
            window,
            frame: [None, Some(0.0)], // Default value: [null, 0]
            groupby: Vec::new(),
            ignore_peers: false,
            normalize: false,
        }
    }

    /// Set the frame specification
    ///
    /// # Parameters
    /// * `frame` - A two-element array where the first element is the lower bound and
    ///   the second element is the upper bound of the window frame
    ///
    /// # Returns
    /// The modified `WindowTransform` instance with the updated frame setting
    ///
    /// # Example
    /// ```rust,ignore
    /// let window_transform = window_transform.with_frame([Some(-5.0), Some(5.0)]); // Window includes 5 rows before and after
    /// ```
    pub const fn with_frame(mut self, frame: [Option<f64>; 2]) -> Self {
        self.frame = frame;
        self
    }

    /// Partitions the rows by one or more fields, one window per combination.
    ///
    /// Each distinct combination of the fields is evaluated on its own. With
    /// no fields the whole table is one window, which is what `Rank`,
    /// `RowNumber` and the ECDF do for an ungrouped column.
    pub fn with_groupbys<I, S>(mut self, groupbys: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.groupby = groupbys.into_iter().map(Into::into).collect();
        self
    }

    /// Set the ignore_peers flag
    ///
    /// # Parameters
    /// * `ignore_peers` - If true, the window frame will ignore peer values (values that are equal when sorted)
    ///
    /// # Returns
    /// The modified `WindowTransform` instance with the updated ignore_peers setting
    ///
    /// # Example
    /// ```rust,ignore
    /// let window_transform = window_transform.with_ignore_peers(true);
    /// ```
    pub const fn with_ignore_peers(mut self, ignore_peers: bool) -> Self {
        self.ignore_peers = ignore_peers;
        self
    }

    /// Set the normalize flag
    ///
    /// # Parameters
    /// * `normalize` - If true, normalize the cumulative frequency to the range `[0, 1]` in each group
    ///
    /// # Returns
    /// The modified `WindowTransform` instance with the updated normalize setting
    ///
    /// # Example
    /// ```rust,ignore
    /// let window_transform = window_transform.with_normalize(true);
    /// ```
    pub const fn with_normalize(mut self, normalize: bool) -> Self {
        self.normalize = normalize;
        self
    }
}

impl<T: Mark> Chart<T> {
    /// Performs a window transformation on the chart's rows.
    ///
    /// A thin wrapper: the work is done by [`WindowTransform::apply`], which the
    /// spec layer calls directly. Keeping one implementation is what stops the
    /// typed API and the JSON dialect from computing different ranks.
    ///
    /// # Errors
    ///
    /// Fails when a field does not exist or an operation is not implemented.
    pub fn transform_window(mut self, params: WindowTransform) -> Result<Self, ChartonError> {
        self.data = params.apply(&self.data)?;
        if let Some(source) = self.source_data.take() {
            self.source_data = Some(params.apply(&source)?);
        }
        Ok(self)
    }
}

impl WindowTransform {
    /// Applies this window operation to a dataset, returning a new one.
    ///
    /// Strategy, unchanged from the typed path:
    /// 1. **Order persistence** — groups keep first-appearance order.
    /// 2. **Null handling** — a null input yields a null output.
    /// 3. **ECDF soundness** — nulls are filtered before the distribution is
    ///    computed so they cannot skew it.
    ///
    /// # Errors
    ///
    /// Fails when a field does not exist or an operation is not implemented.
    pub fn apply(&self, data: &Dataset) -> Result<Dataset, ChartonError> {
        let mut data = data.clone();
        if data.height() == 0 {
            return Ok(data);
        }
        let n = data.height();
        let field_name = &self.window.field;
        let output_name = &self.window.as_;
        let target_col = data.column(field_name)?;

        // --- PHASE 1: GROUPING (with stable first-appearance order) ---
        let group_columns: Vec<&ColumnVector> = self
            .groupby
            .iter()
            .map(|field| data.column(field))
            .collect::<Result<Vec<_>, _>>()?;

        let mut groups: HashMap<Vec<String>, Vec<usize>> = HashMap::new();
        let group_order: Vec<Vec<String>> = if self.groupby.is_empty() {
            // No groupby: the whole table is a single window.
            groups.insert(Vec::new(), (0..n).collect());
            vec![Vec::new()]
        } else {
            let mut order: Vec<Vec<String>> = Vec::new();
            for i in 0..n {
                // `groupby` is non-positional: a missing value becomes the
                // reserved "NA" group, keeping the row in its own window.
                let key: Vec<String> = group_columns
                    .iter()
                    .map(|col| col.label_with_missing(i))
                    .collect();
                if !groups.contains_key(&key) {
                    order.push(key.clone());
                }
                groups.entry(key).or_default().push(i);
            }
            order
        };

        // --- PHASE 3: OPERATION MATCHING ---
        match self.window.op {
            WindowOnlyOp::CumeDist => {
                // ECDF generates a new Dataset (row count changes due to padding)
                data = self.ecdf_with_padding(&data, groups, group_order)?;
            }
            WindowOnlyOp::CumulativeSum => {
                // Same row count as the input; accumulate in row order per group.
                let mut results = vec![f64::NAN; n];
                for key in group_order {
                    if let Some(indices) = groups.remove(&key) {
                        let mut acc = 0.0;
                        for idx in indices {
                            if let Some(v) = target_col.get(idx).to_f64() {
                                acc += v;
                                results[idx] = acc;
                            }
                        }
                    }
                }
                data.add_column(
                    output_name,
                    ColumnVector::Float64 {
                        data: results,
                        validity: None,
                    },
                )?;
            }
            WindowOnlyOp::RowNumber | WindowOnlyOp::Rank => {
                // Ranking operations maintain original row count.
                // Default to NaN so rows with Null inputs remain Null in output.
                let mut results = vec![f64::NAN; n];

                for key in group_order {
                    if let Some(mut indices) = groups.remove(&key) {
                        // Sort within group: Nulls Last
                        indices.sort_by(|&a, &b| {
                            let va = target_col.get(a).to_f64();
                            let vb = target_col.get(b).to_f64();
                            match (va, vb) {
                                (Some(x), Some(y)) => {
                                    x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal)
                                }
                                (None, Some(_)) => std::cmp::Ordering::Greater,
                                (Some(_), None) => std::cmp::Ordering::Less,
                                (None, None) => std::cmp::Ordering::Equal,
                            }
                        });

                        let mut last_val: Option<f64> = None;
                        let mut last_rank = 0;
                        let mut valid_count = 0;

                        for &idx in &indices {
                            let val = target_col.get(idx).to_f64();

                            // Only calculate for non-null values
                            if val.is_none() {
                                continue;
                            }

                            valid_count += 1;
                            match self.window.op {
                                WindowOnlyOp::RowNumber => {
                                    results[idx] = valid_count as f64;
                                }
                                WindowOnlyOp::Rank => {
                                    let rank = if val == last_val {
                                        last_rank
                                    } else {
                                        valid_count
                                    };
                                    results[idx] = rank as f64;
                                    last_val = val;
                                    last_rank = rank;
                                }
                                _ => unreachable!(),
                            }
                        }
                    }
                }
                // Updated to Float64 variant with validity: None
                data.add_column(
                    output_name,
                    ColumnVector::Float64 {
                        data: results,
                        validity: None,
                    },
                )?;
            }
            _ => {
                return Err(ChartonError::Unimplemented(format!(
                    "Operation {:?} not implemented",
                    self.window.op
                )));
            }
        }

        Ok(data)
    }

    /// ECDF with domain expansion: a step curve needs a start and an end point.
    fn ecdf_with_padding(
        &self,
        data: &Dataset,
        mut groups: HashMap<Vec<String>, Vec<usize>>,
        group_order: Vec<Vec<String>>,
    ) -> Result<Dataset, ChartonError> {
        let field_name = &self.window.field;
        let output_name = &self.window.as_;
        let target_col = data.column(field_name)?;

        // --- STEP 1: CALCULATE GLOBAL BOUNDARIES ---
        let mut global_min = f64::MAX;
        let mut global_max = f64::MIN;
        let mut found_any = false;

        for i in 0..data.height() {
            if let Some(v) = target_col.get(i).to_f64() {
                if v < global_min {
                    global_min = v;
                }
                if v > global_max {
                    global_max = v;
                }
                found_any = true;
            }
        }

        if !found_any {
            return Ok(Dataset::new());
        }

        // --- STEP 2: EXPAND ROWS ---
        let mut expanded_x = Vec::new();
        let mut expanded_y = Vec::new();
        // One output column per groupby field.
        let mut expanded_groups: Vec<Vec<String>> = vec![Vec::new(); self.groupby.len()];

        for group_key in group_order {
            if let Some(indices) = groups.remove(&group_key) {
                let mut valid_indices: Vec<usize> = indices
                    .into_iter()
                    .filter(|&idx| target_col.get(idx).to_f64().is_some())
                    .collect();

                if valid_indices.is_empty() {
                    continue;
                }

                valid_indices.sort_by(|&a, &b| {
                    target_col
                        .get(a)
                        .to_f64()
                        .partial_cmp(&target_col.get(b).to_f64())
                        .unwrap()
                });

                let group_size = valid_indices.len() as f64;
                let push_group = |groups: &mut Vec<Vec<String>>| {
                    for (field_index, label) in group_key.iter().enumerate() {
                        groups[field_index].push(label.clone());
                    }
                };

                // A. Start Padding
                expanded_x.push(global_min);
                expanded_y.push(0.0);
                if !self.groupby.is_empty() {
                    push_group(&mut expanded_groups);
                }

                // B. Actual Cumulative Points
                for (i, &idx) in valid_indices.iter().enumerate() {
                    let x_val = target_col.get(idx).to_f64().unwrap();
                    let count = (i + 1) as f64;
                    let y_val = if self.normalize {
                        count / group_size
                    } else {
                        count
                    };

                    expanded_x.push(x_val);
                    expanded_y.push(y_val);
                    if !self.groupby.is_empty() {
                        push_group(&mut expanded_groups);
                    }
                }

                // C. End Padding
                expanded_x.push(global_max);
                expanded_y.push(if self.normalize { 1.0 } else { group_size });
                if !self.groupby.is_empty() {
                    push_group(&mut expanded_groups);
                }
            }
        }

        // --- STEP 3: CONSTRUCT RESULT DATASET ---
        let mut new_ds = Dataset::new();
        // Updated to Float64 variant with validity: None
        new_ds.add_column(
            field_name,
            ColumnVector::Float64 {
                data: expanded_x,
                validity: None,
            },
        )?;
        new_ds.add_column(
            output_name,
            ColumnVector::Float64 {
                data: expanded_y,
                validity: None,
            },
        )?;

        for (field_index, g_name) in self.groupby.iter().enumerate() {
            new_ds.add_column(
                g_name,
                ColumnVector::String {
                    data: std::mem::take(&mut expanded_groups[field_index]),
                    validity: None,
                },
            )?;
        }

        Ok(new_ds)
    }
}
