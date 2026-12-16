//! The checks that need rows.
//!
//! [`validate_with_data`] applies the transforms first, so every check below
//! looks at the table the mark will read. A filter can therefore make an
//! otherwise ambiguous bar chart valid, and a column created by `fold` is
//! visible to the encoding.
use crate::core::data::{ColumnVector, Dataset, SemanticType};
use crate::spec::error::{SpecError, codes};
use crate::spec::types::AggregateSpec;
use crate::spec::types::{
    CoordSpec, DataType, Encoding, ExtensionMark, FieldDef, MarkType, ScaleTypeSpec, Spec,
    SpecMark, StackKind, StackSpec, declared_name, semantic_name,
};
use crate::spec::validate::channels::effective_scale;
use crate::spec::validate::validate;

/// Validate against the actual rows.
///
/// This is the second tier: everything in [`validate`] plus the checks that are
/// impossible without data — whether a field exists, whether its values can
/// serve the channel, and whether the mark's implicit statistics would change
/// what the spec says.
///
/// A missing column is reported once per channel that names it, so one round
/// trip shows every place that needs changing.
#[must_use]
pub fn validate_with_data(spec: &Spec, data: &Dataset) -> Vec<SpecError> {
    let mut errors = validate(spec);

    // Everything below inspects the rows the mark will actually see, so the
    // transforms run first. They are the same pure functions lowering calls;
    // nothing is modelled twice.
    //
    // The root's chain is the shared prefix. Every layer then runs its own chain
    // on the result, so two layers may read different tables from one document.
    let shared = match crate::spec::transforms::apply(&spec.transform, data) {
        Ok(effective) => effective,
        Err(transform_errors) => {
            errors.extend(transform_errors);
            return errors;
        }
    };

    let coord = spec.charton.as_ref().and_then(|ext| ext.coord);
    for (leaf, encoding, effective) in effective_leaves(spec, &shared, &mut errors) {
        check_fields(&encoding, &effective, &mut errors);
        check_channel_semantics(&encoding, &effective, &mut errors);
        check_scalar_field(leaf, &effective, &mut errors);
        check_bar_axis(leaf, &encoding, &effective, &mut errors);
        check_bar_fidelity(leaf, &encoding, &effective, &mut errors);
        check_errorbar_axis(leaf, &encoding, &effective, &mut errors);
        check_geo_data(coord, leaf, &effective, &mut errors);
    }
    check_facet_fields(spec, &shared, &mut errors);

    errors
}

/// Every leaf with the rows it will actually see.
///
/// A layer's own transform chain runs on the shared table, so the dataset handed
/// back here is the one its mark reads. A broken layer chain is reported and the
/// leaf is skipped: the remaining checks would only report its consequences.
fn effective_leaves<'a>(
    spec: &'a Spec,
    shared: &Dataset,
    errors: &mut Vec<SpecError>,
) -> Vec<(&'a Spec, Encoding, Dataset)> {
    let mut collected = Vec::new();
    collect_effective(spec, shared, None, errors, &mut collected);
    collected
}

fn collect_effective<'a>(
    spec: &'a Spec,
    data: &Dataset,
    inherited: Option<&Encoding>,
    errors: &mut Vec<SpecError>,
    collected: &mut Vec<(&'a Spec, Encoding, Dataset)>,
) {
    let mut effective = spec.encoding.clone();
    if let Some(parent) = inherited {
        let mut usable = parent.clone();
        if let Some(mark) = spec.resolved_mark() {
            usable.drop_forbidden(mark);
        }
        effective.inherit(&usable);
    }

    if spec.layer.is_empty() {
        collected.push((spec, effective, data.clone()));
        return;
    }

    for child in &spec.layer {
        match crate::spec::transforms::apply(&child.transform, data) {
            Ok(child_data) => {
                collect_effective(child, &child_data, Some(&effective), errors, collected)
            }
            Err(transform_errors) => errors.extend(transform_errors),
        }
    }
}

/// The facet and contour fields must name real columns.
pub(super) fn check_facet_fields(spec: &Spec, data: &Dataset, errors: &mut Vec<SpecError>) {
    let Some(facet) = spec.facet.as_ref() else {
        return;
    };
    let fields = [
        ("field", facet.field.as_ref()),
        ("row", facet.row.as_ref()),
        ("column", facet.column.as_ref()),
    ];
    for (name, field) in fields {
        let Some(field) = field else { continue };
        if data.column(field).is_err() {
            let available = data.get_column_names();
            errors.push(
                SpecError::new(
                    codes::DATA_FIELD,
                    format!("/facet/{name}"),
                    format!("Column `{field}` is not in the data"),
                )
                .with_hint(format!(
                    "Available columns: {}",
                    crate::spec::error::preview_columns(&available)
                ))
                .with_expected(available),
            );
        }
    }
}

