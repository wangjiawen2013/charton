//! Building a dataset from rows: a spec's inline `data.values`, or a table a
//! command line read from a file.
//!
//! No filesystem, no network. The caller resolves `data.url`, because only the
//! entry point knows what it is allowed to read; this module turns rows into a
//! [`Dataset`] and nothing else.
//!
//! Both kinds of row end up in the same [`InlineTable`], so the typing rule is
//! written once: a column is continuous when every cell is a number, categorical
//! when every cell is a boolean, and text when anything else appears — even a
//! single cell — because text never loses a value.
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;

use serde::Deserialize;
use serde::de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};

use crate::core::data::{ColumnVector, Dataset};
use crate::error::ChartonError;
use crate::spec::types::{Data, InlineRow, InlineValue, Spec};

/// Rows accumulated by column, the shape a [`Dataset`] is built from.
///
/// The spec carries a `Vec<InlineRow>`, but a file arrives as text and is read
/// once: pushing a row at a time into columns means a caller never materializes
/// a map per row, so a million-row NDJSON file spends its memory on the data it
/// keeps and not on a million short-lived `BTreeMap`s with a copy of every
/// column name for every cell.
///
/// A row is started with [`start_row`](Self::start_row) and filled with
/// [`set`](Self::set); a column named for the first time by a later row is
/// backfilled with nulls for the rows already read. [`into_dataset`](Self::into_dataset)
/// applies the typing rule.
///
/// The table is also a deserializer target: `serde_json::from_str::<InlineTable>`
/// reads a JSON array of row objects, and `(&mut table).deserialize(..)` appends
/// one object, which is how NDJSON is read a line at a time.
#[derive(Debug, Default, Clone)]
pub struct InlineTable {
    /// Column names in first-seen order.
    names: Vec<String>,
    /// A column's position, so `set` does not scan `names`.
    positions: HashMap<String, usize>,
    /// One entry per row, `None` where the row did not name the column.
    columns: Vec<Vec<Option<InlineValue>>>,
    /// Rows read. Columns are empty until the first row names them, so the
    /// count cannot be read off a column.
    rows: usize,
}

impl InlineTable {
    /// An empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Rows read so far.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.rows
    }

    /// No rows have been read.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.rows == 0
    }

    /// The columns seen so far, in the order they were first named.
    #[must_use]
    pub fn column_names(&self) -> &[String] {
        &self.names
    }

    /// Start a row whose cells are all null until [`set`](Self::set) names them.
    pub fn start_row(&mut self) {
        for column in &mut self.columns {
            column.push(None);
        }
        self.rows += 1;
    }

    /// Fill the cell of the row in progress, starting a row if there is none.
    ///
    /// A name never seen before becomes a new column, backfilled with nulls.
    pub fn set(&mut self, name: &str, value: InlineValue) {
        if self.rows == 0 {
            self.start_row();
        }
        let position = match self.positions.get(name) {
            Some(&position) => position,
            None => {
                let position = self.names.len();
                self.names.push(name.to_owned());
                self.positions.insert(name.to_owned(), position);
                self.columns.push(vec![None; self.rows]);
                position
            }
        };
        if let Some(cell) = self.columns[position].last_mut() {
            *cell = Some(value);
        }
    }

    /// Append a complete row, the shape the spec's `data.values` uses.
    pub fn push_map(&mut self, row: &InlineRow) {
        self.start_row();
        for (name, value) in row {
            self.set(name, value.clone());
        }
    }

    /// Build the dataset, choosing a type per column.
    ///
    /// Columns are added in name order, not in the order the rows named them:
    /// the document's inline rows have always been sorted, and a file's column
    /// order is not part of the chart, so one rule keeps both deterministic.
    ///
    /// # Errors
    ///
    /// Only when a column's length disagrees with the dataset's, which the
    /// construction above makes impossible; a caller may treat it as a bug.
    pub fn into_dataset(self) -> Result<Dataset, ChartonError> {
        let mut named: Vec<(String, Vec<Option<InlineValue>>)> =
            self.names.into_iter().zip(self.columns).collect();
        named.sort_by(|left, right| left.0.cmp(&right.0));

        let mut dataset = Dataset::new();
        for (name, cells) in named {
            dataset.add_column(name, column_of(cells))?;
        }
        Ok(dataset)
    }
}

