use crate::Precision;
use crate::chart::Chart;
use crate::coordinate::{CoordSystem, CoordinateTrait, Rect};
use crate::core::aesthetics::AestheticMapping;
use crate::core::aesthetics::GlobalAesthetics;
use crate::core::context::{ChartSpec, PanelContext};
use crate::core::data::FacetPartition;
use crate::core::guide::GuideSpec;
use crate::core::layer::{Layer, RectConfig, RenderBackend, TextConfig};
use crate::core::semantic::{Group, Role};
use crate::encode::Channel;
use crate::error::ChartonError;
use crate::facets::{FacetMetrics, FacetPanel, FacetPanelInfo, FacetSpec, FacetStrategy};
#[cfg(feature = "pdf")]
use crate::render::pdf::{PdfDocument, PdfOptions};
use crate::render::svg::{SvgDocument, SvgOptions};
use crate::scale::{
    Expansion, ExplicitTick, Scale, ScaleDomain, create_scale, formatter::LabelFormat,
    mapper::VisualMapper,
};
use crate::theme::{Theme, TitleAnchor};
use crate::visual::color::SingleColor;
use std::sync::Arc;

/// A complete specification for a visual channel before the final Scale object is created.
pub struct ResolvedSpec {
    pub field: String,
    /// Optional display label carried by the encoding (see `Encoding::get_label_by_channel`).
    pub label: Option<String>,
    pub scale_type: Scale,
    pub domain: ScaleDomain,
    pub expand: Expansion,
}

/// Flips a trained domain so its axis runs the other way.
///
/// Categorical domains reverse by reversing their label list, which works
/// because marks look their category up by label. A domain trained from
/// numeric category positions cannot do that: the values are numbers, so
/// flipping only the labels would mislabel every mark. Reject it instead of
/// drawing a wrong axis; reordering the categories is the way to reverse them.
fn reversed_domain(domain: ScaleDomain) -> Result<ScaleDomain, ChartonError> {
    match domain {
        ScaleDomain::Continuous(a, b) => Ok(ScaleDomain::Continuous(b, a)),
        ScaleDomain::Temporal(a, b) => Ok(ScaleDomain::Temporal(b, a)),
        ScaleDomain::Discrete(mut labels) => {
            labels.reverse();
            Ok(ScaleDomain::Discrete(labels))
        }
        ScaleDomain::DiscretePositions { .. } => Err(ChartonError::Scale(
            "reversing an axis with category labels is not supported; reorder the data instead"
                .into(),
        )),
    }
}

/// Where a view's parts land inside its own canvas.
///
/// The top of the chain: [`LayeredChart::resolve_scene`] produces it, and
/// [`crate::composition`](crate::composition) reads it through the `View`
/// abstraction instead of knowing what a chart is. Every field is part of that
/// contract — a page is placed by `panel`, keeps clear of `title_rect`, and may
/// draw `guides` itself.
pub(crate) struct ResolvedScene {
    pub(crate) coord: Arc<dyn CoordinateTrait>,
    pub(crate) panel: Rect,
    /// The band the title is drawn in, when the chart has a title.
    pub(crate) title_rect: Option<Rect>,
    /// The band the legend is drawn in, when the chart has a legend.
    pub(crate) legend_rect: Option<Rect>,
    pub(crate) aesthetics: GlobalAesthetics,
    pub(crate) guides: Vec<GuideSpec>,
    pub(crate) legend_plan: crate::core::layout::LegendLayoutPlan,
    /// Axis space measured for the panel.
    ///
    /// For a single chart this has already been taken out of `panel`, so it is
    /// only informational. For a faceted chart it has *not*: the facet grid owns
    /// the axes and receives these extents as per-column/row tracks.
    pub(crate) axis_constraints: crate::core::layout::AxisLayoutConstraints,
}

/// Everything needed to draw one of a view's legends somewhere else.
///
/// A composition may pull a cell's legend out to the edge of the page, so that it
/// does not sit between two data rectangles. The composition never re-derives
/// what the legend says: it receives the resolved guides, the aesthetics they
/// read, the coordinate system (for the legend's own symbols) and the panel the
/// legend should line up with.
pub(crate) struct LegendMaterial {
    pub(crate) guides: Vec<GuideSpec>,
    pub(crate) aesthetics: GlobalAesthetics,
    pub(crate) coord: Arc<dyn CoordinateTrait>,
    /// The data rectangle the legend accompanies, in the view's own canvas.
    pub(crate) panel: Rect,
    /// The stylesheet the legend was measured with (typography, palette).
    pub(crate) theme: Theme,
}

/// `LayeredChart` is the central orchestrator of the visualization.
///
/// It follows the "Specification" pattern:
/// 1. It holds the structural intent (layers, coordinates, data labels).
/// 2. It stores "Overrides" (User-defined domains or layout tweaks) that
///    take precedence over the [Theme] defaults.
#[derive(Clone)]
pub struct LayeredChart {
    // --- Physical Canvas Dimensions ---
    /// The target width of the rendered output in pixels.
    pub(crate) width: u32,
    /// The target height of the rendered output in pixels.
    pub(crate) height: u32,

    // --- Aesthetic Context ---
    /// The active visual theme. Used as the source for all visual constants
    /// and default layout ratios unless overridden below.
    pub(crate) theme: Theme,

    // --- Content ---
    /// The text content of the chart title. Styled by `theme.title_size/color`.
    pub(crate) title: Option<String>,
    /// A longer description of the chart, exported as the SVG `<desc>` (the
    /// accessible description) and appended to the PDF figure's alternative
    /// text. It has no visual representation, so it never changes the layout.
    pub(crate) description: Option<String>,
    /// The collection of plot layers (points, lines, bars, etc.).
    pub(crate) layers: Vec<Arc<dyn Layer>>,
    /// The logical coordinate system (e.g., Cartesian, Polar).
    pub(crate) coord_system: CoordSystem,

    /// User-defined override to show/hide grid lines.
    /// If `None`, `theme.show_grid_lines` takes precedence.
    pub(crate) show_grid: Option<bool>,

    // --- Layout Overrides (The "Override" Pattern) ---
    /// Manual override for chart margins [top, right, bottom, left].
    /// If `None`, `theme.default_margins` will be used during layout resolution.
    pub(crate) top_margin: Option<f64>,
    pub(crate) right_margin: Option<f64>,
    pub(crate) bottom_margin: Option<f64>,
    pub(crate) left_margin: Option<f64>,

    // --- Axis & Scale Overrides (The "Brain") ---
    // These fields define how data is mapped and labeled, overriding automatic inference.
    /// User-defined range for the X-axis.
    pub(crate) x_domain: Option<ScaleDomain>,
    /// Explicit title for the X-axis (e.g., "Time", "GDP").
    pub(crate) x_label: Option<String>,
    /// Custom expansion/padding rules for the X-axis.
    pub(crate) x_expand: Option<Expansion>,
    /// Explicit ticks for the X-axis.
    pub(crate) x_ticks: Option<Vec<ExplicitTick>>,

    /// User-defined range for the Y-axis.
    pub(crate) y_domain: Option<ScaleDomain>,
    /// Explicit title for the Y-axis.
    pub(crate) y_label: Option<String>,
    /// Custom expansion/padding rules for the Y-axis.
    pub(crate) y_expand: Option<Expansion>,
    /// Explicit ticks for the Y-axis.
    pub(crate) y_ticks: Option<Vec<ExplicitTick>>,

    /// User-defined domain for the Color channel (legend).
    pub(crate) color_domain: Option<ScaleDomain>,
    /// Explicit title for the Color legend.
    pub(crate) color_label: Option<String>,
    pub(crate) color_expand: Option<Expansion>,

    pub(crate) shape_domain: Option<ScaleDomain>,
    pub(crate) shape_label: Option<String>,
    pub(crate) shape_expand: Option<Expansion>,

    pub(crate) size_domain: Option<ScaleDomain>,
    pub(crate) size_label: Option<String>,
    pub(crate) size_expand: Option<Expansion>,

    // --- Label Formatting Overrides ---
    /// Formatter for the X-axis tick labels.
    pub(crate) x_format: Option<LabelFormat>,
    /// Formatter for the Y-axis tick labels.
    pub(crate) y_format: Option<LabelFormat>,
    /// Formatter applied to every legend entry and colour-bar label.
    pub(crate) legend_format: Option<LabelFormat>,

    // --- Structural Modifiers ---
    /// Whether to swap the X and Y axes (common for horizontal bar charts).
    pub(crate) flipped: bool,

    // --- View-Level Overrides (how this view participates in a composition) ---
    //
    // These describe the *view*, not the data: which axis furniture it draws and
    // how much room it wants when it is placed next to other views. They live
    // here (and not on a `Mark`) because a mark shapes data while these shape a
    // page.
    /// `Some(false)` suppresses the x axis (spine, ticks, labels, title) and
    /// stops reserving room for it. `None` keeps the theme's behaviour.
    pub(crate) show_x_axis: Option<bool>,
    /// `Some(false)` suppresses the y axis, mirroring [`Self::show_x_axis`].
    pub(crate) show_y_axis: Option<bool>,
    /// Requested width when this view is a cell of a composition.
    pub(crate) width_spec: Option<crate::composition::TrackSize>,
    /// Requested height when this view is a cell of a composition.
    pub(crate) height_spec: Option<crate::composition::TrackSize>,
    /// A panel rectangle pinned by a composition (`bounds: flush`).
    ///
    /// When set, the layout stops solving "the panel is what the bands leave
    /// over" and stacks the bands around this rectangle instead, so neighbouring
    /// views can share one data rectangle even though their axis furniture
    /// differs.
    pub(crate) panel_override: Option<Rect>,

    // --- Polar Context Overrides ---
    // These override the defaults in `theme.polar_xxx` for specific chart needs.
    pub(crate) polar_start_angle: Option<f64>,
    pub(crate) polar_end_angle: Option<f64>,
    pub(crate) polar_inner_radius: Option<f64>,

    // Pixel-density factor for raster rendering. Defaults to 1.0, which makes
    // raster output exactly `width × height` as configured by `with_size`.
    // Values > 1.0 render the same layout at a higher pixel density (Retina /
    // print assets, terminal image fitting); they are not needed for
    // anti-aliasing, which the raster backend handles internally.
    pub(crate) scale_factor: f32,

    pub(crate) facet: Option<FacetSpec>,

    /// Thread budget for this view's computation. `None` inherits the page's
    /// budget; the root default is a single worker.
    pub(crate) threads: Option<crate::par::Threads>,
}

impl Default for LayeredChart {
    fn default() -> Self {
        Self::new()
    }
}

impl LayeredChart {
    /// Sets how many workers this view may use (`0` = all cores).
    ///
    /// Same semantics as [`Chart::with_threads`](crate::chart::Chart::with_threads).
    pub const fn with_threads(mut self, n: usize) -> Self {
        self.threads = Some(crate::par::Threads::from_count(n));
        self
    }

    pub fn new() -> Self {
        Self {
            width: 500,
            height: 400,

            theme: Theme::default(),
            title: None,
            description: None,

            layers: Vec::new(),
            coord_system: CoordSystem::default(),

            show_grid: None,

            top_margin: None,
            right_margin: None,
            bottom_margin: None,
            left_margin: None,

            // Initializing all overrides as None (defer to automatic inference)
            x_domain: None,
            x_label: None,
            x_expand: None,
            x_ticks: None,

            y_domain: None,
            y_label: None,
            y_expand: None,
            y_ticks: None,

            color_domain: None,
            color_label: None,
            color_expand: None,

            shape_domain: None,
            shape_label: None,
            shape_expand: None,

            size_domain: None,
            size_label: None,
            size_expand: None,

            x_format: None,
            y_format: None,
            legend_format: None,

            flipped: false,

            show_x_axis: None,
            show_y_axis: None,
            width_spec: None,
            height_spec: None,
            panel_override: None,

            polar_start_angle: None,
            polar_end_angle: None,
            polar_inner_radius: None,

            scale_factor: 1.0,

            facet: None,
            threads: None,
        }
    }

