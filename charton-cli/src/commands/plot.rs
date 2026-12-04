//! `charton plot` — a few flags into a chart.
//!
//! The flags become a spec, and the spec is rendered by the same path `render`
//! uses. Nothing here touches the chart builder directly: one meaning, one build
//! path, and `--emit-spec` is exactly what was drawn.

use charton::spec::{
    AggregateSpec, ChartonExt, CoordSpec, Encoding, ExtensionMark, FieldDef, Mark, MarkType,
    SPEC_SCHEMA_URL, Spec, SpecMark,
};
use std::path::Path;

use crate::cli::PlotArgs;
use crate::commands;
use crate::errors::CliError;
use crate::input::{self, Loaded};
use crate::output;

/// Run `charton plot`.
///
/// # Errors
///
/// Fails on unreadable data (exit 3), an unknown mark or a bad output
/// combination (exit 2), or a failed render (exit 5).
pub fn run(args: PlotArgs) -> Result<(), CliError> {
    // `--emit-spec -` owns stdout; the terminal renderer must not write escape
    // sequences over the document.
    let stdout_reserved = args.emit_spec.as_deref() == Some(Path::new("-"));
    let delivery = commands::Delivery::from_args(&args.output, stdout_reserved)?;

    let loaded = input::load(args.input.input.as_deref())?;
    let spec = spec_from(&args, &loaded)?;

    // Written before rendering: a document you can keep is worth more than a
    // half-finished render, and it is the same bytes either way.
    if let Some(path) = args.emit_spec.as_deref() {
        let text = commands::canonical(&spec)?;
        output::write_text(&text, Some(path), args.output.force)?;
    }

    let chart = commands::build_chart(&spec, loaded.dataset, delivery.presentation())
        .map_err(|errors| CliError::spec(errors, false))?;
    delivery.send(&chart)
}

/// The spec these flags describe.
fn spec_from(args: &PlotArgs, loaded: &Loaded) -> Result<Spec, CliError> {
    let mark = resolve_mark(&args.mark)?;
    let coord = match args.coord.as_deref() {
        None => None,
        Some("cartesian") => Some(CoordSpec::Cartesian),
        Some("polar") => Some(CoordSpec::Polar),
        Some("geo") => Some(CoordSpec::Geo),
        Some(other) => {
            return Err(CliError::usage(format!(
                "unknown coordinate system `{other}`; expected cartesian, polar, or geo"
            )));
        }
    };

    let mut encoding = Encoding {
        x: args.x.as_deref().map(FieldDef::new),
        y: args.y.as_deref().map(FieldDef::new),
        y2: args.y2.as_deref().map(FieldDef::new),
        color: args.color.as_deref().map(FieldDef::new),
        size: args.size.as_deref().map(FieldDef::new),
        shape: args.shape.as_deref().map(FieldDef::new),
        text: args.text.as_deref().map(FieldDef::new),
        path_group: args.path_group.as_deref().map(FieldDef::new),
    };

    // The flag front-end speaks Charton's mark semantics: bar and area sum the
    // rows of each `(x, colour)` cell. The document dialect keeps aggregation
    // explicit because a Vega-Lite reader would draw one mark per row. Writing
    // the sum here keeps `plot` aligned with the Nushell plugin while the
    // emitted document stays self-describing.
    //
    // A ranged bar/area (`--y2`) is per-row in both dialects: y and y2 already
    // name the two ends of one rectangle, so it is never aggregated.
    let aggregates =
        matches!(&mark, SpecMark::Vega(MarkType::Bar | MarkType::Area)) && args.y2.is_none();
    if aggregates && let Some(y) = encoding.y.as_mut() {
        y.aggregate = Some(AggregateSpec::Sum);
    }

    let (vega, extension) = match mark {
        SpecMark::Vega(mark) => (Some(mark), None),
        SpecMark::Extension(mark) => (None, Some(mark)),
    };

    let charton = if extension.is_some()
        || args.z.is_some()
        || coord.is_some()
        || args.inner_radius.is_some()
    {
        Some(ChartonExt {
            mark: extension,
            z: args.z.clone(),
            coord,
            inner_radius: args.inner_radius,
        })
    } else {
        None
    };

    Ok(Spec {
        schema: Some(SPEC_SCHEMA_URL.to_owned()),
        data: Some(loaded.data.clone()),
        mark: vega.map(Mark::Type),
        encoding,
        layer: Vec::new(),
        facet: None,
        transform: Vec::new(),
        charton,
        title: args.title.clone(),
        description: args.description.clone(),
        theme: None,
    })
}

/// Map a mark name to the namespace it belongs to.
///
/// The two namespaces stay separate even here: a Charton-only name never becomes
/// a Vega-Lite mark, it becomes `charton.mark`.
fn resolve_mark(name: &str) -> Result<SpecMark, CliError> {
    if let Some(mark) = MarkType::from_wire(name) {
        return Ok(SpecMark::Vega(mark));
    }
    ExtensionMark::ALL
        .iter()
        .copied()
        .find(|mark| mark.as_str() == name)
        .map(SpecMark::Extension)
        .ok_or_else(|| CliError::usage(format!("unknown mark `{name}`")))
}
