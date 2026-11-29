//! The five commands, and the path they share.
//!
//! `plot` does not have its own rendering path: it builds the spec a user would
//! have written, then runs the same validation and the same lowering `render`
//! does. That is what makes `--emit-spec` meaningful — the spec *is* the chart,
//! not a description of one produced by a parallel code path.
//!
//! Both commands also end in [`Delivery`], so `-o`, `--inline`, and the default
//! `chart.svg` are decided once instead of being repeated in each handler.

pub mod mcp;
pub mod plot;
pub mod render;
pub mod schema;
pub mod validate;

use std::path::{Path, PathBuf};

use charton::core::composite::LayeredChart;
use charton::core::data::Dataset;
use charton::spec::{Spec, lower, validate_with_data};
use charton::terminal::InlineStyle;

use crate::cli::OutputArgs;
use crate::errors::CliError;
use crate::inline;
use crate::output;

/// Check the spec against the rows, then build the chart.
///
/// # Errors
///
/// Returns every spec diagnostic, not just the first.
pub fn build_chart(spec: &Spec, data: Dataset) -> Result<LayeredChart, CliError> {
    let errors = validate_with_data(spec, &data);
    if !errors.is_empty() {
        return Err(CliError::spec(errors, false));
    }

    lower(spec, data).map_err(|errors| CliError::spec(errors, false))
}

/// The canonical text of a spec: pretty JSON, field order fixed, defaults
/// omitted, trailing newline. Diffable, and byte-stable enough to test.
pub fn canonical(spec: &Spec) -> Result<String, CliError> {
    let mut text = serde_json::to_string_pretty(spec)
        .map_err(|error| CliError::render(format!("cannot serialise the spec: {error}")))?;
    text.push('\n');
    Ok(text)
}

/// Where a finished chart goes.
///
/// `plot` and `render` share this resolution so a chart cannot be saved by one
/// command and drawn by the other under different rules:
///
/// - `-o` writes that file;
/// - `--inline`, `--inline-style`, or `--force-inline` draws the chart;
/// - with neither, the default `chart.svg` is written;
/// - `-o` and `--inline` together do both.
pub struct Delivery {
    output: Option<PathBuf>,
    inline: Option<InlineStyle>,
    force: bool,
    force_inline: bool,
}

impl Delivery {
    /// Resolve the flags once, before the data is read.
    ///
    /// # Errors
    ///
    /// Fails on an unknown inline style, or on the impossible combination of
    /// `--inline` and `-o -`.
    pub fn from_args(args: &OutputArgs) -> Result<Self, CliError> {
        let wanted = args.inline || args.inline_style.is_some() || args.force_inline;
        if wanted && args.output.as_deref() == Some(Path::new("-")) {
            return Err(CliError::usage(
                "cannot draw in the terminal and write the SVG to `-o -`; stdout is already taken",
            ));
        }

        Ok(Self {
            output: args.output.clone(),
            inline: if wanted {
                Some(inline::style(args.inline_style.as_deref())?)
            } else {
                None
            },
            force: args.force,
            force_inline: args.force_inline,
        })
    }

    /// Send the chart to the file and/or the terminal.
    ///
    /// # Errors
    ///
    /// Fails when writing the file or drawing the terminal fails.
    pub fn send(&self, chart: &LayeredChart) -> Result<(), CliError> {
        if let Some(path) = self.output.as_deref() {
            output::write_chart(chart, Some(path), self.force)?;
        } else if self.inline.is_none() {
            output::write_chart(chart, None, self.force)?;
        }

        if let Some(style) = self.inline {
            inline::show(chart, style, self.force_inline)?;
        }
        Ok(())
    }
}
