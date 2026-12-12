//! Turning a validated spec into a chart.
//!
//! The only module that knows both the wire format and the typed builder.
//! Everything goes through `Chart` and `LayeredChart`, the same path a Rust user
//! takes, so one document cannot render two different ways.
//!
//! Lowering assumes the document is valid. It returns `Result` so a bug cannot
//! become a panic, but every failure here is `E_INTERNAL`: the fix is a missing
//! validation check plus a negative test, not a new error for the caller.
use crate::chart::Chart;
use crate::coordinate::CoordSystem;
use crate::core::composite::LayeredChart;
use crate::core::conversion::IntoLayered;
use crate::core::data::Dataset;
use crate::encode::{
    Encoding, IntoEncoding, color::Color, path_group::PathGroup, shape::Shape, size::Size,
    text::Text, x::X, y::Y, y2::Y2,
};
use crate::error::ChartonError;
use crate::mark::point::PointLayout;
use crate::mark::{
    area::MarkArea, bar::MarkBar, boxplot::MarkBoxplot, contour::MarkContour, density::MarkDensity,
    density_2d::MarkDensity2D, errorbar::MarkErrorBar, histogram::MarkHist, line::MarkLine,
    path::MarkPath, point::MarkPoint, polygon::MarkPolygon, rect::MarkRect, rule::MarkRule,
    text::MarkText, tick::MarkTick, violin::MarkViolin,
};
use crate::scale::Expansion;
use crate::scale::Scale;
use crate::scale::ScaleDomain;
use crate::scale::formatter::LabelFormat;
use crate::spec::error::{SpecError, codes};
use crate::spec::types::{
    AggregateSpec, AxisDef, BandScaleSpec, BandSideSpec, BinSpec, ColorMapSpec, Config, CoordSpec,
    DomainSpec, ExpandSpec, ExtensionMark, FieldDef, FormatSpec, KernelSpec, LevelsSpec, MarkDef,
    MarkParams, MarkType, PaletteSpec, PointLayoutSpec, ScaleTypeSpec, Spec, SpecMark, StackSpec,
    ThemeName,
};
use crate::visual::color::{ColorPalette, SingleColor};

/// Extension marks this build can lower.
///
/// Kept next to the dispatch below, because adding an arm to that match is the
/// only thing that may extend this list. That keeps one property true at all
/// times: if the validator accepts a document, lowering can build it.
pub const SUPPORTED_EXTENSION_MARKS: &[ExtensionMark] = &[
    ExtensionMark::Polygon,
    ExtensionMark::Path,
    ExtensionMark::Violin,
    ExtensionMark::Density,
    ExtensionMark::Density2d,
    ExtensionMark::Contour,
    ExtensionMark::Hist,
];

/// Turn a validated spec plus its data into a chart.
///
/// The caller owns the data: reading a file, a pipeline table or a request body
/// is the entry point's job, and this function never learns which it was.
///
/// # Errors
///
/// Only [`codes::INTERNAL`] — a spec that validation accepted but that could not
/// be built. See the module docs.
pub fn lower(spec: &Spec, data: Dataset) -> Result<LayeredChart, Vec<SpecError>> {
    build(spec, data).map_err(|error| vec![internal(error, spec)])
}

/// The shared build path, in core error terms.
fn build(spec: &Spec, data: Dataset) -> Result<LayeredChart, ChartonError> {
    // The root's transforms are the *shared prefix*: they run once, before the
    // layer tree, so every layer reads the rows they produced. A layer may then
    // add its own chain on top (`build_tree` below). The very same function runs
    // during validation, so the two stages cannot disagree.
    let data = prefix(&spec.transform, &data)?;

    let mut chart = build_tree(spec, data, None)?;
    chart = with_coordinate(chart, spec);

    if let Some(facet) = spec.facet.as_ref() {
        let strategy = spec.charton.as_ref().and_then(|ext| ext.facet_strategy);
        chart = chart.facet(facet_spec(facet, strategy));
    }

    Ok(with_metadata(chart, spec))
}

/// Apply a transform chain, in core error terms.
fn prefix(
    transforms: &[crate::spec::types::Transform],
    data: &Dataset,
) -> Result<Dataset, ChartonError> {
    crate::spec::transforms::apply(transforms, data)
        .map_err(|errors| ChartonError::Data(errors[0].message.clone()))
}

/// Apply the root's Charton coordinate system.
///
/// Layers share it, so it is applied after the layer tree is assembled. A
/// document without a `coord` keeps the Cartesian default.
fn with_coordinate(chart: LayeredChart, spec: &Spec) -> LayeredChart {
    let Some(ext) = spec.charton.as_ref() else {
        return chart;
    };
    let mut chart = chart;
    match ext.coord {
        Some(CoordSpec::Cartesian) => chart = chart.with_coord(CoordSystem::Cartesian2D),
        Some(CoordSpec::Polar) => chart = chart.with_coord(CoordSystem::Polar),
        Some(CoordSpec::Geo) => chart = chart.with_coord(CoordSystem::Geo).with_grid(true),
        None => {}
    }
    if let Some(radius) = ext.inner_radius {
        chart = chart.with_inner_radius(radius);
    }
    if let Some(angle) = ext.start_angle {
        chart = chart.with_start_angle(angle.to_radians());
    }
    if let Some(angle) = ext.end_angle {
        chart = chart.with_end_angle(angle.to_radians());
    }
    if ext.flip == Some(true) {
        chart = chart.coord_flip();
    }
    chart
}