    /// Resolves the unified visual specification for a given channel across all layers.
    ///
    /// This method performs the critical "Scale Arbitration" process. It ensures that
    /// multiple layers can coexist on the same coordinate axis or aesthetic mapping.
    ///
    /// # The Resolution Pipeline:
    /// 1. **Discovery**: Iterates through all layers to find the common field and scale type.
    /// 2. **Constraint Check**: Validates that all layers agree on the mathematical interpretation (Scale).
    /// 3. **Consolidation**: Merges domains (min/max or unique labels) and expands requirements.
    /// 4. **Override**: Applies explicit user settings (highest priority).
    /// 5. **Finalization**: Applies smart defaults for edge cases (e.g., zero-range data).
    pub fn resolve_scale_spec(
        &self,
        channel: Channel,
    ) -> Result<Option<ResolvedSpec>, ChartonError> {
        self.resolve_scale_spec_from(channel, &self.layers)
    }

    /// Same as [`Self::resolve_scale_spec`], but consolidates only the given
    /// layers.
    ///
    /// A faceted chart with free scales uses this to train a scale from a single
    /// panel's layers, so each panel gets its own domain.
    pub fn resolve_scale_spec_from(
        &self,
        channel: Channel,
        layers: &[Arc<dyn Layer>],
    ) -> Result<Option<ResolvedSpec>, ChartonError> {
        // --- Accumulators for Data Inference ---
        let mut inferred_field: Option<String> = None;
        let mut inferred_label: Option<String> = None;
        let mut inferred_type: Option<Scale> = None;

        // Domain and numeric-position accumulators.
        let mut cont_min = f64::INFINITY;
        let mut cont_max = f64::NEG_INFINITY;
        let mut all_labels: Vec<String> = Vec::new();
        let mut temp_min: i64 = i64::MAX;
        let mut temp_max: i64 = i64::MIN;
        let mut pos_min = f64::INFINITY;
        let mut pos_max = f64::NEG_INFINITY;
        let mut has_positions = false;

        // Expansion accumulators (Finding the "Maximum Room" requested by layers)
        let mut max_mult = (0.0f64, 0.0f64);
        let mut max_add = (0.0f64, 0.0f64);
        let mut has_expansion_info = false;

        // Any layer asking for a reversed axis reverses the shared one.
        let mut reverse = false;

        // --- Step 1: Scan Layers ---
        for (i, layer) in layers.iter().enumerate() {
            let (field, current_type) = match (layer.get_field(channel), layer.get_scale(channel)) {
                (Some(f), Some(t)) => (f, t),
                _ => continue, // Layer does not participate in this channel
            };

            // Scale Type Consistency Check
            if let Some(ref existing_type) = inferred_type {
                if existing_type != &current_type {
                    return Err(ChartonError::Scale(format!(
                        "{:?} scale conflict: Layer 0 is {:?}, but layer {} is {:?}",
                        channel, existing_type, i, current_type
                    )));
                }
            } else {
                inferred_field = Some(field);
                inferred_type = Some(current_type);
            }

            // Prefer the first display label any participating layer set.
            if inferred_label.is_none() {
                inferred_label = layer.get_label(channel);
            }

            // Consolidate Domain Data
            match layer.get_data_bounds(channel)? {
                ScaleDomain::Continuous(min, max) => {
                    cont_min = cont_min.min(min);
                    cont_max = cont_max.max(max);
                }
                ScaleDomain::Discrete(labels) => {
                    for label in labels {
                        if !all_labels.contains(&label) {
                            all_labels.push(label);
                        }
                    }
                }
                ScaleDomain::DiscretePositions { labels, extent } => {
                    for label in labels {
                        if !all_labels.contains(&label) {
                            all_labels.push(label);
                        }
                    }
                    if extent.0.is_finite() && extent.1.is_finite() {
                        pos_min = pos_min.min(extent.0);
                        pos_max = pos_max.max(extent.1);
                        has_positions = true;
                    }
                }
                ScaleDomain::Temporal(min_ns, max_ns) => {
                    temp_min = temp_min.min(min_ns);
                    temp_max = temp_max.max(max_ns);
                }
            }

            // Consolidate Expansion Requirements
            if let Some(layer_expand) = layer.get_expand(channel) {
                max_mult.0 = max_mult.0.max(layer_expand.mult.0);
                max_mult.1 = max_mult.1.max(layer_expand.mult.1);
                max_add.0 = max_add.0.max(layer_expand.add.0);
                max_add.1 = max_add.1.max(layer_expand.add.1);
                has_expansion_info = true;
            }

            reverse |= layer.get_reverse(channel);
        }

        // --- Step 2: Retrieve User Overrides ---
        // Per-channel overrides, as (domain, expansion). Titles are applied by
        // the caller: axis titles come from `x_label`/`y_label`, and legend
        // titles from the aesthetic mapping.
        let (manual_domain, manual_expand) = match channel {
            Channel::X => (self.x_domain.clone(), self.x_expand),
            Channel::Y => (self.y_domain.clone(), self.y_expand),
            Channel::Color => (self.color_domain.clone(), self.color_expand),
            Channel::Shape => (self.shape_domain.clone(), self.shape_expand),
            Channel::Size => (self.size_domain.clone(), self.size_expand),
            Channel::Text | Channel::PathGroup => (None, None),
        };

        // --- Step 3: Final Reconciliation ---

        // A. Resolve Scale Type
        let scale_type = match (&inferred_type, &manual_domain) {
            (Some(t), _) => *t,
            (None, Some(d)) => match d {
                ScaleDomain::Discrete(_) | ScaleDomain::DiscretePositions { .. } => Scale::Discrete,
                ScaleDomain::Temporal(_, _) => Scale::Temporal,
                _ => Scale::Linear,
            },
            _ => return Ok(None), // No data and no override
        };

        // B. Resolve the data field
        let field = inferred_field.unwrap_or_else(|| format!("{:?}", channel));

        // C. Resolve Domain (Priority: Manual > Consolidated)
        let domain = if let Some(d) = manual_domain {
            d
        } else {
            match scale_type {
                Scale::Discrete => {
                    if all_labels.is_empty() {
                        return Ok(None);
                    }
                    if has_positions {
                        ScaleDomain::DiscretePositions {
                            labels: all_labels,
                            extent: (pos_min, pos_max),
                        }
                    } else {
                        ScaleDomain::Discrete(all_labels)
                    }
                }
                Scale::Temporal => {
                    if temp_min == i64::MAX || temp_max == i64::MIN {
                        return Ok(None);
                    }
                    ScaleDomain::Temporal(temp_min, temp_max)
                }
                _ => {
                    if cont_min.is_infinite() {
                        ScaleDomain::Continuous(0.0, 1.0)
                    } else {
                        // Zero-range Protection
                        let (mut min, mut max) = (cont_min, cont_max);
                        if (max - min).abs() < 1e-12 {
                            min -= 0.5;
                            max += 0.5;
                        }
                        ScaleDomain::Continuous(min, max)
                    }
                }
            }
        };

        // D. Resolve Expansion (Priority: Manual > Consolidated Max > Type Defaults)
        let expand = if let Some(me) = manual_expand {
            me
        } else if has_expansion_info {
            Expansion {
                mult: max_mult,
                add: max_add,
            }
        } else {
            // Expansion logic depends on both the Scale type and the target Channel.
            match channel {
                // Non-positional channels (Color, Size, Shape) map data points directly
                // to visual identities and typically require zero padding to maintain
                // mathematical limits (e.g., full color scale range).
                Channel::Color | Channel::Size | Channel::Shape => Expansion {
                    mult: (0.0, 0.0),
                    add: (0.0, 0.0),
                },
                // Positional channels (X, Y) require expansion to prevent marks
                // from clipping at the coordinate system boundaries.
                _ => match scale_type {
                    // Discrete scales use an additive constant (0.4) to provide
                    // consistent spacing for bars or categories within their slots.
                    Scale::Discrete => Expansion {
                        mult: (0.0, 0.0),
                        add: (0.4, 0.4),
                    },
                    // Continuous scales apply a 5% multiplicative factor by default
                    // to provide a visual buffer around data points.
                    _ => Expansion::default(),
                },
            }
        };

        // A reversed axis is just the trained domain flipped; the scale layer
        // already expands and ticks a reversed domain correctly.
        let domain = if reverse {
            reversed_domain(domain)?
        } else {
            domain
        };

        Ok(Some(ResolvedSpec {
            field,
            label: inferred_label,
            scale_type,
            domain,
            expand,
        }))
    }

    /// Builds a coordinate system from a pair of resolved positional scales.
    ///
    /// The scene builds one global coordinate system this way. A faceted chart
    /// with free scales builds one per panel, reusing the same coordinate
    /// settings (flip, polar parameters, ...) with the panel's own scales.
    fn build_coord(
        &self,
        x_scale: Arc<dyn crate::scale::ScaleTrait>,
        y_scale: Arc<dyn crate::scale::ScaleTrait>,
        x_title: String,
        y_title: String,
    ) -> Arc<dyn CoordinateTrait> {
        match self.coord_system {
            CoordSystem::Cartesian2D => Arc::new(crate::coordinate::cartesian::Cartesian2D::new(
                x_scale,
                y_scale,
                x_title,
                y_title,
                self.flipped,
            )),
            CoordSystem::Polar => {
                // Resolve parameters by prioritizing User Overrides > Theme Defaults.
                let start_angle = self
                    .polar_start_angle
                    .unwrap_or(self.theme.polar_start_angle);
                let end_angle = self.polar_end_angle.unwrap_or(self.theme.polar_end_angle);
                let inner_radius = self
                    .polar_inner_radius
                    .unwrap_or(self.theme.polar_inner_radius);

                let mut polar =
                    crate::coordinate::polar::Polar::new(x_scale, y_scale, x_title, y_title);
                polar.start_angle = start_angle;
                polar.end_angle = end_angle;
                polar.inner_radius = inner_radius;

                Arc::new(polar)
            }
            CoordSystem::Geo => Arc::new(crate::coordinate::geo::Geo::new(
                x_scale, y_scale, x_title, y_title,
            )),
        }
    }

    /// Extracts unique facet values from all layers for the configured facet specification.
    ///
    /// This method follows the same "Discovery" pattern as `resolve_scale_spec`:
    /// 1. Iterate through all layers to find the facet field
    /// 2. Merges unique values from all layers while preserving first-appearance order
    /// 3. Returns the values organized by field (Wrap: 1 field, Grid: 2 fields)
    ///
    /// # Arguments
    /// * `facet` - The user-configured facet specification
    ///
    /// # Returns
    /// * `Vec<Vec<String>>` - Unique values for each facet field
    ///   - Wrap: `vec![field_values]`
    ///   - Grid: `vec![row_values, col_values]`
    ///
    /// # Errors
    /// Returns `ChartonError::Data` if:
    /// - The facet field is not found in any layer
    /// - The facet field has no valid values.
    pub(crate) fn resolve_facet_factors(
        &self,
        facet: &FacetSpec,
    ) -> Result<Vec<Vec<String>>, ChartonError> {
        // 1. Extract field names from the facet specification
        let fields = facet.field_names();

        // 2. For each field, collect unique values from all layers
        let mut all_factors: Vec<Vec<String>> = Vec::with_capacity(fields.len());

        for &field in &fields {
            let mut values: Vec<String> = Vec::new();
            let mut seen = std::collections::HashSet::new();
            let mut field_found = false;

            // 3. Iterate through all layers to find this field
            for layer in &self.layers {
                let dataset = layer.get_dataset();

                // Check if this layer contains the facet field
                if let Ok(column) = dataset.column(field) {
                    field_found = true;
                    let unique_vals = column.unique_values();

                    // Merge unique values while preserving first-appearance order
                    for val in unique_vals {
                        if seen.insert(val.clone()) {
                            values.push(val);
                        }
                    }
                }
            }

            // 4. Validate that the field was found in at least one layer
            if !field_found {
                return Err(ChartonError::Data(format!(
                    "Facet field '{}' not found in any layer",
                    field
                )));
            }

            // 5. Validate that the field has at least one valid value
            if values.is_empty() {
                return Err(ChartonError::Data(format!(
                    "Facet field '{}' has no valid (non-null) values",
                    field
                )));
            }

            all_factors.push(values);
        }

        Ok(all_factors)
    }

