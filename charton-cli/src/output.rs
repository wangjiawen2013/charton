//! Chart and text output for the command line: files by extension, or stdout.
use std::path::{Path, PathBuf};

use charton::core::composite::LayeredChart;
use charton::delivery::Format as EmitFormat;

use charton_cli::diag::Failure;
use charton_cli::limits;
use charton_cli::paths::{self, Format};
use charton_cli::render;

/// Default output when nothing else produces a chart.
pub const DEFAULT_OUTPUT: &str = "chart.svg";

/// Check that `-o` names a file this build can write.
///
/// `-` is rejected because stdout belongs to `--raw`.
///
/// # Errors
///
/// Fails when the extension is unsupported or the file exists without `--force`.
pub fn resolve(output: Option<&Path>, force: bool) -> Result<(PathBuf, Format), Failure> {
    let Some(output) = output else {
        return resolve(Some(Path::new(DEFAULT_OUTPUT)), force);
    };

    if output == Path::new("-") {
        return Err(Failure::usage(
            "-o - cannot write a chart to stdout; pass --raw (and --png if you want PNG bytes)",
        ));
    }

    let format = paths::format_for(output).map_err(Failure::from)?;

    if output.exists() && !force {
        return Err(Failure::usage(format!(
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
) -> Result<PathBuf, Failure> {
    let (path, format) = resolve(output, force)?;
    let bytes = render::render_bytes(chart, format)?;
    let written = paths::write_atomic(&path, &bytes, limits::MAX_OUTPUT_BYTES, None)?;
    Ok(written.path)
}

/// Render the chart in `format`, for `--raw`.
///
/// # Errors
///
/// Fails when rendering fails.
pub fn render_bytes(chart: &LayeredChart, format: EmitFormat) -> Result<Vec<u8>, Failure> {
    render::render_bytes(
        chart,
        match format {
            EmitFormat::Svg => Format::Svg,
            EmitFormat::Png => Format::Png,
        },
    )
}

/// Write bytes to stdout as one buffer.
///
/// # Errors
///
/// Fails when the write fails, e.g. on a closed pipe.
pub fn write_stdout(bytes: &[u8]) -> Result<(), Failure> {
    use std::io::Write as _;
    let mut stdout = std::io::stdout().lock();
    match stdout.write_all(bytes).and_then(|()| stdout.flush()) {
        Ok(()) => Ok(()),
        // A reader that stopped early (`| head`) is not an error: the chart was
        // produced, and treating a closed pipe as a crash makes every pipeline
        // look broken.
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(Failure::render(format!("cannot write stdout: {error}"))),
    }
}

/// Write a text file, honouring `--force` and `-` for stdout.
///
/// # Errors
///
/// Fails when the file exists without `--force`, or cannot be written.
pub fn write_text(text: &str, output: Option<&Path>, force: bool) -> Result<(), Failure> {
    let Some(output) = output.filter(|path| *path != Path::new("-")) else {
        return write_stdout(text.as_bytes());
    };

    if output.exists() && !force {
        return Err(Failure::usage(format!(
            "{} already exists; pass --force to overwrite it",
            output.display()
        )));
    }

    paths::write_atomic(output, text.as_bytes(), limits::MAX_OUTPUT_BYTES, None)?;
    Ok(())
}
