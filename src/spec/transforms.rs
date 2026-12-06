//! Applying a document's transforms to rows.
//!
//! Validation calls this to learn which rows the mark will see; lowering calls
//! it to produce them. Sharing the function is what keeps the two stages from
//! disagreeing about what a transform does.
//!
//! Malformed entries (a filter with two conditions, an empty `fold`) are skipped
//! here, because the validator already reported them with a pointer.
//! Data-dependent failures (a missing column, an output name that would
//! overwrite one) are reported here, because they need rows to discover.
use crate::core::data::{Dataset, SemanticType};
use crate::error::ChartonError;
use crate::spec::error::{SpecError, codes, preview_columns};
use crate::spec::types::semantic_name;
use crate::spec::types::{
    AggregateEntry, BandEntry, BandScaleSpec, BandSideSpec, BinEntry, BinSpec, ContourEntry,
    Density2dEntry, DensityEntry, FilterExpr, FilterValue, FoldEntry, KernelSpec, LevelsSpec,
    PositionSpec, QuantileBoxEntry, Transform, WindowEntry,
};
use crate::transform::aggregate_transform::{Aggregate, AggregateField};
use crate::transform::bin_transform::Bin;
use crate::transform::filter_transform::{Predicate, PredicateValue};
use crate::transform::fold_transform::{DEFAULT_KEY, DEFAULT_VALUE, Fold};
use crate::transform::window_transform::{WindowFieldDef, WindowTransform};

/// Apply every transform, in order.
///
/// Stops at the first failure: a later step reads what an earlier one produced,
/// so continuing after a broken step would report consequences instead of
/// causes.
pub(crate) fn apply(transforms: &[Transform], data: &Dataset) -> Result<Dataset, Vec<SpecError>> {
    let mut current = data.clone();
    for (index, transform) in transforms.iter().enumerate() {
        current = match step(transform, &current, index) {
            Ok(next) => next,
            Err(error) => return Err(vec![error]),
        };
    }
    Ok(current)
}

fn step(transform: &Transform, data: &Dataset, index: usize) -> Result<Dataset, SpecError> {
    match transform {
        Transform::Filter(entry) => filter_step(&entry.filter, data, index),
        Transform::Fold(entry) => fold_step(entry, data, index),
        Transform::Aggregate(entry) => aggregate_step(entry, data, index),
        Transform::Bin(entry) => bin_step(entry, data, index),
        Transform::Window(entry) => window_step(entry, data, index),
        Transform::Density(entry) => density_step(entry, data, index),
        Transform::Density2d(entry) => density_2d_step(entry, data, index),
        Transform::Contour(entry) => contour_step(entry, data, index),
        Transform::Band(entry) => band_step(entry, data, index),
        Transform::QuantileBox(entry) => quantile_box_step(entry, data, index),
    }
}

// ---------------------------------------------------------------------------
// filter
// ---------------------------------------------------------------------------

fn filter_step(expr: &FilterExpr, data: &Dataset, index: usize) -> Result<Dataset, SpecError> {
    let Some(predicate) = predicate_of(expr) else {
        return Ok(data.clone()); // Malformed; already reported.
    };

    let Ok(column) = data.column(&expr.field) else {
        return Err(missing_column(
            format!("/transform/{index}/filter/field"),
            &expr.field,
            data,
        ));
    };

    if expr.range.is_some() && column.semantic_type() != SemanticType::Continuous {
        return Err(SpecError::new(
            codes::DATA_TYPE,
            format!("/transform/{index}/filter/range"),
            format!(
                "A numeric range cannot test `{}`, which is {}",
                expr.field,
                semantic_name(column.semantic_type())
            ),
        )
        .with_hint("Use `equal` or `oneOf` for a category."));
    }

    predicate.keep(data).map_err(|error| internal(index, error))
}