    /// Computes the facet panels for the chart.
    ///
    /// This method orchestrates the complete faceting pipeline:
    /// 1. Resolves facet factors (unique values) from all layers
    /// 2. Converts the FacetSpec into a concrete Facet implementation
    /// 3. Computes the physical panel layout
    ///
    /// # Arguments
    /// * `container` - The total area available for all facets
    /// * `metrics` - The measured axis extents the grid turns into tracks
    ///
    /// # Returns
    /// * `Some(Vec<FacetPanel>)` if faceting is configured
    /// * `None` if no facet is configured
    pub(crate) fn compute_facet_panels(
        &self,
        container: &Rect,
        metrics: &FacetMetrics,
    ) -> Result<Option<Vec<FacetPanel>>, ChartonError> {
        // 1. Check if faceting is configured
        let facet_spec = match &self.facet {
            Some(spec) => spec,
            None => return Ok(None),
        };

        // 2. Resolve unique facet values from all layers
        let factors = self.resolve_facet_factors(facet_spec)?;

        // 3. Convert spec to concrete implementation
        let facet_impl = facet_spec.clone().into_facet();

        // 4. Compute the physical panels
        let panels = facet_impl.compute_panels(&factors, container, metrics, &self.theme);

        Ok(Some(panels))
    }

    /// Add a layer to the chart
    ///
    /// Adds a new chart layer to create a multi-layered visualization. Each layer can represent
    /// a different data series or chart type, allowing for complex composite visualizations like
    /// line charts overlaid on bar charts.
    ///
    /// Layers are rendered in the order they are added, with the first layer at the bottom
    /// and subsequent layers stacked on top.
    ///
    /// # Arguments
    ///
    /// * `layer` - A Chart instance representing the layer to be added
    ///
    /// # Returns
    ///
    /// Returns the LayeredChart instance for method chaining
    ///
    /// # Example
    ///
    /// ```rust,ignore
    /// use charton::prelude::*;
    /// use polars::prelude::*;
    ///
    /// let df1 = df!["x" => [1, 2, 3], "y" => [10, 20, 30]]?;
    /// let df2 = df!["x" => [1, 2, 3], "y" => [5, 15, 25]]?;
    ///
    /// let base_layer = Chart::<MarkBar>::build(&df1)?
    ///     .mark_bar()?
    ///     .encode(x("x"), y("y"))?;
    ///
    /// let overlay_layer = Chart::<MarkLine>::build(&df2)?
    ///     .mark_line()?
    ///     .encode(x("x"), y("y"))?;
    ///
    /// let chart = LayeredChart::new()
    ///     .add_layer(base_layer)
    ///     .add_layer(overlay_layer);
    /// ```
    pub(crate) fn add_layer<T: crate::mark::Mark + 'static>(mut self, layer: Chart<T>) -> Self
    where
        Chart<T>: Layer,
    {
        // Check if the layer has data before adding it
        if layer.data.height() > 0 {
            self.layers.push(Arc::new(layer));
        }
        // If layer is empty, silently ignore it
        self
    }

    /// Consolidates all metadata, data domains, and physical constraints into a final rendering Scene.
    ///
    /// This implementation follows the "Industrial Defense" pipeline:
    /// 1. **Aesthetic Resolution**: Consolidates Color, Shape, and Size scales using unified specs.
    /// 2. **Coordinate Resolution**: Resolves X and Y scales and constructs the Coordinate system.
    /// 3. **Guide Generation**: Collects legend specifications based on merged fields.
    /// 4. **Layout Measurement**: Calculates the physical pixel Rect for the plot panel.
    ///
    /// The output is the "Final Blueprint" required to begin the actual drawing phase.
    /// Resolves this view's scene: where its parts land, and what they say.
    ///
    /// The one place a chart decides its own geometry, shared by the renderer and
    /// by the composition layer (which reads it through
    /// [`ViewMetrics`](crate::composition::view::ViewMetrics)). Measuring and
    /// drawing therefore cannot disagree.
    pub(crate) fn resolve_scene(&self) -> Result<ResolvedScene, ChartonError> {
        // --- STEP 1: RESOLVE GLOBAL AESTHETIC MAPPINGS ---
        // We resolve non-positional encodings (Color, Shape, Size) across all layers.

        // Legends read from the aesthetic scales (color/shape/size), so the legend
        // format is attached here. Only `Tick::label` is rewritten; normalisation
        // and the visual mappers are forwarded unchanged, so marks are unaffected.
        let legend_format = self.legend_format.as_ref();

        let color_mapping = if let Some(spec) = self.resolve_scale_spec(Channel::Color)? {
            // When the merged discrete domain ends with the reserved missing
            // category, mark that slot so the mapper paints it neutral grey.
            let na_index = spec
                .domain
                .discrete_labels()
                .filter(|labels| {
                    labels.last().map(String::as_str) == Some(crate::core::data::MISSING_CATEGORY)
                })
                .map(|labels| labels.len() - 1);
            let mapper = VisualMapper::new_color_default(&spec.scale_type, &self.theme)
                .with_na_index(na_index);
            let scale_impl = create_scale(
                &spec.scale_type,
                spec.domain,
                spec.expand,
                Some(mapper.clone()),
            )?;
            Some(AestheticMapping {
                field: spec.field,
                title: self.color_label.clone().or(spec.label),
                scale_impl: crate::scale::formatter::format_scale(scale_impl, legend_format),
            })
        } else {
            None
        };

        let shape_mapping = if let Some(spec) = self.resolve_scale_spec(Channel::Shape)? {
            let mapper = VisualMapper::new_shape_default();
            let scale_impl = create_scale(
                &spec.scale_type,
                spec.domain,
                spec.expand,
                Some(mapper.clone()),
            )?;
            Some(AestheticMapping {
                field: spec.field,
                title: self.shape_label.clone().or(spec.label),
                scale_impl: crate::scale::formatter::format_scale(scale_impl, legend_format),
            })
        } else {
            None
        };

        let size_mapping = if let Some(spec) = self.resolve_scale_spec(Channel::Size)? {
            let mapper = VisualMapper::new_size_default(2.0, 9.0);
            let scale_impl = create_scale(
                &spec.scale_type,
                spec.domain,
                spec.expand,
                Some(mapper.clone()),
            )?;
            Some(AestheticMapping {
                field: spec.field,
                title: self.size_label.clone().or(spec.label),
                scale_impl: crate::scale::formatter::format_scale(scale_impl, legend_format),
            })
        } else {
            None
        };

        let aesthetics = GlobalAesthetics::new(color_mapping, shape_mapping, size_mapping);

        // Create the global ChartSpec (Blueprint) early so it can be used for measurement.
        let chart_spec = ChartSpec {
            aesthetics: &aesthetics,
            theme: &self.theme,
        };

        // --- STEP 2: RESOLVE COORDINATE SCALES (X & Y) ---
        let x_spec = self.resolve_scale_spec(Channel::X)?.unwrap();
        let y_spec = self.resolve_scale_spec(Channel::Y)?.unwrap();

        let x_scale = create_scale(&x_spec.scale_type, x_spec.domain, x_spec.expand, None)?;
        let y_scale = create_scale(&y_spec.scale_type, y_spec.domain, y_spec.expand, None)?;
        // Axis formats decorate the positional scales. The tick renderer, the grid,
        // the polar/geo axis renderers and the layout measurement all read the axis
        // through these scales, so they share the same formatted labels and the
        // reserved space matches the drawn text.
        let x_scale = crate::scale::formatter::format_scale(x_scale, self.x_format.as_ref());
        let y_scale = crate::scale::formatter::format_scale(y_scale, self.y_format.as_ref());

        // Axis titles prefer an explicit chart label, then the channel's display
        // label, then the data field name.
        let x_title = self
            .x_label
            .clone()
            .or_else(|| x_spec.label.clone())
            .unwrap_or_else(|| x_spec.field.clone());
        let y_title = self
            .y_label
            .clone()
            .or_else(|| y_spec.label.clone())
            .unwrap_or_else(|| y_spec.field.clone());

        let final_coord = self.build_coord(x_scale, y_scale, x_title.clone(), y_title.clone());

        // --- STEP 3: GUIDE GENERATION ---
        let guide_specs = crate::core::guide::GuideManager::collect_guides(&aesthetics);

        // --- STEP 4: PHYSICAL MEASUREMENT (LAYOUT ENGINE) ---
        //
        // Three quantities depend on one another:
        //   * the plot panel is whatever is left after the title, the legend and
        //     the axes have taken their share,
        //   * the axes depend on the panel (their labels are measured against it),
        //   * the legend depends on the panel (it wraps to match the panel's length).
        //
        // The cycle is broken by measuring a few times in a row: every pass
        // uses the reservations left by the previous one, and the loop stops as
        // soon as the reservations and the axis depths stop changing. Usually
        // that happens after two or three passes. `LAYOUT_PASSES` is a hard cap,
        // not a promise that the sizes settle: tick counts and legend wrapping
        // jump in whole steps, so a rare combination can keep flip-flopping, and
        // the cap is what ends it. Whichever pass the loop ends on, the final
        // plan and the reservation it was fitted into come from that same pass,
        // so the two always agree.
        const LAYOUT_PASSES: usize = 4;

        let w = self.width as f64;
        let h = self.height as f64;

        let top_margin = self.top_margin.unwrap_or(self.theme.top_margin) * h;
        let right_margin = self.right_margin.unwrap_or(self.theme.right_margin) * w;
        let bottom_margin = self.bottom_margin.unwrap_or(self.theme.bottom_margin) * h;
        let left_margin = self.left_margin.unwrap_or(self.theme.left_margin) * w;

        // Canvas area left once the border margins are removed.
        let border_plot_w = w - left_margin - right_margin;
        let border_plot_h = h - top_margin - bottom_margin;

        let direction = crate::core::flow::Direction::for_legend(self.theme.legend_position);
        // Who draws an axis, and therefore who reserves room for it? A view can
        // switch one side off, and a hidden side reserves nothing -- that is what
        // lets a marginal strip use its whole cell as the data rectangle.
        let wants_x_axis = self.show_x_axis.unwrap_or(true);
        let wants_y_axis = self.show_y_axis.unwrap_or(true);
        let wants_axes = self.theme.show_axes
            && self.layers.iter().any(|l| l.requires_axes())
            && (wants_x_axis || wants_y_axis);
        // Who owns the axis space?
        //
        // A single chart owns it on the outer border: the panel is shrunk from
        // the left/bottom and the axes live in the gap. A faceted chart cannot do
        // that, because its axes live *inside* the grid, on specific columns and
        // rows -- reserving them on the border as well is exactly the double
        // reservation that leaves a dead band at the left and bottom edges. So
        // the measured extents are still computed below (the grid needs their
        // size), but they are only added to the border when `!is_faceted`.
        let is_faceted = self.facet.is_some();

        // The area inside the outer margins. Everything the chart needs to show
        // besides the data itself is stacked around the panel inside this area.
        let content = Rect::new(left_margin, top_margin, border_plot_w, border_plot_h);

        let mut axis_box = crate::core::layout::AxisLayoutConstraints::default();
        let mut legend_plan =
            crate::core::layout::LegendLayoutPlan::empty(self.theme.legend_position);
        let mut reservations = crate::core::layout::Reservations::default();
        let mut bands = crate::core::layout::Bands::default();

        for _ in 0..LAYOUT_PASSES {
            // The panel as it stands with the bands measured so far. The axes
            // and the legend are measured against this rectangle, because
            // reserving space for them is exactly what the measuring is about.
            //
            // A composition may have pinned the panel already (`bounds: flush`):
            // the cell then keeps the data rectangle its neighbours share and
            // only the bands around it are solved. The measurement below uses
            // that same rectangle, so tick density matches the drawn panel.
            let panel_guess = match self.panel_override {
                Some(rect) => rect,
                None => crate::core::layout::LayoutEngine::panel_from(
                    content,
                    &reservations,
                    self.theme.min_panel_size,
                ),
            };

            let new_axis_box = if wants_axes {
                let measured = crate::core::layout::LayoutEngine::calculate_axis_constraints(
                    &PanelContext::new(&chart_spec, final_coord.clone(), panel_guess),
                    &self.theme,
                    self.x_ticks.as_deref(),
                    self.y_ticks.as_deref(),
                );
                // A hidden axis reserves no depth. This is the only place that
                // decides it, so the reserved band and the drawn axis agree.
                crate::core::layout::AxisLayoutConstraints {
                    bottom: if wants_x_axis { measured.bottom } else { 0.0 },
                    left: if wants_y_axis { measured.left } else { 0.0 },
                }
            } else {
                crate::core::layout::AxisLayoutConstraints::default()
            };

            // The legend wraps against the panel it sits next to. The panel
            // guess already has the axes and everything else taken out of it,
            // so it is exactly the rectangle the legend will border.
            let legend_budget = direction
                .measure(panel_guess.width, panel_guess.height)
                .main;

            let new_plan = if self.theme.show_legend {
                crate::core::layout::LayoutEngine::pack_guides(
                    &guide_specs,
                    self.theme.legend_position,
                    legend_budget,
                    &self.theme,
                )
            } else {
                crate::core::layout::LegendLayoutPlan::empty(self.theme.legend_position)
            };

            // A chart that drew no guide has no legend strip: reserving its gap
            // anyway would leave a dead band the width of `legend_margin` on the
            // edge the legend would have used.
            let has_legend = self.theme.show_legend && !new_plan.blocks.is_empty();
            let new_bands = crate::core::layout::LayoutEngine::build_bands(
                &self.theme,
                self.title.is_some(),
                has_legend,
                self.theme.legend_position,
                crate::core::layout::LayoutEngine::legend_thickness(&new_plan, w, h, &self.theme),
                &new_axis_box,
                !is_faceted,
            );
            let new_reservations = crate::core::layout::Reservations::of(&new_bands);

            let settled = new_reservations == reservations && new_axis_box == axis_box;
            reservations = new_reservations;
            axis_box = new_axis_box;
            legend_plan = new_plan;
            bands = new_bands;
            if settled {
                break;
            }
        }

        // --- STEP 5: FINAL PANEL RESOLUTION ---
        //
        // The band sizes have settled, so now they are turned into rectangles.
        // The panel is whatever the bands leave in the middle. For a faceted
        // chart the axes are not bands at all: the panel spans the whole grid
        // and the facet layout carves the axis tracks out of it, so the measured
        // extents are forwarded as `FacetMetrics` instead.
        //
        // A pinned panel skips the first half of that (the panel is given) and
        // keeps the second (the bands stack outwards from it), so a cell can land
        // on a shared data rectangle without giving up its own axis furniture.
        let layout = match self.panel_override {
            Some(panel) => crate::core::layout::LayoutEngine::arrange_from_panel(
                panel,
                content,
                &bands,
                self.theme.title_frame,
            ),
            None => crate::core::layout::LayoutEngine::arrange(
                content,
                &bands,
                self.theme.title_frame,
                self.theme.min_panel_size,
            ),
        };

        Ok(ResolvedScene {
            coord: final_coord,
            panel: layout.panel,
            title_rect: layout.title,
            legend_rect: layout.legend,
            aesthetics,
            guides: guide_specs,
            legend_plan,
            axis_constraints: axis_box,
        })
    }

