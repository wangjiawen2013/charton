use crate::error::ChartonError;
use std::collections::HashSet;
use time::{Date, Duration, OffsetDateTime, Time};

/// The reserved label for a missing value on a **non-positional** aesthetic
/// (colour, shape, size) and for a transform's non-positional grouping.
///
/// Charton follows Vega-Lite and ggplot2, whose shared rule is simple: a missing
/// value never becomes a fabricated *position*, but a mark that still has a
/// valid position is not thrown away just because one of its aesthetics is
/// missing. Concretely:
///
/// * **Position (`x` / `y`)** — a row with a missing coordinate cannot be
///   placed, so it is dropped. On `mark_line` / `mark_area` that leaves a
///   visible gap, the honest rendering of an outage in a time series.
/// * **Non-position (colour, shape, size, and the `group` of a lane layout)** —
///   the coordinate is still valid, so the row is kept and its missing value is
///   keyed under this label. A colour scale paints it neutral grey and lists it
///   last in the legend; a lane layout treats it as one extra group.
///
/// This is why [`ColumnVector::unique_values`] never reports it: that list is
/// the *positional* domain, which drops missing values. Use
/// [`ColumnVector::labels_with_missing`] for the category list a non-positional
/// aesthetic should show.
pub const MISSING_CATEGORY: &str = "NA";

/// Encapsulates a single column of data with a high-performance memory layout.
///
/// Naming and structure are designed to be "Polars-friendly", allowing near
/// zero-cost conversion from Polars DataFrames while maintaining a
/// visualization-optimized architecture.
///
/// For temporal types, this enum leverages the Anchored Offset Mapping (ARTM)
/// philosophy, storing high-precision integers that are later normalized
/// against a reference anchor during rendering.
#[derive(Clone, Debug)]
pub enum ColumnVector {
    /// Boolean values (true/false). Nulls are tracked via a validity bitmask.
    Boolean {
        data: Vec<bool>,
        validity: Option<Vec<u8>>,
    },

    // --- Integer Types ---
    // Retained for memory efficiency in Wasm and zero-copy Polars compatibility.
    /// 8-bit signed integers.
    Int8 {
        data: Vec<i8>,
        validity: Option<Vec<u8>>,
    },
    /// 16-bit signed integers.
    Int16 {
        data: Vec<i16>,
        validity: Option<Vec<u8>>,
    },
    /// 32-bit signed integers.
    Int32 {
        data: Vec<i32>,
        validity: Option<Vec<u8>>,
    },
    /// 64-bit signed integers.
    Int64 {
        data: Vec<i64>,
        validity: Option<Vec<u8>>,
    },
    /// 32-bit unsigned integers. Often used for indexing or Categorical keys.
    UInt32 {
        data: Vec<u32>,
        validity: Option<Vec<u8>>,
    },
    /// 64-bit unsigned integers. Often used for large IDs or hashes.
    UInt64 {
        data: Vec<u64>,
        validity: Option<Vec<u8>>,
    },

    // --- Floating Point Types ---
    /// 32-bit floating point numbers.
    Float32 {
        data: Vec<f32>,
        validity: Option<Vec<u8>>,
    },
    /// 64-bit floating point numbers. The primary type for coordinate calculations.
    Float64 {
        data: Vec<f64>,
        validity: Option<Vec<u8>>,
    },

    // --- String & Categorical Types ---
    /// UTF-8 String data. Best for low-cardinality metadata (e.g., tooltips).
    String {
        data: Vec<String>,
        validity: Option<Vec<u8>>,
    },
    /// Categorical data using an index-to-dictionary mapping.
    /// Perfectly maps to Polars' `Categorical` or `Enum` types.
    Categorical {
        /// Physical indices pointing into the values vector.
        keys: Vec<u32>,
        /// The dictionary of unique string labels.
        values: Vec<String>,
        validity: Option<Vec<u8>>,
    },

    // --- Temporal Types ---
    // Stored as physical primitives (i32/i64) to ensure SIMD-friendly scaling.
    /// Date representing a calendar date (Year, Month, Day).
    ///
    /// Stored as an i32 representing the number of days since the UNIX Epoch (1970-01-01).
    /// Matches Polars' `Date` and supports efficient calendar arithmetic.
    Date {
        data: Vec<i32>,
        validity: Option<Vec<u8>>,
    },

    /// Datetime representing a specific point in time.
    ///
    /// Stored as an i64 representing elapsed time since the UNIX Epoch.
    Datetime {
        data: Vec<i64>,
        validity: Option<Vec<u8>>,
        /// Optional IANA timezone string (e.g., "UTC", "Asia/Singapore").
        /// Essential for correct label formatting on axes.
        timezone: Option<String>,
    },

    /// Duration representing a time span or interval.
    ///
    /// Stored as an i64.
    Duration {
        data: Vec<i64>,
        validity: Option<Vec<u8>>,
    },

    /// Time representing a specific time of day, independent of any date.
    ///
    /// Stored as an i64 representing the offset since midnight (00:00:00).
    Time {
        data: Vec<i64>,
        validity: Option<Vec<u8>>,
    },
}

/// Mapping raw types to semantic types allows the engine to automatically
/// select the appropriate Scale (Linear, Temporal, or Discrete) and validation rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticType {
    /// Quantitative/Numeric data that supports arithmetic and interpolation (e.g., 1.2, 100).
    /// Maps to: LinearScale, LogScale, SqrtScale.
    Continuous,

    /// Categorical or Qualitative data used for grouping or indexing (e.g., "Apple", "Orange").
    /// Maps to: DiscreteScale (Ordinal or Nominal).
    Discrete,

    /// Time-based data.
    Temporal,
}