/// Lower one level of the document tree.
///
/// `data` already has this level's transform chain applied. A layer inherits the
/// root's `data` and `encoding`; it speaks up only where it differs, and the
/// child always wins where both set a channel.
fn build_tree(
    spec: &Spec,
    data: Dataset,
    inherited: Option<&crate::spec::Encoding>,
) -> Result<LayeredChart, ChartonError> {
    if !spec.layer.is_empty() {
        let mut merged = spec.encoding.clone();
        if let Some(parent) = inherited {
            merged.inherit(parent);
        }

        let mut accumulated: Option<LayeredChart> = None;
        for child in &spec.layer {
            // The layer's own chain runs on the shared table, so two layers can
            // rewrite the same rows differently (a violin's outline and its
            // inner box, a bump chart's ranked line and its points).
            let child_data = prefix(&child.transform, &data)?;
            let child_chart = build_tree(child, child_data, Some(&merged))?;
            accumulated = Some(match accumulated {
                Some(existing) => existing.and(child_chart),
                None => child_chart,
            });
        }

        return accumulated.ok_or_else(|| ChartonError::Mark("the layer list is empty".into()));
    }

    let mark = spec
        .resolved_mark()
        .ok_or_else(|| ChartonError::Mark("the document names no single mark".into()))?;
    let encoding = encoding_of(&spec.encoding, mark, inherited);
    let style = Style::of(spec);
    let params = spec.mark_params().cloned().unwrap_or_default();

    let base = Chart::build(data)?;

    // Mark first, then its style, then the encoding: that is the order the
    // public examples use, and the order in which the mark configuration is
    // available to the transform that `encode` triggers.
    let chart: LayeredChart = match mark {
        SpecMark::Vega(MarkType::Point) => base
            .mark_point()?
            .configure_point(|mark| style_point(mark, &style, &params))
            .encode(Whole(encoding))?
            .into(),
        SpecMark::Vega(MarkType::Line) => base
            .mark_line()?
            .configure_line(|mark| style_line(mark, &style, &params))
            .encode(Whole(encoding))?
            .into(),
        SpecMark::Vega(MarkType::Bar) => {
            // A polar bar with no `x` is a pie/donut: the core reads the empty
            // x field as "all rows are one angle" and aggregates `y` per colour.
            // Every other bar keeps the document's x.
            let mut encoding = encoding;
            if encoding.x.is_none()
                && spec.charton.as_ref().and_then(|ext| ext.coord) == Some(CoordSpec::Polar)
            {
                encoding.x = Some(X::new(""));
            }
            base.mark_bar()?
                .configure_bar(|mark| style_bar(mark, &style))
                .encode(Whole(normalized(encoding, &params)))?
                .into()
        }
        SpecMark::Vega(MarkType::Area) => base
            .mark_area()?
            .configure_area(|mark| style_area(mark, &style))
            .encode(Whole(encoding))?
            .into(),
        SpecMark::Vega(MarkType::Rect) => base
            .mark_rect()?
            .configure_rect(|mark| style_rect(mark, &style))
            .encode(Whole(encoding))?
            .into(),
        SpecMark::Vega(MarkType::Rule) => base
            .mark_rule()?
            .configure_rule(|mark| style_rule(mark, &style))
            .encode(Whole(encoding))?
            .into(),
        SpecMark::Vega(MarkType::Text) => base
            .mark_text()?
            .configure_text(|mark| style_text(mark, &style, &params))
            .encode(Whole(encoding))?
            .into(),
        SpecMark::Vega(MarkType::Tick) => base
            .mark_tick()?
            .configure_tick(|mark| style_tick(mark, &style, &params))
            .encode(Whole(encoding))?
            .into(),
        SpecMark::Vega(MarkType::Boxplot) => base
            .mark_boxplot()?
            .configure_boxplot(|mark| style_boxplot(mark, &style, &params))
            .encode(Whole(encoding))?
            .into(),
        SpecMark::Vega(MarkType::Errorbar) => base
            .mark_errorbar()?
            .configure_errorbar(|mark| style_errorbar(mark, &style, &params))
            .encode(Whole(encoding))?
            .into(),
        SpecMark::Extension(ExtensionMark::Violin) => base
            .mark_violin()?
            .configure_violin(|mark| style_violin(mark, &style, &params))
            .encode(Whole(encoding))?
            .into(),
        SpecMark::Extension(ExtensionMark::Density) => base
            .mark_density()?
            .configure_density(|mark| style_density(mark, &style, &params))
            .encode(Whole(encoding))?
            .into(),
        SpecMark::Extension(ExtensionMark::Density2d) => {
            let grid = params.grid_size;
            let chart = base.mark_density_2d()?.configure_density_2d(|mark| {
                style_density_2d(mark, &style, grid, params.cell_padding)
            });
            chart.encode(Whole(encoding))?.into()
        }
        SpecMark::Extension(ExtensionMark::Hist) => base
            .mark_hist()?
            .configure_hist(|mark| style_hist(mark, &style))
            .encode(Whole(normalized(encoding, &params)))?
            .into(),
        SpecMark::Extension(ExtensionMark::Polygon) => {
            // GeoJSON supplies longitude, latitude and ring grouping columns.
            // Under geo coordinates the polygon mark reads those columns and the
            // document chooses only the fill colour.
            let mut encoding = encoding;
            let geo = spec.charton.as_ref().and_then(|ext| ext.coord) == Some(CoordSpec::Geo);
            if geo {
                encoding.x = Some(X::new("_lon"));
                encoding.y = Some(Y::new("_lat"));
                // One path per feature part (`_path_id`), with each ring of a
                // polygon as its own subpath (`_ring_id`), so a MultiPolygon
                // country is not stitched into one shape and holes punch out.
                encoding.path_group = Some(PathGroup::new("_path_id").with_subpath("_ring_id"));
            }
            base.mark_polygon()?
                .configure_polygon(|mark| style_polygon(mark, &style))
                .encode(Whole(encoding))?
                .into()
        }
        SpecMark::Extension(ExtensionMark::Path) => base
            .mark_path()?
            .configure_path(|mark| style_path(mark, &style))
            .encode(Whole(encoding))?
            .into(),
        SpecMark::Extension(ExtensionMark::Contour) => {
            let scalar = spec
                .scalar_field()
                .ok_or_else(|| ChartonError::Mark("contour needs a scalar field".into()))?;
            let levels = params.levels.clone();
            let chart = base
                .mark_contour(scalar)?
                .configure_contour(|mark| style_contour(mark, &style, levels.as_ref()));
            chart.encode(Whole(encoding))?.into()
        }
    };

    Ok(chart)
}

