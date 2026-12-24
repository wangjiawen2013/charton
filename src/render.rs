use crate::core::context::PanelContext;
use crate::error::ChartonError;
use crate::visual::color::SingleColor;
use std::path::Path;

/// Writes a rendered document to `path`, choosing the format from its extension.
///
/// One implementation for every document type: a single chart and a page of
/// several differ in how they draw, never in which file they may produce or in
/// what a bad extension reports. Each caller contributes only the three
/// renderers, so a missing feature name is spelled once.
pub(crate) fn save_document(
    path: &Path,
    svg: impl FnOnce() -> Result<String, ChartonError>,
    png: impl FnOnce(&Path) -> Result<(), ChartonError>,
    pdf: impl FnOnce() -> Result<Vec<u8>, ChartonError>,
) -> Result<(), ChartonError> {
    if let Some(parent) = path.parent().filter(|dir| !dir.exists()) {
        std::fs::create_dir_all(parent).map_err(ChartonError::Io)?;
    }

    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_lowercase);

    match extension.as_deref() {
        Some("svg") => std::fs::write(path, svg()?).map_err(ChartonError::Io),
        Some("png") => png(path),
        Some("pdf") => std::fs::write(path, pdf()?).map_err(ChartonError::Io),
        Some(other) => Err(ChartonError::Unimplemented(format!(
            "output format '{other}' is not supported; use .svg, .png or .pdf"
        ))),
        None => Err(ChartonError::Unimplemented(
            "output format could not be determined from the file extension".to_string(),
        )),
    }
}

/// Prints an SVG as an evcxr/Jupyter cell, when one is running.
///
/// Outside a notebook this does nothing: a chart built in a program should not
/// write to its stdout.
pub(crate) fn show_in_notebook(svg: &str) {
    if std::env::var("EVCXR_IS_RUNTIME").is_ok() {
        println!("EVCXR_BEGIN_CONTENT text/html\n{svg}\nEVCXR_END_CONTENT");
    }
}

/// Resolves a mark's colour from a normalized value.
///
/// `Some(f64::NAN)` means this layer maps colour but the row's value is missing
/// (e.g. a null value on a continuous colour scale); it is painted neutral grey,
/// matching ggplot2's `na.value`. `None` means the layer does not map colour at
/// all, so the mark's own fallback colour is used.
pub(crate) fn resolve_color(
    norm: Option<f64>,
    context: &PanelContext<'_>,
    fallback: &SingleColor,
) -> SingleColor {
    if let (Some(value), Some(mapping)) = (norm, &context.spec.aesthetics.color) {
        if value.is_nan() {
            return SingleColor::from_rgba(0.5, 0.5, 0.5, 1.0);
        }
        let scale = mapping.scale_impl.as_ref();
        scale
            .mapper()
            .as_ref()
            .map(|mapper| mapper.map_to_color(value, scale.logical_max()))
            .unwrap_or(*fallback)
    } else {
        *fallback
    }
}

pub(crate) mod area_renderer;
/// The value axes of every rectangular coordinate system (Cartesian, Geo).
pub(crate) mod axis_renderer;
pub(crate) mod backend;
pub(crate) mod bar_renderer;
pub(crate) mod box_renderer;
/// The composite marks (density, violin, contour, density_2d), which draw
/// through a primitive renderer.
pub(crate) mod composite_renderer;
pub(crate) mod errorbar_renderer;
pub(crate) mod geometry;
pub(crate) mod hist_renderer;
pub(crate) mod legend_renderer;
pub(crate) mod line_renderer;
/// Moving a finished drawing to another position on the page.
pub(crate) mod offset;
pub(crate) mod path_renderer;
#[cfg(feature = "pdf")]
/// PDF document assembly: page, tagging and structure tree.
pub mod pdf;
pub(crate) mod point_renderer;
pub(crate) mod polar_axis_renderer;
pub(crate) mod rect_renderer;
pub(crate) mod rule_renderer;
/// Collecting repeated shapes into `ShapeRun`s, in drawing order.
pub(crate) mod run_emitter;
pub(crate) mod scene;
/// SVG document assembly: root element, accessibility metadata and `<defs>`.
pub mod svg;
pub(crate) mod text_renderer;
pub(crate) mod tick_renderer;
#[cfg(all(feature = "wgpu", feature = "png", not(target_arch = "wasm32")))]
pub mod wgpu_renderer;

// Re-export the GPU and raster backends for callers outside the crate.
#[cfg(feature = "wgpu")]
pub use backend::wgpu::WgpuBackend;

#[cfg(all(feature = "wgpu", feature = "png", not(target_arch = "wasm32")))]
pub use wgpu_renderer::WgpuRenderer;

#[cfg(feature = "png")]
pub use backend::raster::RasterBackend;
