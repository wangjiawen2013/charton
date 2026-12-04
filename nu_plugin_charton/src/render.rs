//! Rendering helpers: charton chart → SVG / PNG.
//!
//! The protocol bytes, cursor framing and the shared canvas/typography policy
//! live in `charton::terminal` (enabled by the `terminal` feature), so the CLI
//! and this plugin draw exactly the same chart. This module only keeps the two
//! chart-to-bytes shorthands the command uses.

use charton::prelude::LayeredChart;

/// Render the chart to an SVG string.
pub fn to_svg(chart: &LayeredChart) -> Result<String, String> {
    chart.to_svg().map_err(|e| e.to_string())
}

/// Render the chart to PNG bytes.
pub fn to_png(chart: &LayeredChart) -> Result<Vec<u8>, String> {
    chart.to_png().map_err(|e| e.to_string())
}