/// The facet description as the core's.
fn facet_spec(
    facet: &crate::spec::FacetDef,
    strategy: Option<crate::spec::FacetStrategySpec>,
) -> crate::facets::FacetSpec {
    let spec = if let Some(field) = facet.field.as_ref() {
        let spec = crate::facets::FacetSpec::wrap(field);
        match facet.columns {
            Some(columns) => spec.with_columns(columns),
            None => spec,
        }
    } else {
        crate::facets::FacetSpec::grid(
            facet.row.as_deref().unwrap_or_default(),
            facet.column.as_deref().unwrap_or_default(),
        )
    };

    match strategy {
        Some(strategy) => spec.with_strategy(strategy.to_core()),
        None => spec,
    }
}

/// Hands a fully-built encoding to the chart.
///
/// The public builder API exposes one entry point per channel, because a Rust
/// user writes one channel at a time. A spec arrives complete, so it is applied
/// in one step instead of being re-split into builder calls that would have to
/// re-encode the exact same fields.
struct Whole(Encoding);

impl IntoEncoding for Whole {
    fn apply(self, target: &mut Encoding) {
        *target = self.0;
    }
}

// ---------------------------------------------------------------------------
// Chart-wide metadata
// ---------------------------------------------------------------------------

fn with_metadata(chart: LayeredChart, spec: &Spec) -> LayeredChart {
    let mut chart = chart;
    if let Some(title) = spec.title.as_ref() {
        chart = chart.with_title(title.clone());
    }
    if let Some(description) = spec.description.as_ref() {
        chart = chart.with_description(description.clone());
    }
    if let Some(theme) = spec.theme {
        chart = chart.with_theme(theme.to_core());
    }

    chart = with_config(chart, &spec.config());

    if let Some(axis) = spec.encoding.x.as_ref().and_then(|x| x.axis.as_ref()) {
        chart = with_axis(chart, axis, Axis::X);
    }
    if let Some(axis) = spec.encoding.y.as_ref().and_then(|y| y.axis.as_ref()) {
        chart = with_axis(chart, axis, Axis::Y);
    }
    if let Some(expand) = spec
        .encoding
        .x
        .as_ref()
        .and_then(|x| x.scale.as_ref())
        .and_then(|scale| scale.padding)
    {
        chart = chart.with_x_expand(expansion(expand));
    }
    if let Some(expand) = spec
        .encoding
        .y
        .as_ref()
        .and_then(|y| y.scale.as_ref())
        .and_then(|scale| scale.padding)
    {
        chart = chart.with_y_expand(expansion(expand));
    }

    chart
}

/// The chart-wide appearance block.
fn with_config(chart: LayeredChart, config: &Config) -> LayeredChart {
    let mut chart = chart;
    if let Some(grid) = config.grid {
        chart = chart.with_grid(grid);
    }
    if let Some(margins) = config.margins {
        chart = chart.with_margins(margins[0], margins[1], margins[2], margins[3]);
    }
    chart.configure_theme(|mut theme| {
        if let Some(background) = config.background.as_ref() {
            theme = theme.with_background_color(SingleColor::from(background));
        }
        if let Some(palette) = config.palette.as_ref() {
            theme = theme.with_palette(palette_of(palette));
        }
        if let Some(map) = config.color_map {
            theme = theme.with_color_map(map.to_core());
        }
        if let Some(legend) = config.legend.as_ref() {
            match legend.position() {
                crate::spec::types::LegendPositionSpec::None => {
                    theme = theme.with_show_legend(false);
                }
                position => theme = theme.with_legend_position(legend_position(position)),
            }
        }
        if let Some(count) = config.tick_count {
            theme = theme.with_tick_count(count);
        }
        if let Some(angle) = config.label_angle {
            theme = theme.with_x_tick_label_angle(angle);
        }
        theme
    })
}