    /// This view prepared to be drawn inside a `width` × `height` cell.
    ///
    /// Two things change, and they are the only two a cell is allowed to impose:
    ///
    /// * **its size is the cell's.** A chart is normally protected by a minimum
    ///   panel size, so that a cramped canvas still leaves readable axes. Inside a
    ///   cell that floor is wrong: a 60px strip asked for 60px and must get 60px,
    ///   not the 100px minimum a standalone chart enforces.
    /// * **it keeps its own legend** unless the page draws it instead
    ///   (`show_legend`), which is how a hoisted legend avoids being drawn twice.
    ///
    /// Everything else — scales, theme, marks — is untouched.
    pub(crate) fn for_cell(&self, width: u32, height: u32, show_legend: bool) -> Self {
        let mut sized = self.clone();
        sized.width = width.max(1);
        sized.height = height.max(1);
        sized.theme = sized
            .theme
            .with_min_panel_size(1.0)
            .with_show_legend(show_legend && self.theme.show_legend);
        sized
    }

    /// Draws the chart title in the strip of space the layout set aside for it.
    ///
    /// The title always goes in that one strip, whatever else the chart shows.
    /// Where it sits inside the strip comes from the theme's title anchor, and
    /// the strip is as wide as the frame chosen for the title, not as the text
    /// itself. That is what keeps the title clear of a legend at the top, and
    /// lets it line up with either the data area or the whole figure.
    fn render_title<B: RenderBackend>(
        &self,
        backend: &mut B,
        title_rect: Option<Rect>,
    ) -> Result<(), ChartonError> {
        // Nothing to draw when the chart has no title or no strip was set aside.
        let (Some(title_text), Some(rect)) = (&self.title, title_rect) else {
            return Ok(());
        };

        // The strip already has the right width for the chosen frame, so the
        // anchor only has to choose one of its sides or its middle.
        let (x, text_anchor) = match self.theme.title_anchor {
            TitleAnchor::Start => (rect.x, "start"),
            TitleAnchor::Middle => (rect.x + rect.width / 2.0, "middle"),
            TitleAnchor::End => (rect.x + rect.width, "end"),
        };
        let center_y = rect.y + rect.height / 2.0;

        let config = TextConfig {
            x: x as Precision,
            y: center_y as Precision,
            text: title_text.clone(),
            font_size: self.theme.title_size as Precision,
            font_family: self.theme.title_family.clone(),
            color: self.theme.title_color,
            text_anchor: text_anchor.to_string(),
            dominant_baseline: "middle".into(),
            font_weight: "bold".to_string(),
            font_style: "normal".to_string(),
            opacity: 1.0,
            angle: 0.0,
        };

        backend.begin_group(&Group::new(Role::Title));
        backend.draw_text(config)?;
        backend.end_group();

        Ok(())
    }

    /// Renders the entire layered chart to the provided backend.
    ///
    /// This implementation uses a unified rendering pipeline where:
    /// - Non-faceted charts are treated as a single-panel facet
    /// - Faceted charts render multiple panels with the same core logic
    pub fn render<B: RenderBackend>(&mut self, backend: &mut B) -> Result<(), ChartonError> {
        // The view's worker budget covers the whole render phase.
        let _par = crate::par::enter_scope(self.threads);

        // 0. Guard: Ensure there's something to render.
        if self.layers.is_empty() {
            return Ok(());
        }

        // --- STEP 1: SCENE RESOLUTION ---
        let scene = self.resolve_scene()?;
        let coord = scene.coord;
        let panel = scene.panel;
        let title_rect = scene.title_rect;
        let legend_rect = scene.legend_rect;
        let aesthetics = scene.aesthetics;
        let guide_specs = scene.guides;
        let legend_plan = scene.legend_plan;

        // A chart with no facets never re-runs a statistic per panel, so each
        // layer's pre-statistic snapshot is pure memory. Scale training is done
        // (it only reads the post-statistic data), so drop the snapshots before
        // drawing. This matters for charts kept alive across frames (a GUI
        // canvas, for example); a one-shot `save` frees them on drop.
        if self.facet.is_none() {
            for layer in self.layers.iter_mut() {
                *layer = layer.without_source_data();
            }
        }

        // --- STEP 2: GLOBAL SPECIFICATION SETUP ---
        let spec = ChartSpec {
            aesthetics: &aesthetics,
            theme: &self.theme,
        };

        // --- STEP 3: LAYER SYNCHRONIZATION (The "Back-fill") ---
        for layer in self.layers.iter() {
            layer.inject_resolved_scales(coord.clone(), &aesthetics);
        }

        // --- STEP 4: FACET PARTITIONS ---
        // Split every layer by the facet fields once, then reuse the result for
        // all panels: each panel looks its own rows up in the partition. A layer
        // that cannot be partitioned (e.g. an annotation) yields `None` and is
        // drawn unchanged on every panel.
        let facet_fields: Vec<&str> = self
            .facet
            .as_ref()
            .map(FacetSpec::field_names)
            .unwrap_or_default();
        let facet_partitions: Vec<Option<FacetPartition>> = if facet_fields.is_empty() {
            vec![None; self.layers.len()]
        } else {
            self.layers
                .iter()
                .map(|layer| layer.facet_partition(&facet_fields))
                .collect::<Result<Vec<_>, _>>()?
        };

        // --- STEP 5: RESOLVE PANELS ---
        //
        // Free scales (Free / FreeX / FreeY) train a positional scale inside each
        // panel, and their axis tracks are sized per column/row. The layout needs
        // a first pass to learn the panel cells before those axes can be
        // measured, so free charts run the layout twice.
        let strategy = self
            .facet
            .as_ref()
            .map(|spec| spec.clone().into_facet().strategy())
            .unwrap_or(FacetStrategy::Fixed);
        let free_x = matches!(strategy, FacetStrategy::Free | FacetStrategy::FreeX);
        let free_y = matches!(strategy, FacetStrategy::Free | FacetStrategy::FreeY);
        let wants_x_axis = self.show_x_axis.unwrap_or(true);
        let wants_y_axis = self.show_y_axis.unwrap_or(true);
        let wants_axes = self.theme.show_axes
            && self.layers.iter().any(|l| l.requires_axes())
            && (wants_x_axis || wants_y_axis);

        // Provisional layout with one shared axis size.
        let uniform_metrics = FacetMetrics {
            axis_left: scene.axis_constraints.left,
            axis_bottom: scene.axis_constraints.bottom,
            per_column_left: Vec::new(),
            per_row_bottom: Vec::new(),
        };
        let mut panels = self.resolve_panels(&panel, &uniform_metrics)?;

        // A panel's coordinate system does not depend on its rectangle, so the
        // materialised layers and their scales survive the second layout pass.
        type PanelCache = Vec<(Vec<Arc<dyn Layer>>, Arc<dyn CoordinateTrait>)>;
        let mut panel_cache: Option<PanelCache> = None;

        if (free_x || free_y) && panels.len() > 1 {
            let cols = panels.iter().map(|p| p.info.col).max().unwrap_or(0) + 1;
            let rows = panels.iter().map(|p| p.info.row).max().unwrap_or(0) + 1;
            let mut per_column_left = vec![0.0_f64; cols];
            let mut per_row_bottom = vec![0.0_f64; rows];
            let mut cache = Vec::with_capacity(panels.len());

            for p in &panels {
                let layers = self.effective_layers_for_panel(p, &facet_partitions)?;
                let panel_coord = self.build_panel_coord(&layers, &coord, free_x, free_y)?;
                for layer in &layers {
                    layer.inject_resolved_scales(panel_coord.clone(), &aesthetics);
                }

                if wants_axes {
                    // Measure this panel's axes against its provisional size.
                    let measured = crate::core::layout::LayoutEngine::calculate_axis_constraints(
                        &PanelContext::new(&spec, panel_coord.clone(), p.rect),
                        &self.theme,
                        self.x_ticks.as_deref(),
                        self.y_ticks.as_deref(),
                    );
                    if p.info.show_y_axis && wants_y_axis {
                        per_column_left[p.info.col] =
                            per_column_left[p.info.col].max(measured.left);
                    }
                    if p.info.show_x_axis && wants_x_axis {
                        per_row_bottom[p.info.row] =
                            per_row_bottom[p.info.row].max(measured.bottom);
                    }
                }

                cache.push((layers, panel_coord));
            }

            // Rebuild the grid with one axis track per column and per row.
            let measured_metrics = FacetMetrics {
                axis_left: scene.axis_constraints.left,
                axis_bottom: scene.axis_constraints.bottom,
                per_column_left,
                per_row_bottom,
            };
            panels = self.resolve_panels(&panel, &measured_metrics)?;
            panel_cache = Some(cache);
        }

        let should_show_grid = self
            .show_grid
            .unwrap_or(self.theme.show_grid || panels.len() > 1);

        // --- STEP 6: RENDER TITLE (once, centered over the entire chart) ---
        self.render_title(backend, title_rect)?;

        // --- STEP 7: RENDER ALL PANELS ---
        for (index, p) in panels.iter().enumerate() {
            let (effective_layers, panel_coord) = match &panel_cache {
                Some(cache) => cache[index].clone(),
                None => {
                    // Materialise this panel's layers: the facet subset, with
                    // each layer's statistic re-run on those rows.
                    let layers = self.effective_layers_for_panel(p, &facet_partitions)?;
                    let panel_coord = if free_x || free_y {
                        self.build_panel_coord(&layers, &coord, free_x, free_y)?
                    } else {
                        coord.clone()
                    };
                    for layer in &layers {
                        layer.inject_resolved_scales(panel_coord.clone(), &aesthetics);
                    }
                    (layers, panel_coord)
                }
            };

            self.render_single_panel(
                backend,
                p,
                &spec,
                &panel_coord,
                should_show_grid,
                &effective_layers,
            )?;
        }

        // --- STEP 8: RENDER UNIFIED LEGENDS (once, after all panels) ---
        if self.theme.show_legend
            && let Some(legend_rect) = legend_rect
        {
            let legend_ctx = PanelContext::new(&spec, coord.clone(), panel);
            // A legend may use the whole open area on its side of the panel, so
            // a label that comes out a few pixels wider than expected is still
            // drawn in full. It can never reach the plot itself.
            let band = crate::core::layout::LayoutEngine::legend_band(
                self.theme.legend_position,
                &panel,
                self.width as f64,
                self.height as f64,
            );
            crate::render::legend_renderer::LegendRenderer::render_legend(
                backend,
                &guide_specs,
                &legend_plan,
                &self.theme,
                &legend_ctx,
                &legend_rect,
                &band,
            )?;
        }

        Ok(())
    }

