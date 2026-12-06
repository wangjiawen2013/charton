//! Writing the rendered bytes.
//!
//! A chart goes to a file chosen by `-o`, whose extension decides the format,
//! or to stdout through `--raw`. Nothing here writes a log line, so a pipe stays
//! clean.
use std::path::{Path, PathBuf};

use charton::core::composite::LayeredChart;
use charton::delivery::Format as EmitFormat;

use crate::errors::CliError;

/// Default output when nothing else produces a chart.
pub const DEFAULT_OUTPUT: &str = "chart.svg";

/// An image format, decided by the extension.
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
    fn from_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "svg" => Some(Self::Svg),
            "png" => Some(Self::Png),
            "pdf" => Some(Self::Pdf),
            _ => None,
        }
    }
}

/// Check that `-o` names a file this build can write.
///
/// `-` is rejected: stdout is `--raw`'s to own, and one stream cannot carry both
/// a terminal frame and a document.
///
/// # Errors
///
/// Fails when the extension is not one we render, or when the file exists and
/// `--force` was not given.
pub fn resolve(output: Option<&Path>, force: bool) -> Result<(PathBuf, Format), CliError> {
    let Some(output) = output else {
        return resolve(Some(Path::new(DEFAULT_OUTPUT)), force);
    };

    if output == Path::new("-") {
        return Err(CliError::usage(
            "-o - cannot write a chart to stdout; pass --raw (and --png if you want PNG bytes)",
        ));
    }

    let format = Format::from_path(output).ok_or_else(|| {
        CliError::usage(format!(
            "cannot tell the format of {}; use .svg, .png or .pdf",
            output.display()
        ))
    })?;

    if output.exists() && !force {
        return Err(CliError::usage(format!(
            "{} already exists; pass --force to overwrite it",
            output.display()
        )));
    }

    Ok((output.to_owned(), format))
}

/// Render the chart and write it to `output` (or the default file).
///
/// # Errors
///
/// Fails when rendering or writing fails.
pub fn write_chart(
    chart: &LayeredChart,
    output: Option<&Path>,
    force: bool,
) -> Result<PathBuf, CliError> {
    let (path, format) = resolve(output, force)?;
    std::fs::write(&path, render(chart, format)?)
        .map_err(|error| CliError::render(format!("cannot write {}: {error}", path.display())))?;
    Ok(path)
}

/// Render the chart in `format`, for `--raw`.
///
/// # Errors
///
/// Fails when rendering fails.
pub fn render_bytes(chart: &LayeredChart, format: EmitFormat) -> Result<Vec<u8>, CliError> {
    render(
        chart,
        match format {
            EmitFormat::Svg => Format::Svg,
            EmitFormat::Png => Format::Png,
        },
    )
}

/// Render the chart in `format`.
fn render(chart: &LayeredChart, format: Format) -> Result<Vec<u8>, CliError> {
    match format {
        Format::Svg => chart
            .to_svg()
            .map(String::into_bytes)
            .map_err(|error| CliError::render(format!("cannot render the chart: {error}"))),
        Format::Png => chart
            .to_png()
            .map_err(|error| CliError::render(format!("cannot render the chart: {error}"))),
        Format::Pdf => chart
            .to_pdf()
            .map_err(|error| CliError::render(format!("cannot render the chart: {error}"))),
    }
}

/// Write bytes to stdout as one buffer.
///
/// # Errors
///
/// Fails when the write fails, e.g. on a closed pipe.
pub fn write_stdout(bytes: &[u8]) -> Result<(), CliError> {
    use std::io::Write as _;
    let mut stdout = std::io::stdout().lock();
    match stdout.write_all(bytes).and_then(|()| stdout.flush()) {
        Ok(()) => Ok(()),
        // A reader that stopped early (`| head`) is not an error: the chart was
        // produced, and treating a closed pipe as a crash makes every pipeline
        // look broken.
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(CliError::render(format!("cannot write stdout: {error}"))),
    }
}

/// Write a text file, honouring `--force` and `-` for stdout.
///
/// Used by `--emit-spec` and `schema`, which produce documents rather than
/// images but follow the same overwrite rules.
///
/// # Errors
///
/// Fails when the file exists without `--force`, or cannot be written.
pub fn write_text(text: &str, output: Option<&Path>, force: bool) -> Result<(), CliError> {
    let Some(output) = output.filter(|path| *path != Path::new("-")) else {
        return write_stdout(text.as_bytes());
    };

    if output.exists() && !force {
        return Err(CliError::usage(format!(
            "{} already exists; pass --force to overwrite it",
            output.display()
        )));
    }

    std::fs::write(output, text)
        .map_err(|error| CliError::render(format!("cannot write {}: {error}", output.display())))
}
