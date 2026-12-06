//! Reading rows from a file or stdin.
//!
//! The library never reads a file; each entry point does it itself. Every
//! tabular format becomes the same shape — a `charton::spec::InlineTable`, and
//! from it a `Dataset` — so column typing follows one rule: a column is
//! continuous when every cell is a number, categorical when every cell is a
//! boolean, and text when anything else appears once. For a delimited file that
//! rule needs a first pass of its own, because text has no types: a CSV column
//! is numeric only when every cell parses as a number, so one word makes the
//! whole column text.
//!
//! # Formats
//!
//! - **Delimited** (`.csv`, `.tsv`): a header row and one row per line.
//! - **JSON** (`.json`, `.ndjson`, `.jsonl`, or any JSON on stdin): an array of
//!   row objects, or one object per line. Numbers stay numbers, strings stay
//!   strings, `null` is a missing cell. This is the format to pipe a shell's
//!   own table through: Nushell's `to json` writes `size` as bytes and a date as
//!   ISO-8601, where `to csv` writes the *display* form (`4.0 kB`) and loses
//!   the number.
//! - **GeoJSON** (`.geojson`): geometry, not a table, and loaded as polygons.
//!
//! The format comes from the extension, or from the first non-space character
//! when reading stdin, so `cat sales.csv | charton bar -` and
//! `ls | to json | charton bar -` both work without a file name.
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};

use charton::core::data::Dataset;
use charton::prelude::geojson_to_dataset;
use charton::spec::{Data, InlineTable, InlineValue};
use serde::de::DeserializeSeed;

use crate::errors::CliError;

/// The rows a command loaded, and where they came from.
pub struct Loaded {
    /// The parsed table.
    pub dataset: Dataset,
    /// The rows as the spec's `data` block describes them.
    pub data: Data,
    /// The rows are geometry, not a table: a GeoJSON FeatureCollection.
    pub geojson: bool,
}

/// Read a table from a file or stdin.
///
/// `None` means stdin, and so does a path of `-`.
///
/// # Errors
///
/// Fails when there is no input (stdin is a terminal), when the file cannot be
/// read, or when its contents are not tabular.
pub fn load(source: Option<&Path>) -> Result<Loaded, CliError> {
    let from_stdin = source.is_none() || source.is_some_and(|path| path == Path::new("-"));

    let (text, label, format) = if from_stdin {
        if std::io::stdin().is_terminal() {
            return Err(CliError::usage(
                "no input: pass a CSV, JSON or GeoJSON file, or pipe data on stdin",
            ));
        }
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|error| CliError::data(format!("cannot read stdin: {error}")))?;
        let format = sniff(&text);
        (text, "stdin".to_owned(), format)
    } else {
        let path = source.expect("checked above");
        let text = std::fs::read_to_string(path)
            .map_err(|error| CliError::data(format!("cannot read {}: {error}", path.display())))?;
        let format = Format::from_extension(path).unwrap_or_else(|| sniff(&text));
        (text, path.display().to_string(), format)
    };

    if text.trim().is_empty() {
        return Err(CliError::data(format!("{label} contains no rows")));
    }

    let dataset = match format {
        Format::GeoJson => geojson_to_dataset(&text)
            .map_err(|error| CliError::data(format!("{label}: {error}")))?,
        Format::Csv { delimiter } => dataset_of(table_from_csv(&text, &label, delimiter)?, &label)?,
        Format::Json => dataset_of(table_from_json(&text, &label)?, &label)?,
    };

    // A file records its own path; stdin records `-`, which both this loader and
    // `render` treat as stdin. An emitted spec therefore replays through a pipe.
    let spec_data = match source {
        Some(path) if path != Path::new("-") => Data {
            url: Some(path.to_string_lossy().into_owned()),
            values: None,
        },
        _ => Data {
            url: Some("-".to_owned()),
            values: None,
        },
    };

    Ok(Loaded {
        dataset,
        data: spec_data,
        geojson: format == Format::GeoJson,
    })
}

/// Read a file as UTF-8 text, for specs and for `--data`.
///
/// # Errors
///
/// Fails when the file cannot be read.
pub fn read_text(path: &Path) -> Result<String, CliError> {
    std::fs::read_to_string(path)
        .map_err(|error| CliError::data(format!("cannot read {}: {error}", path.display())))
}

/// Read a chart document from a path, or from stdin when the path is `-`.
///
/// `-` means stdin everywhere in this command line, so `render` and `validate`
/// take a document the same way a mark command takes a table. A document read from a
/// pipe carries its own data or names it relative to the working directory.
///
/// # Errors
///
/// Fails when the document cannot be read, or when stdin is empty.
pub fn read_document(path: &Path) -> Result<String, CliError> {
    if path != Path::new("-") {
        return read_text(path);
    }

    let mut text = String::new();
    std::io::stdin()
        .read_to_string(&mut text)
        .map_err(|error| CliError::data(format!("cannot read stdin: {error}")))?;
    if text.trim().is_empty() {
        return Err(CliError::data("stdin contains no document"));
    }
    Ok(text)
}

