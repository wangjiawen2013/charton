//! Path resolution, missing-file candidates, format detection, atomic writes
//! and stderr audit lines.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::diag::Diagnostic;

/// An image format, decided by the output extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Vector, always available.
    Svg,
    /// Raster.
    Png,
    /// Vector, paginated.
    Pdf,
}

impl Format {
    /// The format an extension names.
    fn from_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "svg" => Some(Self::Svg),
            "png" => Some(Self::Png),
            "pdf" => Some(Self::Pdf),
            _ => None,
        }
    }

    /// The lowercase extension name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Svg => "svg",
            Self::Png => "png",
            Self::Pdf => "pdf",
        }
    }
}

/// Remove a UTF-8 BOM if present.
#[must_use]
pub fn strip_bom(text: String) -> String {
    match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_owned(),
        None => text,
    }
}

/// Expand `~/...` / `~\...` to the home directory.
fn expand_home(requested: &str) -> PathBuf {
    if requested == "~"
        && let Some(home) = home_dir()
    {
        return home;
    }
    for prefix in ["~/", "~\\"] {
        if let Some(rest) = requested.strip_prefix(prefix) {
            if let Some(home) = home_dir() {
                return home.join(rest);
            }
            break;
        }
    }
    PathBuf::from(requested)
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Resolve one path against `base`: `~` expands, an absolute path is kept,
/// anything else joins `base`.
#[must_use]
pub fn resolve(base: &Path, requested: &str) -> PathBuf {
    let expanded = expand_home(requested);
    if expanded.is_absolute() {
        expanded
    } else {
        base.join(expanded)
    }
}

/// Whether a document `url` is a remote or protocol address (`http://`,
/// `file://`, ...). Windows drive paths are paths, not schemes.
#[must_use]
pub fn is_remote(url: &str) -> bool {
    let trimmed = url.trim();
    let lowercase = trimmed.to_ascii_lowercase();
    for scheme in [
        "http://", "https://", "ftp://", "ftps://", "file://", "data:",
    ] {
        if lowercase.starts_with(scheme) {
            return true;
        }
    }
    false
}

/// Up to five files in the same directory whose names resemble `target`.
#[must_use]
pub fn suggestions(target: &Path) -> Vec<String> {
    let Some(parent) = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    else {
        return Vec::new();
    };
    let Some(name) = target.file_name().and_then(|name| name.to_str()) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let needle = name.to_ascii_lowercase();
    let mut scored: Vec<(u32, String)> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter_map(|candidate| {
            let score = similarity(&needle, &candidate.to_ascii_lowercase());
            (score > 0).then_some((score, candidate))
        })
        .collect();
    scored.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    scored.truncate(5);
    scored.into_iter().map(|(_, name)| name).collect()
}

/// A similarity score from shared prefix, substring and edit distance.
fn similarity(needle: &str, candidate: &str) -> u32 {
    if needle == candidate {
        return 100;
    }
    let shared_prefix = needle
        .chars()
        .zip(candidate.chars())
        .take_while(|(left, right)| left == right)
        .count() as u32;
    let contains = if candidate.contains(needle) || needle.contains(candidate) {
        8
    } else {
        0
    };
    let distance = edit_distance(needle, candidate);
    let similarity = if distance <= 3 { 10 - distance } else { 0 };
    let score = shared_prefix * 3 + contains + similarity * 2;
    if score >= 4 { score } else { 0 }
}

fn edit_distance(left: &str, right: &str) -> u32 {
    let left: Vec<char> = left.chars().take(80).collect();
    let right: Vec<char> = right.chars().take(80).collect();
    let mut previous: Vec<u32> = (0..=right.len() as u32).collect();
    for (i, a) in left.iter().enumerate() {
        let mut current = vec![i as u32 + 1];
        for (j, b) in right.iter().enumerate() {
            let cost = u32::from(a != b);
            let value = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
            current.push(value);
        }
        previous = current;
    }
    previous[right.len()]
}

/// Decide an output format from the extension, naming the accepted ones.
///
/// # Errors
///
/// Fails when the extension is not `.svg`, `.png` or `.pdf`.
pub fn format_for(path: &Path) -> Result<Format, Diagnostic> {
    Format::from_path(path).ok_or_else(|| {
        Diagnostic::usage(format!(
            "cannot tell the format of {}; use .svg, .png or .pdf",
            path.display()
        ))
        .hint("the extension decides the format")
        .expected(["svg", "png", "pdf"])
    })
}

/// What a write produced.
#[derive(Debug, Clone)]
pub struct Written {
    /// The absolute path written.
    pub path: PathBuf,
    /// The number of bytes written.
    pub bytes: usize,
    /// Whether an existing file was replaced.
    pub overwritten: bool,
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Create missing parents, write a temp file beside `target`, then rename it
/// over `target`. `tool` names the MCP tool for the audit line; pass `None`
/// from the command line.
///
/// # Errors
///
/// Fails when the bytes exceed `limit` or the file cannot be written.
pub fn write_atomic(
    target: &Path,
    bytes: &[u8],
    limit: usize,
    tool: Option<&str>,
) -> Result<Written, Diagnostic> {
    if bytes.len() > limit {
        let diagnostic = Diagnostic::limit(format!(
            "the output is {} bytes; the output limit is {limit}",
            bytes.len()
        ));
        if let Some(tool) = tool {
            audit(tool, "write", target, bytes.len() as u64, false);
        }
        return Err(diagnostic);
    }
    let absolute = absolutize(target);
    let overwritten = absolute.exists();
    if let Some(parent) = absolute.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|error| {
            if let Some(tool) = tool {
                audit(tool, "write", &absolute, bytes.len() as u64, false);
            }
            Diagnostic::io(format!("cannot create {}: {error}", parent.display()))
        })?;
    }
    let file_name = absolute
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| Diagnostic::usage(format!("{} has no file name", absolute.display())))?;
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp =
        absolute.with_file_name(format!(".{file_name}.{}.{counter}.tmp", std::process::id()));
    let write_result =
        std::fs::write(&temp, bytes).and_then(|()| std::fs::rename(&temp, &absolute));
    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&temp);
        // Windows can refuse a rename over an existing file; retry once after
        // removing the destination, and report the real error if that fails.
        let retry = if absolute.exists() {
            std::fs::remove_file(&absolute).and_then(|()| std::fs::rename(&temp, &absolute))
        } else {
            Err(error)
        };
        if let Err(error) = retry {
            let _ = std::fs::remove_file(&temp);
            if let Some(tool) = tool {
                audit(tool, "write", &absolute, bytes.len() as u64, false);
            }
            return Err(Diagnostic::io(format!(
                "cannot write {}: {error}",
                absolute.display()
            )));
        }
    }
    if let Some(tool) = tool {
        audit(tool, "write", &absolute, bytes.len() as u64, true);
    }
    Ok(Written {
        path: absolute,
        bytes: bytes.len(),
        overwritten,
    })
}

/// An absolute path without requiring the file to exist.
#[must_use]
pub fn absolutize(path: &Path) -> PathBuf {
    if path.is_absolute() {
        normalize(path)
    } else {
        let base = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        normalize(&base.join(path))
    }
}

/// Collapse `.` and `..` segments lexically.
fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;

    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// One JSON audit line on stderr.
pub fn audit(tool: &str, op: &str, path: &Path, bytes: u64, ok: bool) {
    let line = serde_json::json!({
        "event": "mcp.io",
        "tool": tool,
        "op": op,
        "path": path.display().to_string(),
        "bytes": bytes,
        "ok": ok,
    });
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "{line}");
}