fn palette_of(palette: &PaletteSpec) -> ColorPalette {
    match palette {
        PaletteSpec::Named(name) => name.to_core(),
        PaletteSpec::Colors(colors) => {
            ColorPalette::Custom(colors.iter().map(|color| color.to_single_color()).collect())
        }
    }
}

const fn legend_position(
    position: crate::spec::types::LegendPositionSpec,
) -> crate::core::guide::LegendPosition {
    use crate::core::guide::LegendPosition;

    match position {
        crate::spec::types::LegendPositionSpec::Top => LegendPosition::Top,
        crate::spec::types::LegendPositionSpec::Bottom => LegendPosition::Bottom,
        crate::spec::types::LegendPositionSpec::Left => LegendPosition::Left,
        crate::spec::types::LegendPositionSpec::Right => LegendPosition::Right,
        crate::spec::types::LegendPositionSpec::None => LegendPosition::None,
    }
}

/// Which axis an [`AxisDef`] belongs to.
#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
}

fn with_axis(chart: LayeredChart, axis: &AxisDef, which: Axis) -> LayeredChart {
    let mut chart = chart;
    if let Some(format) = axis.format.as_ref() {
        let format = label_format(format);
        chart = match which {
            Axis::X => chart.with_x_label_format(format),
            Axis::Y => chart.with_y_label_format(format),
        };
    }
    if let Some(values) = axis.values.as_ref() {
        chart = match which {
            Axis::X => chart.with_x_ticks(values.clone()),
            Axis::Y => chart.with_y_ticks(values.clone()),
        };
    }
    chart
}

fn label_format(format: &FormatSpec) -> LabelFormat {
    let mut value = LabelFormat::default();
    if let Some(prefix) = format.prefix.as_ref() {
        value = value.with_prefix(prefix.as_str());
    }
    if let Some(suffix) = format.suffix.as_ref() {
        value = value.with_suffix(suffix.as_str());
    }
    if let Some(precision) = format.precision {
        value = value.with_precision(precision);
    }
    if let Some(separator) = format.thousands.as_ref().and_then(|s| s.chars().next()) {
        value = value.with_thousands_separator(separator);
    }
    if let Some(multiplier) = format.multiplier {
        value = value.with_multiplier(multiplier);
    }
    if format.compact == Some(true) {
        value = value.with_compact_notation();
    }
    value
}

fn expansion(expand: ExpandSpec) -> Expansion {
    match expand {
        ExpandSpec::Fraction(fraction) => Expansion {
            mult: (fraction, fraction),
            ..Expansion::default()
        },
        ExpandSpec::Span([low, high]) => Expansion {
            add: (low, high),
            ..Expansion::default()
        },
    }
}

// ---------------------------------------------------------------------------
// Mark style
// ---------------------------------------------------------------------------

/// Every visual override a document can state about a mark.
///
/// Built from two places at once: the Vega-Lite mark properties in `mark` and
/// the Charton-only knobs in `charton.params`. The two are merged here so a mark
/// implementation reads one struct, and a property that appears in neither keeps
/// the mark's own default.
#[derive(Debug, Clone, Default)]
struct Style {
    color: Option<SingleColor>,
    opacity: Option<f64>,
    size: Option<f64>,
    stroke: Option<SingleColor>,
    stroke_width: Option<f64>,
    stroke_dash: Option<Vec<f64>>,
    shape: Option<String>,
    interpolate: Option<String>,
}

impl Style {
    fn of(spec: &Spec) -> Self {
        // A mark's fixed properties live in `mark` or in `charton.mark`, and the
        // shape is the same in both namespaces.
        let vega = spec.mark_def();
        let charton = spec.extension_mark_def();
        Self {
            color: vega
                .and_then(|def| def.color.as_ref())
                .or_else(|| charton.and_then(|def| def.color.as_ref()))
                .map(SingleColor::from),
            opacity: vega
                .and_then(|def| def.opacity)
                .or_else(|| charton.and_then(|def| def.opacity)),
            size: vega
                .and_then(|def| def.size)
                .or_else(|| charton.and_then(|def| def.size)),
            stroke: vega
                .and_then(|def| def.stroke.as_ref())
                .or_else(|| charton.and_then(|def| def.stroke.as_ref()))
                .map(SingleColor::from),
            stroke_width: vega
                .and_then(|def| def.stroke_width)
                .or_else(|| charton.and_then(|def| def.stroke_width)),
            stroke_dash: vega
                .and_then(|def| def.stroke_dash.clone())
                .or_else(|| charton.and_then(|def| def.stroke_dash.clone())),
            shape: vega
                .and_then(|def| def.shape)
                .or_else(|| charton.and_then(|def| def.shape))
                .map(|shape| shape.as_str().to_owned()),
            interpolate: vega
                .and_then(|def| def.interpolate)
                .or_else(|| charton.and_then(|def| def.interpolate))
                .map(|interpolate| interpolate.as_str().to_owned()),
        }
    }
}