/// The spec predicate as the core predicate, or `None` when the document is
/// malformed and has already been reported.
fn predicate_of(expr: &FilterExpr) -> Option<Predicate> {
    let field = expr.field.clone();

    if let Some(value) = expr.equal.as_ref() {
        return Some(Predicate::Equal {
            field,
            value: predicate_value(value),
        });
    }

    if let Some([min, max]) = expr.range.as_ref() {
        return Some(Predicate::Range {
            field,
            min: min.as_number(),
            max: max.as_number(),
        });
    }

    expr.one_of.as_ref().map(|values| Predicate::OneOf {
        field,
        values: values.iter().map(predicate_value).collect(),
    })
}

fn predicate_value(value: &FilterValue) -> PredicateValue {
    match value {
        FilterValue::Number(number) => PredicateValue::Number(*number),
        FilterValue::Text(text) => PredicateValue::Text(text.clone()),
    }
}

// ---------------------------------------------------------------------------
// fold
// ---------------------------------------------------------------------------

fn fold_step(entry: &FoldEntry, data: &Dataset, index: usize) -> Result<Dataset, SpecError> {
    if entry.fold.is_empty() {
        return Ok(data.clone()); // Malformed; already reported.
    }

    for (position, field) in entry.fold.iter().enumerate() {
        if data.column(field).is_err() {
            return Err(missing_column(
                format!("/transform/{index}/fold/{position}"),
                field,
                data,
            ));
        }
    }

    let (key, value) = match entry.as_names.as_ref() {
        Some([key, value]) => (key.clone(), value.clone()),
        None => (DEFAULT_KEY.to_owned(), DEFAULT_VALUE.to_owned()),
    };

    if let Some(clash) = [&key, &value]
        .into_iter()
        .find(|name| data.get_column_names().contains(name))
    {
        let at = if entry.as_names.is_some() {
            format!("/transform/{index}/as")
        } else {
            format!("/transform/{index}/fold")
        };
        return Err(SpecError::new(
            codes::NAME_CLASH,
            at,
            format!("Folding would overwrite the existing column `{clash}`"),
        )
        .with_hint(format!(
            "Name the two output columns explicitly: \"as\": [\"{key}\", \"other\"]."
        )));
    }

    Fold::with_names(entry.fold.clone(), key, value)
        .and_then(|fold| fold.apply(data))
        .map_err(|error| internal(index, error))
}

// ---------------------------------------------------------------------------
// aggregate
// ---------------------------------------------------------------------------

fn aggregate_step(
    entry: &AggregateEntry,
    data: &Dataset,
    index: usize,
) -> Result<Dataset, SpecError> {
    if entry.aggregate.is_empty() {
        return Ok(data.clone()); // Malformed; already reported.
    }

    for (position, name) in entry.groupby.iter().enumerate() {
        if data.column(name).is_err() {
            return Err(missing_column(
                format!("/transform/{index}/groupby/{position}"),
                name,
                data,
            ));
        }
    }

    let mut fields = Vec::with_capacity(entry.aggregate.len());
    for (position, spec) in entry.aggregate.iter().enumerate() {
        let field = match spec.field.as_ref() {
            Some(name) => {
                let Ok(column) = data.column(name) else {
                    return Err(missing_column(
                        format!("/transform/{index}/aggregate/{position}/field"),
                        name,
                        data,
                    ));
                };
                // Everything but `count` is arithmetic, which a category cannot do.
                if spec.op.to_core() != crate::core::data::AggregateOp::Count
                    && column.semantic_type() != SemanticType::Continuous
                {
                    return Err(SpecError::new(
                        codes::DATA_TYPE,
                        format!("/transform/{index}/aggregate/{position}/field"),
                        format!(
                            "`{}` needs a continuous field; `{name}` is {}",
                            spec.op.as_str(),
                            semantic_name(column.semantic_type())
                        ),
                    )
                    .with_hint("Only `count` works on a categorical field."));
                }
                Some(name.clone())
            }
            None => None,
        };

        // An aggregate output may not shadow a group column: the group column is
        // still needed, and `add_column` would overwrite it.
        if entry.groupby.contains(&spec.as_name) {
            return Err(SpecError::new(
                codes::NAME_CLASH,
                format!("/transform/{index}/aggregate/{position}/as"),
                format!(
                    "`{}` would overwrite the group column of the same name",
                    spec.as_name
                ),
            )
            .with_hint("Rename the measure, or the group column."));
        }

        fields.push(AggregateField {
            op: spec.op.to_core(),
            field,
            as_name: spec.as_name.clone(),
        });
    }

    Aggregate::new(entry.groupby.clone(), fields)
        .and_then(|aggregate| aggregate.apply(data))
        .map_err(|error| internal(index, error))
}

