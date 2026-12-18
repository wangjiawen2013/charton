//! Terminal rendering for `--inline`.
//!
//! Renderer choice: `--inline STYLE`, then `CHARTON_INLINE_STYLE`, then the
//! default `text` renderer.

use std::io::Write;

use charton::core::composite::LayeredChart;
use charton::terminal::{self, InlineStyle, Presentation};

use crate::errors::CliError;

/// Resolve the renderer from `--inline STYLE`, then `CHARTON_INLINE_STYLE`,
/// then the text renderer.
///
/// # Errors
///
/// Fails when the command line or the environment names a style this build does
/// not have.
pub fn renderer(named: Option<&str>) -> Result<InlineStyle, CliError> {
    if let Some(named) = named {
        return InlineStyle::parse(named)
            .map_err(|error| CliError::usage(format!("{error} (from --inline)")));
    }
    let Some(named) = std::env::var("CHARTON_INLINE_STYLE").ok() else {
        return Ok(InlineStyle::default());
    };
    InlineStyle::parse(&named)
        .map_err(|error| CliError::usage(format!("{error} (from CHARTON_INLINE_STYLE)")))
}

/// Draw `chart` in the terminal with `renderer`.
///
/// `chart` has already had its size, density and typography applied (see
/// [`crate::commands::build_chart`]); the frame helper only fits it to the
/// terminal.
///
/// # Errors
///
/// Fails when the chart cannot be drawn or the write fails.
pub fn show(
    chart: &LayeredChart,
    presentation: &Presentation,
    renderer: InlineStyle,
) -> Result<(), CliError> {
    let (cols, rows) = crate::tty::size();
    let (max_cols, max_rows) = terminal::cell_budget(cols, rows);

    // The library chooses the renderer and adds the cursor framing; this module
    // only decides where to write it.
    let frame = terminal::frame_for_chart(chart, presentation, renderer, max_cols, max_rows)
        .map_err(CliError::render)?;

    let mut out = std::io::stdout().lock();
    match frame.write_to(&mut out).and_then(|()| out.flush()) {
        Ok(()) => Ok(()),
        // A reader that stopped early (`| head`) is not an error, matching `--raw`.
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(CliError::render(format!(
            "cannot write the {} chart to the terminal: {error}",
            renderer.name()
        ))),
    }
}