fn style_point(mut mark: MarkPoint, style: &Style, params: &MarkParams) -> MarkPoint {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_color(*color);
    }
    if let Some(opacity) = style.opacity {
        mark = mark.with_opacity(opacity);
    }
    if let Some(size) = style.size {
        mark = mark.with_size(size);
    }
    if let Some(stroke) = style.stroke.as_ref() {
        mark = mark.with_stroke(*stroke);
    }
    if let Some(width) = style.stroke_width {
        mark = mark.with_stroke_width(width);
    }
    if let Some(shape) = style.shape.as_ref() {
        mark = mark.with_shape(shape.as_str());
    }
    if let Some(layout) = params.layout {
        mark = mark.with_layout(point_layout(layout));
    }
    if let Some(method) = params.quasirandom.as_ref() {
        mark = mark.with_quasirandom_method(method.as_str());
    }
    if let Some(width) = params.mark_width {
        mark = mark.with_width(width);
    }
    if let Some(spacing) = params.spacing {
        mark = mark.with_spacing(spacing);
    }
    if let Some(span) = params.span {
        mark = mark.with_span(span);
    }
    mark
}

fn style_line(mut mark: MarkLine, style: &Style, params: &MarkParams) -> MarkLine {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_color(*color);
    }
    if let Some(opacity) = style.opacity {
        mark = mark.with_opacity(opacity);
    }
    if let Some(width) = style.stroke_width {
        mark = mark.with_stroke_width(width);
    }
    if let Some(dash) = style.stroke_dash.as_ref() {
        mark = mark.with_dash(dash.clone());
    }
    if let Some(interpolation) = style.interpolate.as_ref() {
        mark = mark.with_interpolation(interpolation.as_str());
    }
    if params.loess == Some(true) || params.loess_bandwidth.is_some() {
        mark = mark.with_loess(true);
    }
    if let Some(bandwidth) = params.loess_bandwidth {
        mark = mark.with_loess_bandwidth(bandwidth);
    }
    mark
}

fn style_bar(mut mark: MarkBar, style: &Style) -> MarkBar {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_color(*color);
    }
    if let Some(opacity) = style.opacity {
        mark = mark.with_opacity(opacity);
    }
    if let Some(stroke) = style.stroke.as_ref() {
        mark = mark.with_stroke(*stroke);
    }
    if let Some(width) = style.stroke_width {
        mark = mark.with_stroke_width(width);
    }
    mark
}

fn style_area(mut mark: MarkArea, style: &Style) -> MarkArea {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_color(*color);
    }
    if let Some(opacity) = style.opacity {
        mark = mark.with_opacity(opacity);
    }
    if let Some(stroke) = style.stroke.as_ref() {
        mark = mark.with_stroke(*stroke);
    }
    if let Some(width) = style.stroke_width {
        mark = mark.with_stroke_width(width);
    }
    if let Some(dash) = style.stroke_dash.as_ref() {
        mark = mark.with_dash(dash.clone());
    }
    mark
}

fn style_rect(mut mark: MarkRect, style: &Style) -> MarkRect {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_color(*color);
    }
    if let Some(opacity) = style.opacity {
        mark = mark.with_opacity(opacity);
    }
    if let Some(stroke) = style.stroke.as_ref() {
        mark = mark.with_stroke(*stroke);
    }
    if let Some(width) = style.stroke_width {
        mark = mark.with_stroke_width(width);
    }
    mark
}

fn style_rule(mut mark: MarkRule, style: &Style) -> MarkRule {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_color(*color);
    }
    if let Some(opacity) = style.opacity {
        mark = mark.with_opacity(opacity);
    }
    if let Some(width) = style.stroke_width {
        mark = mark.with_stroke_width(width);
    }
    mark
}

fn style_text(mut mark: MarkText, style: &Style, params: &MarkParams) -> MarkText {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_color(*color);
    }
    if let Some(opacity) = style.opacity {
        mark = mark.with_opacity(opacity);
    }
    if let Some(size) = style.size {
        mark = mark.with_size(size);
    }
    if let Some(anchor) = params.anchor.as_ref() {
        mark = mark.with_anchor(anchor.as_str());
    }
    if let Some(weight) = params.weight.as_ref() {
        mark = mark.with_weight(weight.as_str());
    }
    if let Some(italic) = params.italic {
        mark = mark.with_italic(italic);
    }
    mark
}

fn style_tick(mut mark: MarkTick, style: &Style, params: &MarkParams) -> MarkTick {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_color(*color);
    }
    if let Some(opacity) = style.opacity {
        mark = mark.with_opacity(opacity);
    }
    if let Some(stroke) = style.stroke.as_ref() {
        mark = mark.with_stroke(*stroke);
    }
    if let Some(thickness) = style.size {
        mark = mark.with_thickness(thickness);
    }
    if let Some(size) = params.band_size {
        mark = mark.with_band_size(size);
    }
    if let Some(width) = params.mark_width {
        mark = mark.with_thickness(width);
    }
    mark
}

fn style_boxplot(mut mark: MarkBoxplot, style: &Style, params: &MarkParams) -> MarkBoxplot {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_color(*color);
    }
    if let Some(opacity) = style.opacity {
        mark = mark.with_opacity(opacity);
    }
    if let Some(stroke) = style.stroke.as_ref() {
        mark = mark.with_stroke(*stroke);
    }
    if let Some(width) = style.stroke_width {
        mark = mark.with_stroke_width(width);
    }
    if let Some(color) = params.outlier_color.as_ref() {
        mark = mark.with_outlier_color(SingleColor::from(color));
    }
    if let Some(show) = params.outliers {
        mark = mark.with_outliers(show);
    }
    if let Some(size) = params.outlier_size {
        mark = mark.with_outlier_size(size);
    }
    if let Some(width) = params.mark_width {
        mark = mark.with_width(width);
    }
    if let Some(span) = params.span {
        mark = mark.with_span(span);
    }
    if let Some(spacing) = params.spacing {
        mark = mark.with_spacing(spacing);
    }
    mark
}

