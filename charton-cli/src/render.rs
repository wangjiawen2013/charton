//! The shared build path: presentation → validate → lower → rendered bytes.

use charton::core::composite::LayeredChart;
use charton::core::data::Dataset;
use charton::spec::{Spec, ThemeName, lower, validate_with_data};
use charton::terminal::Presentation;
use charton::theme::ThemeMode;

use crate::diag::{Diagnostic, Failure};
use crate::limits;
use crate::paths::Format;

/// Build the presentation from the canvas, typography and theme arguments.
/// `auto` leaves the theme to the destination fallback.
///
/// # Errors
///
/// Returns a usage diagnostic when a number is out of range or `theme` is not
/// `auto`, `light` or `dark`.
pub fn presentation(
    width: Option<u32>,
    height: Option<u32>,
    scale: Option<f32>,
    font_scale: Option<f64>,
    theme: Option<&str>,
) -> Result<Presentation, Diagnostic> {
    limits::check_canvas(width, height)?;
    if let Some(scale) = scale
        && !(scale > 0.0 && scale.is_finite())
    {
        return Err(Diagnostic::usage("`scale` must be greater than 0"));
    }
    if let Some(font_scale) = font_scale
        && !(font_scale > 0.0 && font_scale.is_finite())
    {
        return Err(Diagnostic::usage("`font_scale` must be greater than 0"));
    }
    let mut presentation = Presentation::default();
    if let Some(width) = width {
        presentation.width = width;
    }
    if let Some(height) = height {
        presentation.height = height;
    }
    if let Some(scale) = scale {
        presentation.scale = Some(scale);
    }
    if let Some(font_scale) = font_scale {
        presentation.font_scale = font_scale;
    }
    if let Some(theme) = theme.filter(|theme| *theme != "auto") {
        presentation.theme = Some(theme.parse::<ThemeMode>().map_err(|error| {
            Diagnostic::usage(format!("{error} (from theme)")).expected(["auto", "light", "dark"])
        })?);
    }
    Ok(presentation)
}

/// Validate the spec against the rows, lower it and apply the presentation.
///
/// # Errors
///
/// Returns every spec diagnostic.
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

/// Canonical spec text: pretty JSON, defaults omitted, trailing newline.
///
/// # Errors
///
/// Fails when the document cannot be serialised.
pub fn canonical(spec: &Spec) -> Result<String, Failure> {
    let mut text = serde_json::to_string_pretty(spec)
        .map_err(|error| Failure::render(format!("cannot serialise the spec: {error}")))?;
    text.push('\n');
    Ok(text)
}

/// Render the chart in `format`.
///
/// # Errors
///
/// Fails when the backend cannot render the chart.
pub fn render_bytes(chart: &LayeredChart, format: Format) -> Result<Vec<u8>, Failure> {
    match format {
        Format::Svg => chart
            .to_svg()
            .map(String::into_bytes)
            .map_err(|error| Failure::render(format!("cannot render the chart: {error}"))),
        Format::Png => chart
            .to_png()
            .map_err(|error| Failure::render(format!("cannot render the chart: {error}"))),
        Format::Pdf => chart
            .to_pdf()
            .map_err(|error| Failure::render(format!("cannot render the chart: {error}"))),
    }
}