/// Resolve a document's `data.url` against the document file's directory.
///
/// The rule is fixed: relative paths are relative to the *document*, not to the
/// process's working directory, so a spec means the same thing wherever it is
/// run from.
///
/// # Errors
///
/// Fails when the spec has neither inline rows nor a path, or when the path
/// cannot be read.
pub fn dataset_for(spec: &charton::spec::Spec, spec_path: &Path) -> Result<Dataset, CliError> {
    if let Some(data) =
        charton::spec::inline_dataset_of(spec).map_err(|error| CliError::data(error.to_string()))?
    {
        return Ok(data);
    }

    let Some(url) = spec.data.as_ref().and_then(|data| data.url.as_deref()) else {
        return Err(CliError::data(
            "the spec names no data: add `url` or `values`",
        ));
    };

    // `-` names stdin, which is how a spec emitted from a pipe can be replayed
    // through another pipe.
    if url == "-" {
        return load(None).map(|loaded| loaded.dataset);
    }

    let base = spec_path.parent().unwrap_or_else(|| Path::new("."));
    let resolved: PathBuf = base.join(url);
    let candidate = if resolved.exists() {
        resolved
    } else {
        // Fall back to the working directory so a spec moved next to its data
        // still works, and name both places we looked.
        let from_cwd = PathBuf::from(url);
        if from_cwd.exists() {
            from_cwd
        } else {
            return Err(CliError::data(format!(
                "cannot find the data named by the spec: tried {} and {}",
                resolved.display(),
                from_cwd.display()
            )));
        }
    };

    load(Some(&candidate)).map(|loaded| loaded.dataset)
}

/// Tabular formats we read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    /// Comma- or tab-separated, with a header row.
    Csv { delimiter: u8 },
    /// A JSON array of row objects, or one object per line.
    Json,
    /// A GeoJSON FeatureCollection, loaded into longitude/latitude polygons.
    GeoJson,
}

impl Format {
    fn from_extension(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "csv" => Some(Self::Csv { delimiter: b',' }),
            "tsv" => Some(Self::Csv { delimiter: b'\t' }),
            "json" | "ndjson" | "jsonl" => Some(Self::Json),
            "geojson" => Some(Self::GeoJson),
            _ => None,
        }
    }
}

/// Guess the format of stdin: a GeoJSON FeatureCollection, another JSON value,
/// or a delimited table.
fn sniff(text: &str) -> Format {
    let trimmed = text.trim_start();
    if trimmed.starts_with('{') {
        let head: String = trimmed.chars().take(4096).collect();
        if head.contains("\"FeatureCollection\"") && head.contains("\"features\"") {
            return Format::GeoJson;
        }
        return Format::Json;
    }
    if trimmed.starts_with('[') {
        return Format::Json;
    }
    Format::Csv { delimiter: b',' }
}

/// A table and its dataset, refusing a table with no rows.
fn dataset_of(table: InlineTable, label: &str) -> Result<Dataset, CliError> {
    if table.is_empty() {
        return Err(CliError::data(format!("{label} contains no rows")));
    }
    table
        .into_dataset()
        .map_err(|error| CliError::data(format!("{label}: {error}")))
}

/// Read a JSON table: an array of row objects, or one object per line.
///
/// Both shapes are the same table, so the first non-space character picks the
/// reader: `[` is an array, anything else is one object per line. A real file of
/// one object per line is NDJSON whatever it is called.
fn table_from_json(text: &str, label: &str) -> Result<InlineTable, CliError> {
    if text.trim_start().starts_with('[') {
        return serde_json::from_str(text)
            .map_err(|error| CliError::data(format!("{label}: {}", at_line(&error, None))));
    }

    let mut table = InlineTable::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut json = serde_json::Deserializer::from_str(line);
        (&mut table).deserialize(&mut json).map_err(|error| {
            // One object that spans several lines is a document, not a table:
            // say so, instead of reporting a syntax error on line 2.
            if index == 0 && is_document(text) {
                return CliError::data(format!(
                    "{label} is one JSON object, not a table: pass an array of rows, or \
                     render a chart document with `charton render`"
                ));
            }
            CliError::data(format!("{label}: {}", at_line(&error, Some(index + 1))))
        })?;
        json.end().map_err(|error| {
            CliError::data(format!("{label}: {}", at_line(&error, Some(index + 1))))
        })?;
    }
    Ok(table)
}

/// Whether the whole text is one JSON object, i.e. a document rather than rows.
fn is_document(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text).is_ok_and(|value| value.is_object())
}