fn style_errorbar(mut mark: MarkErrorBar, style: &Style, params: &MarkParams) -> MarkErrorBar {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_color(*color);
    }
    if let Some(opacity) = style.opacity {
        mark = mark.with_opacity(opacity);
    }
    if let Some(width) = style.stroke_width {
        mark = mark.with_stroke_width(width);
    }
    if let Some(length) = params.cap_length {
        mark = mark.with_cap_length(length);
    }
    if let Some(show) = params.center {
        mark = mark.with_center(show);
    }
    if let Some(width) = params.mark_width {
        mark = mark.with_width(width);
    }
    if let Some(span) = params.span {
        mark = mark.with_span(span);
    }
    if let Some(spacing) = params.spacing {
        mark = mark.with_spacing(spacing);
    }
    mark
}

fn style_violin(mut mark: MarkViolin, style: &Style, params: &MarkParams) -> MarkViolin {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_color(*color);
    }
    if let Some(opacity) = style.opacity {
        mark = mark.with_opacity(opacity);
    }
    if let Some(stroke) = style.stroke.as_ref() {
        mark = mark.with_stroke(*stroke);
    }
    if let Some(width) = style.stroke_width {
        mark = mark.with_stroke_width(width);
    }
    if let Some(bandwidth) = params.bandwidth {
        mark = mark.with_bandwidth(crate::transform::density_transform::BandwidthType::Fixed(
            bandwidth,
        ));
    }
    if let Some(trim) = params.trim {
        mark = mark.with_trim(trim);
    }
    if let Some(split) = params.split {
        mark = mark.with_split(split);
    }
    if let Some(side) = params.side {
        mark = mark.with_side(match side {
            BandSideSpec::Both => crate::transform::band_transform::BandSide::Both,
            BandSideSpec::Left => crate::transform::band_transform::BandSide::Left,
            BandSideSpec::Right => crate::transform::band_transform::BandSide::Right,
        });
    }
    if let Some(scale) = params.scale {
        mark = mark.with_scale(match scale {
            BandScaleSpec::Global => crate::transform::band_transform::BandScale::Global,
            BandScaleSpec::PerGroup => crate::transform::band_transform::BandScale::PerGroup,
        });
    }
    if let Some(width) = params.mark_width {
        mark = mark.with_width(width);
    }
    if let Some(span) = params.span {
        mark = mark.with_span(span);
    }
    if let Some(overlap) = params.overlap {
        mark = mark.with_overlap(overlap);
    }
    mark
}

fn style_density(mut mark: MarkDensity, style: &Style, params: &MarkParams) -> MarkDensity {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_color(*color);
    }
    if let Some(opacity) = style.opacity {
        mark = mark.with_opacity(opacity);
    }
    if let Some(stroke) = style.stroke.as_ref() {
        mark = mark.with_stroke(*stroke);
    }
    if let Some(width) = style.stroke_width {
        mark = mark.with_stroke_width(width);
    }
    if let Some(dash) = style.stroke_dash.as_ref() {
        mark = mark.with_dash(dash.clone());
    }
    if let Some(bandwidth) = params.bandwidth {
        mark = mark.with_bandwidth(crate::transform::density_transform::BandwidthType::Fixed(
            bandwidth,
        ));
    }
    if let Some(kernel) = params.kernel {
        mark = mark.with_kernel(kernel_of(kernel));
    }
    if let Some(trim) = params.trim {
        mark = mark.with_trim(trim);
    }
    if let Some(counts) = params.counts {
        mark = mark.with_counts(counts);
    }
    if let Some(cumulative) = params.cumulative {
        mark = mark.with_cumulative(cumulative);
    }
    mark
}

fn style_density_2d(
    mut mark: MarkDensity2D,
    style: &Style,
    grid: Option<usize>,
    cell_padding: Option<f64>,
) -> MarkDensity2D {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_color(*color);
    }
    if let Some(stroke) = style.stroke.as_ref() {
        mark = mark.with_stroke(*stroke);
    }
    if let Some(grid) = grid {
        mark = mark.with_grid_size(grid);
    }
    if let Some(padding) = cell_padding {
        mark = mark.with_cell_padding(padding);
    }
    mark
}

fn style_hist(mut mark: MarkHist, style: &Style) -> MarkHist {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_color(*color);
    }
    if let Some(opacity) = style.opacity {
        mark = mark.with_opacity(opacity);
    }
    if let Some(stroke) = style.stroke.as_ref() {
        mark = mark.with_stroke(*stroke);
    }
    if let Some(width) = style.stroke_width {
        mark = mark.with_stroke_width(width);
    }
    mark
}

fn style_polygon(mut mark: MarkPolygon, style: &Style) -> MarkPolygon {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_fill(*color);
    }
    if let Some(opacity) = style.opacity {
        mark = mark.with_opacity(opacity);
    }
    if let Some(stroke) = style.stroke.as_ref() {
        mark = mark.with_stroke(*stroke);
    }
    if let Some(width) = style.stroke_width {
        mark = mark.with_stroke_width(width);
    }
    if let Some(dash) = style.stroke_dash.as_ref() {
        mark = mark.with_dash(dash.clone());
    }
    mark
}