pub(super) fn check_fields(encoding: &Encoding, data: &Dataset, errors: &mut Vec<SpecError>) {
    let available = data.get_column_names();

    for (channel, def) in encoding.present() {
        let Ok(column) = data.column(&def.field) else {
            errors.push(
                SpecError::new(
                    codes::DATA_FIELD,
                    format!("/encoding/{channel}/field"),
                    format!("Column `{}` is not in the data", def.field),
                )
                .with_hint(format!(
                    "Available columns: {}",
                    crate::spec::error::preview_columns(&available)
                ))
                .with_expected(available.clone()),
            );
            continue;
        };

        let semantic = column.semantic_type();
        let usable = match def.data_type {
            Some(DataType::Quantitative) => SemanticType::Continuous,
            Some(DataType::Nominal | DataType::Ordinal) => SemanticType::Discrete,
            Some(DataType::Temporal) => SemanticType::Temporal,
            None => semantic,
        };

        if let Some(declared) = def.data_type
            && usable != semantic
        {
            errors.push(
                SpecError::new(
                    codes::DATA_TYPE,
                    format!("/encoding/{channel}/type"),
                    format!(
                        "Field `{}` is declared `{}` but the data is {}",
                        def.field,
                        declared_name(declared),
                        semantic_name(semantic)
                    ),
                )
                .with_hint("Remove `type` to let Charton infer it, or fix the declaration."),
            );
            continue;
        }

        if let Some(category) = def
            .charton
            .as_ref()
            .and_then(|ext| ext.category_field.as_ref())
            && data.column(category).is_err()
        {
            errors.push(
                SpecError::new(
                    codes::DATA_FIELD,
                    format!("/encoding/{channel}/charton/categoryField"),
                    format!("Column `{category}` is not in the data"),
                )
                .with_hint(format!(
                    "Available columns: {}",
                    crate::spec::error::preview_columns(&available)
                ))
                .with_expected(available.clone()),
            );
        }

        if def.bin.is_some() && semantic != SemanticType::Continuous {
            errors.push(
                SpecError::new(
                    codes::DATA_TYPE,
                    format!("/encoding/{channel}/bin"),
                    format!(
                        "`bin` needs a continuous field; `{}` is {}",
                        def.field,
                        semantic_name(semantic)
                    ),
                )
                .with_hint("Bin a measure, not a category."),
            );
        }

        if let Some(aggregate) = def.aggregate
            && !matches!(aggregate, AggregateSpec::Count)
            && semantic != SemanticType::Continuous
        {
            errors.push(
                SpecError::new(
                    codes::DATA_TYPE,
                    format!("/encoding/{channel}/aggregate"),
                    format!(
                        "`{}` needs a continuous field; `{}` is {}",
                        aggregate.as_str(),
                        def.field,
                        semantic_name(semantic)
                    ),
                )
                .with_hint("Only `count` works on a categorical field."),
            );
        }
    }
}

/// `charton.z` is not a channel, but it is a column like any other.
pub(super) fn check_scalar_field(spec: &Spec, data: &Dataset, errors: &mut Vec<SpecError>) {
    let Some(scalar) = spec.scalar_field() else {
        return;
    };
    if data.column(scalar).is_err() {
        let available = data.get_column_names();
        errors.push(
            SpecError::new(
                codes::DATA_FIELD,
                "/charton/z",
                format!("Column `{scalar}` is not in the data"),
            )
            .with_hint(format!(
                "Available columns: {}",
                crate::spec::error::preview_columns(&available)
            ))
            .with_expected(available),
        );
    }
}

