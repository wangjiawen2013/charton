//! The five commands, and the path they share.
//!
//! `plot` does not have its own rendering path: it builds the spec a user would
//! have written, then runs the same validation and the same lowering `render`
//! does. That is what makes `--emit-spec` meaningful — the spec *is* the chart,
//! not a description of one produced by a parallel code path.
//!
//! Both commands also end in [`Delivery`], so `-o`, inline rendering and the
//! default `chart.svg` are decided once instead of being repeated in each
//! handler.

pub mod mcp;
pub mod plot;
pub mod render;
pub mod schema;
pub mod validate;

use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use charton::core::composite::LayeredChart;
use charton::core::data::Dataset;
use charton::spec::{Spec, lower, validate_with_data};
use charton::terminal::{self, InlineStyle, Presentation};

use crate::cli::OutputArgs;
use crate::errors::CliError;
use crate::inline;
use crate::output;

/// Apply the entry point's canvas, typography and light/dark preset.
///
/// A document that names a theme keeps it; otherwise the terminal's background
/// decides the preset. This is the single presentation step shared by the CLI
/// and the MCP renderer, so a document looks the same wherever it is drawn.
fn present(spec: &Spec, chart: LayeredChart, presentation: &Presentation) -> LayeredChart {
    let mut presentation = *presentation;
    if spec.theme.is_none() {
        presentation.theme = Some(terminal::theme_mode_from_environment());
    }
    presentation.apply(chart)
}

/// Check the spec against the rows, then lower and present the chart.
///
/// This is the one build path every front-end uses: the CLI's `plot` and
/// `render`, and the MCP `render_spec` tool. Presentation (canvas size, density,
/// typography, light/dark preset) is the entry point's decision, not the
/// document's, so it is applied here — after lowering but before anything is
/// written — with the same defaults as the Nushell plugin. A document that names
/// a theme keeps it.
///
/// # Errors
///
/// Returns every spec diagnostic, not just the first. Callers turn them into
/// their own error type (exit code 4 for the CLI, an in-band report for MCP).
pub fn build_chart(
    spec: &Spec,
    data: Dataset,
    presentation: &Presentation,
) -> Result<LayeredChart, Vec<charton::spec::SpecError>> {
    let errors = validate_with_data(spec, &data);
    if !errors.is_empty() {
        return Err(errors);
    }

    let chart = lower(spec, data)?;
    Ok(present(spec, chart, presentation))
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
/// - with neither, a terminal shows the chart and a pipe writes the default
///   `chart.svg` (the Nushell plugin makes the same TTY decision);
/// - `-o` and inline together do both.
///
/// `stdout_reserved` is for `--emit-spec -`: the document owns stdout, so the
/// terminal renderer must not write escape sequences over it.
pub struct Delivery {
    output: Option<PathBuf>,
    inline: Option<InlineStyle>,
    force: bool,
    force_inline: bool,
    presentation: Presentation,
}

impl Delivery {
    /// Resolve the flags once, before the data is read.
    ///
    /// # Errors
    ///
    /// Fails on an unknown inline style, on contradictory inline flags, or when
    /// inline rendering and a document on stdout would share it.
    pub fn from_args(args: &OutputArgs, stdout_reserved: bool) -> Result<Self, CliError> {
        let mut presentation = Presentation::default();
        if let Some(width) = args.width {
            presentation.width = width;
        }
        if let Some(height) = args.height {
            presentation.height = height;
        }
        if let Some(scale) = args.scale {
            presentation.scale = Some(scale).filter(|scale| *scale > 0.0);
        }
        if let Some(font_scale) = args.font_scale {
            presentation.font_scale = font_scale;
        }

        let explicit = args.inline || args.inline_style.is_some() || args.force_inline;
        if explicit && args.no_inline {
            return Err(CliError::usage(
                "--no-inline cannot be combined with --inline, --inline-style, or --force-inline",
            ));
        }

        let stdout_taken = stdout_reserved || args.output.as_deref() == Some(Path::new("-"));
        if explicit && stdout_taken {
            return Err(CliError::usage(if stdout_reserved {
                "cannot draw in the terminal while --emit-spec writes to stdout"
            } else {
                "cannot draw in the terminal and write the SVG to `-o -`; stdout is already taken"
            }));
        }

        // Like the Nushell plugin: a terminal is shown the chart by default;
        // a pipe keeps the stable `chart.svg` behavior. `--no-inline` is the
        // opt-out, `--inline` (and a style) the explicit opt-in.
        let inline = if explicit {
            Some(inline::style(args.inline_style.as_deref())?)
        } else if !args.no_inline && !stdout_taken && std::io::stdout().is_terminal() {
            Some(inline::style(None)?)
        } else {
            None
        };

        Ok(Self {
            output: args.output.clone(),
            inline,
            force: args.force,
            force_inline: args.force_inline,
            presentation,
        })
    }

    /// The canvas and typography this command resolved.
    #[must_use]
    pub fn presentation(&self) -> &Presentation {
        &self.presentation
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
            inline::show(chart, &self.presentation, style, self.force_inline)?;
        }
        Ok(())
    }
}