fn style_path(mut mark: MarkPath, style: &Style) -> MarkPath {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_stroke(*color);
    }
    if let Some(opacity) = style.opacity {
        mark = mark.with_opacity(opacity);
    }
    if let Some(stroke) = style.stroke.as_ref() {
        mark = mark.with_stroke(*stroke);
    }
    if let Some(width) = style.stroke_width {
        mark = mark.with_stroke_width(width);
    }
    if let Some(dash) = style.stroke_dash.as_ref() {
        mark = mark.with_dash(dash.clone());
    }
    mark
}

fn style_contour(mut mark: MarkContour, style: &Style, levels: Option<&LevelsSpec>) -> MarkContour {
    if let Some(color) = style.color.as_ref() {
        mark = mark.with_stroke(*color);
    }
    if let Some(stroke) = style.stroke.as_ref() {
        mark = mark.with_stroke(*stroke);
    }
    if let Some(width) = style.stroke_width {
        mark = mark.with_stroke_width(width);
    }
    if let Some(dash) = style.stroke_dash.as_ref() {
        mark = mark.with_dash(dash.clone());
    }
    match levels {
        Some(LevelsSpec::Count(count)) => mark = mark.with_levels(*count),
        Some(LevelsSpec::Values(values)) => mark = mark.with_levels_values(values.clone()),
        None => {}
    }
    mark
}

const fn point_layout(layout: PointLayoutSpec) -> PointLayout {
    match layout {
        PointLayoutSpec::Standard => PointLayout::Standard,
        PointLayoutSpec::Jitter => PointLayout::Jitter,
        PointLayoutSpec::Beeswarm => PointLayout::Beeswarm,
        PointLayoutSpec::Quasirandom => PointLayout::Quasirandom,
    }
}

const fn kernel_of(kernel: KernelSpec) -> crate::stats::kde::KernelType {
    use crate::stats::kde::KernelType;

    match kernel {
        KernelSpec::Normal => KernelType::Normal,
        KernelSpec::Epanechnikov => KernelType::Epanechnikov,
        KernelSpec::Uniform => KernelType::Uniform,
    }
}

// ---------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------

fn encoding_of(
    source: &crate::spec::Encoding,
    mark: SpecMark,
    inherited: Option<&crate::spec::Encoding>,
) -> Encoding {
    let mut merged = source.clone();
    if let Some(parent) = inherited {
        // Inherit only what this mark can draw, so a dumbbell's `y2` stays on
        // the rule layer instead of reaching the points.
        let mut usable = parent.clone();
        usable.drop_forbidden(mark);
        merged.inherit(&usable);
    }
    let source = &merged;

    let mut encoding = Encoding {
        x: source.x.as_ref().map(build_x),
        y: source.y.as_ref().map(build_y),
        y2: source.y2.as_ref().map(build_y2),
        color: source.color.as_ref().map(build_color),
        size: source.size.as_ref().map(build_size),
        shape: source.shape.as_ref().map(build_shape),
        text: source.text.as_ref().map(build_text),
        path_group: source.path_group.as_ref().map(build_path_group),
    };

    // The histogram mark *is* a count over x: it creates the count column and
    // writes it to y. When the document leaves y out, naming that generated
    // column here is the mark's own semantics, not a guess about the data.
    if matches!(mark, SpecMark::Extension(ExtensionMark::Hist)) && encoding.y.is_none() {
        encoding.y = Some(Y::new("count"));
    }

    encoding
}

/// Apply the mark's normalisation request to the y channel.
///
/// The bar and histogram statistics read it from the encoding they receive, so
/// the parameter is folded in here, next to the two marks that declare it.
fn normalized(mut encoding: Encoding, params: &MarkParams) -> Encoding {
    if params.normalize == Some(true)
        && let Some(y) = encoding.y.as_mut()
    {
        y.normalize = true;
    }
    encoding
}

/// Scale settings shared by every channel that has a scale.
struct ScaleParts {
    kind: Option<Scale>,
    domain: Option<ScaleDomain>,
    zero: Option<bool>,
    reverse: bool,
}

/// Resolve a channel's scale once, so every channel reads the same rules.
///
/// An explicit `scale.type` wins over a declared field `type`, which wins over
/// inference from the data.
fn scale_parts(def: &FieldDef) -> ScaleParts {
    let scale = def.scale.as_ref();
    let kind = scale
        .and_then(|scale| scale.scale_type)
        .or_else(|| def.data_type.map(scale_type_of))
        .map(|kind| match kind {
            ScaleTypeSpec::Linear => Scale::Linear,
            ScaleTypeSpec::Log => Scale::Log,
            ScaleTypeSpec::Band | ScaleTypeSpec::Point | ScaleTypeSpec::Ordinal => Scale::Discrete,
            ScaleTypeSpec::Time | ScaleTypeSpec::Utc => Scale::Temporal,
        });

    ScaleParts {
        kind,
        domain: scale.and_then(|scale| scale.domain.as_ref()).map(domain_of),
        zero: scale.and_then(|scale| scale.zero),
        reverse: scale.and_then(|scale| scale.reverse).unwrap_or(false),
    }
}