/// Represents a dynamically-typed scalar value borrowed safely from a ColumnVector.
/// This acts as the single unified interface for extracting row-level data.
#[derive(Debug, Clone, PartialEq)]
pub enum AnyValue<'a> {
    Null,
    Boolean(bool),
    Int8(i8),
    Int16(i16),
    Int32(i32),
    Int64(i64),
    UInt32(u32),
    UInt64(u64),
    Float32(f32),
    Float64(f64),
    String(&'a str),
    Date(i32),
    Datetime(i64, Option<&'a str>),
    Duration(i64),
    Time(i64),
}

impl<'a> AnyValue<'a> {
    /// Safely casts any numeric or temporal type to f64.
    /// Handles NaN filtering and boolean mapping automatically.
    #[inline]
    pub const fn to_f64(&self) -> Option<f64> {
        match self {
            AnyValue::Null => None,
            AnyValue::Boolean(v) => Some(if *v { 1.0 } else { 0.0 }),
            AnyValue::Int8(v) => Some(*v as f64),
            AnyValue::Int16(v) => Some(*v as f64),
            AnyValue::Int32(v) => Some(*v as f64),
            AnyValue::Int64(v) => Some(*v as f64),
            AnyValue::UInt32(v) => Some(*v as f64),
            AnyValue::UInt64(v) => Some(*v as f64),
            AnyValue::Float32(v) => {
                if v.is_nan() {
                    None
                } else {
                    Some(*v as f64)
                }
            }
            AnyValue::Float64(v) => {
                if v.is_nan() {
                    None
                } else {
                    Some(*v)
                }
            }
            AnyValue::Date(v) => Some(*v as f64),
            AnyValue::Datetime(v, _) => Some(*v as f64),
            AnyValue::Duration(v) => Some(*v as f64),
            AnyValue::Time(v) => Some(*v as f64),
            AnyValue::String(_) => None,
        }
    }

    /// Formats the scalar value into an owned String for display/tooltips.
    pub fn to_string(&self) -> Option<String> {
        match self {
            AnyValue::Null => None,
            AnyValue::Boolean(v) => Some(v.to_string()),
            AnyValue::Int8(v) => Some(v.to_string()),
            AnyValue::Int16(v) => Some(v.to_string()),
            AnyValue::Int32(v) => Some(v.to_string()),
            AnyValue::Int64(v) => Some(v.to_string()),
            AnyValue::UInt32(v) => Some(v.to_string()),
            AnyValue::UInt64(v) => Some(v.to_string()),
            AnyValue::Float32(v) => {
                if v.is_nan() {
                    None
                } else {
                    Some(v.to_string())
                }
            }
            AnyValue::Float64(v) => {
                if v.is_nan() {
                    None
                } else {
                    Some(v.to_string())
                }
            }
            AnyValue::String(s) => Some(s.to_string()),
            AnyValue::Date(v) => Some(v.to_string()),
            AnyValue::Datetime(v, _) => Some(v.to_string()),
            AnyValue::Duration(v) => Some(v.to_string()),
            AnyValue::Time(v) => Some(v.to_string()),
        }
    }
}

impl ColumnVector {
    /// Returns a data-free copy that keeps only the physical-type metadata a
    /// transform needs to restore its output column.
    ///
    /// Transforms often start from an input column and must write their result
    /// back with the *same* physical type (a date stays a date, a categorical
    /// column keeps its dictionary). Cloning the whole column just to read its
    /// type would copy every row; this helper copies only the small metadata
    /// (a timezone string or a category dictionary) and drops the row data.
    ///
    /// Any type without restorable metadata falls back to an empty `Float64`
    /// prototype, which the transforms treat as "use the default output type".
    pub(crate) fn type_prototype(&self) -> Self {
        match self {
            Self::Datetime { timezone, .. } => Self::Datetime {
                data: Vec::new(),
                validity: None,
                timezone: timezone.clone(),
            },
            Self::Categorical { values, .. } => Self::Categorical {
                keys: Vec::new(),
                values: values.clone(),
                validity: None,
            },
            Self::Date { .. } => Self::Date {
                data: Vec::new(),
                validity: None,
            },
            Self::Duration { .. } => Self::Duration {
                data: Vec::new(),
                validity: None,
            },
            Self::Time { .. } => Self::Time {
                data: Vec::new(),
                validity: None,
            },
            _ => Self::Float64 {
                data: Vec::new(),
                validity: None,
            },
        }
    }

    /// Creates a Categorical column from pre-encoded keys and a dictionary.
    ///
    /// This is the preferred method for bridges (like Polars) where data is
    /// already physically separated into indices and values.
    pub const fn from_categorical(
        keys: Vec<u32>,
        values: Vec<String>,
        validity: Option<Vec<u8>>,
    ) -> Self {
        Self::Categorical {
            keys,
            values,
            validity,
        }
    }

    /// Creates a `Categorical` column from a sequence of strings.
    ///
    /// This method automatically handles:
    /// 1. Dictionary encoding (deduplicating strings into the `values` vector).
    /// 2. Null tracking (generating the `validity` bitmask if `None` is present).
    /// 3. Physical mapping (assigning `u32` keys to each entry).
    pub fn from_str_as_cat_opt<S, I>(iter: I) -> Self
    where
        S: AsRef<str>,
        I: IntoIterator<Item = Option<S>>,
    {
        let mut values = Vec::new();
        let mut lookup = std::collections::HashMap::new();
        let mut keys = Vec::new();

        let mut validity_builder = Vec::new();
        let mut current_byte = 0u8;
        let mut bit_idx = 0;
        let mut has_null = false;

        for item in iter {
            // Expand validity bitmask buffer
            if bit_idx == 8 {
                validity_builder.push(current_byte);
                current_byte = 0;
                bit_idx = 0;
            }

            match item {
                Some(s) => {
                    let s_ref = s.as_ref();
                    // Get existing key or create new one
                    let &mut key = lookup.entry(s_ref.to_string()).or_insert_with(|| {
                        let new_key = values.len() as u32;
                        values.push(s_ref.to_string());
                        new_key
                    });
                    keys.push(key);
                    // Mark as valid (1)
                    current_byte |= 1 << bit_idx;
                }
                None => {
                    keys.push(0); // Placeholder for null
                    has_null = true;
                    // Mark as invalid (0)
                }
            }
            bit_idx += 1;
        }

        // Push trailing validity bits
        if bit_idx > 0 {
            validity_builder.push(current_byte);
        }

        Self::Categorical {
            keys,
            values,
            validity: if has_null {
                Some(validity_builder)
            } else {
                None
            },
        }
    }

    /// no null version: support &str / String / &String
    pub fn from_str_as_cat<S, I>(iter: I) -> Self
    where
        S: AsRef<str>,
        I: IntoIterator<Item = S>,
    {
        Self::from_str_as_cat_opt(iter.into_iter().map(Some))
    }

    /// Infers the [SemanticType] of the column based on its internal storage variant.
    ///
    /// This is a low-latency operation used to guide the selection of
    /// visual encoding strategies (e.g., choosing a TemporalScale for Datetime).
    pub const fn semantic_type(&self) -> SemanticType {
        match self {
            // --- Continuous: Measurable numeric values ---
            ColumnVector::Float64 { .. }
            | ColumnVector::Float32 { .. }
            | ColumnVector::Int64 { .. }
            | ColumnVector::Int32 { .. }
            | ColumnVector::Int16 { .. }
            | ColumnVector::Int8 { .. }
            | ColumnVector::UInt64 { .. }
            | ColumnVector::UInt32 { .. } => SemanticType::Continuous,

            // --- Discrete: Qualitative categories ---
            ColumnVector::String { .. }
            | ColumnVector::Categorical { .. }
            | ColumnVector::Boolean { .. } => SemanticType::Discrete,

            // --- Temporal: Points or spans in time ---
            ColumnVector::Date { .. }
            | ColumnVector::Datetime { .. }
            | ColumnVector::Time { .. }
            | ColumnVector::Duration { .. } => SemanticType::Temporal,
        }
    }

    /// Returns a short string representation of the data type,
    /// consistent with Polars' naming conventions (e.g., "f64", "str", "datetime").
    ///
    /// This is used primarily for diagnostic printing and debugging,
    /// allowing users to quickly identify the physical storage of a column.
    pub const fn dtype_name(&self) -> &'static str {
        match self {
            // --- Floats ---
            ColumnVector::Float64 { .. } => "f64",
            ColumnVector::Float32 { .. } => "f32",

            // --- Signed Integers ---
            ColumnVector::Int64 { .. } => "i64",
            ColumnVector::Int32 { .. } => "i32",
            ColumnVector::Int16 { .. } => "i16",
            ColumnVector::Int8 { .. } => "i8",

            // --- Unsigned Integers ---
            ColumnVector::UInt64 { .. } => "u64",
            ColumnVector::UInt32 { .. } => "u32",

            // --- Booleans ---
            ColumnVector::Boolean { .. } => "bool",

            // --- Strings & Categorical ---
            ColumnVector::String { .. } => "str", // Polars uses "str" for String/Utf8
            ColumnVector::Categorical { .. } => "cat", // Consistent with Polars' Categorical shorthand

            // --- Temporal: Simplified Polars-style naming ---
            ColumnVector::Date { .. } => "date",

            // For Datetime, Time, and Duration, Polars usually clarifies the unit.
            // Since we return &'static str, we pick the most descriptive shorthand.
            ColumnVector::Datetime { .. } => "datetime[ns]",
            ColumnVector::Duration { .. } => "duration[ns]",
            ColumnVector::Time { .. } => "time[ns]",
        }
    }

    /// Returns the number of rows in this column.
    pub const fn len(&self) -> usize {
        match self {
            // Standard numeric and boolean types
            ColumnVector::Boolean { data, .. } => data.len(),
            ColumnVector::Int8 { data, .. } => data.len(),
            ColumnVector::Int16 { data, .. } => data.len(),
            ColumnVector::Int32 { data, .. } => data.len(),
            ColumnVector::Int64 { data, .. } => data.len(),
            ColumnVector::UInt32 { data, .. } => data.len(),
            ColumnVector::UInt64 { data, .. } => data.len(),
            ColumnVector::Float32 { data, .. } => data.len(),
            ColumnVector::Float64 { data, .. } => data.len(),

            // Strings
            ColumnVector::String { data, .. } => data.len(),

            // Categorical: The length is determined by the number of keys (indices),
            // not the number of unique values in the dictionary.
            ColumnVector::Categorical { keys, .. } => keys.len(),

            // Temporal types
            ColumnVector::Date { data, .. } => data.len(),
            ColumnVector::Datetime { data, .. } => data.len(),
            ColumnVector::Duration { data, .. } => data.len(),
            ColumnVector::Time { data, .. } => data.len(),
        }
    }

    /// Returns `true` if the column contains no elements.
    ///
    /// This is the preferred way to check for empty columns in Rust
    /// as it aligns with standard library collection APIs.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Checks if a specific row index is marked as valid in the optional bitmask.
    ///
    /// - If the mask is `None`, all rows are considered valid.
    /// - If the mask exists, it performs a bitwise check: (byte >> bit_offset) & 1.
    pub fn is_valid_in_mask(mask: &Option<Vec<u8>>, index: usize) -> bool {
        match mask {
            // No mask means data is 100% complete.
            None => true,
            Some(bits) => {
                let byte_idx = index / 8;
                let bit_idx = index % 8;

                // Get the specific byte, then check the bit at bit_idx.
                // We return false if the index is somehow out of bounds.
                bits.get(byte_idx)
                    .map(|&byte| (byte >> bit_idx) & 1 == 1)
                    .unwrap_or(false)
            }
        }
    }

    /// Single source of truth for retrieving cell data.
    pub fn get(&self, row: usize) -> AnyValue<'_> {
        if row >= self.len() || self.is_null(row) {
            return AnyValue::Null;
        }

        match self {
            ColumnVector::Boolean { data, .. } => AnyValue::Boolean(data[row]),
            ColumnVector::Int8 { data, .. } => AnyValue::Int8(data[row]),
            ColumnVector::Int16 { data, .. } => AnyValue::Int16(data[row]),
            ColumnVector::Int32 { data, .. } => AnyValue::Int32(data[row]),
            ColumnVector::Int64 { data, .. } => AnyValue::Int64(data[row]),
            ColumnVector::UInt32 { data, .. } => AnyValue::UInt32(data[row]),
            ColumnVector::UInt64 { data, .. } => AnyValue::UInt64(data[row]),
            ColumnVector::Float32 { data, .. } => AnyValue::Float32(data[row]),
            ColumnVector::Float64 { data, .. } => AnyValue::Float64(data[row]),
            ColumnVector::String { data, .. } => AnyValue::String(&data[row]),
            ColumnVector::Categorical { keys, values, .. } => {
                let key = keys[row] as usize;
                AnyValue::String(&values[key])
            }
            ColumnVector::Date { data, .. } => AnyValue::Date(data[row]),
            ColumnVector::Datetime { data, timezone, .. } => {
                AnyValue::Datetime(data[row], timezone.as_deref())
            }
            ColumnVector::Duration { data, .. } => AnyValue::Duration(data[row]),
            ColumnVector::Time { data, .. } => AnyValue::Time(data[row]),
        }
    }

    /// [WASM PREPARATION]: High-performance in-place capacity reuse.
    /// Clears the existing f64 vector and copies new data without reallocating heap memory.
    pub fn update_f64_data(&mut self, new_data: &[f64]) -> Result<(), ChartonError> {
        match self {
            ColumnVector::Float64 { data, .. } => {
                data.clear();
                data.extend_from_slice(new_data); // Extremely fast memcpy under the hood
                Ok(())
            }
            _ => Err(ChartonError::Data(
                "Cannot perform in-place f64 update on non-Float64 column".to_string(),
            )),
        }
    }

    /// Projects the entire column into a contiguous `f64` vector.
    ///
    /// This is a high-cost operation ($O(n)$ time + memory allocation).
    /// To maximize performance, the type-check is hoisted outside the loop,
    /// allowing the compiler to optimize the inner loops for specific data types
    /// and enabling SIMD auto-vectorization.
    pub fn to_f64_vec(&self) -> Vec<f64> {
        let n = self.len();
        let mut out = Vec::with_capacity(n);

        match self {
            // --- Floating Point Types ---
            // These require an explicit NaN check to ensure the output buffer
            // is safe for rendering (NaNs can cause issues in coordinate systems).
            ColumnVector::Float64 { data, validity } => {
                for (i, &v) in data.iter().enumerate().take(n) {
                    let is_valid = Self::is_valid_in_mask(validity, i);
                    out.push(if is_valid && !v.is_nan() { v } else { 0.0 });
                }
            }
            ColumnVector::Float32 { data, validity } => {
                for (i, &v) in data.iter().enumerate().take(n) {
                    let is_valid = Self::is_valid_in_mask(validity, i);
                    out.push(if is_valid && !v.is_nan() {
                        v as f64
                    } else {
                        0.0
                    });
                }
            }

            // --- 64-bit Integer & Temporal Types ---
            // Datetime, Duration, and Time are physically stored as i64.
            // We project the raw integer values into f64 for numerical calculations.
            ColumnVector::Int64 { data, validity }
            | ColumnVector::Datetime { data, validity, .. }
            | ColumnVector::Duration { data, validity, .. }
            | ColumnVector::Time { data, validity, .. } => {
                for (i, &v) in data.iter().enumerate().take(n) {
                    out.push(if Self::is_valid_in_mask(validity, i) {
                        v as f64
                    } else {
                        0.0
                    });
                }
            }

            // --- 32-bit Integer & Date Types ---
            // Date is physically stored as an i32 representing days since the Epoch.
            ColumnVector::Int32 { data, validity } | ColumnVector::Date { data, validity } => {
                for (i, &v) in data.iter().enumerate().take(n) {
                    out.push(if Self::is_valid_in_mask(validity, i) {
                        v as f64
                    } else {
                        0.0
                    });
                }
            }

            // --- Unsigned Integer Types ---
            // Handled separately to accommodate different underlying data types in the enum variants.
            ColumnVector::UInt32 { data, validity } => {
                for (i, &v) in data.iter().enumerate().take(n) {
                    out.push(if Self::is_valid_in_mask(validity, i) {
                        v as f64
                    } else {
                        0.0
                    });
                }
            }
            ColumnVector::UInt64 { data, validity } => {
                for (i, &v) in data.iter().enumerate().take(n) {
                    out.push(if Self::is_valid_in_mask(validity, i) {
                        v as f64
                    } else {
                        0.0
                    });
                }
            }

            // --- Small Integer Types ---
            ColumnVector::Int16 { data, validity } => {
                for (i, &v) in data.iter().enumerate().take(n) {
                    out.push(if Self::is_valid_in_mask(validity, i) {
                        v as f64
                    } else {
                        0.0
                    });
                }
            }
            ColumnVector::Int8 { data, validity } => {
                for (i, &v) in data.iter().enumerate().take(n) {
                    out.push(if Self::is_valid_in_mask(validity, i) {
                        v as f64
                    } else {
                        0.0
                    });
                }
            }

            // --- Boolean Type ---
            // Logical mapping where true becomes 1.0 and false becomes 0.0.
            ColumnVector::Boolean { data, validity } => {
                for (i, &v) in data.iter().enumerate().take(n) {
                    out.push(if Self::is_valid_in_mask(validity, i) && v {
                        1.0
                    } else {
                        0.0
                    });
                }
            }

            // --- Non-Numeric Types ---
            // Strings and Categorical data cannot be projected to a continuous numerical scale.
            // We return a zero-filled vector of length `n` as a safe fallback.
            ColumnVector::String { .. } | ColumnVector::Categorical { .. } => {
                out.resize(n, 0.0);
            }
        }

        out
    }

    /// Projects the column into a vector of `Option<f64>`, preserving the original
    /// null/validity states. Useful for statistical calculations where nulls
    /// should not be coerced to 0.0.
    pub fn to_f64_options(&self) -> Vec<Option<f64>> {
        (0..self.len()).map(|i| self.get(i).to_f64()).collect()
    }

    /// Creates a new ColumnVector containing only the specified rows based on the provided indices.
    ///
    /// This is a fundamental operation for filtering, sorting, and shuffling.
    /// It preserves the original variant type and re-indexes the validity
    /// bitmask to ensure null-state consistency after row reordering.
    pub fn take(&self, indices: &[usize]) -> Self {
        match self {
            // --- Floating Point Types ---
            ColumnVector::Float64 { data, validity } => ColumnVector::Float64 {
                data: indices.iter().map(|&i| data[i]).collect(),
                validity: self.take_validity(validity, indices),
            },
            ColumnVector::Float32 { data, validity } => ColumnVector::Float32 {
                data: indices.iter().map(|&i| data[i]).collect(),
                validity: self.take_validity(validity, indices),
            },

            // --- Integer Types ---
            ColumnVector::Int64 { data, validity } => ColumnVector::Int64 {
                data: indices.iter().map(|&i| data[i]).collect(),
                validity: self.take_validity(validity, indices),
            },
            ColumnVector::Int32 { data, validity } => ColumnVector::Int32 {
                data: indices.iter().map(|&i| data[i]).collect(),
                validity: self.take_validity(validity, indices),
            },
            ColumnVector::Int16 { data, validity } => ColumnVector::Int16 {
                data: indices.iter().map(|&i| data[i]).collect(),
                validity: self.take_validity(validity, indices),
            },
            ColumnVector::Int8 { data, validity } => ColumnVector::Int8 {
                data: indices.iter().map(|&i| data[i]).collect(),
                validity: self.take_validity(validity, indices),
            },
            ColumnVector::UInt64 { data, validity } => ColumnVector::UInt64 {
                data: indices.iter().map(|&i| data[i]).collect(),
                validity: self.take_validity(validity, indices),
            },
            ColumnVector::UInt32 { data, validity } => ColumnVector::UInt32 {
                data: indices.iter().map(|&i| data[i]).collect(),
                validity: self.take_validity(validity, indices),
            },

            // --- Boolean Type ---
            ColumnVector::Boolean { data, validity } => ColumnVector::Boolean {
                data: indices.iter().map(|&i| data[i]).collect(),
                validity: self.take_validity(validity, indices),
            },

            // --- Strings & Categorical Types ---
            ColumnVector::String { data, validity } => ColumnVector::String {
                data: indices.iter().map(|&i| data[i].clone()).collect(),
                validity: self.take_validity(validity, indices),
            },
            ColumnVector::Categorical {
                keys,
                values,
                validity,
            } => ColumnVector::Categorical {
                keys: indices.iter().map(|&i| keys[i]).collect(),
                values: values.clone(), // The dictionary/mapping is preserved
                validity: self.take_validity(validity, indices),
            },

            // --- Temporal Types ---
            ColumnVector::Date { data, validity } => ColumnVector::Date {
                data: indices.iter().map(|&i| data[i]).collect(),
                validity: self.take_validity(validity, indices),
            },
            ColumnVector::Datetime {
                data,
                validity,
                timezone,
            } => ColumnVector::Datetime {
                data: indices.iter().map(|&i| data[i]).collect(),
                validity: self.take_validity(validity, indices),
                timezone: timezone.clone(),
            },
            ColumnVector::Duration { data, validity } => ColumnVector::Duration {
                data: indices.iter().map(|&i| data[i]).collect(),
                validity: self.take_validity(validity, indices),
            },
            ColumnVector::Time { data, validity } => ColumnVector::Time {
                data: indices.iter().map(|&i| data[i]).collect(),
                validity: self.take_validity(validity, indices),
            },
        }
    }

    /// Re-indexes the packed bitmask (validity map) based on the provided row indices.
    ///
    /// This function creates a new bitmask where each bit represents the validity
    /// of the row at that position in the new index set. If the input validity
    /// is None, it implies all rows are valid, and None is returned.
    fn take_validity(&self, validity: &Option<Vec<u8>>, indices: &[usize]) -> Option<Vec<u8>> {
        // If the original column has no nulls (None), the new column won't either.
        validity.as_ref()?;

        let num_rows = indices.len();
        // Allocate a zeroed bitmask. 0 means Null/Invalid by default.
        let mut new_mask = vec![0u8; num_rows.div_ceil(8)];

        for (new_idx, &old_idx) in indices.iter().enumerate() {
            // Check if the original row was valid using the helper method.
            if Self::is_valid_in_mask(validity, old_idx) {
                let byte_idx = new_idx / 8;
                let bit_idx = new_idx % 8;
                // Set the corresponding bit to 1 (Valid).
                new_mask[byte_idx] |= 1 << bit_idx;
            }
        }

        Some(new_mask)
    }

    /// Returns true if any row is null (validity bitmask or `NaN`).
    pub fn has_null(&self) -> bool {
        (0..self.len()).any(|i| self.is_null(i))
    }

    /// Returns true if the value at the given row is considered "null".
    ///
    /// This method is the "source of truth" for data presence. It checks:
    /// 1. The validity bitmask (if present, a 0 bit indicates a Null value).
    /// 2. Floating-point NaN (Not-a-Number) status, which is also treated as Null.
    pub fn is_null(&self, row: usize) -> bool {
        match self {
            // Floating-point types require a dual check: the bitmask AND NaN status.
            ColumnVector::Float64 { data, validity } => {
                !Self::is_valid_in_mask(validity, row) || data[row].is_nan()
            }
            ColumnVector::Float32 { data, validity } => {
                !Self::is_valid_in_mask(validity, row) || data[row].is_nan()
            }

            // For all other types (Integers, Strings, Categorical, Temporal),
            // Null status is determined solely by the validity bitmask.
            _ => !Self::is_valid_in_mask(self.get_validity_mask(), row),
        }
    }

    /// Provides a reference to the optional validity bitmask for this column.
    ///
    /// The bitmask uses a packed `u8` format where each bit represents the
    /// validity of a row (1 for Valid, 0 for Null).
    pub const fn get_validity_mask(&self) -> &Option<Vec<u8>> {
        match self {
            ColumnVector::Float64 { validity, .. } => validity,
            ColumnVector::Float32 { validity, .. } => validity,
            ColumnVector::Int8 { validity, .. } => validity,
            ColumnVector::Int16 { validity, .. } => validity,
            ColumnVector::Int32 { validity, .. } => validity,
            ColumnVector::Int64 { validity, .. } => validity,
            ColumnVector::UInt32 { validity, .. } => validity,
            ColumnVector::UInt64 { validity, .. } => validity,
            ColumnVector::Boolean { validity, .. } => validity,
            ColumnVector::String { validity, .. } => validity,
            ColumnVector::Categorical { validity, .. } => validity,
            ColumnVector::Date { validity, .. } => validity,
            ColumnVector::Datetime { validity, .. } => validity,
            ColumnVector::Time { validity, .. } => validity,
            ColumnVector::Duration { validity, .. } => validity,
        }
    }

    /// Returns the number of unique non-null values in the column.
    ///
    /// The 'Null' state is determined strictly by the validity bitmask.
    /// For floating-point types, NaNs are treated as valid unique values if
    /// the bitmask marks the row as valid.
    pub fn n_unique(&self) -> usize {
        // --- FAST PATH: Categorical ---
        if let ColumnVector::Categorical { values, .. } = self {
            return values.len();
        }

        // Every arm collects the distinct values of one column into a set.
        macro_rules! unique_impl {
            ($data:expr, $validity:expr) => {{
                let data = $data;
                let validity = $validity;
                let mut seen = HashSet::new();
                for i in 0..data.len() {
                    if Self::is_valid_in_mask(validity, i) {
                        seen.insert(data[i].clone());
                    }
                }
                seen.len()
            }};
        }

        match self {
            ColumnVector::Categorical { .. } => unreachable!(),

            // --- FLOAT PATHS ---
            // Even though we use validity masks, we still normalize -0.0 and 0.0
            // so they are not counted as two different unique values.
            ColumnVector::Float64 { data, validity } => {
                let mut seen = HashSet::new();
                for (i, &value) in data.iter().enumerate() {
                    if Self::is_valid_in_mask(validity, i) {
                        seen.insert(if value == 0.0 { 0.0 } else { value }.to_bits());
                    }
                }
                seen.len()
            }
            ColumnVector::Float32 { data, validity } => {
                let mut seen = HashSet::new();
                for (i, &value) in data.iter().enumerate() {
                    if Self::is_valid_in_mask(validity, i) {
                        seen.insert(if value == 0.0 { 0.0 } else { value }.to_bits());
                    }
                }
                seen.len()
            }

            // --- ALL OTHER PATHS ---
            ColumnVector::String { data, validity } => unique_impl!(data, validity),
            ColumnVector::Int64 { data, validity } => unique_impl!(data, validity),
            ColumnVector::Int32 { data, validity } => unique_impl!(data, validity),
            ColumnVector::Int16 { data, validity } => unique_impl!(data, validity),
            ColumnVector::Int8 { data, validity } => unique_impl!(data, validity),
            ColumnVector::UInt64 { data, validity } => unique_impl!(data, validity),
            ColumnVector::UInt32 { data, validity } => unique_impl!(data, validity),
            ColumnVector::Boolean { data, validity } => unique_impl!(data, validity),
            ColumnVector::Date { data, validity } => unique_impl!(data, validity),
            ColumnVector::Datetime { data, validity, .. } => unique_impl!(data, validity),
            ColumnVector::Duration { data, validity, .. } => unique_impl!(data, validity),
            ColumnVector::Time { data, validity, .. } => unique_impl!(data, validity),
        }
    }

    /// The label of one row for a non-positional aesthetic: the cell's string,
    /// or [`MISSING_CATEGORY`] when the cell is null (validity bit or `NaN`).
    ///
    /// This is the per-row counterpart of [`labels_with_missing`], so a row's
    /// label always appears in the list that list returns.
    ///
    /// [`labels_with_missing`]: Self::labels_with_missing
    pub fn label_with_missing(&self, row: usize) -> String {
        self.get(row)
            .to_string()
            .unwrap_or_else(|| MISSING_CATEGORY.to_string())
    }

    /// The category list a non-positional aesthetic should show.
    ///
    /// It is [`unique_values`](Self::unique_values) with one addition: if the
    /// column has any missing value, the reserved [`MISSING_CATEGORY`] label is
    /// appended last (a literal `"NA"` in the data is moved to that slot rather
    /// than duplicated).
    ///
    /// Use this for colour/shape/size domains so observations with a missing
    /// aesthetic are kept and listed; use [`unique_values`](Self::unique_values)
    /// for positional domains, which drop missing values.
    pub fn labels_with_missing(&self) -> Vec<String> {
        let mut labels = self.unique_values();
        let missing_position = labels.iter().position(|label| label == MISSING_CATEGORY);
        if let Some(position) = missing_position {
            labels.remove(position);
        }
        if missing_position.is_some() || self.has_null() {
            labels.push(MISSING_CATEGORY.to_string());
        }
        labels
    }

    /// Returns a stable, unique list of values as Strings for Discrete scales.
    ///
    /// The 'Null' state is determined strictly by the validity bitmask.
    /// This method preserves the "First Appearance" order to ensure stable
    /// visual mapping in charts (e.g., consistent color assignment).
    pub fn unique_values(&self) -> Vec<String> {
        // --- FAST PATH: Categorical ---
        if let ColumnVector::Categorical { values, .. } = self {
            return values.clone();
        }

        let mut result = Vec::new();

        match self {
            ColumnVector::Categorical { .. } => unreachable!(),

            // --- FLOAT PATHS ---
            // We trust the validity mask. NaNs are included if valid.
            // We normalize -0.0 and 0.0 to prevent duplicate string entries.
            ColumnVector::Float64 { data, validity } => {
                let mut seen = HashSet::new();
                for (i, &v) in data.iter().enumerate() {
                    if Self::is_valid_in_mask(validity, i) {
                        let norm = if v == 0.0 { 0.0 } else { v };
                        if seen.insert(norm.to_bits()) {
                            result.push(v.to_string());
                        }
                    }
                }
            }
            ColumnVector::Float32 { data, validity } => {
                let mut seen = HashSet::new();
                for (i, &v) in data.iter().enumerate() {
                    if Self::is_valid_in_mask(validity, i) {
                        let norm = if v == 0.0 { 0.0 } else { v };
                        if seen.insert(norm.to_bits()) {
                            result.push(v.to_string());
                        }
                    }
                }
            }

            // --- STRING PATH ---
            ColumnVector::String { data, validity } => {
                let mut seen = HashSet::new();
                for (i, s) in data.iter().enumerate() {
                    if Self::is_valid_in_mask(validity, i) && seen.insert(s) {
                        result.push(s.clone());
                    }
                }
            }

            // --- PRIMITIVE & TEMPORAL PATHS ---
            _ => {
                self.collect_unique_primitives_as_strings(&mut result);
            }
        }
        result
    }

    /// Internal helper that uses i128 casting to deduplicate various integer and
    /// temporal types into a single stable String vector.
    fn collect_unique_primitives_as_strings(&self, result: &mut Vec<String>) {
        let mut seen = HashSet::<i128>::new();

        macro_rules! collect_cast {
            ($data:expr, $validity:expr) => {
                for (i, &v) in $data.iter().enumerate() {
                    if Self::is_valid_in_mask($validity, i) && seen.insert(v as i128) {
                        result.push(v.to_string());
                    }
                }
            };
        }

        match self {
            ColumnVector::Int8 { data, validity } => collect_cast!(data, validity),
            ColumnVector::Int16 { data, validity } => collect_cast!(data, validity),
            ColumnVector::Int32 { data, validity } => collect_cast!(data, validity),
            ColumnVector::Int64 { data, validity } => collect_cast!(data, validity),
            ColumnVector::UInt64 { data, validity } => collect_cast!(data, validity),
            ColumnVector::UInt32 { data, validity } => collect_cast!(data, validity),

            ColumnVector::Date { data, validity } => collect_cast!(data, validity),
            ColumnVector::Datetime { data, validity, .. } => collect_cast!(data, validity),
            ColumnVector::Duration { data, validity, .. } => collect_cast!(data, validity),
            ColumnVector::Time { data, validity, .. } => collect_cast!(data, validity),

            ColumnVector::Boolean { data, validity } => {
                for (i, &v) in data.iter().enumerate() {
                    if Self::is_valid_in_mask(validity, i) && seen.insert(if v { 1 } else { 0 }) {
                        result.push(v.to_string());
                    }
                }
            }
            _ => {}
        }
    }

    /// Computes both minimum and maximum values in a single pass.
    ///
    /// Returns a tuple `(min, max)` as `f64`. This method respects the
    /// validity bitmask and filters out floating-point NaNs for accurate ranges.
    pub fn min_max(&self) -> (f64, f64) {
        match self {
            ColumnVector::Float64 { data, validity } => {
                Self::scan_with_mask(data, validity, |&v| v)
            }
            ColumnVector::Float32 { data, validity } => {
                Self::scan_with_mask(data, validity, |&v| v as f64)
            }
            ColumnVector::Int64 { data, validity } => {
                Self::scan_with_mask(data, validity, |&v| v as f64)
            }
            ColumnVector::Int32 { data, validity } => {
                Self::scan_with_mask(data, validity, |&v| v as f64)
            }
            ColumnVector::Int16 { data, validity } => {
                Self::scan_with_mask(data, validity, |&v| v as f64)
            }
            ColumnVector::Int8 { data, validity } => {
                Self::scan_with_mask(data, validity, |&v| v as f64)
            }
            ColumnVector::UInt64 { data, validity } => {
                Self::scan_with_mask(data, validity, |&v| v as f64)
            }
            ColumnVector::UInt32 { data, validity } => {
                Self::scan_with_mask(data, validity, |&v| v as f64)
            }
            ColumnVector::Date { data, validity } => {
                Self::scan_with_mask(data, validity, |&v| v as f64)
            }
            ColumnVector::Datetime { data, validity, .. } => {
                Self::scan_with_mask(data, validity, |&v| v as f64)
            }
            ColumnVector::Duration { data, validity, .. } => {
                Self::scan_with_mask(data, validity, |&v| v as f64)
            }
            ColumnVector::Time { data, validity, .. } => {
                Self::scan_with_mask(data, validity, |&v| v as f64)
            }
            _ => (0.0, 0.0),
        }
    }

    /// Folds `(min, max)` over a masked numeric column, ignoring nulls and NaNs.
    fn scan_with_mask<T, F>(data: &[T], validity: &Option<Vec<u8>>, convert: F) -> (f64, f64)
    where
        F: Fn(&T) -> f64,
    {
        let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
        for (i, item) in data.iter().enumerate() {
            if Self::is_valid_in_mask(validity, i) {
                let value = convert(item);
                // NaNs must be skipped or they poison every comparison.
                if !value.is_nan() {
                    min = min.min(value);
                    max = max.max(value);
                }
            }
        }
        (min, max)
    }

    /// Converts an Apache Arrow Array into a Charton ColumnVector.
    ///
    /// Arrow temporal values are normalized to nanoseconds (charton's internal
    /// representation), so second/millisecond/microsecond units are scaled on
    /// ingestion.
    #[cfg(feature = "arrow")]
    pub fn from_arrow(array: &dyn crate::arrow::array::Array) -> Result<Self, ChartonError> {
        use crate::arrow::array::*;
        use crate::arrow::datatypes::*;

        match array.data_type() {
            // --- FLOATING POINT ---
            DataType::Float64 => {
                let arr = array.as_primitive::<Float64Type>();
                let (data, validity) = Self::extract_arrow_primitives(arr);
                Ok(ColumnVector::Float64 { data, validity })
            }
            DataType::Float32 => {
                let arr = array.as_primitive::<Float32Type>();
                let (data, validity) = Self::extract_arrow_primitives(arr);
                Ok(ColumnVector::Float32 { data, validity })
            }

            // --- INTEGERS ---
            DataType::Int64 => {
                let arr = array.as_primitive::<Int64Type>();
                let (data, validity) = Self::extract_arrow_primitives(arr);
                Ok(ColumnVector::Int64 { data, validity })
            }
            DataType::Int32 => {
                let arr = array.as_primitive::<Int32Type>();
                let (data, validity) = Self::extract_arrow_primitives(arr);
                Ok(ColumnVector::Int32 { data, validity })
            }
            DataType::UInt32 => {
                let arr = array.as_primitive::<UInt32Type>();
                let (data, validity) = Self::extract_arrow_primitives(arr);
                Ok(ColumnVector::UInt32 { data, validity })
            }
            DataType::UInt64 => {
                let arr = array.as_primitive::<UInt64Type>();
                let (data, validity) = Self::extract_arrow_primitives(arr);
                Ok(ColumnVector::UInt64 { data, validity })
            }

            // --- STRINGS ---
            DataType::Utf8 | DataType::LargeUtf8 => {
                let (data, validity) =
                    if let Some(arr) = array.as_any().downcast_ref::<StringArray>() {
                        Self::collect_arrow_strings(arr)
                    } else if let Some(arr) = array.as_any().downcast_ref::<LargeStringArray>() {
                        Self::collect_arrow_strings(arr)
                    } else {
                        return Err(ChartonError::Data(
                            "Failed to downcast string array".to_string(),
                        ));
                    };
                Ok(ColumnVector::String { data, validity })
            }

            // --- TEMPORAL & DURATION ---
            DataType::Timestamp(unit, tz) => {
                let (raw, validity) = match unit {
                    TimeUnit::Second => {
                        Self::extract_arrow_primitives(array.as_primitive::<TimestampSecondType>())
                    }
                    TimeUnit::Millisecond => Self::extract_arrow_primitives(
                        array.as_primitive::<TimestampMillisecondType>(),
                    ),
                    TimeUnit::Microsecond => Self::extract_arrow_primitives(
                        array.as_primitive::<TimestampMicrosecondType>(),
                    ),
                    TimeUnit::Nanosecond => Self::extract_arrow_primitives(
                        array.as_primitive::<TimestampNanosecondType>(),
                    ),
                };
                let data = Self::scale_to_nanos(raw, Self::arrow_time_unit_factor(unit));
                Ok(ColumnVector::Datetime {
                    data,
                    validity,
                    timezone: tz.as_ref().map(|s| s.to_string()),
                })
            }
            DataType::Date32 => {
                let arr = array.as_primitive::<Date32Type>();
                let (data, validity) = Self::extract_arrow_primitives(arr);
                Ok(ColumnVector::Date { data, validity })
            }
            DataType::Duration(unit) => {
                let (raw, validity) = match unit {
                    TimeUnit::Second => {
                        Self::extract_arrow_primitives(array.as_primitive::<DurationSecondType>())
                    }
                    TimeUnit::Millisecond => Self::extract_arrow_primitives(
                        array.as_primitive::<DurationMillisecondType>(),
                    ),
                    TimeUnit::Microsecond => Self::extract_arrow_primitives(
                        array.as_primitive::<DurationMicrosecondType>(),
                    ),
                    TimeUnit::Nanosecond => Self::extract_arrow_primitives(
                        array.as_primitive::<DurationNanosecondType>(),
                    ),
                };
                let data = Self::scale_to_nanos(raw, Self::arrow_time_unit_factor(unit));
                Ok(ColumnVector::Duration { data, validity })
            }
            // Time32 is physically i32 and only supports second/millisecond units.
            DataType::Time32(unit) => {
                let (raw, validity) = match unit {
                    TimeUnit::Second => {
                        Self::extract_arrow_primitives(array.as_primitive::<Time32SecondType>())
                    }
                    TimeUnit::Millisecond => Self::extract_arrow_primitives(
                        array.as_primitive::<Time32MillisecondType>(),
                    ),
                    other => {
                        return Err(ChartonError::Data(format!(
                            "Unsupported Arrow Time32 unit: {other:?}"
                        )));
                    }
                };
                let factor = Self::arrow_time_unit_factor(unit);
                let data: Vec<i64> = raw.into_iter().map(|v| v as i64 * factor).collect();
                Ok(ColumnVector::Time { data, validity })
            }
            DataType::Time64(unit) => {
                let (raw, validity) = match unit {
                    TimeUnit::Microsecond => Self::extract_arrow_primitives(
                        array.as_primitive::<Time64MicrosecondType>(),
                    ),
                    TimeUnit::Nanosecond => {
                        Self::extract_arrow_primitives(array.as_primitive::<Time64NanosecondType>())
                    }
                    other => {
                        return Err(ChartonError::Data(format!(
                            "Unsupported Arrow Time64 unit: {other:?}"
                        )));
                    }
                };
                let data = Self::scale_to_nanos(raw, Self::arrow_time_unit_factor(unit));
                Ok(ColumnVector::Time { data, validity })
            }

            _ => Err(ChartonError::Data(format!(
                "Unsupported Arrow type: {:?}",
                array.data_type()
            ))),
        }
    }

    /// Number of nanoseconds contained in a single Arrow [`TimeUnit`].
    #[cfg(feature = "arrow")]
    const fn arrow_time_unit_factor(unit: &crate::arrow::datatypes::TimeUnit) -> i64 {
        use crate::arrow::datatypes::TimeUnit;
        match unit {
            TimeUnit::Second => 1_000_000_000,
            TimeUnit::Millisecond => 1_000_000,
            TimeUnit::Microsecond => 1_000,
            TimeUnit::Nanosecond => 1,
        }
    }

    /// Scales physical Arrow temporal values (i64) to nanoseconds.
    #[cfg(feature = "arrow")]
    fn scale_to_nanos(values: Vec<i64>, factor: i64) -> Vec<i64> {
        if factor == 1 {
            values
        } else {
            values
                .into_iter()
                .map(|v| v.saturating_mul(factor))
                .collect()
        }
    }

    #[cfg(feature = "arrow")]
    fn extract_arrow_primitives<T>(
        arr: &crate::arrow::array::PrimitiveArray<T>,
    ) -> (Vec<T::Native>, Option<Vec<u8>>)
    where
        T: crate::arrow::datatypes::ArrowPrimitiveType,
    {
        use crate::arrow::array::Array as _;

        let data = arr.values().to_vec();
        let validity = arr.nulls().map(|nb| nb.buffer().as_slice().to_vec());
        (data, validity)
    }

    /// Collects a nullable Arrow byte/string array into owned strings.
    #[cfg(feature = "arrow")]
    fn collect_arrow_strings<T>(
        arr: &crate::arrow::array::GenericByteArray<T>,
    ) -> (Vec<String>, Option<Vec<u8>>)
    where
        T: crate::arrow::datatypes::ByteArrayType,
        T::Native: std::fmt::Display,
    {
        use crate::arrow::array::Array as _;

        collect_with_validity(
            (0..arr.len()).map(|i| {
                if arr.is_valid(i) {
                    Some(arr.value(i).to_string())
                } else {
                    None
                }
            }),
            String::new(),
        )
    }

    /// Creates a new ColumnVector containing a sub-range of the data.
    ///
    /// This follows Charton's columnar layout: slicing owned data for eager operations.
    /// The validity bitmask (if present) is sliced and bit-shifted to maintain alignment.
    pub fn slice(&self, offset: usize, len: usize) -> Self {
        // Safety: Prevent out-of-bounds panics by saturating the range based on actual length.
        let total_len = self.len();
        let actual_offset = offset.min(total_len);
        let end = (actual_offset + len).min(total_len);
        let actual_len = end - actual_offset;

        match self {
            // --- Boolean Variant ---
            ColumnVector::Boolean { data, validity } => ColumnVector::Boolean {
                data: data[actual_offset..end].to_vec(),
                validity: validity
                    .as_ref()
                    .map(|v| self.slice_validity(v, actual_offset, actual_len)),
            },

            // --- Integer Variants ---
            ColumnVector::Int8 { data, validity } => ColumnVector::Int8 {
                data: data[actual_offset..end].to_vec(),
                validity: validity
                    .as_ref()
                    .map(|v| self.slice_validity(v, actual_offset, actual_len)),
            },
            ColumnVector::Int16 { data, validity } => ColumnVector::Int16 {
                data: data[actual_offset..end].to_vec(),
                validity: validity
                    .as_ref()
                    .map(|v| self.slice_validity(v, actual_offset, actual_len)),
            },
            ColumnVector::Int32 { data, validity } => ColumnVector::Int32 {
                data: data[actual_offset..end].to_vec(),
                validity: validity
                    .as_ref()
                    .map(|v| self.slice_validity(v, actual_offset, actual_len)),
            },
            ColumnVector::Int64 { data, validity } => ColumnVector::Int64 {
                data: data[actual_offset..end].to_vec(),
                validity: validity
                    .as_ref()
                    .map(|v| self.slice_validity(v, actual_offset, actual_len)),
            },
            ColumnVector::UInt32 { data, validity } => ColumnVector::UInt32 {
                data: data[actual_offset..end].to_vec(),
                validity: validity
                    .as_ref()
                    .map(|v| self.slice_validity(v, actual_offset, actual_len)),
            },
            ColumnVector::UInt64 { data, validity } => ColumnVector::UInt64 {
                data: data[actual_offset..end].to_vec(),
                validity: validity
                    .as_ref()
                    .map(|v| self.slice_validity(v, actual_offset, actual_len)),
            },

            // --- Floating Point Variants ---
            ColumnVector::Float32 { data, validity } => ColumnVector::Float32 {
                data: data[actual_offset..end].to_vec(),
                validity: validity
                    .as_ref()
                    .map(|v| self.slice_validity(v, actual_offset, actual_len)),
            },
            ColumnVector::Float64 { data, validity } => ColumnVector::Float64 {
                data: data[actual_offset..end].to_vec(),
                validity: validity
                    .as_ref()
                    .map(|v| self.slice_validity(v, actual_offset, actual_len)),
            },

            // --- String & Categorical Variants ---
            ColumnVector::String { data, validity } => ColumnVector::String {
                data: data[actual_offset..end].to_vec(),
                validity: validity
                    .as_ref()
                    .map(|v| self.slice_validity(v, actual_offset, actual_len)),
            },
            ColumnVector::Categorical {
                keys,
                values,
                validity,
            } => ColumnVector::Categorical {
                keys: keys[actual_offset..end].to_vec(),
                values: values.clone(), // Dictionary remains shared
                validity: validity
                    .as_ref()
                    .map(|v| self.slice_validity(v, actual_offset, actual_len)),
            },

            // --- Temporal Variants ---
            ColumnVector::Date { data, validity } => ColumnVector::Date {
                data: data[actual_offset..end].to_vec(),
                validity: validity
                    .as_ref()
                    .map(|v| self.slice_validity(v, actual_offset, actual_len)),
            },
            ColumnVector::Time { data, validity } => ColumnVector::Time {
                data: data[actual_offset..end].to_vec(),
                validity: validity
                    .as_ref()
                    .map(|v| self.slice_validity(v, actual_offset, actual_len)),
            },
            ColumnVector::Datetime {
                data,
                validity,
                timezone,
            } => ColumnVector::Datetime {
                data: data[actual_offset..end].to_vec(),
                validity: validity
                    .as_ref()
                    .map(|v| self.slice_validity(v, actual_offset, actual_len)),
                timezone: timezone.clone(),
            },
            ColumnVector::Duration { data, validity } => ColumnVector::Duration {
                data: data[actual_offset..end].to_vec(),
                validity: validity
                    .as_ref()
                    .map(|v| self.slice_validity(v, actual_offset, actual_len)),
            },
        }
    }

    /// Slices a validity bitmap [u8] by accounting for bit-level offsets.
    ///
    /// Since the 'offset' might not be a multiple of 8, we cannot simply slice the bytes.
    /// This function performs bit-shifting to realign the bits so that the new bitmap
    /// starts at bit 0 for the first row of the sliced data.
    fn slice_validity(&self, v: &[u8], offset: usize, len: usize) -> Vec<u8> {
        if len == 0 {
            return Vec::new();
        }

        let n_bytes = len.div_ceil(8);
        let mut new_v = Vec::with_capacity(n_bytes);

        let byte_offset = offset / 8;
        let bit_shift = offset % 8;

        if bit_shift == 0 {
            // OPTIMIZATION: If the offset is byte-aligned, perform a direct slice copy.
            // We use .min() and .resize() to safely handle cases where the source buffer
            // is not padded to full bytes.
            let end_byte = (byte_offset + n_bytes).min(v.len());
            new_v.extend_from_slice(&v[byte_offset..end_byte]);

            if new_v.len() < n_bytes {
                new_v.resize(n_bytes, 0);
            }
        } else {
            // RE-ALIGNMENT: Stitch adjacent bytes together using bitwise shifting.
            // We assume LSB-first (Least Significant Bit) bit order, matching Arrow standards.
            for i in 0..n_bytes {
                // SAFETY: Using .get().unwrap_or(0) prevents panics if the source bitmap
                // is shorter than the requested slice range.
                let current = v.get(byte_offset + i).copied().unwrap_or(0);
                let next = v.get(byte_offset + i + 1).copied().unwrap_or(0);

                // Construct the new byte by combining the high bits of the current byte
                // with the low bits of the subsequent byte.
                let combined = (current >> bit_shift) | (next << (8 - bit_shift));
                new_v.push(combined);
            }
        }

        // HYGIENE: The last byte might contain "dirty" bits beyond the requested 'len'.
        // We apply a bitmask to zero out bits exceeding the length to ensure consistent
        // results in downstream operations like population counts or equality checks.
        if let Some(last) = new_v.last_mut() {
            let trailing_bits = len % 8;
            if trailing_bits != 0 {
                let mask = (1u8 << trailing_bits) - 1;
                *last &= mask;
            }
        }

        new_v
    }
}

