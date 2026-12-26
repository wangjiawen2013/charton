//! Load tables and chart documents from files, stdin or inline JSON: CSV, TSV,
//! JSON arrays, NDJSON and GeoJSON, converted to a `Dataset` through
//! `charton::spec::InlineTable`.
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};

use charton::core::data::Dataset;
use charton::prelude::geojson_to_dataset;
use charton::spec::{Data, InlineTable, InlineValue};
use serde::de::DeserializeSeed;

use crate::diag::{Diagnostic, Failure};
use crate::limits;
use crate::paths;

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
pub fn load(source: Option<&Path>) -> Result<Loaded, Failure> {
    load_with_audit(source, None)
}

/// Read a table and, when `audit` names an MCP tool, log the read on stderr.
///
/// # Errors
///
/// As [`load`].
pub fn load_with_audit(source: Option<&Path>, audit: Option<&str>) -> Result<Loaded, Failure> {
    let from_stdin = source.is_none() || source.is_some_and(|path| path == Path::new("-"));

    let (text, label, format) = if from_stdin {
        if std::io::stdin().is_terminal() {
            return Err(Failure::usage(
                "no input: pass a CSV, JSON or GeoJSON file, or pipe data on stdin",
            ));
        }
        let mut text = String::new();
        std::io::stdin()
            .take(limits::MAX_DATA_FILE_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(|error| Failure::data(format!("cannot read stdin: {error}")))?;
        if text.len() as u64 > limits::MAX_DATA_FILE_BYTES {
            return Err(Diagnostic::limit(format!(
                "stdin is larger than the data file limit of {} bytes",
                limits::MAX_DATA_FILE_BYTES
            ))
            .into());
        }
        let text = paths::strip_bom(text);
        let format = sniff(&text);
        (text, "stdin".to_owned(), format)
    } else {
        let path = source.expect("checked above");
        let size = std::fs::metadata(path).map_or(0, |metadata| metadata.len());
        let text = match read_table_file(path) {
            Ok(text) => text,
            Err(failure) => {
                if let Some(tool) = audit {
                    paths::audit(tool, "read", path, size, false);
                }
                return Err(failure);
            }
        };
        if let Some(tool) = audit {
            paths::audit(tool, "read", path, text.len() as u64, true);
        }
        let format = format_for(path, &text);
        (text, path.display().to_string(), format)
    };

    if text.trim().is_empty() {
        return Err(Failure::data(format!("{label} contains no rows")));
    }

    let dataset = match format {
        Format::GeoJson => {
            geojson_to_dataset(&text).map_err(|error| Failure::data(format!("{label}: {error}")))?
        }
        Format::Csv { delimiter } => dataset_of(table_from_csv(&text, &label, delimiter)?, &label)?,
        Format::Json => dataset_of(table_from_json(&text, &label)?, &label)?,
    };

    limits::check_data_points(dataset.height())?;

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

/// Read a data file, checking its size limit first.
fn read_table_file(path: &Path) -> Result<String, Failure> {
    limits::check_data_file(path)?;
    let text = std::fs::read_to_string(path).map_err(|error| {
        let candidates = paths::suggestions(path);
        let hint = if candidates.is_empty() {
            String::new()
        } else {
            format!("closest files: {}", candidates.join(", "))
        };
        Diagnostic::io(format!("cannot read {}: {error}", path.display())).hint(hint)
    })?;
    Ok(paths::strip_bom(text))
}

/// Read a UTF-8 text file within the document limit; `audit` logs the read on
/// stderr.
///
/// # Errors
///
/// Fails when the file cannot be read or exceeds the document limit.
pub fn read_text(path: &Path, audit: Option<&str>) -> Result<String, Failure> {
    let text = match limits::read_text(path, limits::MAX_DOCUMENT_BYTES, "document") {
        Ok(text) => {
            if let Some(tool) = audit {
                paths::audit(tool, "read", path, text.len() as u64, true);
            }
            text
        }
        Err(diagnostic) => {
            if let Some(tool) = audit {
                paths::audit(tool, "read", path, 0, false);
            }
            return Err(Failure::from(diagnostic));
        }
    };
    Ok(text)
}

/// Read a chart document from a path, or from stdin when the path is `-`.
///
/// # Errors
///
/// Fails when the document cannot be read, or when stdin is empty.
pub fn read_document(path: &Path) -> Result<String, Failure> {
    if path != Path::new("-") {
        return read_text(path, None);
    }

    let mut text = String::new();
    std::io::stdin()
        .take(limits::MAX_DOCUMENT_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|error| Failure::data(format!("cannot read stdin: {error}")))?;
    if text.len() > limits::MAX_DOCUMENT_BYTES {
        return Err(Diagnostic::limit(format!(
            "stdin is larger than the document limit of {} bytes",
            limits::MAX_DOCUMENT_BYTES
        ))
        .into());
    }
    if text.trim().is_empty() {
        return Err(Failure::data("stdin contains no document"));
    }
    Ok(paths::strip_bom(text))
}

/// Resolve a document's data: inline rows directly, `data.url` through
/// `resolve` (`Some(path)` for a file, `None` for stdin).
///
/// # Errors
///
/// Fails when the spec has neither inline rows nor a path, when the resolver
/// refuses the path, or when the file cannot be read.
pub fn dataset_for_with<F>(
    spec: &charton::spec::Spec,
    audit: Option<&str>,
    resolve: F,
) -> Result<Dataset, Failure>
where
    F: FnOnce(&str) -> Result<Option<PathBuf>, Failure>,
{
    if let Some(data) =
        charton::spec::inline_dataset_of(spec).map_err(|error| Failure::data(error.to_string()))?
    {
        return Ok(data);
    }

    let Some(url) = spec.data.as_ref().and_then(|data| data.url.as_deref()) else {
        return Err(Failure::data(
            "the spec names no data: add `url` or `values`",
        ));
    };

    let path = resolve(url)?;
    load_with_audit(path.as_deref(), audit).map(|loaded| loaded.dataset)
}

/// Resolve a document's `data.url` against the document's directory; a spec
/// path of `-` uses the current directory. `-` means stdin.
///
/// # Errors
///
/// Fails when the spec has neither inline rows nor a path, or when the path
/// cannot be read.
pub fn dataset_for(spec: &charton::spec::Spec, spec_path: &Path) -> Result<Dataset, Failure> {
    dataset_for_with(spec, None, |url| {
        if url == "-" {
            return Ok(None);
        }
        if paths::is_remote(url) {
            return Err(Failure::data(format!(
                "`{url}` is a remote address; charton reads local files only"
            )));
        }
        let base = spec_path.parent().unwrap_or_else(|| Path::new("."));
        let resolved = paths::resolve(base, url);
        if !resolved.exists() {
            let candidates = paths::suggestions(&resolved);
            let hint = if candidates.is_empty() {
                String::new()
            } else {
                format!("; closest files: {}", candidates.join(", "))
            };
            return Err(Failure::data(format!(
                "cannot find the data named by the spec: {}{hint}",
                resolved.display()
            )));
        }
        Ok(Some(resolved))
    })
}

/// Build a table from inline JSON: an array of row objects, or
/// `{"values": [...]}`.
///
/// # Errors
///
/// Fails when the value is not a row array, has too many rows, or cannot be
/// typed into columns.
pub fn dataset_from_values(value: &serde_json::Value) -> Result<Loaded, Failure> {
    let rows = match value {
        serde_json::Value::Array(rows) => rows.clone(),
        serde_json::Value::Object(object) => match object.get("values") {
            Some(serde_json::Value::Array(rows)) => rows.clone(),
            Some(_) => return Err(Failure::data("`values` must be an array of row objects")),
            None => {
                return Err(Failure::data(
                    "inline data must be an array of rows or {\"values\": [...]}",
                ));
            }
        },
        _ => {
            return Err(Failure::data(
                "inline data must be an array of rows or {\"values\": [...]}",
            ));
        }
    };
    limits::check_inline_rows(rows.len())?;
    let cells: usize = rows
        .iter()
        .map(|row| row.as_object().map_or(0, serde_json::Map::len))
        .sum();
    if cells > charton::spec::MAX_INLINE_CELLS {
        return Err(Diagnostic::limit(format!(
            "inline data has {cells} cells; the limit is {}",
            charton::spec::MAX_INLINE_CELLS
        ))
        .into());
    }
    let array = serde_json::Value::Array(rows.clone());
    let table: InlineTable = serde_json::from_value(array)
        .map_err(|error| Failure::data(format!("inline data: {error}")))?;
    let dataset = dataset_of(table, "inline data")?;
    let values: Vec<charton::spec::InlineRow> =
        serde_json::from_value(serde_json::Value::Array(rows))
            .map_err(|error| Failure::data(format!("inline data: {error}")))?;
    Ok(Loaded {
        dataset,
        data: Data {
            url: None,
            values: Some(values),
        },
        geojson: false,
    })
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

/// A file's format. `.json` may be either a row table or a GeoJSON
/// FeatureCollection, so its content decides; every other extension is
/// decisive.
fn format_for(path: &Path, text: &str) -> Format {
    match Format::from_extension(path) {
        Some(Format::Json) if matches!(sniff(text), Format::GeoJson) => Format::GeoJson,
        Some(format) => format,
        None => sniff(text),
    }
}

/// Classify text by its first non-space character: a GeoJSON
/// FeatureCollection, another JSON value, or a delimited table. Stdin uses it,
/// and so does a `.json` file whose content the extension cannot settle.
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
fn dataset_of(table: InlineTable, label: &str) -> Result<Dataset, Failure> {
    if table.is_empty() {
        return Err(Failure::data(format!("{label} contains no rows")));
    }
    table
        .into_dataset()
        .map_err(|error| Failure::data(format!("{label}: {error}")))
}

/// Read a JSON table: an array of row objects, or one object per line.
///
/// Both shapes are the same table, so the first non-space character picks the
/// reader: `[` is an array, anything else is one object per line. A real file of
/// one object per line is NDJSON whatever it is called.
fn table_from_json(text: &str, label: &str) -> Result<InlineTable, Failure> {
    if text.trim_start().starts_with('[') {
        return serde_json::from_str(text)
            .map_err(|error| Failure::data(format!("{label}: {}", at_line(&error, None))));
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
                return Failure::data(format!(
                    "{label} is one JSON object, not a table: pass an array of rows, or \
                     render a chart document with `charton render`"
                ));
            }
            Failure::data(format!("{label}: {}", at_line(&error, Some(index + 1))))
        })?;
        json.end().map_err(|error| {
            Failure::data(format!("{label}: {}", at_line(&error, Some(index + 1))))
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
/// `line` replaces serde's line number when text was read in pieces (one
/// NDJSON line at a time), so the message names the real input line.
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
fn table_from_csv(text: &str, label: &str, delimiter: u8) -> Result<InlineTable, Failure> {
    let mut records = records(text, delimiter)
        .map_err(|error| Failure::data(format!("{label}: {error}")))?
        .into_iter();

    let headers = records
        .next()
        .ok_or_else(|| Failure::data(format!("{label}: the header row is empty")))?;

    // One column at a time, so a column's type is decided from all its cells
    // rather than from the first one.
    let mut columns: Vec<Vec<Option<String>>> = vec![Vec::new(); headers.len()];
    for (index, record) in records.enumerate() {
        if record.len() != headers.len() {
            return Err(Failure::data(format!(
                "{label}: row {}: the header names {} columns, this row has {}",
                index + 2,
                headers.len(),
                record.len()
            )));
        }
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

/// The records of a delimited text, one `Vec` of fields per record.
///
/// RFC 4180: a field may be quoted, a quoted field may hold the delimiter and
/// line breaks, `""` inside a quoted field is one quote, and a record ends at an
/// unquoted line break. A blank line is not a record, so a file that ends in a
/// newline does not gain an empty row.
///
/// The only malformed input is a quote that never closes, and its error names
/// the row the way a person counting lines would: the header is row 1, so the
/// first record is row 2.
fn records(text: &str, delimiter: u8) -> Result<Vec<Vec<String>>, String> {
    let delimiter = char::from(delimiter);
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut record: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();

    while let Some(character) = chars.next() {
        if quoted {
            match character {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                _ => field.push(character),
            }
            continue;
        }
        match character {
            // A quote only opens a field at its start; anywhere else it is a
            // character like any other, so `4'7"` stays one field.
            '"' if field.is_empty() => quoted = true,
            '"' => field.push('"'),
            character if character == delimiter => {
                record.push(std::mem::take(&mut field));
            }
            '\r' | '\n' => {
                if character == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                record.push(std::mem::take(&mut field));
                keep(&mut records, std::mem::take(&mut record));
            }
            _ => field.push(character),
        }
    }

    if quoted {
        return Err(format!(
            "row {}: a quoted field is never closed",
            records.len() + 1
        ));
    }
    if !field.is_empty() || !record.is_empty() {
        record.push(field);
        keep(&mut records, record);
    }
    Ok(records)
}

/// Add a finished record unless it is the empty line a trailing newline leaves.
fn keep(records: &mut Vec<Vec<String>>, record: Vec<String>) {
    if record.len() != 1 || !record[0].is_empty() {
        records.push(record);
    }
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
    fn a_json_feature_collection_is_geometry_by_content() {
        let feature_collection = r#"{"type":"FeatureCollection","features":[]}"#;
        assert_eq!(
            format_for(Path::new("world.json"), feature_collection),
            Format::GeoJson
        );
        // A row array in the same extension is still ordinary JSON.
        assert_eq!(
            format_for(Path::new("rows.json"), r#"[{"a":1}]"#),
            Format::Json
        );
    }

    #[test]
    fn a_document_is_not_read_as_rows() {
        let document = "{\n  \"mark\": \"bar\",\n  \"encoding\": {}\n}\n";
        let error = table_from_json(document, "chart.json").expect_err("not a table");
        let text = format!("{error}");
        assert!(text.contains("charton render"), "{text}");
    }

    #[test]
    fn a_quoted_cell_may_hold_the_delimiter_and_a_line_break() {
        let table = table_from_csv("a,b\n\"x,y\",\"one\ntwo\"\n", "test", b',').expect("a table");
        let dataset = table.into_dataset().expect("a dataset");
        assert_eq!(dataset.height(), 1);
        assert_eq!(dataset.get("a", 0).to_string().as_deref(), Some("x,y"));
        assert_eq!(dataset.get("b", 0).to_string().as_deref(), Some("one\ntwo"));
    }

    #[test]
    fn a_doubled_quote_is_one_quote() {
        let table = table_from_csv("a\n\"say \"\"hi\"\"\"\n", "test", b',').expect("a table");
        let dataset = table.into_dataset().expect("a dataset");
        assert_eq!(
            dataset.get("a", 0).to_string().as_deref(),
            Some("say \"hi\"")
        );
    }

    #[test]
    fn a_quote_inside_a_field_is_literal() {
        let table = table_from_csv("a\n4'7\"\n", "test", b',').expect("a table");
        let dataset = table.into_dataset().expect("a dataset");
        assert_eq!(dataset.get("a", 0).to_string().as_deref(), Some("4'7\""));
    }

    #[test]
    fn crlf_and_a_trailing_newline_do_not_add_a_row() {
        let table = table_from_csv("a,b\r\n1,2\r\n", "test", b',').expect("a table");
        let dataset = table.into_dataset().expect("a dataset");
        assert_eq!(dataset.height(), 1);
        assert_eq!(dataset.get("b", 0).to_string().as_deref(), Some("2"));
    }

    #[test]
    fn a_blank_line_is_not_a_row() {
        let table = table_from_csv("a\n1\n\n2\n", "test", b',').expect("a table");
        let dataset = table.into_dataset().expect("a dataset");
        assert_eq!(dataset.height(), 2);
    }

    #[test]
    fn a_tab_separates_fields_like_a_comma() {
        let table = table_from_csv("a\tb\n1\t2\n", "test", b'\t').expect("a table");
        let dataset = table.into_dataset().expect("a dataset");
        assert_eq!(dataset.get("b", 0).to_string().as_deref(), Some("2"));
    }

    #[test]
    fn a_row_with_the_wrong_number_of_cells_is_refused_by_row() {
        let error = table_from_csv("a,b\n1,2\n3\n", "test", b',').expect_err("not a table");
        let text = format!("{error}");
        assert!(text.contains("row 3"), "{text}");
        assert!(text.contains("2 columns"), "{text}");
    }

    #[test]
    fn an_unclosed_quote_is_refused_by_row() {
        let error = table_from_csv("a\n\"open\n", "test", b',').expect_err("not a table");
        let text = format!("{error}");
        assert!(text.contains("row 2"), "{text}");
        assert!(text.contains("never closed"), "{text}");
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
