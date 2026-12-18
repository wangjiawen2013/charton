//! The document's shape: one mark or layers, data at the root, one facet.
//!
//! Everything here is answerable from the document alone. Checks that need rows
//! live in `data.rs`.
use crate::spec::SUPPORTED_EXTENSION_MARKS;
use crate::spec::error::{SpecError, codes};
use crate::spec::types::{
    CoordSpec, Data, ExtensionMark, LevelsSpec, MarkType, SPEC_SCHEMA_URL, SUPPORTED_SPEC_VERSION,
    Spec, SpecMark,
};
use crate::spec::validate::{MAX_INLINE_CELLS, MAX_INLINE_ROWS};

/// The document's shape: one mark or layers, data at the root, one facet.
pub(super) fn check_structure(spec: &Spec, at: &str, is_root: bool, errors: &mut Vec<SpecError>) {
    match (is_root, spec.data.is_some()) {
        (true, false) => errors.push(
            SpecError::new(
                codes::MISSING_FIELD,
                format!("{at}/data"),
                "`data` is missing",
            )
            .with_hint("The document root names its rows with `url` or `values`."),
        ),
        (false, true) => errors.push(
            SpecError::new(
                codes::UNSUPPORTED_FIELD,
                format!("{at}/data"),
                "A layer may not bring its own data",
            )
            .with_hint("Put `data` on the root; every layer reads it."),
        ),
        _ => {}
    }

    let has_mark =
        spec.mark.is_some() || spec.charton.as_ref().is_some_and(|ext| ext.mark.is_some());
    let layered = !spec.layer.is_empty();

    if has_mark && layered {
        errors.push(
            SpecError::new(
                codes::MARK_SOURCE,
                format!("{at}/mark"),
                "A document is either one `mark` or a `layer` list, not both",
            )
            .with_hint("Remove `mark`, or wrap the layers in their own document."),
        );
    }

    if !is_root {
        let owned: &[(&str, bool, &str)] = &[
            ("/layer", layered, "Layers do not nest; flatten them."),
            ("/facet", spec.facet.is_some(), "Facets belong to the root."),
            (
                "/title",
                spec.title.is_some(),
                "The chart title belongs to the root.",
            ),
            (
                "/description",
                spec.description.is_some(),
                "The description belongs to the root.",
            ),
        ];
        for (path, present, hint) in owned {
            if *present {
                errors.push(
                    SpecError::new(
                        codes::UNSUPPORTED_FIELD,
                        format!("{at}{path}"),
                        "A layer may not set this",
                    )
                    .with_hint(*hint),
                );
            }
        }

        if spec.charton.as_ref().is_some_and(|ext| {
            ext.coord.is_some()
                || ext.inner_radius.is_some()
                || ext.start_angle.is_some()
                || ext.end_angle.is_some()
                || ext.flip.is_some()
                || ext.facet_strategy.is_some()
        }) {
            errors.push(
                SpecError::new(
                    codes::UNSUPPORTED_FIELD,
                    format!("{at}/charton"),
                    "A layer may not set the coordinate system",
                )
                .with_hint("Put `coord`/`facetStrategy` on the document root."),
            );
        }
    }

    for (index, child) in spec.layer.iter().enumerate() {
        check_structure(child, &format!("{at}/layer/{index}"), false, errors);
    }
}

