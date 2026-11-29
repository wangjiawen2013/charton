//! Drawing a finished chart in the terminal.
//!
//! The flow is: resolve the protocol, render the chart to a PNG fitted to the
//! terminal's cell budget, then let [`charton::terminal`] wrap that PNG in the
//! protocol's cursor frame. Those encoders are shared with the Nushell plugin,
//! so both front-ends draw the same picture.
//!
//! Inline is opt-in. A default that switched between a file and escape
//! sequences based on whether stdout is a terminal would make a script depend
//! on where it was run; `--force-inline` is the explicit override.

use std::io::{IsTerminal, Write};

use charton::core::composite::LayeredChart;
use charton::prelude::IntoLayered;
use charton::terminal::{self, DEFAULT_CELL_H, DEFAULT_CELL_W, InlineStyle, inline_scale};

use crate::errors::CliError;

/// The CLI does not expose a canvas size, so every chart uses `LayeredChart`'s
/// default 500x400. Terminal fitting starts from that logical size and changes
/// only the raster density.
const LOGICAL_WIDTH: u32 = 500;
const LOGICAL_HEIGHT: u32 = 400;

/// Fallback when the terminal does not report a size (stdout is redirected but
/// `--force-inline` was given).
const FALLBACK_COLS: usize = 100;
const FALLBACK_ROWS: usize = 30;

/// Charton's base type is sized for a standalone figure; a terminal makes it
/// look small. The Nushell plugin uses the same factor, so both front-ends read
/// alike.
const INLINE_FONT_SCALE: f64 = 1.5;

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
/// # Errors
///
/// Fails when stdout is not a terminal and `force` is not set, or when the PNG
/// render, protocol encode, or terminal write fails.
pub fn show(chart: &LayeredChart, style: InlineStyle, force: bool) -> Result<(), CliError> {
    if !force && !std::io::stdout().is_terminal() {
        return Err(CliError::usage(
            "--inline needs a terminal on stdout; pass --force-inline to write the escape sequences anyway",
        ));
    }

    let (cols, rows) = terminal_size::terminal_size()
        .map(|(w, h)| (w.0 as usize, h.0 as usize))
        .unwrap_or((FALLBACK_COLS, FALLBACK_ROWS));
    // Leave one column for the cursor and two rows for the prompt, exactly as
    // the Nushell plugin does, so the chart never pushes the prompt off-screen.
    let max_cols = cols.saturating_sub(1).max(20);
    let max_rows = rows.saturating_sub(2).max(6);

    // Bitmap protocols are fitted to the terminal's pixel area; half-blocks are
    // downsampled per cell, so they keep the full-resolution raster.
    let terminal_sized = matches!(
        style,
        InlineStyle::Iterm2 | InlineStyle::Kitty | InlineStyle::Sixel
    );

    let mut chart = chart
        .clone()
        .configure_theme(|theme| theme.with_font_scale(INLINE_FONT_SCALE));
    if terminal_sized {
        chart = chart.with_scale_factor(inline_scale(
            LOGICAL_WIDTH,
            LOGICAL_HEIGHT,
            max_cols,
            max_rows,
            DEFAULT_CELL_W,
            DEFAULT_CELL_H,
        ));
    }

    let bytes = chart
        .to_png()
        .map_err(|error| CliError::render(format!("cannot render the inline chart: {error}")))?;

    // The library chooses the protocol and adds the cursor framing; this module
    // only decides whether and where to write it.
    let frame = terminal::frame_for(
        style,
        &bytes,
        max_cols,
        max_rows,
        DEFAULT_CELL_W,
        DEFAULT_CELL_H,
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