    /// Resolves the list of panels to render.
    ///
    /// Non-faceted charts return a single panel with empty header and no facet values.
    /// Faceted charts return the panels computed from the facet specification.
    fn resolve_panels(
        &self,
        main_panel: &Rect,
        metrics: &FacetMetrics,
    ) -> Result<Vec<FacetPanel>, ChartonError> {
        if let Some(panels) = self.compute_facet_panels(main_panel, metrics)? {
            return Ok(panels);
        }

        // Non-faceted: single panel with no header
        Ok(vec![FacetPanel {
            rect: *main_panel,
            header_rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            info: FacetPanelInfo {
                row: 0,
                col: 0,
                total_rows: 1,
                total_cols: 1,
                label: String::new(),
                row_label: String::new(),
                col_label: String::new(),
                facet_filter: Vec::new(),
                show_x_axis: true,
                show_y_axis: true,
            },
        }])
    }

    /// Renders a single panel (either a facet panel or the main panel).
    ///
    /// This is the unified rendering core that handles both faceted and
    /// non-faceted charts with identical logic.
    /// Materialises one panel's layers: each layer is subset to the panel's rows
    /// and its statistic is re-run on that subset.
    fn effective_layers_for_panel(
        &self,
        panel: &FacetPanel,
        facet_partitions: &[Option<FacetPartition>],
    ) -> Result<Vec<Arc<dyn Layer>>, ChartonError> {
        let empty: [usize; 0] = [];
        let mut layers = Vec::with_capacity(self.layers.len());

        for (layer, partition) in self.layers.iter().zip(facet_partitions.iter()) {
            let effective = match partition {
                Some(partition) => {
                    let rows = partition
                        .row_indices(&panel.info.facet_filter)
                        .unwrap_or(&empty);
                    match layer.subset_rows(rows)? {
                        Some(subset) => subset,
                        None => layer.clone(),
                    }
                }
                // A layer without a partition (e.g. an annotation) is drawn
                // unchanged on every panel.
                None => layer.clone(),
            };
            layers.push(effective);
        }

        Ok(layers)
    }

    /// Builds the coordinate system for one panel under free scales.
    ///
    /// Only the channels allowed to vary are rebuilt from the panel's layers;
    /// the others reuse the global scale, which is what `FreeX` / `FreeY` mean.
    fn build_panel_coord(
        &self,
        layers: &[Arc<dyn Layer>],
        global: &Arc<dyn CoordinateTrait>,
        free_x: bool,
        free_y: bool,
    ) -> Result<Arc<dyn CoordinateTrait>, ChartonError> {
        let x_scale = if free_x {
            self.panel_scale(Channel::X, layers)?
                .unwrap_or_else(|| global.get_x_arc())
        } else {
            global.get_x_arc()
        };

        let y_scale = if free_y {
            self.panel_scale(Channel::Y, layers)?
                .unwrap_or_else(|| global.get_y_arc())
        } else {
            global.get_y_arc()
        };

        Ok(self.build_coord(
            x_scale,
            y_scale,
            global.get_x_label().to_string(),
            global.get_y_label().to_string(),
        ))
    }

    /// Trains one positional scale from a panel's layers.
    ///
    /// Returns `None` when the panel has no data for that channel, so the caller
    /// can fall back to the global scale.
    fn panel_scale(
        &self,
        channel: Channel,
        layers: &[Arc<dyn Layer>],
    ) -> Result<Option<Arc<dyn crate::scale::ScaleTrait>>, ChartonError> {
        let Some(spec) = self.resolve_scale_spec_from(channel, layers)? else {
            return Ok(None);
        };

        let scale = create_scale(&spec.scale_type, spec.domain, spec.expand, None)?;
        let format = match channel {
            Channel::X => self.x_format.as_ref(),
            Channel::Y => self.y_format.as_ref(),
            _ => None,
        };

        Ok(Some(crate::scale::formatter::format_scale(scale, format)))
    }

    fn render_single_panel<B: RenderBackend>(
        &self,
        backend: &mut B,
        panel: &FacetPanel,
        spec: &ChartSpec<'_>,
        coord: &Arc<dyn CoordinateTrait>,
        should_show_grid: bool,
        effective_layers: &[Arc<dyn Layer>],
    ) -> Result<(), ChartonError> {
        // 1. Create a localized panel context
        let panel_ctx = PanelContext::new(spec, coord.clone(), panel.rect);

        // 2. Render panel header (only if label is non-empty, i.e., facet panel)
        if !panel.info.label.is_empty() {
            self.render_facet_header(backend, panel.header_rect, panel.rect, &panel.info.label)?;
        }

        // 3. Render grid lines when enabled, including the multi-panel default.
        //    The grid only restates the tick positions, so it is a decorative
        //    scope: a stylesheet can hide or fade it as a whole.
        if should_show_grid {
            backend.begin_group(&Group::new(Role::Grid));
            coord.render_grid_lines(
                backend,
                &self.theme,
                &panel.rect,
                self.x_ticks.as_deref(),
                self.y_ticks.as_deref(),
            )?;
            backend.end_group();
        }

        // 4. Render marks. The plot group owns the clip rectangle (so the marks
        //    cannot spill into the axis bands) and every layer gets its own
        //    scope inside it, carrying the layer index and the mark type. The
        //    caller already materialised this panel's layers (facet subset plus
        //    the per-panel statistic).
        backend.begin_group(&Group::new(Role::Plot).clip(panel.rect));
        for (index, layer) in effective_layers.iter().enumerate() {
            backend.begin_group(&Group::new(Role::Mark).layer(index).mark(layer.mark_type()));
            layer.render_marks(backend, &panel_ctx)?;
            backend.end_group();
        }
        backend.end_group();

        // 5. Render axes (if enabled and needed)
        if self.theme.show_axes && self.layers.iter().any(|l| l.requires_axes()) {
            coord.render_axes(
                backend,
                &self.theme,
                &panel.rect,
                self.x_ticks.as_deref(),
                self.y_ticks.as_deref(),
                crate::coordinate::AxisVisibility {
                    // Two independent reasons to hide an axis meet here: the
                    // facet strategy (one axis per column/row of a grid) and the
                    // view's own switch (a marginal strip). Either one hides it.
                    show_x: panel.info.show_x_axis && self.show_x_axis.unwrap_or(true),
                    show_y: panel.info.show_y_axis && self.show_y_axis.unwrap_or(true),
                },
            )?;
        }

        Ok(())
    }

    /// Renders the facet panel header (strip label).
    ///
    /// This draws the category label at the top of each facet panel,
    /// helping users identify which data subset is shown in each panel.
    ///
    /// # Arguments
    /// * `backend` - The rendering backend
    /// * `header` - The physical rectangle for the header strip
    /// * `plot` - The panel's physical plotting rectangle
    /// * `label` - The text label to display
    fn render_facet_header<B: RenderBackend>(
        &self,
        backend: &mut B,
        header: Rect,
        plot: Rect,
        label: &str,
    ) -> Result<(), ChartonError> {
        // Draw header text
        let config = TextConfig {
            x: (plot.x + plot.width / 2.0) as Precision,
            y: (header.y + header.height / 2.0) as Precision,
            text: label.to_string(),
            font_size: self.theme.facet_label_size as Precision,
            font_family: self.theme.title_family.clone(),
            color: self.theme.facet_label_color,
            text_anchor: "middle".to_string(),
            dominant_baseline: "middle".into(),
            font_weight: "bold".to_string(),
            font_style: "normal".to_string(),
            opacity: 1.0,
            angle: 0.0,
        };

        backend.begin_group(&Group::new(Role::FacetLabel));
        backend.draw_text(config)?;
        backend.end_group();

        Ok(())
    }

    /// Generates and returns the SVG representation of the chart.
    ///
    /// This is shorthand for `to_svg_with(&SvgOptions::default())`: the same
    /// document that carries semantic groups, the accessible name, the shared
    /// `<defs>` block and the drawn scene. The chart is cloned to run the
    /// stateful training phase (syncing scales and aesthetics) without mutating
    /// this instance.
    ///
    /// Use [`LayeredChart::to_svg_with`] to switch the accessibility mode, add
    /// custom `<defs>`, or fix the id namespace.
    pub fn to_svg(&self) -> Result<String, ChartonError> {
        self.to_svg_with(&SvgOptions::default())
    }

    /// Generates the SVG representation of the chart with explicit [`SvgOptions`].
    ///
    /// `options` only decides how the document is serialised, never how it
    /// looks: the same chart rendered with different options is visually
    /// identical, but one document may carry semantic classes, accessibility
    /// metadata, custom `<defs>`, or a different id namespace.
    pub fn to_svg_with(&self, options: &SvgOptions) -> Result<String, ChartonError> {
        let mut chart_instance = self.clone();

        SvgDocument {
            width: self.width,
            height: self.height,
            title: self.title.as_deref(),
            description: self.description.as_deref(),
            options,
        }
        .render(|backend| {
            // The canvas fill is decoration: it carries no information that the
            // marks below it do not already carry.
            backend.begin_group(&Group::new(Role::Background));
            backend.draw_rect(RectConfig {
                x: 0.0,
                y: 0.0,
                width: self.width as Precision,
                height: self.height as Precision,
                fill: self.theme.background_color,
                stroke: SingleColor::literal("none"),
                stroke_width: 0.0,
                opacity: 1.0,
            });
            backend.end_group();

            chart_instance.render(backend)
        })
    }

    /// Generates and returns the PDF representation of the chart.
    ///
    /// This is shorthand for `to_pdf_with(&PdfOptions::default())`: a tagged
    /// document, compressed. Drawing goes straight into the PDF page, so the
    /// same layout and colors that produce the SVG and raster output are used
    /// here as well; the chart is cloned so the stateful training phase does not
    /// modify the original instance.
    ///
    /// Use [`LayeredChart::to_pdf_with`] to turn tagging off or to write an
    /// inspectable file.
    #[cfg(feature = "pdf")]
    pub fn to_pdf(&self) -> Result<Vec<u8>, ChartonError> {
        self.to_pdf_with(&PdfOptions::default())
    }

    /// Generates the PDF with explicit [`PdfOptions`].
    ///
    /// The options decide whether the page is tagged and whether it is written
    /// in an inspectable form; they never change the picture.
    #[cfg(feature = "pdf")]
    pub fn to_pdf_with(&self, options: &PdfOptions) -> Result<Vec<u8>, ChartonError> {
        let mut chart_instance = self.clone();

        PdfDocument {
            width: self.width,
            height: self.height,
            title: self.title.as_deref(),
            description: self.description.as_deref(),
            options,
        }
        .render(|backend| {
            // The canvas fill is decoration; the tagged document marks it as an
            // artifact.
            backend.begin_group(&Group::new(Role::Background));
            backend.draw_rect(RectConfig {
                x: 0.0,
                y: 0.0,
                width: self.width as Precision,
                height: self.height as Precision,
                fill: self.theme.background_color,
                stroke: SingleColor::literal("none"),
                stroke_width: 0.0,
                opacity: 1.0,
            });
            backend.end_group();

            chart_instance.render(backend)
        })
    }

    /// Resolves the raster export plan shared by all bitmap exporters.
    ///
    /// The rule itself lives in the raster backend, so a composition and a
    /// single chart cannot disagree about it.
    #[cfg(feature = "png")]
    fn raster_plan(&self) -> crate::render::backend::raster::RasterPlan {
        crate::render::backend::raster::RasterPlan::new(self.width, self.height, self.scale_factor)
    }

