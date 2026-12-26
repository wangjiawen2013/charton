//! CLI commands, the shared `finish` tail and the delivery policy.

pub mod describe;
pub mod mark;
pub mod mcp;
pub mod recipe;
pub mod render;
pub mod schema;
pub mod validate;

use std::io::IsTerminal;

use charton::core::composite::LayeredChart;
use charton::core::data::Dataset;
use charton::delivery::{Plan, Request};
use charton::spec::Spec;
use charton::terminal::{self, Presentation};
use charton::theme::ThemeMode;

use charton_cli::diag::Failure;
use charton_cli::render as engine;

use crate::cli::DeliveryArgs;
use crate::inline;
use crate::output;

/// Emit the document when asked, build the chart and deliver it.
///
/// # Errors
///
/// Fails when the document cannot be written (exit 2/5), the spec disagrees
/// with the rows (exit 4), or delivering the chart fails (exit 5).
pub fn finish(
    spec: &Spec,
    data: Dataset,
    delivery: &Delivery,
    emit_spec: Option<&std::path::Path>,
) -> Result<(), Failure> {
    if let Some(path) = emit_spec {
        let text = engine::canonical(spec)?;
        output::write_text(&text, Some(path), delivery.force)?;
    }
    let chart = engine::build_chart(
        spec,
        data,
        delivery.presentation(),
        delivery.fallback_theme(),
    )
    .map_err(Failure::spec)?;
    delivery.send(&chart)
}

/// Where a finished chart goes.
///
/// Mark commands and `render` use the same rules from `charton::delivery`:
///
/// - `-o` saves a copy, and nothing else;
/// - `--inline` draws the chart in the terminal, and also saves it if `-o` is present;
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
    /// saved file. Every entry point applies the same rule.
    fallback_theme: ThemeMode,
}

impl Delivery {
    /// Resolve the flags once, before the data is read.
    ///
    /// # Errors
    ///
    /// Fails on an unknown renderer, on a combination the policy rejects, or
    /// when a document owns stdout.
    pub fn from_args(args: &DeliveryArgs, stdout_reserved: bool) -> Result<Self, Failure> {
        // `auto` leaves the preset to the destination; an explicit name is
        // stored on the presentation and overrides a document's own theme.
        let presentation = engine::presentation(
            args.width,
            args.height,
            args.scale,
            args.font_scale,
            args.theme.as_deref(),
        )?;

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
        .map_err(Failure::usage)?;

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

    /// Send the chart to the terminal, the output file and/or stdout.
    ///
    /// # Errors
    ///
    /// Fails when writing the file, drawing the terminal, or writing stdout
    /// fails.
    pub fn send(&self, chart: &LayeredChart) -> Result<(), Failure> {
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