impl<'de> Deserialize<'de> for InlineTable {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct Rows;

        impl<'de> Visitor<'de> for Rows {
            type Value = InlineTable;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an array of rows, each a JSON object of cell values")
            }

            fn visit_seq<A>(self, mut rows: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut table = InlineTable::new();
                while rows.next_element_seed(&mut table)?.is_some() {}
                Ok(table)
            }
        }

        deserializer.deserialize_seq(Rows)
    }
}

/// Appending one row: the seed behind a JSON object, and behind one NDJSON line.
impl<'de> DeserializeSeed<'de> for &mut InlineTable {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct Row<'a> {
            table: &'a mut InlineTable,
        }

        impl<'de> Visitor<'de> for Row<'_> {
            type Value = ();

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a row: a JSON object of cell values")
            }

            fn visit_map<A>(self, mut cells: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                self.table.start_row();
                while let Some(name) = cells.next_key::<Cow<'de, str>>()? {
                    let value = cells.next_value::<InlineValue>()?;
                    self.table.set(&name, value);
                }
                Ok(())
            }
        }

        deserializer.deserialize_map(Row { table: self })
    }
}

/// Build the dataset a spec carries inline.
///
/// - `Ok(None)` — the spec uses `data.url`; the caller resolves it.
/// - `Ok(Some(dataset))` — the rows in `data.values`.
/// - `Err(_)` — an internal inconsistency (column lengths). Validation rejects
///   the inputs that could cause it, so a caller may treat this as a bug.
///
/// Column types are inferred from the cells: all numbers become a continuous
/// column, booleans a categorical one, anything else text. A single text cell
/// makes the whole column text, which is the only choice that never loses a
/// value.
pub fn inline_dataset(data: &Data) -> Result<Option<Dataset>, ChartonError> {
    let Some(rows) = data.values.as_ref() else {
        return Ok(None);
    };
    if rows.is_empty() {
        return Ok(None);
    }

    let mut table = InlineTable::new();
    for row in rows {
        table.push_map(row);
    }
    Ok(Some(table.into_dataset()?))
}

/// Convenience wrapper: the inline dataset of a whole spec, if it has one.
pub fn inline_dataset_of(spec: &Spec) -> Result<Option<Dataset>, ChartonError> {
    match spec.data.as_ref() {
        Some(data) => inline_dataset(data),
        None => Ok(None),
    }
}

/// Pick the narrowest column type that can hold every cell.
fn column_of(cells: Vec<Option<InlineValue>>) -> ColumnVector {
    let mut has_text = false;
    let mut has_bool = false;
    let mut has_number = false;

    for value in cells.iter().flatten() {
        match value {
            InlineValue::Text(_) => has_text = true,
            InlineValue::Bool(_) => has_bool = true,
            InlineValue::Number(_) => has_number = true,
            InlineValue::Null(()) => {}
        }
    }

    // Mixed content: text is the only representation that keeps every cell.
    if has_text || (has_bool && has_number) {
        return ColumnVector::from(
            cells
                .into_iter()
                .map(|cell| match cell {
                    None | Some(InlineValue::Null(())) => None,
                    Some(value) => Some(text_of(value)),
                })
                .collect::<Vec<Option<String>>>(),
        );
    }

    if has_bool {
        return ColumnVector::from(
            cells
                .into_iter()
                .map(|cell| match cell {
                    Some(InlineValue::Bool(value)) => Some(value),
                    _ => None,
                })
                .collect::<Vec<Option<bool>>>(),
        );
    }

    ColumnVector::from(
        cells
            .into_iter()
            .map(|cell| match cell {
                Some(InlineValue::Number(value)) => Some(value),
                _ => None,
            })
            .collect::<Vec<Option<f64>>>(),
    )
}

/// A cell rendered as text, for mixed columns.
fn text_of(value: InlineValue) -> String {
    match value {
        InlineValue::Null(()) => String::new(),
        InlineValue::Bool(value) => value.to_string(),
        InlineValue::Number(value) => value.to_string(),
        InlineValue::Text(value) => value,
    }
}