// --- Float Variants (Now with Validity Bitmask support) ---
impl From<Vec<Option<f64>>> for ColumnVector {
    fn from(v: Vec<Option<f64>>) -> Self {
        let (data, validity) = collect_with_validity(v, f64::NAN);
        ColumnVector::Float64 { data, validity }
    }
}

impl From<Vec<Option<f32>>> for ColumnVector {
    fn from(v: Vec<Option<f32>>) -> Self {
        let (data, validity) = collect_with_validity(v, f32::NAN);
        ColumnVector::Float32 { data, validity }
    }
}

// --- Integer Variants ---
impl From<Vec<Option<i64>>> for ColumnVector {
    fn from(v: Vec<Option<i64>>) -> Self {
        let (data, validity) = collect_with_validity(v, 0i64);
        ColumnVector::Int64 { data, validity }
    }
}

impl From<Vec<Option<i32>>> for ColumnVector {
    fn from(v: Vec<Option<i32>>) -> Self {
        let (data, validity) = collect_with_validity(v, 0i32);
        ColumnVector::Int32 { data, validity }
    }
}

impl From<Vec<Option<i16>>> for ColumnVector {
    fn from(v: Vec<Option<i16>>) -> Self {
        let (data, validity) = collect_with_validity(v, 0i16);
        ColumnVector::Int16 { data, validity }
    }
}

