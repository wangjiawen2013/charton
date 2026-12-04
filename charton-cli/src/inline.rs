//! Drawing a finished chart in the terminal.
//!
//! The flow is: resolve the protocol, fit the chart to the terminal's cell
//! budget with the shared [`Presentation`], render it to a PNG, then let
//! [`charton::terminal`] wrap that PNG in the protocol's cursor frame. The
//! encoders and the fitting policy are shared with the Nushell plugin, so the
//! protocol output cannot drift between the two front-ends.
//!
//! Whether to draw inline at all is a delivery decision (see
//! [`crate::commands::Delivery`]); this module only renders into a terminal it
//! has been told to use.

use std::io::{IsTerminal, Write};

use charton::core::composite::LayeredChart;
use charton::terminal::{self, FALLBACK_COLS, FALLBACK_ROWS, InlineStyle, Presentation};

use crate::errors::CliError;

/// Resolve the renderer from the flag, then `CHARTON_INLINE_STYLE`, then the
/// universal half-block default.
///
/// # Errors
///
/// Fails when the style name is unknown.
pub fn style(flag: Option<&str>) -> Result<InlineStyle, CliError> {
    let from_env = std::env::var("CHARTON_INLINE_STYLE").ok();
    let name = flag.or(from_env.as_deref()).unwrap_or("halfblock");

    InlineStyle::parse(name).map_err(|error| {
        CliError::usage(format!(
            "{error} (from --inline-style or CHARTON_INLINE_STYLE)"
        ))
    })
}

/// Draw `chart` in the terminal with `style`.
///
/// `chart` has already had its size, density and typography applied (see
/// [`crate::commands::build_chart`]); only the bitmap density is refitted here.
///
/// # Errors
///
/// Fails when stdout is not a terminal and `force` is not set, or when the PNG
/// render, protocol encode, or terminal write fails.
pub fn show(
    chart: &LayeredChart,
    presentation: &Presentation,
    style: InlineStyle,
    force: bool,
) -> Result<(), CliError> {
    if !force && !std::io::stdout().is_terminal() {
        return Err(CliError::usage(
            "--inline needs a terminal on stdout; pass --force-inline to write the escape sequences anyway",
        ));
    }

    let (cols, rows) = terminal_size::terminal_size()
        .map(|(w, h)| (w.0 as usize, h.0 as usize))
        .unwrap_or((FALLBACK_COLS, FALLBACK_ROWS));
    let (max_cols, max_rows) = terminal::cell_budget(cols, rows);

    // Keep the chart's logical layout identical to the saved output. Only the
    // raster density changes for bitmap protocols.
    let inline_chart = presentation.fit_inline(chart.clone(), style, max_cols, max_rows);

    let bytes = inline_chart
        .to_png()
        .map_err(|error| CliError::render(format!("cannot render the inline chart: {error}")))?;

    // The library chooses the protocol and adds the cursor framing; this module
    // only decides whether and where to write it.
    let frame = terminal::frame_for(
        style,
        &bytes,
        max_cols,
        max_rows,
        presentation.cell_w,
        presentation.cell_h,
    )
    .map_err(|error| CliError::render(format!("cannot encode the inline chart: {error}")))?;

    let mut out = std::io::stdout().lock();
    frame
        .write_to(&mut out)
        .and_then(|()| out.flush())
        .map_err(|error| {
            CliError::render(format!(
                "cannot write the {} chart to the terminal: {error}",
                style.name()
            ))
        })
}