    /// Renders the chart into the off-screen pixel buffer at the configured
    /// size, after supersampling and downsampling.
    ///
    /// [`to_png`](Self::to_png) is this plus PNG encoding, and that is the only
    /// difference between them: rendering and encoding are separate steps, so
    /// callers and tests that need pixels do not have to go through a PNG
    /// encode/decode round trip. The buffer is exactly what `to_png` encodes.
    #[cfg(feature = "png")]
    pub(crate) fn render_pixmap(&self) -> Result<tiny_skia::Pixmap, ChartonError> {
        // The chart is cloned so the stateful training phase (scale and
        // aesthetic synchronisation) leaves the original recipe untouched.
        let mut chart_instance = self.clone();
        let plan = self.raster_plan();

        crate::render::backend::raster::render_document(
            &plan,
            self.theme.background_color,
            |backend| chart_instance.render(backend),
        )
    }

    /// Generates and returns a PNG representation of the chart as a byte vector.
    ///
    /// This method renders the entire chart into a pixel buffer using the `tiny-skia`
    /// engine. It creates a mutable clone of the chart to perform the stateful
    /// "Training Phase" (synchronizing scales and aesthetics) while preserving
    /// the original chart as an immutable recipe.
    ///
    /// # Output size
    /// The produced bitmap is exactly `width × height` as configured by
    /// `with_size`, multiplied by `scale_factor` (default `1.0`). With the
    /// default this is the configured size; `with_scale_factor` is only for
    /// explicitly requesting a higher-density asset, not for sharpness.
    ///
    /// To keep small canvases free of aliasing, the chart is rendered
    /// internally at 2x and box-downsampled back to the requested size. That
    /// supersampling is skipped when the requested density is already >= 2x or
    /// when the intermediate buffer would be too large.
    ///
    /// # Returns
    /// A Result containing the PNG encoded bytes or a ChartonError.
    #[cfg(feature = "png")]
    pub fn to_png(&self) -> Result<Vec<u8>, ChartonError> {
        self.render_pixmap()?
            .encode_png()
            .map_err(|e| ChartonError::Render(format!("Failed to encode PNG: {}", e)))
    }

    /// Renders the chart as text for a terminal, one character per cell.
    ///
    /// This is the text transport's counterpart of [`Self::to_svg`]: the chart
    /// is drawn directly onto a `cols × rows` character grid instead of being
    /// rasterised and then squeezed into one. Labels are written as their own
    /// characters, so they stay readable at any terminal size; line art is drawn
    /// with box-drawing and braille characters, which resolve `2 × 4` positions
    /// inside every cell.
    ///
    /// The grid is fitted to the chart's own aspect ratio rather than stretched
    /// to fill the terminal, so margins, tick density and relative type match the
    /// image backends. Each cell is one character advance wide and one line tall,
    /// which keeps a label's reserved width equal to the characters that draw it.
    /// The y-axis title is horizontal here: a terminal cell cannot rotate a
    /// glyph, so the renderer reserves a line above the plot for it instead. A
    /// chart drawn this way needs no escape-protocol support, no font and no
    /// image codec — only UTF-8 and 24-bit colour.
    ///
    /// The result starts at column 0 and ends with a newline after the last row.
    #[cfg(feature = "terminal")]
    pub fn to_terminal(&self, cols: usize, rows: usize) -> Result<String, ChartonError> {
        use crate::core::conversion::IntoLayered as _;

        let cols = cols.max(1);
        let rows = rows.max(1);
        let mut chart = self.clone();
        // One cell is one character advance wide and one line tall. Deriving the
        // cell from the theme's own text metrics keeps a label's reserved width
        // equal to the characters that will draw it. The *smallest* text size is
        // the binding one: a cell sized for it holds every label and leaves the
        // larger text slack.
        let (cell_w, cell_h) = crate::terminal::text_cell(chart.theme.smallest_text_size());
        // Fill the terminal only as far as the chart's own aspect allows. Taking
        // every column and row would stretch a 4:3 chart into the terminal's
        // shape, and then its margins, ticks and relative type would no longer
        // match the same chart drawn by the image backends.
        let (cols, rows) =
            crate::terminal::fit_text_grid(self.width, self.height, cols, rows, cell_w, cell_h);
        let width = (cols as f64 * cell_w).round().max(16.0);
        let height = (rows as f64 * cell_h).round().max(16.0);
        chart = chart.with_size(width as u32, height as u32);

        // The text renderer cannot rotate the y-axis title, so the axis renderer
        // writes it horizontally above the plot. Reserve that line here; the
        // image backends keep their vertical title and need no extra margin.
        let y_title = chart
            .y_label
            .clone()
            .or_else(|| {
                chart
                    .layers
                    .iter()
                    .find_map(|layer| layer.get_label(Channel::Y))
            })
            .or_else(|| {
                chart
                    .layers
                    .iter()
                    .find_map(|layer| layer.get_field(Channel::Y))
            })
            .unwrap_or_default();
        if !y_title.is_empty() && chart.coord_system != CoordSystem::Polar {
            let canvas_h = f64::from(chart.height).max(1.0);
            let top = chart.top_margin.unwrap_or(chart.theme.top_margin) * canvas_h;
            let line = chart.theme.label_size * 1.15;
            chart.top_margin = Some((top + line) / canvas_h);
        }

        let [r, g, b, _] = chart.theme.background_color.rgba();
        let backdrop = crate::render::backend::terminal::backdrop([r, g, b]);
        // The terminal's own foreground is the only ink guaranteed to contrast
        // with its background. Theme text, axes and the default mark colour are
        // therefore emitted as the default foreground; series colours and grid
        // lines keep their RGB values.
        let black = crate::visual::color::SingleColor::literal("black");
        let ink = [
            chart.theme.title_color,
            chart.theme.label_color,
            chart.theme.tick_label_color,
            chart.theme.legend_title_color,
            chart.theme.legend_label_color,
            chart.theme.facet_label_color,
            chart.theme.axes_color,
            chart.theme.tick_color,
            black,
        ]
        .map(|color| {
            let [r, g, b, _] = color.rgba();
            crate::render::backend::terminal::backdrop([r, g, b])
        });
        let mut backend = crate::render::backend::terminal::TerminalBackend::new(
            cols, rows, width, height, backdrop,
        )
        .with_terminal_ink(ink);
        chart.render(&mut backend)?;
        Ok(backend.render())
    }

    /// Generate the chart and display in Jupyter
    ///
    /// Renders the chart as an SVG and displays it directly in a Jupyter notebook
    /// environment using the EVCXR kernel. This method is specifically designed
    /// for interactive data exploration in Jupyter notebooks.
    ///
    /// The method automatically detects if it's running in an EVCXR environment
    /// and will only display the chart in that context. In other environments,
    /// this method will successfully execute but won't produce any visible output.
    ///
    /// # Returns
    ///
    /// Returns a Result indicating success or a ChartonError if SVG generation fails
    ///
    /// # Example
    ///
    /// ```rust,ignore
    /// use charton::prelude::*;
    /// use polars::prelude::*;
    ///
    /// let df = df!["x" => [1, 2, 3], "y" => [10, 20, 30]]?;
    /// let chart = Chart::build(&df)?
    ///     .mark_point()?
    ///     .encode(X::new("x"), Y::new("y"))?;
    ///
    /// chart.show()?; // Displays in Jupyter notebook
    /// ```
    pub fn show(&self) -> Result<(), ChartonError> {
        let svg_content = self.to_svg()?;

        // Check if we're in EVCXR Jupyter environment
        if std::env::var("EVCXR_IS_RUNTIME").is_ok() {
            println!(
                "EVCXR_BEGIN_CONTENT text/html\n{}\nEVCXR_END_CONTENT",
                svg_content
            );
        }

        Ok(())
    }

    /// Generates the chart and saves it to a file.
    ///
    /// The format follows the file extension (`svg`, `png`, `pdf`). Documents are
    /// written with the default options; call `to_svg_with` / `to_pdf_with` and
    /// write the result yourself when you need control over classes,
    /// accessibility, tagging or the id namespace.
    ///
    /// # Arguments
    ///
    /// * `path` - A path-like object specifying where to save the chart file
    ///
    /// # Returns
    ///
    /// Returns a Result indicating success or a ChartonError if SVG/PNG generation or file writing fails
    ///
    /// # Example
    ///
    /// ```rust,ignore
    /// use charton::prelude::*;
    /// use polars::prelude::*;
    ///
    /// let df = df!["x" => [1, 2, 3], "y" => [10, 20, 30]]?;
    /// let chart = Chart::build(&df)?
    ///     .mark_point()?
    ///     .encode(alt::x("x"), alt::y("y"))?;
    ///
    /// chart.save("my_chart.svg")?; // Save as SVG file
    /// ```
    ///
    pub fn save<P: AsRef<std::path::Path>>(&self, path: P) -> Result<(), ChartonError> {
        let path_obj = path.as_ref();

        // Create parent directories if they do not exist
        if let Some(parent) = path_obj.parent().filter(|p| !p.exists()) {
            std::fs::create_dir_all(parent).map_err(ChartonError::Io)?;
        }

        // Extract and normalize the file extension
        let ext = path_obj
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_lowercase());

        match ext.as_deref() {
            Some("svg") => {
                let svg_content = self.to_svg()?;
                std::fs::write(path_obj, svg_content).map_err(ChartonError::Io)?;
            }
            Some("pdf") => {
                #[cfg(feature = "pdf")]
                {
                    let pdf_data = self.to_pdf()?;
                    std::fs::write(path_obj, pdf_data).map_err(ChartonError::Io)?;
                }
                #[cfg(not(feature = "pdf"))]
                {
                    return Err(ChartonError::Unimplemented(
                        "PDF support is disabled. Please enable the 'pdf' feature".to_string(),
                    ));
                }
            }
            Some("png") => {
                // Branch 1: High-performance GPU-accelerated rendering via wgpu
                #[cfg(all(feature = "wgpu", feature = "png"))]
                {
                    // Block on the async GPU pipeline to execute synchronously within this thread context
                    pollster::block_on(self.save_wgpu_png(path_obj))?;
                }

                // Branch 2: Standard CPU-bound fallback rendering via tiny-skia
                #[cfg(all(feature = "png", not(feature = "wgpu")))]
                {
                    let png_data = self.to_png()?;
                    std::fs::write(path_obj, png_data).map_err(ChartonError::Io)?;
                }

                // Branch 3: Guard rail triggered if no raster backends are active
                #[cfg(not(feature = "png"))]
                {
                    return Err(ChartonError::Unimplemented(
                        "To save PNG images onto the local file system, you must also enable the 'png' feature."
                        .to_string()
                    ));
                }
            }
            Some(format) => {
                return Err(ChartonError::Unimplemented(format!(
                    "Output format '{}' is not supported",
                    format
                )));
            }
            None => {
                return Err(ChartonError::Unimplemented(
                    "Output format could not be determined from file extension".to_string(),
                ));
            }
        }