/// A facet splits by one field (wrap) or by two (grid), never both spellings.
pub(super) fn check_facet(spec: &Spec, errors: &mut Vec<SpecError>) {
    if spec
        .charton
        .as_ref()
        .is_some_and(|ext| ext.facet_strategy.is_some())
        && spec.facet.is_none()
    {
        errors.push(
            SpecError::new(
                codes::UNSUPPORTED_FIELD,
                "/charton/facetStrategy",
                "`facetStrategy` describes a facet, but the document has none",
            )
            .with_hint("Add `facet`, or remove `charton.facetStrategy`."),
        );
        return;
    }
    let Some(facet) = spec.facet.as_ref() else {
        return;
    };

    let wrap = facet.field.is_some();
    let grid = facet.row.is_some() || facet.column.is_some();

    match (wrap, grid) {
        (true, true) => errors.push(
            SpecError::new(
                codes::TYPE_MISMATCH,
                "/facet",
                "A facet wraps by `field` or grids by `row` and `column`, not both",
            )
            .with_hint("Keep one spelling."),
        ),
        (false, false) => errors.push(
            SpecError::new(codes::MISSING_FIELD, "/facet", "The facet names no field")
                .with_hint("Add `field`, or `row` and `column`."),
        ),
        (true, false) => {
            if facet.columns == Some(0) {
                errors.push(SpecError::new(
                    codes::TYPE_MISMATCH,
                    "/facet/columns",
                    "`columns` must be at least 1",
                ));
            }
        }
        (false, true) => {
            for (name, value) in [
                ("row", facet.row.as_ref()),
                ("column", facet.column.as_ref()),
            ] {
                if value.is_none() {
                    errors.push(
                        SpecError::new(
                            codes::MISSING_FIELD,
                            format!("/facet/{name}"),
                            format!("A grid facet needs `{name}`"),
                        )
                        .with_hint("Use `field` for a wrap layout instead."),
                    );
                }
            }
            if facet.columns.is_some() {
                errors.push(
                    SpecError::new(
                        codes::UNSUPPORTED_FIELD,
                        "/facet/columns",
                        "`columns` only applies to a wrap facet",
                    )
                    .with_hint("A grid's shape comes from `row` and `column`."),
                );
            }
        }
    }
}

pub(super) fn check_version(spec: &Spec, errors: &mut Vec<SpecError>) {
    let Some(url) = spec.schema.as_deref() else {
        return; // Absent means "the version this build reads".
    };

    if url == SPEC_SCHEMA_URL {
        return;
    }

    if url.contains("vega-lite") {
        errors.push(
            SpecError::new(
                codes::SPEC_VERSION,
                "/$schema",
                "This is Vega-Lite's schema URL, which describes more than Charton implements",
            )
            .with_hint("Remove `$schema`: Charton reads a subset, and `charton schema` prints it.")
            .with_expected([SPEC_SCHEMA_URL]),
        );
        return;
    }

    let version = url
        .rsplit('/')
        .next()
        .and_then(|file| file.strip_prefix("charton-"))
        .and_then(|file| file.strip_suffix(".schema.json"));

    match version {
        Some(version) if version == SUPPORTED_SPEC_VERSION => {}
        Some(version) => errors.push(
            SpecError::new(
                codes::SPEC_VERSION,
                "/$schema",
                format!(
                    "Spec version `{version}` is not supported; this build reads `{SUPPORTED_SPEC_VERSION}`"
                ),
            )
            .with_hint("Upgrade Charton, or rewrite the document for the supported version."),
        ),
        None => errors.push(
            SpecError::new(codes::SPEC_VERSION, "/$schema", "Unrecognised `$schema` URL")
                .with_hint(
                    "`$schema` is a version gate: use Charton's, or remove the field.",
                )
                .with_expected([SPEC_SCHEMA_URL]),
        ),
    }
}

/// Which mark the document asks for, if it asks for exactly one.
pub(super) fn check_mark_source(spec: &Spec, errors: &mut Vec<SpecError>) -> Option<SpecMark> {
    if let Some(mark) = spec.resolved_mark() {
        return Some(mark);
    }

    let both = spec.mark.is_some() && spec.charton.as_ref().is_some_and(|ext| ext.mark.is_some());
    errors.push(if both {
        SpecError::new(
            codes::MARK_SOURCE,
            "/mark",
            "Two competing marks: both `mark` and `charton.mark` are set",
        )
        .with_hint("Keep one. `mark` is Vega-Lite's; `charton.mark` is for Charton-only marks.")
    } else {
        SpecError::new(codes::MARK_SOURCE, "/mark", "No mark to draw")
            .with_hint("Add `mark` (Vega-Lite name) or `charton.mark` (Charton-only mark).")
    });
    None
}

