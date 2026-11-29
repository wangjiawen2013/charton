//! Rendering helpers: charton chart → SVG / PNG, plus the inline terminal
//! encoders.
//!
//! The protocol bytes and cursor framing live in `charton::terminal` (enabled
//! by the `terminal` feature) so the CLI and this plugin draw exactly the same
//! chart. This module keeps the two chart-to-bytes shorthands the command uses
//! and re-exports the terminal API under the names the plugin already calls.

use charton::prelude::LayeredChart;

pub use charton::terminal::{DEFAULT_CELL_H, DEFAULT_CELL_W, InlineStyle, frame_for, inline_scale};

/// Render the chart to an SVG string.
pub fn to_svg(chart: &LayeredChart) -> Result<String, String> {
    chart.to_svg().map_err(|e| e.to_string())
}

/// Render the chart to PNG bytes.
pub fn to_png(chart: &LayeredChart) -> Result<Vec<u8>, String> {
    chart.to_png().map_err(|e| e.to_string())
}