/// Channels whose meaning rules out some kinds of data.
///
/// These are the rules the renderer enforces anyway; checking them here is what
/// turns a mid-render `ChartonError` into a located, actionable diagnostic.
pub(super) fn check_channel_semantics(
    encoding: &Encoding,
    data: &Dataset,
    errors: &mut Vec<SpecError>,
) {
    for (channel, def) in encoding.present() {
        let Ok(column) = data.column(&def.field) else {
            continue; // Missing column is already reported.
        };
        let semantic = column.semantic_type();

        // `size` is a magnitude: a category has no area to map.
        if channel == "size" && semantic != SemanticType::Continuous {
            errors.push(
                SpecError::new(
                    codes::DATA_TYPE,
                    format!("/encoding/{channel}/field"),
                    format!(
                        "`size` needs a continuous field; `{}` is {}",
                        def.field,
                        semantic_name(semantic)
                    ),
                )
                .with_hint("Map the measure to `size`, or the category to `shape` or `color`."),
            );
        }

        // `shape` is a finite set of symbols: a continuous field has no
        // meaningful set of shapes to choose from.
        if channel == "shape" && semantic != SemanticType::Discrete {
            errors.push(
                SpecError::new(
                    codes::DATA_TYPE,
                    format!("/encoding/{channel}/field"),
                    format!(
                        "`shape` needs a categorical field; `{}` is {}",
                        def.field,
                        semantic_name(semantic)
                    ),
                )
                .with_hint("Map a category to `shape`, or the measure to `size`."),
            );
        }

        // The scale family has to be able to read the column at all.
        if let Some(kind) = effective_scale(def) {
            let required = match kind {
                ScaleTypeSpec::Linear | ScaleTypeSpec::Log => Some(SemanticType::Continuous),
                ScaleTypeSpec::Time | ScaleTypeSpec::Utc => Some(SemanticType::Temporal),
                ScaleTypeSpec::Band | ScaleTypeSpec::Point | ScaleTypeSpec::Ordinal => None,
            };
            if let Some(required) = required
                && semantic != required
            {
                errors.push(
                    SpecError::new(
                        codes::DATA_TYPE,
                        format!("/encoding/{channel}/scale/type"),
                        format!(
                            "A `{}` scale cannot read `{}`, which is {}",
                            kind.as_str(),
                            def.field,
                            semantic_name(semantic)
                        ),
                    )
                    .with_hint("Drop `scale.type` and let the data choose, or use a scale family that fits."),
                );
            }
        }
    }
}

/// GeoJSON is loaded into the four fixed columns a geo polygon reads.
///
/// The loader is the entry point's job, but a document can point `data` at the
/// wrong file type. Naming the missing columns here keeps the failure a
/// diagnostic instead of an internal lowering error.
pub(super) fn check_geo_data(
    coord: Option<CoordSpec>,
    spec: &Spec,
    data: &Dataset,
    errors: &mut Vec<SpecError>,
) {
    if coord != Some(CoordSpec::Geo)
        || !matches!(
            spec.resolved_mark(),
            Some(SpecMark::Extension(ExtensionMark::Polygon))
        )
    {
        return;
    }
    for column in ["_lon", "_lat", "_path_id", "_ring_id"] {
        if data.column(column).is_err() {
            errors.push(
                SpecError::new(
                    codes::DATA_FIELD,
                    "/data",
                    format!("geo polygon data is missing the `{column}` column"),
                )
                .with_hint(
                    "Point `data.url` at a GeoJSON FeatureCollection (`.geojson`), not at a CSV.",
                ),
            );
        }
    }
}

/// Whether a channel reads as a band: a categorical scale, or a column whose
/// values are categories. A declared scale wins over the data, so `"type":
/// "nominal"` on a numeric column is respected.
fn reads_as_band(def: &FieldDef, data: &Dataset) -> bool {
    match effective_scale(def) {
        Some(ScaleTypeSpec::Band | ScaleTypeSpec::Point | ScaleTypeSpec::Ordinal) => true,
        Some(_) => false,
        // No declared scale: the column decides. A missing column is reported
        // elsewhere, so it is not a band-mismatch here.
        None => data.column(&def.field).map_or(true, |column| {
            column.semantic_type() == SemanticType::Discrete
        }),
    }
}

/// An error bar without `y2` is dodged over its `x` band.
///
/// The mark summarises each `x` group into mean +/- std, so `x` is a category by
/// construction; on a continuous axis the groups would be positions and the
/// summary meaningless. With `y2` the interval is per row, and a continuous x
/// (a date, a measurement) is exactly right.
pub(super) fn check_errorbar_axis(
    spec: &Spec,
    encoding: &Encoding,
    data: &Dataset,
    errors: &mut Vec<SpecError>,
) {
    if spec.resolved_mark() != Some(SpecMark::Vega(MarkType::Errorbar)) || encoding.y2.is_some() {
        return;
    }
    let Some(x) = encoding.x.as_ref() else {
        return; // Missing channels are already reported.
    };
    let Ok(column) = data.column(&x.field) else {
        return; // Missing column is already reported.
    };
    if reads_as_band(x, data) {
        return;
    }
    errors.push(
        SpecError::new(
            codes::DATA_TYPE,
            "/encoding/x",
            format!(
                "`errorbar` without `y2` summarises each `x` group, so `x` must be categorical; `{}` is {}",
                x.field,
                semantic_name(column.semantic_type())
            ),
        )
        .with_hint("Map a category to `x`, or give the two bounds with `y2`, which allows a continuous x."),
    );
}