        Ok(())
    }

    /// Shared core rendering path: render only GPU primitives, return text ledger for external compositing.
    /// Architecture: WGPU = geometry only, text = deferred to caller
    #[cfg(feature = "wgpu")]
    async fn render_primitive_only(
        &self,
        backend: &mut crate::render::backend::wgpu::WgpuBackend,
        target_view: &wgpu::TextureView,
    ) -> Result<Vec<TextConfig>, ChartonError> {
        // Reset backend state for a clean frame pass
        backend.reset();
        backend.collected_texts.clear();

        // Base layer: Draw solid white background. Coordinates are logical; the
        // WGPU shader applies `scale_factor` itself, so passing the logical size
        // here covers the whole physical target without double-scaling.
        backend.draw_rect(RectConfig {
            x: 0.0,
            y: 0.0,
            width: self.width as Precision,
            height: self.height as Precision,
            fill: self.theme.background_color,
            stroke: SingleColor::literal("none"),
            stroke_width: 0.0,
            opacity: 1.0,
        });

        // Render all chart geometry (text marks are intercepted and deferred to backend.collected_texts)
        let mut chart_clone = self.clone();
        chart_clone.render(backend)?;

        // Create or maintain a container.
        // In highly interactive loops, you would pass this frame_ledger from the outer app context.
        let mut frame_ledger = Vec::with_capacity(backend.collected_texts.len());

        // Flush and populate the reusable frame_ledger
        backend.flush_and_render(target_view, &mut frame_ledger);

        Ok(frame_ledger)
    }

    /// Future-proof entry: render chart into an external WGPU texture view.
    /// Expects an active backend instance passed from the host application (e.g., Bevy/egui system).
    #[cfg(feature = "wgpu")]
    pub async fn render_to_surface(
        &self,
        backend: &mut crate::render::backend::wgpu::WgpuBackend,
        target_view: &wgpu::TextureView,
    ) -> Result<Vec<TextConfig>, ChartonError> {
        // Re-use external backend to avoid resource reallocation overhead in interactive loops
        self.render_primitive_only(backend, target_view).await
    }

    /// Desktop/Headless: Render via WGPU and save to PNG with tiny-skia text compositing.
    #[cfg(all(feature = "wgpu", feature = "png"))]
    pub async fn save_wgpu_png<P: AsRef<std::path::Path>>(
        &self,
        path: P,
    ) -> Result<(), ChartonError> {
        use crate::render::backend::wgpu::WgpuBackend;

        // 1. Initialize headless wgpu instance
        let instance = wgpu::Instance::default();
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .map_err(|_| ChartonError::Render("Failed to request wgpu adapter".to_string()))?;

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .map_err(|e| ChartonError::Render(format!("wgpu device error: {}", e)))?;

        // 2. Resolve the shared raster plan and create an off-screen texture at
        //    the internal (possibly supersampled) size.
        let plan = self.raster_plan();

        let texture_size = wgpu::Extent3d {
            width: plan.render_width,
            height: plan.render_height,
            depth_or_array_layers: 1,
        };

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Chart Texture"),
            size: texture_size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        // 3. Initialize backend & render core primitives
        let mut backend = WgpuBackend::new(
            device.clone(),
            queue.clone(),
            self.width,
            self.height,
            plan.render_scale,
        )
        .await;

        // Single pass generation: yields geometry on GPU and text ledger on CPU
        let saved_texts = self.render_primitive_only(&mut backend, &view).await?;

        // 4. Readback buffer setup
        let bytes_per_pixel = 4;
        let unpadded_bytes_per_row = plan.render_width * bytes_per_pixel;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padding = (align - unpadded_bytes_per_row % align) % align;
        let padded_bytes_per_row = unpadded_bytes_per_row + padding;
        let buffer_size = padded_bytes_per_row * plan.render_height;

        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Readback Buffer"),
            size: buffer_size as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                aspect: wgpu::TextureAspect::All,
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(plan.render_height),
                },
            },
            texture_size,
        );
        queue.submit(std::iter::once(encoder.finish()));

        // 5. Map GPU buffer asynchronously and await synchronization fence
        let buffer_slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer_slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });

        // Block host thread until GPU fence execution guarantees data availability
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });

        rx.recv()
            .unwrap()
            .map_err(|e| ChartonError::Render(format!("Buffer mapping failed: {:?}", e)))?;

        // 6. Convert raw texture pixels to tiny_skia compatible layout (BGRA Premultiplied)
        let mut skia_pixels =
            Vec::with_capacity((plan.render_width * plan.render_height * 4) as usize);

        {
            // Explicit scope restricts raw pointer lifetime before unmapping the buffer
            let raw_padded_data = buffer_slice.get_mapped_range();
            for row in 0..plan.render_height {
                let start = (row * padded_bytes_per_row) as usize;
                for col in 0..plan.render_width as usize {
                    let pixel_offset = start + (col * 4);
                    let r = raw_padded_data[pixel_offset];
                    let g = raw_padded_data[pixel_offset + 1];
                    let b = raw_padded_data[pixel_offset + 2];
                    let a = raw_padded_data[pixel_offset + 3];

                    // Performance Fast-Path: Bypass floating-point arithmetic for fully opaque pixels
                    if a == 255 {
                        skia_pixels.push(r);
                        skia_pixels.push(g);
                        skia_pixels.push(b);
                        skia_pixels.push(255);
                    } else {
                        let alpha_factor = a as f32 / 255.0;
                        let premultiplied_r =
                            (r as f32 * alpha_factor).round().clamp(0.0, 255.0) as u8;
                        let premultiplied_g =
                            (g as f32 * alpha_factor).round().clamp(0.0, 255.0) as u8;
                        let premultiplied_b =
                            (b as f32 * alpha_factor).round().clamp(0.0, 255.0) as u8;

                        skia_pixels.push(premultiplied_r);
                        skia_pixels.push(premultiplied_g);
                        skia_pixels.push(premultiplied_b);
                        skia_pixels.push(a);
                    }
                }
            }
        }
        buffer.unmap();

        // 7. Initialize tiny_skia CPU canvas wrapped over the WGPU raw pixel payload
        let mut pixmap = tiny_skia::Pixmap::from_vec(
            skia_pixels,
            tiny_skia::IntSize::from_wh(plan.render_width, plan.render_height)
                .ok_or_else(|| ChartonError::Render("Invalid dimensions for Pixmap".to_string()))?,
        )
        .ok_or_else(|| ChartonError::Render("Failed to create Pixmap from GPU data".to_string()))?;

        // 8. Compositing layer: Draw ALL DEFERRED TEXT with tiny-skia (CPU)
        {
            let mut skia_backend =
                crate::render::backend::raster::RasterBackend::new(&mut pixmap, plan.render_scale);

            // Render text collected from the deferred ledger
            for text_config in saved_texts {
                skia_backend.draw_text(text_config)?;
            }
        }

        // 9. Box-downsample back to the requested output size.
        let pixmap = if plan.supersample > 1 {
            crate::render::backend::raster::downsample_premultiplied(&pixmap, plan.supersample)
                .ok_or_else(|| {
                    ChartonError::Render("Failed to downsample supersampled buffer".to_string())
                })?
        } else {
            pixmap
        };

        // 10. Encode image and serialize to filesystem target
        let png_bytes = pixmap
            .encode_png()
            .map_err(|e| ChartonError::Render(format!("PNG encoding failed: {}", e)))?;
        std::fs::write(path, png_bytes).map_err(ChartonError::Io)?;

        Ok(())
    }

    /// WASM/Web: Render to HTML Canvas using WGPU via cached virtual surface + native Canvas2D text compositing.
    #[cfg(feature = "wgpu")]
    pub async fn render_to_canvas(&self, canvas_id: &str) -> Result<(), ChartonError> {
        #[cfg(target_arch = "wasm32")]
        {
            use crate::render::backend::wgpu::WgpuBackend;
            use std::cell::RefCell;
            use std::collections::HashMap;
            use std::rc::Rc;
            use wasm_bindgen::JsCast;
            use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

            thread_local! {
                /// Global thread-local cache to persist WebGPU contexts and prevent expensive re-initialization overhead on hot-reloads
                static RENDER_CACHE: RefCell<HashMap<String, Rc<RenderState>>> = RefCell::new(HashMap::new());
            }

            struct RenderState {
                surface: wgpu::Surface<'static>,
                adapter: wgpu::Adapter,
                device: wgpu::Device,
                /// Allow dead_code warning. The queue reference must be explicitly held by the struct
                /// to preserve its lifespan and prevent premature dropping of the WebGPU command queue.
                #[allow(dead_code)]
                queue: wgpu::Queue,
                text_canvas: HtmlCanvasElement,
                /// Persistent rendering backend pipeline cache to handle dynamic hot-reloads seamlessly
                backend: RefCell<WgpuBackend>,
            }

            let window = web_sys::window()
                .ok_or_else(|| ChartonError::Render(String::from("No window found")))?;
            let document = window
                .document()
                .ok_or_else(|| ChartonError::Render(String::from("No document found")))?;

            let host_canvas = document
                .get_element_by_id(canvas_id)
                .ok_or_else(|| ChartonError::Render(format!("Canvas {} not found", canvas_id)))?
                .dyn_into::<HtmlCanvasElement>()
                .map_err(|_| {
                    ChartonError::Render(String::from("Element is not a canvas"))
                })?;

            let dpr = window.device_pixel_ratio();
            let display_width = (self.width as f64 * dpr).round() as u32;
            let display_height = (self.height as f64 * dpr).round() as u32;

            // Enforce synchronized matching dimensions between HTML canvas bounds and underlying WebGPU buffer
            host_canvas.set_width(display_width);
            host_canvas.set_height(display_height);

            // Set the background color
            let host_html_element =
                host_canvas
                    .dyn_ref::<web_sys::HtmlElement>()
                    .ok_or_else(|| {
                        ChartonError::Render(String::from(
                            "Failed to cast host canvas to HtmlElement",
                        ))
                    })?;
            host_html_element
                .style()
                .set_property(
                    "background-color",
                    &self.theme.background_color.to_css_string(),
                )
                .map_err(|_| {
                    ChartonError::Render(String::from(
                        "Failed to set CSS background property",
                    ))
                })?;

            let state = if let Some(cached) =
                RENDER_CACHE.with(|c| c.borrow().get(canvas_id).cloned())
            {
                cached
            } else {
                // Initialize text overlay canvas if a cache miss occurs
                let text_canvas = document
                    .create_element("canvas")
                    .map_err(|_| {
                        ChartonError::Render(String::from("Failed to create text canvas"))
                    })?
                    .dyn_into::<HtmlCanvasElement>()
                    .map_err(|_| {
                        ChartonError::Render(String::from("Text element is not a canvas"))
                    })?;

                text_canvas.set_id(&format!("{}_text_layer", canvas_id));

                let html_element =
                    text_canvas
                        .dyn_ref::<web_sys::HtmlElement>()
                        .ok_or_else(|| {
                            ChartonError::Render(String::from(
                                "Failed to cast to HtmlElement",
                            ))
                        })?;

                fn set_style(
                    element: &web_sys::HtmlElement,
                    name: &str,
                    value: &str,
                ) -> Result<(), ChartonError> {
                    element.style().set_property(name, value).map_err(|_| {
                        ChartonError::Render(format!("Failed to set the CSS property {name}"))
                    })
                }

                // The overlay is positioned over the host canvas, so its containing
                // block must be the parent that holds both of them. A parent that is
                // not positioned already would make `left`/`top` resolve against a
                // further ancestor, so give it a positioning context of its own.
                let parent = host_canvas.parent_element().ok_or_else(|| {
                    ChartonError::Render(String::from("Canvas has no parent element"))
                })?;
                let parent_position = window
                    .get_computed_style(&parent)
                    .map_err(|_| {
                        ChartonError::Render(String::from("Failed to read parent style"))
                    })?
                    .map(|style| style.get_property_value("position").unwrap_or_default())
                    .unwrap_or_default();
                if parent_position == "static" {
                    let parent_html = parent.dyn_ref::<web_sys::HtmlElement>().ok_or_else(|| {
                        ChartonError::Render(String::from("Parent is not an HtmlElement"))
                    })?;
                    set_style(parent_html, "position", "relative")?;
                }
                parent.append_child(&text_canvas).map_err(|_| {
                    ChartonError::Render(String::from("Failed to append the text canvas"))
                })?;

                // Match the canvas' CSS box, so the text lands on the pixels the GPU
                // drew underneath it even when the parent is larger than the canvas.
                let css_width = match host_canvas.client_width() {
                    0 => self.width as i32,
                    width => width,
                };
                let css_height = match host_canvas.client_height() {
                    0 => self.height as i32,
                    height => height,
                };
                set_style(html_element, "position", "absolute")?;
                set_style(
                    html_element,
                    "left",
                    &format!("{}px", host_canvas.offset_left()),
                )?;
                set_style(
                    html_element,
                    "top",
                    &format!("{}px", host_canvas.offset_top()),
                )?;
                set_style(html_element, "width", &format!("{}px", css_width))?;
                set_style(html_element, "height", &format!("{}px", css_height))?;
                set_style(html_element, "pointer-events", "none")?;
                set_style(html_element, "background", "transparent")?;

                let instance = wgpu::Instance::default();
                let surface_target = wgpu::SurfaceTarget::Canvas(host_canvas.clone());
                let surface = instance.create_surface(surface_target).map_err(|e| {
                    ChartonError::Render(format!("Failed to create Web surface: {}", e))
                })?;

                let adapter = instance
                    .request_adapter(&wgpu::RequestAdapterOptions {
                        compatible_surface: Some(&surface),
                        power_preference: wgpu::PowerPreference::HighPerformance,
                        force_fallback_adapter: false,
                    })
                    .await
                    .map_err(|e| ChartonError::Render(format!("GPU adapter err: {:?}", e)))?;

                let (device, queue) = adapter
                    .request_device(&wgpu::DeviceDescriptor::default())
                    .await
                    .map_err(|e| ChartonError::Render(format!("Device err: {}", e)))?;

                // DPI Mapping Alignment: Explicitly supply both logical dimensions (self.width) and the
                // device_pixel_ratio to avoid projection matrices compressing geometry into the top-left corner.
                let backend = WgpuBackend::new(
                    device.clone(),
                    queue.clone(),
                    self.width,
                    self.height,
                    dpr as f32,
                )
                .await;

                let s = Rc::new(RenderState {
                    surface,
                    adapter,
                    device,
                    queue,
                    text_canvas,
                    backend: RefCell::new(backend),
                });
                RENDER_CACHE.with(|c| c.borrow_mut().insert(canvas_id.to_string(), s.clone()));
                s
            };

            state.text_canvas.set_width(display_width);
            state.text_canvas.set_height(display_height);

            let caps = state.surface.get_capabilities(&state.adapter);

            // Dynamically select an alpha_mode that supports transparent blending.
            let alpha_mode = if caps
                .alpha_modes
                .contains(&wgpu::CompositeAlphaMode::PreMultiplied)
            {
                wgpu::CompositeAlphaMode::PreMultiplied
            } else if caps
                .alpha_modes
                .contains(&wgpu::CompositeAlphaMode::PostMultiplied)
            {
                wgpu::CompositeAlphaMode::PostMultiplied
            } else {
                caps.alpha_modes[0] // fallback to default
            };

            // Strict Pipeline Target Lock: Enforce a hardcoded Rgba8Unorm format constraint.
            // Do not use the dynamic browser format fallback (caps.formats[0]) because the core
            // wgpu.rs pipelines are heavily optimized and pre-compiled against Rgba8Unorm.
            let config = wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: wgpu::TextureFormat::Rgba8Unorm,
                width: display_width,
                height: display_height,
                present_mode: wgpu::PresentMode::AutoVsync,
                alpha_mode,
                view_formats: vec![],
                desired_maximum_frame_latency: 2,
            };
            state.surface.configure(&state.device, &config);

            let surface_texture = match state.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(tex)
                | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
                other => {
                    return Err(ChartonError::Render(format!(
                        "Surface texture error: {:?}",
                        other
                    )));
                }
            };

            let view = surface_texture
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());

            // Borrow the fully warm and cached pipeline backend instance
            let mut backend = state.backend.borrow_mut();

            // Render primitive geometry directly to the GPU core buffer
            let text_ledger = self.render_primitive_only(&mut backend, &view).await?;
            surface_texture.present();

            let ctx = state
                .text_canvas
                .get_context("2d")
                .map_err(|e| ChartonError::Render(format!("Could not get 2D context: {:?}", e)))?
                .ok_or_else(|| {
                    ChartonError::Render(String::from("2D context unavailable"))
                })?
                .dyn_into::<CanvasRenderingContext2d>()
                .map_err(|_| {
                    ChartonError::Render(String::from("Failed to cast 2D context"))
                })?;

            ctx.clear_rect(0.0, 0.0, display_width as f64, display_height as f64);
            ctx.save();
            let _ = ctx.scale(dpr, dpr);

            // Execute the native high-performance Canvas2D HTML text rendering pass
            for config in text_ledger {
                let font = format!(
                    "{} {}px {}",
                    config.font_weight, config.font_size, config.font_family
                );
                ctx.set_font(&font);

                let color_str = config.color.to_css_string();
                #[allow(deprecated)]
                ctx.set_fill_style(&color_str.into());

                match config.text_anchor.as_str() {
                    "start" | "left" => ctx.set_text_align("left"),
                    "end" | "right" => ctx.set_text_align("right"),
                    _ => ctx.set_text_align("center"),
                }

                match config.dominant_baseline.as_str() {
                    "hanging" | "top" => ctx.set_text_baseline("top"),
                    "alphabetic" | "bottom" => ctx.set_text_baseline("bottom"),
                    _ => ctx.set_text_baseline("middle"),
                }

                ctx.fill_text(&config.text, config.x as f64, config.y as f64)
                    .map_err(|e| ChartonError::Render(format!("fill_text failed: {:?}", e)))?;
            }

            ctx.restore();

            Ok(())
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = canvas_id;
            Err(ChartonError::Render(
                "render_to_canvas is only supported on WebAssembly platforms".into(),
            ))
        }
    }
}