// ---------------------------------------------------------------------------
// bin
// ---------------------------------------------------------------------------

fn bin_step(entry: &BinEntry, data: &Dataset, index: usize) -> Result<Dataset, SpecError> {
    let maxbins = match entry.bin {
        BinSpec::Enabled(true) => None,
        BinSpec::Enabled(false) => return Ok(data.clone()), // Malformed; already reported.
        BinSpec::Params(params) => {
            if params.step.is_some() || params.maxbins == Some(0) {
                return Ok(data.clone()); // Malformed; already reported.
            }
            params.maxbins
        }
    };

    let Ok(column) = data.column(&entry.field) else {
        return Err(missing_column(
            format!("/transform/{index}/field"),
            &entry.field,
            data,
        ));
    };

    if column.semantic_type() != SemanticType::Continuous {
        return Err(SpecError::new(
            codes::DATA_TYPE,
            format!("/transform/{index}/field"),
            format!(
                "`bin` needs a continuous field; `{}` is {}",
                entry.field,
                semantic_name(column.semantic_type())
            ),
        )
        .with_hint("Bin a measure, not a category."));
    }

    let (start, end) = match entry.as_names.as_ref() {
        Some([start, end]) => (start.clone(), end.clone()),
        None => Bin::default_names(&entry.field),
    };

    if let Some(clash) = [&start, &end]
        .into_iter()
        .find(|name| data.get_column_names().contains(name))
    {
        let at = if entry.as_names.is_some() {
            format!("/transform/{index}/as")
        } else {
            format!("/transform/{index}")
        };
        return Err(SpecError::new(
            codes::NAME_CLASH,
            at,
            format!("Binning would overwrite the existing column `{clash}`"),
        )
        .with_hint("Name the edges explicitly with `as`."));
    }

    Bin::new(entry.field.clone(), maxbins, start, end)
        .and_then(|bin| bin.apply(data))
        .map_err(|error| internal(index, error))
}

// ---------------------------------------------------------------------------
// window
// ---------------------------------------------------------------------------

fn window_step(entry: &WindowEntry, data: &Dataset, index: usize) -> Result<Dataset, SpecError> {
    if entry.window.is_empty() {
        return Ok(data.clone()); // Malformed; already reported.
    }

    for (position, name) in entry.groupby.iter().enumerate() {
        if data.column(name).is_err() {
            return Err(missing_column(
                format!("/transform/{index}/groupby/{position}"),
                name,
                data,
            ));
        }
    }

    // The core adds the output column in place, so a clash would overwrite real
    // data. Track the names as they become taken, including earlier outputs of
    // this same entry.
    let mut taken: Vec<String> = data.get_column_names();

    let mut current = data.clone();
    for (position, spec) in entry.window.iter().enumerate() {
        if !spec.op.is_implemented() {
            continue; // Malformed; already reported.
        }
        let Some(field) = spec.field.as_ref() else {
            continue; // Malformed; already reported.
        };
        if current.column(field).is_err() {
            return Err(missing_column(
                format!("/transform/{index}/window/{position}/field"),
                field,
                &current,
            ));
        }
        if taken.contains(&spec.as_name) {
            return Err(SpecError::new(
                codes::NAME_CLASH,
                format!("/transform/{index}/window/{position}/as"),
                format!("`{}` would overwrite an existing column", spec.as_name),
            )
            .with_hint("Rename the window output."));
        }

        let transform = WindowTransform::new(WindowFieldDef::new(
            field,
            spec.op.to_core(),
            spec.as_name.clone(),
        ))
        .with_groupbys(entry.groupby.clone());

        current = transform
            .apply(&current)
            .map_err(|error| internal(index, error))?;
        taken.push(spec.as_name.clone());
    }

    Ok(current)
}

