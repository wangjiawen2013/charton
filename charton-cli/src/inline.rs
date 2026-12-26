//! Terminal rendering for `--inline`.
//!
//! Renderer choice: `--inline STYLE`, then `CHARTON_INLINE_STYLE`, then the
//! default `text` renderer.

use std::io::Write;

use charton::core::composite::LayeredChart;
use charton::terminal::{self, InlineStyle, Presentation};

use charton_cli::diag::Failure;

/// Resolve the renderer from `--inline STYLE`, `CHARTON_INLINE_STYLE`, or the
/// default text renderer.
///
/// # Errors
///
/// Fails on an unknown style name.
pub fn renderer(named: Option<&str>) -> Result<InlineStyle, Failure> {
    if let Some(named) = named {
        return InlineStyle::parse(named)
            .map_err(|error| Failure::usage(format!("{error} (from --inline)")));
    }
    let Some(named) = std::env::var("CHARTON_INLINE_STYLE").ok() else {
        return Ok(InlineStyle::default());
    };
    InlineStyle::parse(&named)
        .map_err(|error| Failure::usage(format!("{error} (from CHARTON_INLINE_STYLE)")))
}

/// Draw `chart` in the terminal with `renderer`.
///
/// # Errors
///
/// Fails when the chart cannot be drawn or the write fails.
pub fn show(
    chart: &LayeredChart,
    presentation: &Presentation,
    renderer: InlineStyle,
) -> Result<(), Failure> {
    let (cols, rows) = crate::tty::size();
    let (max_cols, max_rows) = terminal::cell_budget(cols, rows);

    // The library chooses the renderer and adds the cursor framing; this module
    // only decides where to write it.
    let frame = terminal::frame_for_chart(chart, presentation, renderer, max_cols, max_rows)
        .map_err(Failure::render)?;

    let mut out = std::io::stdout().lock();
    match frame.write_to(&mut out).and_then(|()| out.flush()) {
        Ok(()) => Ok(()),
        // A reader that stopped early (`| head`) is not an error, matching `--raw`.
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(Failure::render(format!(
            "cannot write the {} chart to the terminal: {error}",
            renderer.name()
        ))),
    }
}
