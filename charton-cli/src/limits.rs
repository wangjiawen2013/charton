//! Entry-point resource limits, checked before reading or rendering.

use std::io::Read;
use std::path::Path;

use crate::diag::Diagnostic;

/// Largest data file a tool reads.
pub const MAX_DATA_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Largest document / spec / inline JSON payload.
pub const MAX_DOCUMENT_BYTES: usize = 4 * 1024 * 1024;
/// Largest JSON-RPC message on the stdio transport.
pub const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
/// Largest number of rows in an inline table (the main crate's document limit).
pub const MAX_INLINE_ROWS: usize = charton::spec::MAX_INLINE_ROWS;
/// Largest number of data points (rows in the dataset).
pub const MAX_DATA_POINTS: usize = 1_000_000;
/// Smallest canvas side in pixels.
pub const MIN_CANVAS_SIDE: u32 = 1;
/// Largest canvas side in pixels.
pub const MAX_CANVAS_SIDE: u32 = 8192;
/// Largest output file written.
pub const MAX_OUTPUT_BYTES: usize = 64 * 1024 * 1024;

/// Refuse a data file larger than [`MAX_DATA_FILE_BYTES`].
pub fn check_data_file(path: &Path) -> Result<(), Diagnostic> {
    let size = std::fs::metadata(path)
        .map(|metadata| metadata.len())
        .map_err(|error| {
            let candidates = crate::paths::suggestions(path);
            let hint = if candidates.is_empty() {
                "check the path".to_owned()
            } else {
                format!("closest files: {}", candidates.join(", "))
            };
            Diagnostic::io(format!("cannot read {}: {error}", path.display())).hint(hint)
        })?;
    if size > MAX_DATA_FILE_BYTES {
        return Err(Diagnostic::limit(format!(
            "{} is {size} bytes; the data file limit is {MAX_DATA_FILE_BYTES}",
            path.display()
        ))
        .hint("split the table, or aggregate it before reading"));
    }
    Ok(())
}

/// Read a UTF-8 text file up to `limit` bytes.
pub fn read_text(path: &Path, limit: usize, what: &str) -> Result<String, Diagnostic> {
    let size = std::fs::metadata(path)
        .map(|metadata| metadata.len())
        .map_err(|error| {
            let candidates = crate::paths::suggestions(path);
            let hint = if candidates.is_empty() {
                "check the path".to_owned()
            } else {
                format!("closest files: {}", candidates.join(", "))
            };
            Diagnostic::io(format!("cannot read {}: {error}", path.display())).hint(hint)
        })?;
    if size as usize > limit {
        return Err(Diagnostic::limit(format!(
            "{} is {size} bytes; the {what} limit is {limit}",
            path.display()
        )));
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(limit as u64 + 1).read_to_string(&mut text))
        .map_err(|error| Diagnostic::io(format!("cannot read {}: {error}", path.display())))?;
    if text.len() > limit {
        return Err(Diagnostic::limit(format!(
            "{} is larger than the {what} limit of {limit} bytes",
            path.display()
        )));
    }
    Ok(crate::paths::strip_bom(text))
}

/// Refuse a document text larger than [`MAX_DOCUMENT_BYTES`].
pub fn check_document_bytes(bytes: usize, what: &str) -> Result<(), Diagnostic> {
    if bytes > MAX_DOCUMENT_BYTES {
        return Err(Diagnostic::limit(format!(
            "{what} is {bytes} bytes; the document limit is {MAX_DOCUMENT_BYTES}"
        )));
    }
    Ok(())
}

/// Refuse an inline table with too many rows.
pub fn check_inline_rows(rows: usize) -> Result<(), Diagnostic> {
    if rows > MAX_INLINE_ROWS {
        return Err(Diagnostic::limit(format!(
            "inline data has {rows} rows; the limit is {MAX_INLINE_ROWS}"
        ))
        .hint("write the table to a file and pass its path instead"));
    }
    Ok(())
}

/// Refuse a dataset with too many rows.
pub fn check_data_points(rows: usize) -> Result<(), Diagnostic> {
    if rows > MAX_DATA_POINTS {
        return Err(Diagnostic::limit(format!(
            "the table has {rows} rows; the data point limit is {MAX_DATA_POINTS}"
        )));
    }
    Ok(())
}

/// Refuse a canvas side outside [`MIN_CANVAS_SIDE`]..=[`MAX_CANVAS_SIDE`].
pub fn check_canvas(width: Option<u32>, height: Option<u32>) -> Result<(), Diagnostic> {
    for (name, value) in [("width", width), ("height", height)] {
        if let Some(value) = value
            && !(MIN_CANVAS_SIDE..=MAX_CANVAS_SIDE).contains(&value)
        {
            return Err(Diagnostic::limit(format!(
                "{name} is {value}; the canvas side must be {MIN_CANVAS_SIDE}..={MAX_CANVAS_SIDE}"
            )));
        }
    }
    Ok(())
}