impl From<Vec<Option<i8>>> for ColumnVector {
    fn from(v: Vec<Option<i8>>) -> Self {
        let (data, validity) = collect_with_validity(v, 0i8);
        ColumnVector::Int8 { data, validity }
    }
}

impl From<Vec<Option<u64>>> for ColumnVector {
    fn from(v: Vec<Option<u64>>) -> Self {
        let (data, validity) = collect_with_validity(v, 0u64);
        ColumnVector::UInt64 { data, validity }
    }
}

impl From<Vec<Option<u32>>> for ColumnVector {
    fn from(v: Vec<Option<u32>>) -> Self {
        let (data, validity) = collect_with_validity(v, 0u32);
        ColumnVector::UInt32 { data, validity }
    }
}

// --- Boolean Variant ---
impl From<Vec<Option<bool>>> for ColumnVector {
    fn from(v: Vec<Option<bool>>) -> Self {
        let (data, validity) = collect_with_validity(v, false);
        ColumnVector::Boolean { data, validity }
    }
}

// --- String Variants ---
impl From<Vec<Option<String>>> for ColumnVector {
    fn from(v: Vec<Option<String>>) -> Self {
        let (data, validity) = collect_with_validity(v, String::new());
        ColumnVector::String { data, validity }
    }
}

impl From<Vec<Option<&str>>> for ColumnVector {
    fn from(v: Vec<Option<&str>>) -> Self {
        let (data, validity) = collect_with_validity(
            v.into_iter().map(|opt| opt.map(|s| s.to_string())),
            String::new(),
        );
        ColumnVector::String { data, validity }
    }
}