pub(super) fn check_data(data: Option<&Data>, errors: &mut Vec<SpecError>) {
    let Some(data) = data else {
        return; // Missing root data is reported by `check_structure`.
    };
    match (&data.url, &data.values) {
        (Some(_), Some(_)) => errors.push(
            SpecError::new(
                codes::DATA_SOURCE,
                "/data",
                "`data` has both `url` and `values`",
            )
            .with_hint("Keep one source: a file path, or inline rows."),
        ),
        (None, None) => errors.push(
            SpecError::new(codes::DATA_SOURCE, "/data", "`data` names no source")
                .with_hint("Add `url` (a CSV or NDJSON path) or `values` (inline rows)."),
        ),
        (Some(url), None) => {
            if url.trim().is_empty() {
                errors.push(
                    SpecError::new(codes::DATA_SOURCE, "/data/url", "`url` is empty")
                        .with_hint("Point it at a CSV or NDJSON file."),
                );
            } else if url.contains("://") {
                errors.push(
                    SpecError::new(
                        codes::DATA_SOURCE,
                        "/data/url",
                        "Remote URLs are not read; `url` is a local file path",
                    )
                    .with_hint(
                        "Download the data first. Charton never fetches over the network from a spec.",
                    ),
                );
            }
        }
        (None, Some(rows)) => {
            if rows.is_empty() {
                errors.push(
                    SpecError::new(codes::DATA_SOURCE, "/data/values", "`values` is empty")
                        .with_hint("Provide at least one row, or use `url`."),
                );
                return;
            }
            if rows.len() > MAX_INLINE_ROWS {
                errors.push(
                    SpecError::new(
                        codes::DATA_SOURCE,
                        "/data/values",
                        format!(
                            "{} inline rows exceeds the limit of {MAX_INLINE_ROWS}",
                            rows.len()
                        ),
                    )
                    .with_hint("Put the data in a CSV file and use `url`."),
                );
                return;
            }

            let cells: usize = rows.iter().map(std::collections::BTreeMap::len).sum();
            if cells > MAX_INLINE_CELLS {
                errors.push(
                    SpecError::new(
                        codes::DATA_SOURCE,
                        "/data/values",
                        format!("{cells} inline cells exceeds the limit of {MAX_INLINE_CELLS}"),
                    )
                    .with_hint("Put the data in a CSV file and use `url`."),
                );
            }

            if let Some(index) = rows.iter().position(std::collections::BTreeMap::is_empty) {
                errors.push(
                    SpecError::new(
                        codes::DATA_SOURCE,
                        format!("/data/values/{index}"),
                        "Inline row has no columns",
                    )
                    .with_hint("Every row must name at least one column."),
                );
            }
        }
    }
}

/// Mark properties the schema accepts but this build cannot apply yet.
pub(super) fn check_mark_properties(spec: &Spec, errors: &mut Vec<SpecError>) {
    let Some(mark) = spec.resolved_mark() else {
        return;
    };
    let Some(def) = spec.mark_def() else {
        return;
    };

    // A fixed property that the chosen mark cannot draw would be taken and
    // silently ignored, so it is refused with the place to move it to.
    if def.shape.is_some() && mark != SpecMark::Vega(MarkType::Point) {
        errors.push(
            SpecError::new(
                codes::UNKNOWN_FIELD,
                "/mark/shape",
                format!("`{}` has no fixed symbol shape", mark.as_str()),
            )
            .with_hint("Fix a shape on `point`, or map the `shape` channel."),
        );
    }
    if def.interpolate.is_some() && mark != SpecMark::Vega(MarkType::Line) {
        errors.push(
            SpecError::new(
                codes::UNKNOWN_FIELD,
                "/mark/interpolate",
                format!("`{}` has no line to interpolate", mark.as_str()),
            )
            .with_hint("Interpolation belongs to `line` and `path`."),
        );
    }
    if let Some(opacity) = def.opacity
        && !(0.0..=1.0).contains(&opacity)
    {
        errors.push(
            SpecError::new(
                codes::TYPE_MISMATCH,
                "/mark/opacity",
                "`opacity` must be between 0.0 and 1.0",
            )
            .with_hint("1.0 is opaque, 0.0 invisible."),
        );
    }
}