/// A bar is drawn over a band: one bar per position, not one per value.
///
/// A continuous x is what a histogram is for, so it is reported here instead of
/// failing in the builder with "expects a Discrete scale". An area reads a
/// continuous x happily, which is why this is a bar rule rather than a shared
/// one.
pub(super) fn check_bar_axis(
    spec: &Spec,
    encoding: &Encoding,
    data: &Dataset,
    errors: &mut Vec<SpecError>,
) {
    if spec.resolved_mark() != Some(SpecMark::Vega(MarkType::Bar)) {
        return;
    }
    let Some(x) = encoding.x.as_ref() else {
        return; // Missing channels are already reported.
    };
    let Ok(column) = data.column(&x.field) else {
        return; // Missing column is already reported.
    };
    if reads_as_band(x, data) {
        return;
    }
    errors.push(
        SpecError::new(
            codes::DATA_TYPE,
            "/encoding/x",
            format!(
                "`bar` needs a categorical `x`; `{}` is {}",
                x.field,
                semantic_name(column.semantic_type())
            ),
        )
        .with_hint(
            "Map a category to `x`, or summarise the measure first: `hist` bins it, and a document can `bin` x.",
        ),
    );
}

/// Bar and area aggregate their rows; a spec may not silently get that for free.
///
/// Vega-Lite draws one bar per row when `aggregate` is absent and the bars are
/// not stacked. Charton's bar layout sums each `(x, colour)` cell. Where the two
/// would differ — repeated x values that no stack absorbs — this is an error,
/// not a different-looking chart. Everywhere else the results are identical and
/// nothing is reported.
///
/// A ranged bar/area (`y2`) is one of those identical cases: `y` and `y2` already
/// name the two ends of a single rectangle, so both dialects draw one mark per
/// row and there is nothing to infer.
pub(super) fn check_bar_fidelity(
    spec: &Spec,
    encoding: &Encoding,
    data: &Dataset,
    errors: &mut Vec<SpecError>,
) {
    let Some(SpecMark::Vega(MarkType::Bar | MarkType::Area)) = spec.resolved_mark() else {
        return;
    };
    let (Some(y), Some(x)) = (encoding.y.as_ref(), encoding.x.as_ref()) else {
        return; // Missing channels are already reported.
    };

    if y.aggregate.is_some() || encoding.y2.is_some() {
        return;
    }

    // A stack absorbs repeated cells: stacked bars per (x, colour) sum to the
    // same column height either way, so the two tools agree.
    let stacked = encoding.color.is_some()
        && !matches!(
            y.stack,
            Some(StackSpec::Mode(StackKind::None) | StackSpec::Flag(false))
        );
    if stacked {
        return;
    }

    let Ok(column) = data.column(&x.field) else {
        return; // Missing column is already reported.
    };

    // Each facet panel is its own chart, so repetition is judged inside a panel:
    // the same month in two regions is not a repeated x.
    let panels: Vec<&ColumnVector> = spec
        .facet
        .as_ref()
        .map(facet_fields)
        .unwrap_or_default()
        .iter()
        .filter_map(|field| data.column(field).ok())
        .collect();

    let panel_maps: Vec<_> = panels
        .iter()
        .map(|panel| panel.category_codes_with_missing())
        .collect();
    let column_map = column.category_codes_with_missing();
    let mut seen = std::collections::HashSet::new();
    let mut key = Vec::with_capacity(panel_maps.len() + 1);
    for row in 0..data.height() {
        key.clear();
        key.extend(panel_maps.iter().map(|map| map.codes[row]));
        key.push(column_map.codes[row]);
        if seen.contains(key.as_slice()) {
            errors.push(
                SpecError::new(
                    codes::DATA_SHAPE,
                    "/encoding/y/aggregate",
                    format!(
                        "`{}` repeats, and {} without `aggregate` would sum those rows, not draw one mark per row",
                        x.field,
                        spec.resolved_mark().map_or("the mark", SpecMark::as_str)
                    ),
                )
                .with_hint(
                    "Add an `aggregate` to `y` (for example \"sum\"), or aggregate the data before writing the spec.",
                ),
            );
            return;
        }
        seen.insert(key.clone());
    }
}

/// The fields a facet splits by, in panel order.
pub(super) fn facet_fields(facet: &crate::spec::FacetDef) -> Vec<&str> {
    let mut fields = Vec::new();
    if let Some(field) = facet.field.as_deref() {
        fields.push(field);
    }
    if let Some(row) = facet.row.as_deref() {
        fields.push(row);
    }
    if let Some(column) = facet.column.as_deref() {
        fields.push(column);
    }
    fields
}