/// A JSON error with the position serde reported, if it has one.
///
/// `line` replaces serde's own line number when the text was read in pieces —
/// one NDJSON line at a time — so the message names the line of the input the
/// caller actually holds, not the line of the fragment.
fn at_line(error: &serde_json::Error, line: Option<usize>) -> String {
    // serde_json's message already ends in "at line L column C"; keep the
    // sentence and place the position once, where it belongs to our input.
    let message = error.to_string();
    let message = message.split(" at line ").next().unwrap_or(&message);
    let line = line.unwrap_or_else(|| error.line());
    match (line, error.column()) {
        (0, _) | (_, 0) => message.to_owned(),
        (line, column) => format!("line {line} column {column}: {message}"),
    }
}

/// Read a delimited table.
///
/// A column is numeric only when every cell in it parses as a number; one word
/// makes it text. Deciding per column rather than per cell is what keeps an id
/// column of "1", "2", "n/a" readable instead of half-numeric.
fn table_from_csv(text: &str, label: &str, delimiter: u8) -> Result<InlineTable, CliError> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(true)
        .flexible(false)
        .from_reader(text.as_bytes());

    let headers: Vec<String> = reader
        .headers()
        .map_err(|error| CliError::data(format!("{label}: cannot read the header row: {error}")))?
        .iter()
        .map(str::to_owned)
        .collect();

    if headers.is_empty() {
        return Err(CliError::data(format!("{label}: the header row is empty")));
    }

    // One column at a time, so a column's type is decided from all its cells
    // rather than from the first one.
    let mut columns: Vec<Vec<Option<String>>> = vec![Vec::new(); headers.len()];
    for (index, record) in reader.records().enumerate() {
        let record = record
            .map_err(|error| CliError::data(format!("{label}: row {}: {error}", index + 2)))?;
        for (position, cell) in record.iter().enumerate() {
            columns[position].push(Some(cell.to_owned()).filter(|cell| !cell.is_empty()));
        }
    }

    let numeric: Vec<bool> = columns
        .iter()
        .map(|column| {
            let mut any = false;
            let all = column.iter().flatten().all(|cell| {
                any = true;
                cell.parse::<f64>().is_ok()
            });
            any && all
        })
        .collect();

    let mut table = InlineTable::new();
    for row in 0..columns.first().map_or(0, Vec::len) {
        table.start_row();
        for ((header, column), numeric) in headers.iter().zip(&columns).zip(&numeric) {
            let value = match (&column[row], *numeric) {
                (None, _) => InlineValue::Null(()),
                (Some(text), true) => InlineValue::Number(
                    text.parse().expect("checked when deciding the column type"),
                ),
                (Some(text), false) => InlineValue::Text(text.clone()),
            };
            table.set(header, value);
        }
    }
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_json_array_is_a_table() {
        let table = table_from_json(r#"[{"name":"a","size":2},{"name":"b","size":4}]"#, "test")
            .expect("a table");
        assert_eq!(table.len(), 2);
        assert_eq!(table.column_names(), ["name", "size"]);
    }

    #[test]
    fn ndjson_is_a_table() {
        let table = table_from_json("{\"g\":\"a\",\"v\":1}\n{\"g\":\"b\",\"v\":2}\n", "test")
            .expect("a table");
        assert_eq!(table.len(), 2);
    }

    #[test]
    fn a_column_named_late_is_null_in_the_rows_before_it() {
        let table = table_from_json("[{\"a\":1},{\"a\":2,\"b\":9}]", "test").expect("a table");
        let dataset = table.into_dataset().expect("a dataset");
        assert_eq!(dataset.height(), 2);
        assert!(dataset.is_null("b", 0));
        assert!(!dataset.is_null("b", 1));
    }

    #[test]
    fn a_nested_value_is_refused_by_name() {
        let error = table_from_json(r#"[{"a":{"b":1}}]"#, "test").expect_err("not a cell");
        let text = format!("{error}");
        assert!(text.contains("not an object"), "{text}");
    }

    #[test]
    fn a_document_is_not_read_as_rows() {
        let document = "{\n  \"mark\": \"bar\",\n  \"encoding\": {}\n}\n";
        let error = table_from_json(document, "chart.json").expect_err("not a table");
        let text = format!("{error}");
        assert!(text.contains("charton render"), "{text}");
    }

    #[test]
    fn a_csv_column_is_numeric_only_when_every_cell_is() {
        let table = table_from_csv("a,b\n1,2\nx,3\n", "test", b',').expect("a table");
        let dataset = table.into_dataset().expect("a dataset");
        assert_eq!(
            dataset.column("a").expect("column a").semantic_type(),
            charton::core::data::SemanticType::Discrete
        );
        assert_eq!(
            dataset.column("b").expect("column b").semantic_type(),
            charton::core::data::SemanticType::Continuous
        );
    }
}
