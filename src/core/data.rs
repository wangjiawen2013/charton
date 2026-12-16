//! The two data types of the engine: a column and a table.
//!
//! [`mod@column`] owns [`ColumnVector`] — one typed, null-aware column and the
//! conversions into it. [`mod@dataset`] owns [`Dataset`] — a set of named columns
//! with the row and group operations the grammar needs. They are separate
//! modules because each has a documentation chapter of its own
//! (`docs/src/engine/column_vector.md`, `docs/src/engine/dataset_core.md`) and
//! because the column half is mostly type plumbing the table half never sees.
//!
//! Both are re-exported here, so `charton::core::data::Dataset` and
//! `charton::core::data::ColumnVector` stay the paths callers use.

pub mod column;
pub mod dataset;

pub use column::{
    AnyValue, ColumnVector, FromColumnVector, IntoColumn, MISSING_CATEGORY, SemanticType,
};
pub(crate) use dataset::RowGroups;
pub use dataset::{
    AggregateOp, Dataset, DatasetView, FacetPartition, GroupedIndices, RowAccessor, ToDataset,
    get_quantile,
};