/// A declared field type is a scale hint: it says how the values should be
/// read, which is exactly what a scale type decides.
const fn scale_type_of(data_type: crate::spec::types::DataType) -> ScaleTypeSpec {
    match data_type {
        crate::spec::types::DataType::Quantitative => ScaleTypeSpec::Linear,
        crate::spec::types::DataType::Nominal | crate::spec::types::DataType::Ordinal => {
            ScaleTypeSpec::Band
        }
        crate::spec::types::DataType::Temporal => ScaleTypeSpec::Time,
    }
}

fn domain_of(domain: &DomainSpec) -> ScaleDomain {
    match domain {
        DomainSpec::Continuous([min, max]) => ScaleDomain::Continuous(*min, *max),
        DomainSpec::Discrete(labels) => ScaleDomain::Discrete(labels.clone()),
    }
}

/// `bin: true` means "let Charton choose", which is what it does for the marks
/// that bin at all (`hist` on x, `rect` on x and y).
fn bin_count(def: &FieldDef) -> Option<usize> {
    match def.bin.as_ref()? {
        BinSpec::Enabled(true) => None,
        BinSpec::Enabled(false) => None,
        BinSpec::Params(params) => params.maxbins,
    }
}

fn build_x(def: &FieldDef) -> X {
    let parts = scale_parts(def);
    let mut x = X::new(&def.field);
    x.label = def.axis.as_ref().and_then(|axis| axis.title.clone());
    x.scale_type = parts.kind;
    x.domain = parts.domain;
    x.zero = parts.zero;
    x.reverse = parts.reverse;
    x.bins = bin_count(def);
    if let Some(category) = def
        .charton
        .as_ref()
        .and_then(|ext| ext.category_field.as_ref())
    {
        x = x.with_category_labels(category);
    }
    x
}

fn build_y(def: &FieldDef) -> Y {
    let parts = scale_parts(def);
    let mut y = Y::new(&def.field);
    y.label = def.axis.as_ref().and_then(|axis| axis.title.clone());
    y.aggregate = def
        .aggregate
        .map(AggregateSpec::to_core)
        .unwrap_or_default();
    y.scale_type = parts.kind;
    y.domain = parts.domain;
    y.zero = parts.zero;
    y.reverse = parts.reverse;
    y.bins = bin_count(def);
    y.stack = def.stack.map(stack_of).unwrap_or_default();
    y
}

fn build_y2(def: &FieldDef) -> Y2 {
    Y2::new(&def.field)
}

fn build_color(def: &FieldDef) -> Color {
    let parts = scale_parts(def);
    let mut color = Color::new(&def.field);
    color.label = def.axis.as_ref().and_then(|axis| axis.title.clone());
    color.aggregate = def
        .aggregate
        .map(AggregateSpec::to_core)
        .unwrap_or_default();
    color.scale_type = parts.kind;
    color.domain = parts.domain;
    color
}

fn build_size(def: &FieldDef) -> Size {
    let parts = scale_parts(def);
    let mut size = Size::new(&def.field);
    size.label = def.axis.as_ref().and_then(|axis| axis.title.clone());
    size.scale_type = parts.kind;
    size.domain = parts.domain;
    size
}

fn build_shape(def: &FieldDef) -> Shape {
    let parts = scale_parts(def);
    let mut shape = Shape::new(&def.field);
    shape.label = def.axis.as_ref().and_then(|axis| axis.title.clone());
    shape.scale_type = parts.kind;
    shape.domain = parts.domain;
    shape
}

fn build_text(def: &FieldDef) -> Text {
    Text::new(&def.field)
}

fn build_path_group(def: &FieldDef) -> PathGroup {
    let parts = scale_parts(def);
    let mut group = PathGroup::new(&def.field);
    group.scale_type = parts.kind;
    group.domain = parts.domain;
    group
}

/// Vega-Lite's stacking modes, mapped to the core's.
///
/// `"zero"` is Vega-Lite's default for bar and area, and it is the same thing as
/// the core's `Stacked`: a slice grows from the accumulated baseline.
/// `true`/`false` are Vega-Lite's booleans for the two named modes; the modes
/// themselves map in [`StackKind::stack_mode`], which the front-ends share.
const fn stack_of(stack: StackSpec) -> crate::encode::y::StackMode {
    use crate::encode::y::StackMode;

    match stack {
        StackSpec::Flag(true) => StackMode::Stacked,
        StackSpec::Flag(false) => StackMode::None,
        StackSpec::Mode(kind) => kind.stack_mode(),
    }
}

// ---------------------------------------------------------------------------
// Diagnostics
// ---------------------------------------------------------------------------

/// Turn a core failure into the diagnostic that says "this is our bug".
fn internal(error: ChartonError, spec: &Spec) -> SpecError {
    let mark = spec.resolved_mark().map_or("unknown", SpecMark::as_str);
    SpecError::new(
        codes::INTERNAL,
        "",
        format!("Spec was accepted but `{mark}` could not be built: {error}"),
    )
    .with_hint(
        "This is a bug in Charton's validator, not in the document. \
         Please report it together with the spec.",
    )
}

/// Silence unused-import warnings for names kept for the next stage.
const _: () = {
    let _ = core::mem::size_of::<MarkDef>();
    let _ = core::mem::size_of::<Config>();
    let _ = core::mem::size_of::<ThemeName>();
    let _ = core::mem::size_of::<ColorMapSpec>();
};
