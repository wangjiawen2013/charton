//! `charton plot` — a few flags into a chart.
//!
//! The flags become a spec, and the spec is rendered by the same path `render`
//! uses. Nothing here touches the chart builder directly: one meaning, one build
//! path, and `--emit-spec` is exactly what was drawn.

use charton::spec::{
    AggregateSpec, BinParams, BinSpec, ChartonExt, CoordSpec, Encoding, ExtensionMark, FacetDef,
    FieldDef, Mark, MarkType, SPEC_SCHEMA_URL, Spec, SpecMark, StackKind, StackSpec,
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

    // A GeoJSON file is geometry, not a table: drawn as one, it says so instead
    // of failing later with "polygon needs an x channel".
    if loaded.geojson
        && !(coord == Some(CoordSpec::Geo)
            && matches!(mark, SpecMark::Extension(ExtensionMark::Polygon)))
    {
        return Err(CliError::usage(
            "a GeoJSON FeatureCollection is geometry; draw it with `--mark polygon --coord geo`",
        ));
    }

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

    // The explicit flags speak the document's vocabulary, through the parsers
    // the plugin uses: `--stack stacked` and `--stack zero` are the same
    // request, and the document always says `zero`.
    let stack = args
        .stack
        .as_deref()
        .map(|text| {
            StackKind::from_wire(text).ok_or_else(|| {
                CliError::usage(format!(
                    "unknown stack mode `{text}`; expected one of {}",
                    words(StackKind::ALL.iter().map(|mode| mode.as_str()))
                ))
            })
        })
        .transpose()?;
    let aggregate = args
        .aggregate
        .as_deref()
        .map(|text| {
            AggregateSpec::from_wire(text).ok_or_else(|| {
                CliError::usage(format!(
                    "unknown aggregate `{text}`; expected one of {}",
                    words(AggregateSpec::ALL.iter().map(|op| op.as_str()))
                ))
            })
        })
        .transpose()?;

    if stack.is_some() || aggregate.is_some() {
        let Some(y) = encoding.y.as_mut() else {
            return Err(CliError::usage(
                "`--stack` and `--aggregate` describe the y channel; add `--y <COLUMN>`",
            ));
        };
        if let Some(mode) = stack {
            y.stack = Some(StackSpec::Mode(mode));
        }
        if let Some(op) = aggregate {
            y.aggregate = Some(op);
        }
    }
    if let Some(bins) = args.bins {
        let Some(x) = encoding.x.as_mut() else {
            return Err(CliError::usage(
                "`--bins` bins the x channel; add `--x <COLUMN>`",
            ));
        };
        x.bin = Some(BinSpec::Params(BinParams {
            maxbins: Some(bins),
            step: None,
        }));
    }

    let facet = args.facet_wrap.as_deref().map(|field| FacetDef {
        field: Some(field.to_owned()),
        row: None,
        column: None,
        columns: args.facet_columns,
    });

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
        facet,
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
/// a Vega-Lite mark, it becomes `charton.mark`. `--mark` also accepts the
/// hyphenated spelling (`density-2d`, `quantile-box`), because that is how the
/// Nushell plugin spells the same mark as a subcommand.
fn resolve_mark(name: &str) -> Result<SpecMark, CliError> {
    let canonical = name.to_ascii_lowercase().replace('-', "_");
    if let Some(mark) = MarkType::from_wire(&canonical) {
        return Ok(SpecMark::Vega(mark));
    }
    ExtensionMark::ALL
        .iter()
        .copied()
        .find(|mark| mark.as_str() == canonical)
        .map(SpecMark::Extension)
        .ok_or_else(|| CliError::usage(format!("unknown mark `{name}`")))
}

/// A comma-separated list for an error message.
fn words<'a>(words: impl Iterator<Item = &'a str>) -> String {
    words.collect::<Vec<_>>().join(", ")
}