// --- Temporal Variant Implementations ---

impl From<Vec<Option<Date>>> for ColumnVector {
    /// Maps Date objects to i32 days relative to Unix Epoch (1970-01-01).
    /// Physical unit: Day (inferred).
    fn from(v: Vec<Option<Date>>) -> Self {
        let unix_epoch = Date::from_calendar_date(1970, time::Month::January, 1).unwrap();
        let mapped = v
            .into_iter()
            .map(|opt| opt.map(|d| (d - unix_epoch).whole_days() as i32));

        let (data, validity) = collect_with_validity(mapped, 0i32);
        ColumnVector::Date { data, validity }
    }
}

impl From<Vec<Option<OffsetDateTime>>> for ColumnVector {
    /// Projects OffsetDateTime objects into i64 nanoseconds.
    /// Retains the maximum precision provided by the input objects.
    fn from(v: Vec<Option<OffsetDateTime>>) -> Self {
        let mapped = v
            .into_iter()
            .map(|opt| opt.map(|dt| dt.unix_timestamp_nanos() as i64));

        let (data, validity) = collect_with_validity(mapped, 0i64);
        ColumnVector::Datetime {
            data,
            validity,
            timezone: None,
        }
    }
}

impl From<Vec<Option<Time>>> for ColumnVector {
    /// Maps Time objects to i64 nanoseconds elapsed since 00:00:00.
    fn from(v: Vec<Option<Time>>) -> Self {
        let mapped = v
            .into_iter()
            .map(|opt| opt.map(|t| (t - Time::MIDNIGHT).whole_nanoseconds() as i64));

        let (data, validity) = collect_with_validity(mapped, 0i64);
        ColumnVector::Time { data, validity }
    }
}

