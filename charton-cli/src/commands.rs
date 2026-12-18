//! Commands and the shared execution path.
//!
//! Mark commands, recipes and `render` all build a [`charton::spec::Spec`],
//! validate it against the data, lower it to a chart and deliver the result.
//! The helpers here keep canvas size, theme, typography, `--emit-spec` and
//! output rules identical across commands.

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
use charton::spec::{Spec, ThemeName, lower, validate_with_data};
use charton::terminal::{self, Presentation};
use charton::theme::ThemeMode;

use crate::cli::DeliveryArgs;
use crate::errors::CliError;
use crate::inline;
use crate::output;

/// Check the spec against the rows, then lower and present the chart.
///
/// This is the shared build path used by mark commands, `render` and the MCP
/// `render_spec` tool. Presentation (canvas size, density,
/// typography, light/dark preset) is the entry point's decision, not the
/// document's, so it is applied here — before anything is written — with the
/// shared `Presentation` defaults.
///
/// The theme mode is folded into the document before lowering rather than
/// pushed onto the finished theme: document `config` overrides (background,
/// palette, legend, grid, margins) must be applied *after* the preset, or a
/// presentation fallback would erase them.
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

    // Precedence is `--theme` > the document's own `theme` > the destination.
    let mode = presentation
        .theme
        .or_else(|| spec.theme.is_none().then_some(fallback_theme));
    let mut document = spec.clone();
    if let Some(mode) = mode {
        document.theme = Some(match mode {
            ThemeMode::Light => ThemeName::Light,
            ThemeMode::Dark => ThemeName::Dark,
        });
    }

    let chart = lower(&document, data)?;
    // The mode is already in the document and config has been applied on top
    // of it; apply only the remaining presentation (size, density, typography).
    let mut layout = *presentation;
    layout.theme = None;
    Ok(layout.apply(chart))
}

/// Build the presentation from the shared canvas/typography/theme flags.
///
/// Shared by the CLI and the MCP `render_spec` tool. A theme value of `auto`
/// leaves the preset to the destination fallback.
///
/// # Errors
///
/// Returns the parser's message when `theme` is not a supported preset.
pub fn presentation(
    width: Option<u32>,
    height: Option<u32>,
    scale: Option<f32>,
    font_scale: Option<f64>,
    theme: Option<&str>,
) -> Result<Presentation, String> {
    let mut presentation = Presentation::default();
    if let Some(width) = width {
        presentation.width = width;
    }
    if let Some(height) = height {
        presentation.height = height;
    }
    if let Some(scale) = scale {
        presentation.scale = Some(scale).filter(|scale| *scale > 0.0);
    }
    if let Some(font_scale) = font_scale {
        presentation.font_scale = font_scale;
    }
    if let Some(theme) = theme.filter(|theme| *theme != "auto") {
        presentation.theme = Some(theme.parse::<ThemeMode>()?);
    }
    Ok(presentation)
}

/// Emit the document (when asked), build the chart and deliver it.
///
/// This is the single tail every command that draws a chart shares: mark
/// commands, recipes and `render`. Keeping it in one place is what guarantees
/// that `--emit-spec` writes exactly what is drawn and that delivery rules are
/// applied identically everywhere.
///
/// # Errors
///
/// Fails when the document cannot be written, the spec disagrees with the rows
/// (exit 4), or delivering the chart fails.
pub fn finish(
    spec: &Spec,
    data: Dataset,
    delivery: &Delivery,
    emit_spec: Option<&std::path::Path>,
    force: bool,
) -> Result<(), CliError> {
    if let Some(path) = emit_spec {
        let text = canonical(spec)?;
        output::write_text(&text, Some(path), force)?;
    }
    let chart = build_chart(
        spec,
        data,
        delivery.presentation(),
        delivery.fallback_theme(),
    )
    .map_err(|errors| CliError::spec(errors, false))?;
    delivery.send(&chart)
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
    pub fn from_args(args: &DeliveryArgs, stdout_reserved: bool) -> Result<Self, CliError> {
        // `auto` leaves the preset to the destination; an explicit name is
        // stored on the presentation and overrides a document's own theme.
        let presentation = presentation(
            args.width,
            args.height,
            args.scale,
            args.font_scale,
            args.theme.as_deref(),
        )
        .map_err(|error| CliError::usage(format!("{error} (from --theme)")))?;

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
