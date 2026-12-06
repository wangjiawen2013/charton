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

use charton::core::composite::LayeredChart;
use charton::core::data::Dataset;
use charton::delivery::{Plan, Request};
use charton::spec::{Spec, lower, validate_with_data};
use charton::terminal::{self, Presentation};
use charton::theme::ThemeMode;

use crate::cli::OutputArgs;
use crate::errors::CliError;
use crate::inline;
use crate::output;

/// Apply the entry point's canvas, typography and light/dark preset.
///
/// Precedence is `--theme` > the document's own `theme` > the destination:
/// the terminal's background for an inline chart, `COLORFGBG` for a saved file.
/// This is the single presentation step shared by the CLI and the MCP renderer,
/// so a document looks the same wherever it is drawn.
fn present(
    spec: &Spec,
    chart: LayeredChart,
    presentation: &Presentation,
    fallback: ThemeMode,
) -> LayeredChart {
    let mut presentation = *presentation;
    // An explicit `--theme` wins over the document; otherwise a document with
    // its own `theme` keeps it, and only a document that names none gets the
    // destination's automatic preset.
    if spec.theme.is_none() && presentation.theme.is_none() {
        presentation.theme = Some(fallback);
    }
    presentation.apply(chart)
}

/// Check the spec against the rows, then lower and present the chart.
///
/// This is the one build path every front-end uses: the CLI's `plot` and
/// `render`, and the MCP `render_spec` tool. Presentation (canvas size, density,
/// typography, light/dark preset) is the entry point's decision, not the
/// document's, so it is applied here — after lowering but before anything is
/// written — with the same defaults as the Nushell plugin. An explicit theme
/// wins over a document; otherwise a document that names one keeps it.
///
/// # Errors
///
/// Returns every spec diagnostic, not just the first. Callers turn them into
/// their own error type (exit code 4 for the CLI, an in-band report for MCP).
pub fn build_chart(
    spec: &Spec,
    data: Dataset,
    presentation: &Presentation,
    fallback_theme: ThemeMode,
) -> Result<LayeredChart, Vec<charton::spec::SpecError>> {
    let errors = validate_with_data(spec, &data);
    if !errors.is_empty() {
        return Err(errors);
    }

    let chart = lower(spec, data)?;
    Ok(present(spec, chart, presentation, fallback_theme))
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
/// `plot` and `render` share this resolution, and it is the same resolution the
/// Nushell plugin runs (`charton::delivery`), so a chart cannot be saved by one
/// front-end and drawn by the other under different rules:
///
/// - `-o` saves a copy, and nothing else;
/// - `--inline` draws the chart in the terminal, as well if `-o` was given;
/// - `--raw` writes the chart to stdout instead of drawing it;
/// - with no flag at all, a terminal shows the chart and a pipe writes
///   `chart.svg`.
///
/// `stdout_reserved` is for `--emit-spec -`: the document owns stdout, so a
/// terminal frame must not be written over it.
pub struct Delivery {
    plan: Plan,
    force: bool,
    presentation: Presentation,
    /// The preset a document that names no theme gets when the command names
    /// none either: the terminal's for an inline chart, `COLORFGBG`'s for a
    /// saved file. The same rule the Nushell plugin applies.
    fallback_theme: ThemeMode,
}

impl Delivery {
    /// Resolve the flags once, before the data is read.
    ///
    /// # Errors
    ///
    /// Fails on an unknown renderer, on a combination the policy rejects, or
    /// when a document owns stdout.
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
        // `auto` leaves the preset to the destination; an explicit name is
        // stored on the presentation and overrides a document's own theme.
        if let Some(theme) = args.theme.as_deref().filter(|theme| *theme != "auto") {
            presentation.theme = Some(
                theme
                    .parse::<ThemeMode>()
                    .map_err(|error| CliError::usage(format!("{error} (from --theme)")))?,
            );
        }

        let plan = Request {
            output: args.output.clone(),
            raw: args.raw,
            png: args.png,
            inline: args.inline.is_some(),
            renderer: inline::renderer(args.inline.as_ref().and_then(|style| style.as_deref()))?,
            stdout_is_terminal: std::io::stdout().is_terminal(),
            stdout_reserved,
        }
        .plan()
        .map_err(CliError::usage)?;

        // A chart drawn in a terminal is read on that terminal's background, so
        // a document with no theme of its own gets the terminal's preset; a
        // file is looked at on its own, so it follows `COLORFGBG`.
        let fallback_theme = if plan.terminal.is_some() {
            terminal::theme_mode_for_terminal()
        } else {
            terminal::theme_mode_from_environment()
        };

        Ok(Self {
            plan,
            force: args.force,
            presentation,
            fallback_theme,
        })
    }

    /// The canvas and typography this command resolved.
    #[must_use]
    pub fn presentation(&self) -> &Presentation {
        &self.presentation
    }

    /// The preset a document that names no theme gets.
    #[must_use]
    pub const fn fallback_theme(&self) -> ThemeMode {
        self.fallback_theme
    }

    /// Send the chart wherever the flags asked for.
    ///
    /// The three destinations are independent, so a command can save a copy,
    /// draw the chart and emit bytes without any of them cancelling another.
    ///
    /// # Errors
    ///
    /// Fails when writing the file, drawing the terminal, or writing stdout
    /// fails.
    pub fn send(&self, chart: &LayeredChart) -> Result<(), CliError> {
        if let Some(style) = self.plan.terminal {
            inline::show(chart, &self.presentation, style)?;
        }
        match self.plan.save.as_deref() {
            Some(path) => {
                output::write_chart(chart, Some(path), self.force)?;
            }
            None if self.plan.is_empty() => {
                // A pipe still has to produce something: the default file.
                output::write_chart(chart, None, self.force)?;
            }
            None => {}
        }
        if let Some(format) = self.plan.emit {
            output::write_stdout(&output::render_bytes(chart, format)?)?;
        }
        Ok(())
    }
}