impl From<Vec<Option<Duration>>> for ColumnVector {
    fn from(v: Vec<Option<Duration>>) -> Self {
        let mapped = v
            .into_iter()
            .map(|opt| opt.map(|d| d.whole_nanoseconds() as i64));

        let (data, validity) = collect_with_validity(mapped, 0i64);
        ColumnVector::Duration { data, validity }
    }
}

// --- Non-Option Vectors (100% Validity) ---

impl From<Vec<f64>> for ColumnVector {
    fn from(data: Vec<f64>) -> Self {
        ColumnVector::Float64 {
            data,
            validity: None,
        }
    }
}

impl From<Vec<f32>> for ColumnVector {
    fn from(data: Vec<f32>) -> Self {
        ColumnVector::Float32 {
            data,
            validity: None,
        }
    }
}

impl From<Vec<i64>> for ColumnVector {
    fn from(data: Vec<i64>) -> Self {
        ColumnVector::Int64 {
            data,
            validity: None,
        }
    }
}

impl From<Vec<i32>> for ColumnVector {
    fn from(data: Vec<i32>) -> Self {
        ColumnVector::Int32 {
            data,
            validity: None,
        }
    }
}

impl From<Vec<i16>> for ColumnVector {
    fn from(data: Vec<i16>) -> Self {
        ColumnVector::Int16 {
            data,
            validity: None,
        }
    }
}