/// Refuse a mark the dialect knows but this build cannot draw.
///
/// Saying "unsupported" here rather than failing later keeps one invariant: a
/// document that validates is a document that renders.
pub(super) fn check_mark_supported(spec: &Spec, errors: &mut Vec<SpecError>) {
    let Some(SpecMark::Extension(mark)) = spec.resolved_mark() else {
        return;
    };
    if SUPPORTED_EXTENSION_MARKS.contains(&mark) {
        return;
    }
    errors.push(
        SpecError::new(
            codes::UNSUPPORTED_FIELD,
            "/charton/mark",
            format!(
                "Charton mark `{}` is part of the dialect but is not drawable by this build",
                mark.as_str()
            ),
        )
        .with_hint(format!(
            "Supported Charton marks: {}.",
            if SUPPORTED_EXTENSION_MARKS.is_empty() {
                "none yet".to_owned()
            } else {
                SUPPORTED_EXTENSION_MARKS
                    .iter()
                    .map(|mark| mark.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        )),
    );
}

/// A coordinate system is one root choice; the polar knobs are only meaningful
/// with polar coordinates and must stay inside their ranges.
pub(super) fn check_coordinate(spec: &Spec, errors: &mut Vec<SpecError>) {
    let Some(ext) = spec.charton.as_ref() else {
        return;
    };
    let polar = ext.coord == Some(CoordSpec::Polar);

    let knobs: [(&str, Option<f64>); 3] = [
        ("innerRadius", ext.inner_radius),
        ("startAngle", ext.start_angle),
        ("endAngle", ext.end_angle),
    ];
    for (name, value) in knobs {
        if value.is_some() && !polar {
            errors.push(
                SpecError::new(
                    codes::UNSUPPORTED_FIELD,
                    format!("/charton/{name}"),
                    format!("`{name}` only applies to polar coordinates"),
                )
                .with_hint("Set `\"coord\": \"polar\"` as well, or remove it."),
            );
        }
    }

    if let Some(radius) = ext.inner_radius
        && polar
        && !(0.0..=1.0).contains(&radius)
    {
        errors.push(
            SpecError::new(
                codes::TYPE_MISMATCH,
                "/charton/innerRadius",
                "`innerRadius` must be between 0.0 and 1.0",
            )
            .with_hint("0.0 is a pie; larger values open the centre into a donut."),
        );
    }
}

/// The chart-wide appearance block: a legend format only means something when a
/// legend is drawn, and a margin list is exactly four numbers.
pub(super) fn check_config(spec: &Spec, errors: &mut Vec<SpecError>) {
    let Some(config) = spec.config.as_ref() else {
        return;
    };
    if let Some(margins) = config.margins
        && margins
            .iter()
            .any(|margin| !margin.is_finite() || *margin < 0.0)
    {
        errors.push(
            SpecError::new(
                codes::TYPE_MISMATCH,
                "/config/margins",
                "`margins` must be four non-negative numbers",
            )
            .with_hint(
                "Order is `[top, right, bottom, left]`, as fractions of the canvas.",
            ),
        );
    }
    if let Some(crate::spec::types::LegendSpec::Def(def)) = config.legend.as_ref()
        && def.position.is_none()
        && def.format.is_none()
    {
        errors.push(
            SpecError::new(
                codes::MISSING_FIELD,
                "/config/legend",
                "An empty legend record says nothing",
            )
            .with_hint("Write a position (`\"bottom\"`) or a `format`."),
        );
    }
}

/// `charton.params` belongs to the mark that reads each knob.
///
/// The parameter record is one flat object, so a typo cannot hide: every key is
/// checked twice — does *this* mark read it, and is the value usable. A knob a
/// mark would silently ignore is an error, exactly like `z`.
pub(super) fn check_extension_parameters(spec: &Spec, errors: &mut Vec<SpecError>) {
    use ExtensionMark as E;
    use MarkType as V;

    let Some(ext) = spec.charton.as_ref() else {
        return;
    };
    let Some(params) = ext.params.as_ref() else {
        return;
    };
    let Some(mark) = spec.resolved_mark() else {
        return;
    };

    const POINT: &[SpecMark] = &[SpecMark::Vega(V::Point)];
    const LINE: &[SpecMark] = &[SpecMark::Vega(V::Line)];
    const BAR: &[SpecMark] = &[SpecMark::Vega(V::Bar)];
    const RECT: &[SpecMark] = &[SpecMark::Vega(V::Rect)];
    const ERRORBAR: &[SpecMark] = &[SpecMark::Vega(V::Errorbar)];
    const BOXPLOT: &[SpecMark] = &[SpecMark::Vega(V::Boxplot)];
    const TEXT: &[SpecMark] = &[SpecMark::Vega(V::Text)];
    const TICK: &[SpecMark] = &[SpecMark::Vega(V::Tick)];
    const VIOLIN: &[SpecMark] = &[SpecMark::Extension(E::Violin)];
    const HIST: &[SpecMark] = &[SpecMark::Extension(E::Hist)];
    const DENSITY: &[SpecMark] = &[SpecMark::Extension(E::Density)];
    const DENSITY_2D: &[SpecMark] = &[SpecMark::Extension(E::Density2d)];
    const CONTOUR: &[SpecMark] = &[SpecMark::Extension(E::Contour)];

    macro_rules! only {
        ($key:literal, $set:expr, $marks:expr) => {
            if $set && !$marks.contains(&mark) {
                errors.push(
                    SpecError::new(
                        codes::UNKNOWN_FIELD,
                        concat!("/charton/params/", $key),
                        format!("`{}` does not read `{}`", mark.as_str(), $key),
                    )
                    .with_hint(format!(
                        "`{}` is read by: {}.",
                        $key,
                        $marks
                            .iter()
                            .map(|mark| mark.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )),
                );
            }
        };
    }

    only!("layout", params.layout.is_some(), POINT);
    only!("quasirandom", params.quasirandom.is_some(), POINT);
    only!(
        "markWidth",
        params.mark_width.is_some(),
        &[POINT, BAR, TICK, ERRORBAR, BOXPLOT, VIOLIN].concat()
    );
    only!(
        "cellPadding",
        params.cell_padding.is_some(),
        &[RECT, DENSITY_2D].concat()
    );
    only!(
        "normalize",
        params.normalize.is_some(),
        &[BAR, HIST].concat()
    );
    only!("capLength", params.cap_length.is_some(), ERRORBAR);
    only!("center", params.center.is_some(), ERRORBAR);
    only!("outliers", params.outliers.is_some(), BOXPLOT);
    only!("outlierColor", params.outlier_color.is_some(), BOXPLOT);
    only!("outlierSize", params.outlier_size.is_some(), BOXPLOT);
    only!("anchor", params.anchor.is_some(), TEXT);
    only!("weight", params.weight.is_some(), TEXT);
    only!("italic", params.italic.is_some(), TEXT);
    only!("loess", params.loess.is_some(), LINE);
    only!("loessBandwidth", params.loess_bandwidth.is_some(), LINE);
    only!(
        "bandwidth",
        params.bandwidth.is_some(),
        &[VIOLIN, DENSITY].concat()
    );
    only!("kernel", params.kernel.is_some(), DENSITY);
    only!("cumulative", params.cumulative.is_some(), DENSITY);
    only!("counts", params.counts.is_some(), DENSITY);
    only!("trim", params.trim.is_some(), &[VIOLIN, DENSITY].concat());
    only!("gridSize", params.grid_size.is_some(), DENSITY_2D);
    only!("levels", params.levels.is_some(), CONTOUR);
    only!("side", params.side.is_some(), VIOLIN);
    only!("scale", params.scale.is_some(), VIOLIN);
    only!("overlap", params.overlap.is_some(), VIOLIN);
    only!(
        "span",
        params.span.is_some(),
        &[POINT, BAR, ERRORBAR, BOXPLOT, VIOLIN].concat()
    );
    only!("split", params.split.is_some(), VIOLIN);
    only!(
        "spacing",
        params.spacing.is_some(),
        &[POINT, BAR, ERRORBAR, BOXPLOT].concat()
    );
    only!("bandSize", params.band_size.is_some(), TICK);

    // Values that are usable only inside a range.
    for (name, value, low, high) in [
        ("markWidth", params.mark_width, 0.0, 1.0),
        ("span", params.span, 0.0, 1.0),
        ("loessBandwidth", params.loess_bandwidth, 0.0, 1.0),
    ] {
        if let Some(value) = value
            && !(low..=high).contains(&value)
        {
            errors.push(
                SpecError::new(
                    codes::TYPE_MISMATCH,
                    format!("/charton/params/{name}"),
                    format!("`{name}` must be between {low} and {high}"),
                )
                .with_hint("It is a fraction of the available slot or range."),
            );
        }
    }
    if let Some(overlap) = params.overlap
        && overlap <= 0.0
    {
        errors.push(
            SpecError::new(
                codes::TYPE_MISMATCH,
                "/charton/params/overlap",
                "`overlap` must be greater than 0",
            )
            .with_hint("1.0 keeps each band inside its lane."),
        );
    }
    if let Some(grid) = params.grid_size
        && grid < 2
    {
        errors.push(
            SpecError::new(
                codes::TYPE_MISMATCH,
                "/charton/params/gridSize",
                "`gridSize` must be at least 2 cells per axis",
            )
            .with_hint("A 1-cell grid cannot show a density field."),
        );
    }
    if let Some(LevelsSpec::Count(0)) = params.levels {
        errors.push(
            SpecError::new(
                codes::TYPE_MISMATCH,
                "/charton/params/levels",
                "`levels` must be at least 1",
            )
            .with_hint("A contour needs at least one iso-level."),
        );
    }
}

/// `charton.z` exists for one mark and one mark only.
pub(super) fn check_extension_scalar(spec: &Spec, errors: &mut Vec<SpecError>) {
    let scalar = spec.scalar_field();
    let mark = spec.resolved_mark();

    match (mark, scalar) {
        (Some(SpecMark::Extension(ExtensionMark::Contour)), None) => errors.push(
            SpecError::new(
                codes::MISSING_FIELD,
                "/charton/z",
                "`contour` needs a scalar field",
            )
            .with_hint("Add `\"charton\": {\"mark\": \"contour\", \"z\": \"<column>\"}`."),
        ),
        (Some(SpecMark::Extension(ExtensionMark::Contour)), Some("")) => errors.push(
            SpecError::new(codes::MISSING_FIELD, "/charton/z", "`charton.z` is empty")
                .with_hint("Name the column that holds the height of the surface."),
        ),
        (Some(mark), Some(_)) if mark != SpecMark::Extension(ExtensionMark::Contour) => errors
            .push(
                SpecError::new(
                    codes::UNKNOWN_FIELD,
                    "/charton/z",
                    format!("`{}` has no scalar field", mark.as_str()),
                )
                .with_hint("`charton.z` is only read by `contour`."),
            ),
        _ => {}
    }
}