// ---------------------------------------------------------------------------
// Charton transforms
// ---------------------------------------------------------------------------
//
// These five are the core's own statistics, exposed to a document. Each one is a
// pure `Dataset -> Dataset` function, so a document's transform chain and the
// core's builder do exactly the same arithmetic. A mark that runs the same
// statistic (`violin`, `density`, `hist`) is a shortcut, not a second
// implementation.

/// The core chart a transform is applied to.
///
/// The core's transforms are methods on a chart because a Rust user chains them
/// with marks. A document needs only the table they return, so the chart is built
/// and immediately unwrapped.
fn chart(data: &Dataset) -> Result<crate::chart::Chart<crate::mark::no_mark::NoMark>, SpecError> {
    crate::chart::Chart::build(data.clone()).map_err(|error| internal_transform(0, error))
}

const fn bandwidth(value: f64) -> crate::transform::density_transform::BandwidthType {
    crate::transform::density_transform::BandwidthType::Fixed(value)
}

const fn kernel(kernel: KernelSpec) -> crate::transform::density_transform::KernelType {
    use crate::transform::density_transform::KernelType;

    match kernel {
        KernelSpec::Normal => KernelType::Normal,
        KernelSpec::Epanechnikov => KernelType::Epanechnikov,
        KernelSpec::Uniform => KernelType::Uniform,
    }
}

fn density_step(entry: &DensityEntry, data: &Dataset, index: usize) -> Result<Dataset, SpecError> {
    let params = density_params(entry, index)?;
    let chart = chart(data)?;
    let chart = chart
        .transform_density(params)
        .map_err(|error| internal(index, error))?;
    Ok(chart.data)
}

fn density_params(
    entry: &DensityEntry,
    index: usize,
) -> Result<crate::transform::density_transform::DensityTransform, SpecError> {
    let mut params = crate::transform::density_transform::DensityTransform::new(&entry.field);
    if let Some([value, density]) = entry.as_names.as_ref() {
        params = params.with_as(value, density);
    }
    if !entry.groupby.is_empty() {
        params = params.with_groupbys(entry.groupby.clone());
    }
    if let Some(width) = entry.bandwidth {
        params = params.with_bandwidth(bandwidth(width));
    }
    if let Some(kernel_type) = entry.kernel {
        params = params.with_kernel(kernel(kernel_type));
    }
    if let Some(cumulative) = entry.cumulative {
        params = params.with_cumulative(cumulative);
    }
    if let Some(counts) = entry.counts {
        params = params.with_counts(counts);
    }
    if let Some(trim) = entry.trim {
        params = params.with_trim(trim);
    }
    let _ = index;
    Ok(params)
}

fn density_2d_step(
    entry: &Density2dEntry,
    data: &Dataset,
    index: usize,
) -> Result<Dataset, SpecError> {
    let mut params =
        crate::transform::density_2d_transform::Density2DTransform::new(&entry.x, &entry.y);
    if let Some([x, y, density]) = entry.as_names.as_ref() {
        params = params.with_as(x, y, density);
    }
    if let Some(grid) = entry.grid_size {
        params = params.with_grid_size(grid);
    }
    if let Some(width) = entry.bandwidth {
        params = params.with_bandwidth(bandwidth(width));
    }
    if let Some(padding) = entry.padding {
        params = params.with_padding(padding);
    }

    let chart = chart(data)?;
    let chart = chart
        .transform_density_2d(params)
        .map_err(|error| internal(index, error))?;
    Ok(chart.data)
}

fn contour_step(entry: &ContourEntry, data: &Dataset, index: usize) -> Result<Dataset, SpecError> {
    let mut params =
        crate::transform::contour_transform::ContourTransform::new(&entry.x, &entry.y, &entry.z);
    if let Some([x, y, path_group]) = entry.as_names.as_ref() {
        params = params.with_as(x, y, path_group);
    }
    if let Some(level_as) = entry.level_as.as_ref() {
        params = params.with_level_as(level_as);
    }
    match entry.levels.as_ref() {
        Some(LevelsSpec::Count(count)) => params = params.with_levels(*count),
        Some(LevelsSpec::Values(values)) => params = params.with_levels_values(values.clone()),
        None => {}
    }

    let chart = chart(data)?;
    let chart = chart
        .transform_contour(params)
        .map_err(|error| internal(index, error))?;
    Ok(chart.data)
}