impl From<Vec<i8>> for ColumnVector {
    fn from(data: Vec<i8>) -> Self {
        ColumnVector::Int8 {
            data,
            validity: None,
        }
    }
}

impl From<Vec<u64>> for ColumnVector {
    fn from(data: Vec<u64>) -> Self {
        ColumnVector::UInt64 {
            data,
            validity: None,
        }
    }
}

impl From<Vec<u32>> for ColumnVector {
    fn from(data: Vec<u32>) -> Self {
        ColumnVector::UInt32 {
            data,
            validity: None,
        }
    }
}

impl From<Vec<bool>> for ColumnVector {
    fn from(data: Vec<bool>) -> Self {
        ColumnVector::Boolean {
            data,
            validity: None,
        }
    }
}

impl From<Vec<String>> for ColumnVector {
    fn from(data: Vec<String>) -> Self {
        ColumnVector::String {
            data,
            validity: None,
        }
    }
}

impl From<Vec<&str>> for ColumnVector {
    fn from(v: Vec<&str>) -> Self {
        // Using String::from is the idiomatic way to transfer ownership of a slice.
        // Rust's collect() is efficient here as it knows the size of the iterator.
        let data: Vec<String> = v.into_iter().map(String::from).collect();

        ColumnVector::String {
            data,
            validity: None,
        }
    }
}