#[cfg(test)]
mod legend_layout_tests {
    use super::*;
    use crate::alt;
    use crate::core::conversion::IntoLayered;
    use crate::core::data::Dataset;
    use crate::core::flow::Direction;
    use crate::core::guide::LegendPosition;

    /// Builds a point chart whose colour legend has `categories` entries.
    fn chart_with_categories(categories: usize) -> LayeredChart {
        let count = 60;
        let x: Vec<f64> = (0..count).map(|i| i as f64).collect();
        let y: Vec<f64> = x.iter().map(|v| (v * 0.35).sin() * 10.0).collect();
        let cat: Vec<String> = (0..count)
            .map(|i| format!("Category {:02}", i % categories))
            .collect();

        let dataset = Dataset::new()
            .with_column("x", x)
            .unwrap()
            .with_column("y", y)
            .unwrap()
            .with_column("cat", cat)
            .unwrap();

        Chart::build(dataset)
            .unwrap()
            .mark_point()
            .unwrap()
            .encode((alt::x("x"), alt::y("y"), alt::color("cat")))
            .unwrap()
            .with_size(720, 480)
    }

    /// Regression test: a legend with many entries used to be packed against the
    /// panel size measured *before* the axes claimed their space, so the last one
    /// or two entries spilled over the x-axis. The strip must never be longer than
    /// the panel it is packed against.
    #[test]
    fn a_long_legend_never_grows_past_the_panel() {
        for position in [
            LegendPosition::Right,
            LegendPosition::Left,
            LegendPosition::Top,
            LegendPosition::Bottom,
        ] {
            let chart = chart_with_categories(30)
                .configure_theme(|theme| theme.with_legend_position(position));
            let scene = chart.resolve_scene().unwrap();
            let direction = Direction::for_legend(position);

            let legend_length = direction
                .measure(scene.legend_plan.width, scene.legend_plan.height)
                .main;
            let panel_length = direction
                .measure(scene.panel.width, scene.panel.height)
                .main;

            assert!(
                legend_length <= panel_length + 1e-6,
                "{position:?}: legend is {legend_length} long but the panel is only {panel_length}"
            );
        }
    }

    /// Builds a point chart with a continuous colour mapping (a gradient bar).
    fn chart_with_colorbar(width: u32, height: u32) -> LayeredChart {
        let count = 60;
        let x: Vec<f64> = (0..count).map(|i| i as f64).collect();
        let y: Vec<f64> = x.iter().map(|v| (v * 0.35).sin() * 10.0).collect();
        let value: Vec<f64> = (0..count).map(|i| (i as f64) * 1.7 - 20.0).collect();

        let dataset = Dataset::new()
            .with_column("x", x)
            .unwrap()
            .with_column("y", y)
            .unwrap()
            .with_column("value", value)
            .unwrap();

        Chart::build(dataset)
            .unwrap()
            .mark_point()
            .unwrap()
            .encode((alt::x("x"), alt::y("y"), alt::color("value")))
            .unwrap()
            .with_size(width, height)
    }

    /// Regression test: the gradient bar used to be drawn at a fixed 150px length
    /// whatever the panel size, so on a short canvas it ran past the x-axis. Its
    /// length now comes from the same measurement that reserves the space for it.
    #[test]
    fn a_colorbar_never_grows_past_the_panel() {
        for (width, height) in [(720, 260), (720, 480), (720, 1000), (400, 300)] {
            for position in [LegendPosition::Right, LegendPosition::Left] {
                let chart = chart_with_colorbar(width, height)
                    .configure_theme(|theme| theme.with_legend_position(position));
                let scene = chart.resolve_scene().unwrap();
                let block = &scene.legend_plan.blocks[0];
                let bar = block.colorbar.expect("colour bar geometry");
                let direction = Direction::for_legend(position);

                // The bar plus its title is what the block reserves, and the block
                // is packed against the panel.
                let reserved = bar.length + block.height - bar.length;
                let panel_length = direction
                    .measure(scene.panel.width, scene.panel.height)
                    .main;
                assert!(
                    reserved <= panel_length + 1e-6,
                    "{width}x{height} {position:?}: colour bar block is {reserved} tall \
                     but the panel is only {panel_length} long"
                );
            }
        }
    }

    /// The same invariant expressed in absolute coordinates for the two vertical
    /// positions, where the strip is anchored to the top edge of the panel.
    #[test]
    fn vertical_legend_entries_stay_above_the_bottom_of_the_panel() {
        for position in [LegendPosition::Right, LegendPosition::Left] {
            let chart = chart_with_categories(30)
                .configure_theme(|theme| theme.with_legend_position(position));
            let scene = chart.resolve_scene().unwrap();

            let lowest_entry_bottom = scene
                .legend_plan
                .blocks
                .iter()
                .flat_map(|block| {
                    block
                        .entries
                        .iter()
                        .map(|entry| block.offset_y + entry.y + block.metrics.row)
                })
                .fold(0.0_f64, f64::max);

            let panel_bottom = scene.panel.y + scene.panel.height;
            assert!(
                scene.panel.y + lowest_entry_bottom <= panel_bottom + 1e-6,
                "{position:?}: legend reaches {} but the panel ends at {panel_bottom}",
                scene.panel.y + lowest_entry_bottom
            );
        }
    }
}

#[cfg(all(test, feature = "pdf"))]
mod pdf_export_tests {
    use super::*;
    use crate::alt;
    use crate::core::conversion::IntoLayered;
    use crate::core::data::Dataset;

    /// Builds a small multi-series point chart used to exercise PDF output.
    fn sample_chart() -> LayeredChart {
        let x: Vec<f64> = (0..12).map(|i| i as f64).collect();
        let y: Vec<f64> = x.iter().map(|v| (v * 0.5).sin() * 3.0 + v * 0.2).collect();
        let group: Vec<String> = (0..12)
            .map(|i| if i % 2 == 0 { "A" } else { "B" }.to_string())
            .collect();

        let dataset = Dataset::new()
            .with_column("x", x)
            .unwrap()
            .with_column("y", y)
            .unwrap()
            .with_column("group", group)
            .unwrap();

        Chart::build(dataset)
            .unwrap()
            .mark_point()
            .unwrap()
            .encode((alt::x("x"), alt::y("y"), alt::color("group")))
            .unwrap()
            .with_size(480, 320)
    }

    /// The exported bytes must be a PDF document with a sane size.
    #[test]
    fn pdf_export_produces_a_document() {
        let bytes = sample_chart().to_pdf().unwrap();
        assert!(bytes.starts_with(b"%PDF-"), "missing PDF header");
        assert!(bytes.len() > 512, "PDF looks suspiciously small");
    }
}

#[cfg(all(test, feature = "png"))]
mod png_export_tests {
    use super::*;
    use crate::alt;
    use crate::core::conversion::IntoLayered;
    use crate::core::data::Dataset;

    /// Reads `(width, height)` straight out of the PNG IHDR chunk.
    fn png_size(bytes: &[u8]) -> (u32, u32) {
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "not a PNG");
        // IHDR is always the first chunk: [len:4][type:4][width:4][height:4].
        let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
        (width, height)
    }

    fn sample_png_chart() -> LayeredChart {
        let x: Vec<f64> = (0..12).map(|i| i as f64).collect();
        let y: Vec<f64> = x.iter().map(|v| v.sin() * 3.0).collect();
        let dataset = Dataset::new()
            .with_column("x", x)
            .unwrap()
            .with_column("y", y)
            .unwrap();

        Chart::build(dataset)
            .unwrap()
            .mark_point()
            .unwrap()
            .encode((alt::x("x"), alt::y("y")))
            .unwrap()
            .with_size(300, 200)
    }

    /// The default output size is exactly the configured layout size, even
    /// though rendering internally supersamples at 2x.
    #[test]
    fn png_output_matches_with_size() {
        let (width, height) = png_size(&sample_png_chart().to_png().unwrap());
        assert_eq!((width, height), (300, 200));
    }

    /// `with_scale_factor` intentionally multiplies the pixel density while
    /// keeping the same layout.
    #[test]
    fn scale_factor_multiplies_pixel_density() {
        let (width, height) =
            png_size(&sample_png_chart().with_scale_factor(2.0).to_png().unwrap());
        assert_eq!((width, height), (600, 400));
    }

    /// A fractional density rounds the output size instead of truncating.
    #[test]
    fn fractional_scale_factor_rounds_output_size() {
        let (width, height) =
            png_size(&sample_png_chart().with_scale_factor(1.5).to_png().unwrap());
        assert_eq!((width, height), (450, 300));
    }
}