fn band_step(entry: &BandEntry, data: &Dataset, index: usize) -> Result<Dataset, SpecError> {
    let mut params =
        crate::transform::band_transform::BandTransform::new(&entry.value, &entry.width);
    if let Some([x, y, path_group]) = entry.as_names.as_ref() {
        params = params.with_as(x, y, path_group);
    }
    if let Some(center) = entry.center.as_ref() {
        params = params.with_center(center);
    }
    if let Some(group) = entry.group.as_ref() {
        params = params.with_group(group);
    }
    if let Some(side) = entry.side {
        params = params.with_side(match side {
            BandSideSpec::Both => crate::transform::band_transform::BandSide::Both,
            BandSideSpec::Left => crate::transform::band_transform::BandSide::Left,
            BandSideSpec::Right => crate::transform::band_transform::BandSide::Right,
        });
    }
    if let Some(scale) = entry.scale {
        params = params.with_scale(match scale {
            BandScaleSpec::Global => crate::transform::band_transform::BandScale::Global,
            BandScaleSpec::PerGroup => crate::transform::band_transform::BandScale::PerGroup,
        });
    }
    if let Some(width) = entry.band_width {
        params = params.with_width(width);
    }
    if let Some(overlap) = entry.overlap {
        params = params.with_overlap(overlap);
    }
    if let Some(span) = entry.span {
        params = params.with_span(span);
    }
    if let Some(split) = entry.split {
        params = params.with_split(split);
    }
    if let Some(PositionSpec::Dodge) = entry.position {
        params = params.with_position(crate::position::Position::dodge());
    }

    let chart = chart(data)?;
    let chart = chart
        .transform_band(params)
        .map_err(|error| internal(index, error))?;
    Ok(chart.data)
}

fn quantile_box_step(
    entry: &QuantileBoxEntry,
    data: &Dataset,
    index: usize,
) -> Result<Dataset, SpecError> {
    let mut params = crate::transform::box_transform::QuantileBoxTransform::new(&entry.value);
    if let Some([x, y, path_group]) = entry.as_names.as_ref() {
        params = params.with_as(x, y, path_group);
    }
    if let Some(category) = entry.category.as_ref() {
        params = params.with_category(category);
    }
    if let Some(group) = entry.group.as_ref() {
        params = params.with_group(group);
    }
    if let Some(width) = entry.width {
        params = params.with_width(width);
    }
    if let Some(width) = entry.box_width {
        params = params.with_box_width(width);
    }
    if let Some(span) = entry.span {
        params = params.with_span(span);
    }
    if let Some(PositionSpec::Dodge) = entry.position {
        params = params.with_position(crate::position::Position::dodge());
    }

    let chart = chart(data)?;
    let chart = chart
        .transform_quantile_box(params)
        .map_err(|error| internal(index, error))?;
    Ok(chart.data)
}

// ---------------------------------------------------------------------------
// shared diagnostics
// ---------------------------------------------------------------------------

fn missing_column(at: String, field: &str, data: &Dataset) -> SpecError {
    let available = data.get_column_names();
    SpecError::new(
        codes::DATA_FIELD,
        at,
        format!("Column `{field}` is not in the data"),
    )
    .with_hint(format!(
        "Available columns: {}",
        preview_columns(&available)
    ))
    .with_expected(available)
}

/// A failure from the core, which validation should have prevented.
fn internal(index: usize, error: ChartonError) -> SpecError {
    SpecError::new(
        codes::INTERNAL,
        format!("/transform/{index}"),
        error.to_string(),
    )
    .with_hint("This is a bug: validation accepted a transform that cannot run.")
}

/// A failure from building the chart a transform runs on.
fn internal_transform(index: usize, error: ChartonError) -> SpecError {
    internal(index, error)
}