// --- Non-Nullable Temporal Variant Implementations ---

impl From<Vec<Date>> for ColumnVector {
    /// Maps Date objects to i32 days relative to Unix Epoch (1970-01-01).
    /// Standard epoch-day representation (Industrial standard).
    fn from(v: Vec<Date>) -> Self {
        let unix_epoch = Date::from_calendar_date(1970, time::Month::January, 1).unwrap();
        let data: Vec<i32> = v
            .into_iter()
            .map(|d| (d - unix_epoch).whole_days() as i32)
            .collect();

        ColumnVector::Date {
            data,
            validity: None,
        }
    }
}

impl From<Vec<OffsetDateTime>> for ColumnVector {
    /// Projects OffsetDateTime objects into i64 nanoseconds.
    /// Retains the maximum precision provided by the input objects.
    fn from(v: Vec<OffsetDateTime>) -> Self {
        let data: Vec<i64> = v
            .into_iter()
            .map(|dt| dt.unix_timestamp_nanos() as i64)
            .collect();

        ColumnVector::Datetime {
            data,
            validity: None,
            timezone: None,
        }
    }
}

impl From<Vec<Time>> for ColumnVector {
    /// Maps Time objects to i64 nanoseconds elapsed since 00:00:00.
    /// Uses MIDNIGHT as the reference to capture full nanosecond fidelity.
    fn from(v: Vec<Time>) -> Self {
        let data: Vec<i64> = v
            .into_iter()
            .map(|t| (t - Time::MIDNIGHT).whole_nanoseconds() as i64)
            .collect();

        ColumnVector::Time {
            data,
            validity: None,
        }
    }
}

impl From<Vec<Duration>> for ColumnVector {
    /// Maps Duration objects to i64 nanoseconds.
    /// Preserves raw duration magnitude in high precision.
    fn from(v: Vec<Duration>) -> Self {
        let data: Vec<i64> = v
            .into_iter()
            .map(|d| d.whole_nanoseconds() as i64)
            .collect();

        ColumnVector::Duration {
            data,
            validity: None,
        }
    }
}

/// Helper function to create a validity bitmask from an iterator of Options.
/// Returns (DataVec, ValidityMask).
fn collect_with_validity<T, I>(iter: I, default: T) -> (Vec<T>, Option<Vec<u8>>)
where
    I: IntoIterator<Item = Option<T>>,
    T: Clone,
{
    let iter = iter.into_iter();
    let (lower, _) = iter.size_hint();

    // Optimization: Pre-allocate memory based on size_hint
    let mut data = Vec::with_capacity(lower);
    let mut validity = Vec::with_capacity(lower.div_ceil(8));
    let mut has_nulls = false;

    let mut current_byte = 0u8;
    let mut bit_count = 0;

    for opt in iter {
        match opt {
            Some(v) => {
                data.push(v);
                // Set the corresponding bit to 1 (Valid) using LSB order
                current_byte |= 1 << (bit_count % 8);
            }
            None => {
                data.push(default.clone());
                has_nulls = true;
                // Bit remains 0 (Null)
            }
        }

        bit_count += 1;
        // When a byte is full (8 bits), push it to the vector
        if bit_count % 8 == 0 {
            validity.push(current_byte);
            current_byte = 0;
        }
    }

    // Handle the last partial byte if it exists
    if bit_count % 8 != 0 {
        validity.push(current_byte);
    }

    // MEMORY OPTIMIZATION: If no nulls were encountered, we drop the bitmask
    // to save memory and CPU cycles in downstream SIMD operations.
    let validity_mask = if has_nulls && !data.is_empty() {
        Some(validity)
    } else {
        None
    };

    (data, validity_mask)
}

/// A convenience trait to improve the ergonomics of manual data construction.
///
/// This trait provides the `.into_column()` method for any type that can be
/// converted into a `ColumnVector`. It makes batch ingestion (like using
/// `to_dataset`) more readable by being explicit about the target type.
pub trait IntoColumn {
    fn into_column(self) -> ColumnVector;
}

impl<T> IntoColumn for T
where
    T: Into<ColumnVector>,
{
    #[inline]
    fn into_column(self) -> ColumnVector {
        self.into()
    }
}

/// Universal bridge for fixed-size arrays: [T; N] -> ColumnVector.
impl<Item, const N: usize> From<[Item; N]> for ColumnVector
where
    Vec<Item>: Into<ColumnVector>,
    // Item doesn't need Clone here if we consume the array
{
    fn from(arr: [Item; N]) -> Self {
        // Vec::from(arr) is efficient and consumes the array without unnecessary cloning
        Vec::from(arr).into()
    }
}

/// Bridge for array references: &[T; N] -> ColumnVector.
impl<Item, const N: usize> From<&[Item; N]> for ColumnVector
where
    Vec<Item>: Into<ColumnVector>,
    Item: Clone,
{
    fn from(arr: &[Item; N]) -> Self {
        // Here we must clone, so to_vec() is appropriate
        arr.to_vec().into()
    }
}

/// Bridge for slices: `&[Item]` -> `ColumnVector`.
impl<Item> From<&[Item]> for ColumnVector
where
    Vec<Item>: Into<ColumnVector>,
    Item: Clone,
{
    fn from(slice: &[Item]) -> Self {
        slice.to_vec().into()
    }
}

/// Bridge for Vec references: `&Vec<Item>` -> `ColumnVector`.
impl<Item> From<&Vec<Item>> for ColumnVector
where
    Vec<Item>: Into<ColumnVector>,
    Item: Clone,
{
    fn from(v: &Vec<Item>) -> Self {
        // Directly clone the Vec instead of going through a slice
        v.clone().into()
    }
}

/// Get data from a column vector.
/// Internal trait to bridge ColumnVector and concrete Rust physical types.
pub trait FromColumnVector: Sized {
    /// Attempts to retrieve a reference to the underlying data slice.
    fn try_from_col(col: &ColumnVector) -> Option<&[Self]>;
}

// --- Floating Point ---

impl FromColumnVector for f64 {
    fn try_from_col(col: &ColumnVector) -> Option<&[Self]> {
        if let ColumnVector::Float64 { data, .. } = col {
            Some(data)
        } else {
            None
        }
    }
}

impl FromColumnVector for f32 {
    fn try_from_col(col: &ColumnVector) -> Option<&[Self]> {
        if let ColumnVector::Float32 { data, .. } = col {
            Some(data)
        } else {
            None
        }
    }
}

// --- Integers (The Specialized Trio) ---

impl FromColumnVector for i64 {
    fn try_from_col(col: &ColumnVector) -> Option<&[Self]> {
        match col {
            ColumnVector::Int64 { data, .. } => Some(data),
            ColumnVector::Datetime { data, .. } => Some(data),
            ColumnVector::Time { data, .. } => Some(data),
            ColumnVector::Duration { data, .. } => Some(data),
            _ => None,
        }
    }
}

impl FromColumnVector for i32 {
    fn try_from_col(col: &ColumnVector) -> Option<&[Self]> {
        match col {
            ColumnVector::Int32 { data, .. } => Some(data),
            ColumnVector::Date { data, .. } => Some(data),
            _ => None,
        }
    }
}

impl FromColumnVector for u32 {
    fn try_from_col(col: &ColumnVector) -> Option<&[Self]> {
        match col {
            ColumnVector::UInt32 { data, .. } => Some(data),
            ColumnVector::Categorical { keys, .. } => Some(keys),
            _ => None,
        }
    }
}

// --- Remaining Fixed-size Integers ---

impl FromColumnVector for i16 {
    fn try_from_col(col: &ColumnVector) -> Option<&[Self]> {
        if let ColumnVector::Int16 { data, .. } = col {
            Some(data)
        } else {
            None
        }
    }
}

impl FromColumnVector for i8 {
    fn try_from_col(col: &ColumnVector) -> Option<&[Self]> {
        if let ColumnVector::Int8 { data, .. } = col {
            Some(data)
        } else {
            None
        }
    }
}

impl FromColumnVector for u64 {
    fn try_from_col(col: &ColumnVector) -> Option<&[Self]> {
        if let ColumnVector::UInt64 { data, .. } = col {
            Some(data)
        } else {
            None
        }
    }
}

// --- Boolean & String ---

impl FromColumnVector for bool {
    fn try_from_col(col: &ColumnVector) -> Option<&[Self]> {
        if let ColumnVector::Boolean { data, .. } = col {
            Some(data)
        } else {
            None
        }
    }
}

impl FromColumnVector for String {
    fn try_from_col(col: &ColumnVector) -> Option<&[Self]> {
        if let ColumnVector::String { data, .. } = col {
            Some(data)
        } else {
            None
        }
    }
}
