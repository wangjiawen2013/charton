use super::aesthetics::GlobalAesthetics;
use super::data::{Dataset, FacetPartition};
use crate::Precision;
use crate::coordinate::CoordinateTrait;
use crate::core::context::PanelContext;
use crate::core::semantic::{Element, Group};
use crate::encode::Channel;
use crate::error::ChartonError;
use crate::scale::{Expansion, Scale, ScaleDomain};
use crate::visual::color::SingleColor;
use std::sync::Arc;

/// Tells the backend what kind of shape a path describes.
///
/// * [`Simple`](PathTopology::Simple): open lines, only stroked.
/// * [`Convex`](PathTopology::Convex): one closed shape with no holes.
/// * [`Complex`](PathTopology::Complex): one or more closed shapes, possibly
///   with holes. An inner ring becomes a hole in the ring around it.
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub enum PathTopology {
    /// Open polylines, stroked only.
    #[default]
    Simple,

    /// A single closed convex ring, filled.
    Convex,

    /// One or more closed rings; an inner ring makes a hole.
    Complex,
}

/// An id for a reusable shape, so backends can cache work per shape.
///
/// Two templates with the same id must have the same shape. The id comes from
/// the shape's own points, not from where it is placed.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShapeId(u64);

impl ShapeId {
    /// Builds the id from the shape's points and kind. The result is the same
    /// every run.
    pub fn of(subpaths: &[Vec<(Precision, Precision)>], topology: PathTopology) -> Self {
        const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
        const PRIME: u64 = 0x0000_0100_0000_01b3;
        let mut hash = OFFSET;
        let mut feed = |bytes: &[u8]| {
            for byte in bytes {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(PRIME);
            }
        };
        feed(&[match topology {
            PathTopology::Simple => 0,
            PathTopology::Convex => 1,
            PathTopology::Complex => 2,
        }]);
        feed(&(subpaths.len() as u32).to_le_bytes());
        for points in subpaths {
            feed(&(points.len() as u32).to_le_bytes());
            for (x, y) in points {
                feed(&x.to_bits().to_le_bytes());
                feed(&y.to_bits().to_le_bytes());
            }
        }
        Self(hash)
    }
}

/// A reusable shape drawn around the origin at radius 1.
///
/// A circle has its own variant because every format can draw a real circle.
/// All other shapes are stored as a path, so adding a new marker only needs a
/// new path and no backend changes.
#[derive(Copy, Clone, Debug)]
pub enum ShapeTemplate<'a> {
    /// The unit circle, radius 1.
    Circle,

    /// A closed path in local space. A run places copies of it with a uniform
    /// scale, so the vertices are the shape *up to size*: rotation and aspect
    /// are baked in.
    Path {
        /// Independent rings. One ring for a convex or star-shaped marker;
        /// several when an inner ring is a hole.
        subpaths: &'a [Vec<(Precision, Precision)>],
        /// [`Convex`](PathTopology::Convex) or [`Complex`](PathTopology::Complex);
        /// a run is always filled, so [`Simple`](PathTopology::Simple) is not a
        /// legal template topology.
        topology: PathTopology,
        /// Cache identity; see [`ShapeId`].
        id: ShapeId,
    },
}

/// Where one copy of a [`ShapeTemplate`] goes, and how big it is.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ShapePlacement {
    /// Centre of the copy, in the layer's coordinate space.
    pub x: Precision,
    pub y: Precision,
    /// Uniform scale of the template: the radius for a circle, the
    /// circumradius for the regular polygons. Rotation lives in the template.
    pub scale: Precision,
}

impl ShapePlacement {
    /// The absolute position of a template vertex under this placement.
    ///
    /// Backends and the emitters share this one arithmetic so "placed" means
    /// the same thing in every output format.
    #[inline]
    pub fn place(self, x: Precision, y: Precision) -> (Precision, Precision) {
        (self.x + x * self.scale, self.y + y * self.scale)
    }
}

/// One shape drawn at many positions with the same paint.
///
/// A scatter, a row of ticks and a legend key all use this to hand over a whole
/// group of copies at once, so a backend can prepare the shape once instead of
/// once per point.
///
/// Rules that keep the result identical to drawing each copy separately:
///
/// 1. A run is always closed and filled, never dashed.
/// 2. `scale` is the same in both directions and positive. Rotation is part of
///    the shape, so a rotated copy uses its own template.
/// 3. All items use the same paint. A new paint starts a new run.
/// 4. Copies stay in drawing order and are never regrouped, so overlapping
///    marks look the same as before.
/// 5. One item must look exactly like the same shape drawn as a plain path.
/// 6. A shape with holes must not be combined with other copies into one path,
///    because the holes would change where the copies overlap.
pub struct ShapeRun<'a> {
    pub template: ShapeTemplate<'a>,
    pub fill: SingleColor,
    pub stroke: SingleColor,
    pub stroke_width: Precision,
    pub opacity: Precision,
    pub items: &'a [ShapePlacement],
}

pub struct CircleConfig {
    pub x: Precision,
    pub y: Precision,
    pub radius: Precision,
    pub fill: SingleColor,
    pub stroke: SingleColor,
    pub stroke_width: Precision,
    pub opacity: Precision,
}

#[derive(Clone, Copy, Debug)]
pub struct RectConfig {
    pub x: Precision,
    pub y: Precision,
    pub width: Precision,
    pub height: Precision,
    pub fill: SingleColor,
    pub stroke: SingleColor,
    pub stroke_width: Precision,
    pub opacity: Precision,
}

/// One rectangle in a [`RectRun`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RectPlacement {
    pub x: Precision,
    pub y: Precision,
    pub width: Precision,
    pub height: Precision,
}

/// Many rectangles drawn with one paint.
///
/// The rectangle counterpart of [`ShapeRun`]: marks that emit a flat stream of
/// rectangles hand them over together so a backend can prepare the paint once,
/// batch the geometry, or hoist the paint onto a parent group. Drawing order,
/// overlap order and per-item element identities are preserved exactly as if
/// the rectangles had been drawn one by one with [`RenderBackend::draw_rect`].
///
/// `elements`, when present, runs parallel to `items`; `None` in a slot means
/// that rectangle has no element scope of its own.
pub struct RectRun<'a> {
    pub fill: SingleColor,
    pub stroke: SingleColor,
    pub stroke_width: Precision,
    pub opacity: Precision,
    pub items: &'a [RectPlacement],
    pub elements: Option<&'a [Option<Element<'a>>]>,
}

#[derive(Clone, Debug)]
pub struct LineConfig {
    pub x1: Precision,
    pub y1: Precision,
    pub x2: Precision,
    pub y2: Precision,
    pub color: SingleColor,
    pub width: Precision,
    pub opacity: Precision,
    pub dash: Vec<Precision>,
}

/// One or more lines or closed outlines drawn with the same paint.
///
/// A line has one open part; a shape with holes has one closed part for the
/// outside and one for each hole. For filled shapes, any area enclosed an odd
/// number of times is filled, so an inner ring leaves a hole regardless of the
/// direction its points are listed in.
#[derive(Clone, Debug)]
pub struct PathConfig {
    /// Independent vertex sequences. Empty subpaths are ignored by backends.
    pub subpaths: Vec<Vec<(Precision, Precision)>>,
    pub fill: SingleColor,
    pub stroke: SingleColor,
    pub stroke_width: Precision,
    pub opacity: Precision,
    pub dash: Vec<Precision>,

    /// What kind of shape the points describe.
    pub topology: PathTopology,
}

impl PathConfig {
    /// A single-subpath path with neutral paint defaults.
    pub fn new(points: Vec<(Precision, Precision)>) -> Self {
        Self::from_subpaths(vec![points])
    }

    /// A path with one or more subpaths and neutral paint defaults.
    pub const fn from_subpaths(subpaths: Vec<Vec<(Precision, Precision)>>) -> Self {
        Self {
            subpaths,
            fill: SingleColor::none(),
            stroke: SingleColor::none(),
            stroke_width: 0.0,
            opacity: 1.0,
            dash: vec![],
            topology: PathTopology::Simple,
        }
    }

    /// Sets the topology hint.
    pub const fn with_topology(mut self, topology: PathTopology) -> Self {
        self.topology = topology;
        self
    }

    /// Whether this path is a closed, filled region.
    pub const fn is_closed(&self) -> bool {
        matches!(self.topology, PathTopology::Convex | PathTopology::Complex)
    }

    /// Whether a stroking backend must append the first point of `points` to
    /// close that particular subpath.
    ///
    /// The SVG/PDF/raster backends close a path with `Z`/`close()`. The WGPU
    /// stroke shader extrudes one quad per consecutive pair and never wraps, so
    /// it must re-append the first point itself.
    #[cfg_attr(not(any(feature = "wgpu", test)), allow(dead_code))]
    pub(crate) fn stroke_closes(topology: PathTopology, points: &[(Precision, Precision)]) -> bool {
        matches!(topology, PathTopology::Convex | PathTopology::Complex)
            && points.len() >= 2
            && points.first() != points.last()
    }

    /// The normalized dash pattern, yielded without allocating.
    ///
    /// It follows the SVG `stroke-dasharray` rules: negative lengths are
    /// clamped to zero, an odd number of entries is repeated once so the
    /// pattern always alternates dash/gap, and a pattern with no positive entry
    /// yields nothing (a solid stroke). The WGPU and raster backends apply
    /// these rules themselves; the iterator is shared so the GPU path writes
    /// the pattern straight into its flat storage buffer.
    #[cfg(any(feature = "wgpu", test))]
    pub(crate) fn normalized_dash_iter(dash: &[Precision]) -> impl Iterator<Item = Precision> + '_ {
        let active = !dash.is_empty() && dash.iter().any(|&value| value > 0.0);
        let copies = if active {
            if dash.len() % 2 == 1 { 2 } else { 1 }
        } else {
            0
        };
        (0..copies).flat_map(move |_| dash.iter().map(|&value| value.max(0.0)))
    }

    #[cfg(test)]
    pub(crate) fn normalized_dash(&self) -> Vec<f32> {
        Self::normalized_dash_iter(&self.dash).collect()
    }
}

#[derive(Clone, Debug)]
pub struct TextConfig {
    pub x: Precision,
    pub y: Precision,
    pub text: String,
    pub font_size: Precision,
    pub font_family: String,
    pub color: SingleColor,
    pub text_anchor: String,       // "start", "middle", "end"
    pub dominant_baseline: String, // "alphabetic", "hanging", "central", etc.
    pub font_weight: String,       // "normal", "bold", or numeric "400"
    pub font_style: String,        // "normal", "italic", or "oblique"
    pub opacity: Precision,
    pub angle: Precision, // Rotation angle in degrees
}

/// A colour ramp drawn as one rectangle, used by colour bars.
///
/// `stops` are `(offset, colour)` pairs with the offset in `0.0..=1.0`. The ramp
/// becomes a gradient *definition* in formats that have one (SVG `<linearGradient>`,
/// PDF shading); the rectangle merely references it. `field` names the data
/// field the ramp stands for, so the definition can be told apart in the output.
#[derive(Clone, Debug)]
pub struct GradientRectConfig {
    pub x: Precision,
    pub y: Precision,
    pub width: Precision,
    pub height: Precision,
    pub stops: Vec<(Precision, SingleColor)>,
    pub is_vertical: bool,
    /// The data field whose scale this ramp visualises.
    pub field: String,
}

/// A drawing target that receives shapes, paths, text and groups.
///
/// SVG, PNG, PDF, terminal and GPU output each implement this interface.
pub trait RenderBackend {
    /// Draws one shape at every position in a run.
    ///
    /// This is the only marker entry point, so adding a new marker shape does
    /// not change any backend. One item must look the same as the equivalent
    /// circle or path.
    fn draw_shape_run(&mut self, run: &ShapeRun<'_>);

    /// Draws one circle, as a one-item shape run.
    fn draw_circle(&mut self, config: CircleConfig) {
        let items = [ShapePlacement {
            x: config.x,
            y: config.y,
            scale: config.radius,
        }];
        self.draw_shape_run(&ShapeRun {
            template: ShapeTemplate::Circle,
            fill: config.fill,
            stroke: config.stroke,
            stroke_width: config.stroke_width,
            opacity: config.opacity,
            items: &items,
        });
    }

    /// Draws a rectangle with optional fill and stroke.
    fn draw_rect(&mut self, config: RectConfig);

    /// Draws a run of rectangles that share one paint.
    ///
    /// The default implementation forwards every item through `draw_rect`,
    /// preserving element scopes and order, so every backend supports runs
    /// without changes. Backends may override it to batch the geometry or
    /// hoist the shared paint.
    fn draw_rect_run(&mut self, run: &RectRun<'_>) {
        for (index, item) in run.items.iter().enumerate() {
            let element = run
                .elements
                .and_then(|elements| elements.get(index))
                .copied()
                .flatten();
            if let Some(element) = element {
                self.begin_element(element);
            }
            self.draw_rect(RectConfig {
                x: item.x,
                y: item.y,
                width: item.width,
                height: item.height,
                fill: run.fill,
                stroke: run.stroke,
                stroke_width: run.stroke_width,
                opacity: run.opacity,
            });
            if element.is_some() {
                self.end_element();
            }
        }
    }

    /// Draws a path made of open lines or closed outlines.
    fn draw_path(&mut self, config: PathConfig);

    /// Draws text at a position.
    ///
    /// Can fail when the backend has to find a real font and none of the
    /// requested families is available.
    fn draw_text(&mut self, config: TextConfig) -> Result<(), ChartonError>;

    /// Whether this backend can draw rotated text.
    fn supports_rotated_text(&self) -> bool {
        true
    }

    /// Draws a straight line between two points.
    fn draw_line(&mut self, config: LineConfig);

    /// Draws a rectangle filled with a smooth two-end colour ramp.
    fn draw_gradient_rect(&mut self, config: GradientRectConfig);

    /// Starts a named group of following drawing calls.
    ///
    /// The group carries what the part is (a mark, an axis, a legend entry) and
    /// may carry a rectangle to clip it to. Each group must be closed with
    /// [`RenderBackend::end_group`]; groups can be nested.
    fn begin_group(&mut self, group: &Group<'_>) {
        let _ = group;
    }

    /// Closes the innermost scope opened by [`RenderBackend::begin_group`].
    fn end_group(&mut self) {}

    /// Says that the next shapes all belong to one data value.
    ///
    /// The value is written on the shape itself so a page stylesheet can target
    /// it. Call [`RenderBackend::end_element`] when the value is finished.
    fn begin_element(&mut self, element: Element<'_>) {
        let _ = element;
    }

    /// Stops attaching the value set by [`RenderBackend::begin_element`].
    fn end_element(&mut self) {}
}

/// Something that can draw a mark's shapes for one chart panel.
pub trait MarkRenderer {
    /// Draws this mark into `backend` for the panel described by `context`.
    ///
    /// A faceted chart calls this once per panel, with the panel's own area and
    /// scales.
    fn render_marks(
        &self,
        backend: &mut dyn RenderBackend,
        context: &PanelContext,
    ) -> Result<(), ChartonError>;
}

/// `Layer` is the core trait for the layered grammar of graphics in Charton.
///
/// A layer represents a single component of a chart (e.g., a Scatter plot, a
/// Regression line, or a Bar set). It integrates metadata discovery
/// with the actual rendering logic.
///
/// The lifecycle of a Layer during the rendering pipeline is:
/// 1. **Statistics**: the mark's own summary (binning, stacking, density) is
///    applied to the dataset, per group. A faceted chart re-runs it per panel.
/// 2. **Discovery**: `LayeredChart` queries `get_data_bounds` to understand data ranges.
/// 3. **Training**: the engine aggregates those bounds into a scale. By default
///    one scale is shared by every layer and panel (*fixed*); a faceted chart
///    may instead train one per panel (`Free` / `FreeX` / `FreeY`).
/// 4. **Scales**: the engine passes the finished scales to the layer.
/// 5. **Rendering**: the engine calls `render_marks` to produce the final geometry.
pub trait Layer: MarkRenderer + Send + Sync {
    /// The mark type this layer draws (`"line"`, `"point"`, `"bar"`, ...).
    ///
    /// Used to give the layer's marks a `charton-mark-<type>` class and a
    /// `data-mark` attribute, so a stylesheet can treat a line differently from
    /// a band without counting elements. Layers with no mark return `""`.
    fn mark_type(&self) -> &'static str {
        ""
    }

    /// Returns true if this layer requires coordinate axes (X/Y) to be drawn.
    /// Some layers, like annotations or background fills, might not need them.
    fn requires_axes(&self) -> bool;

    /// Returns the data field name mapped to a specific visual channel (e.g., "horsepower" -> Color).
    fn get_field(&self, channel: Channel) -> Option<String>;

    /// Returns a display label for a channel, when the encoding set one.
    ///
    /// Used for axis and legend titles; layers without labels return `None`.
    fn get_label(&self, channel: Channel) -> Option<String> {
        let _ = channel;
        None
    }

    /// Returns a reference to the underlying Dataset.
    ///
    /// For faceting this is the data from *before* the mark's statistic, because
    /// a statistic may drop or reshape the very columns the facet is keyed on.
    /// See [`Layer::facet_partition`] and [`Layer::subset_rows`].
    fn get_dataset(&self) -> &Dataset;

    /// Returns the scale type the layer prefers for a channel.
    fn get_scale(&self, channel: Channel) -> Option<Scale>;

    /// Returns the expansion rules (padding/margins) requested by this layer for a channel.
    fn get_expand(&self, channel: Channel) -> Option<Expansion>;

    /// Whether this layer asked for a reversed positional axis.
    ///
    /// Defaults to `false` so non-positional layers ignore it.
    fn get_reverse(&self, channel: Channel) -> bool {
        let _ = channel;
        false
    }

    /// Returns the data range or category list this layer needs on a channel.
    fn get_data_bounds(&self, channel: Channel) -> Result<ScaleDomain, ChartonError>;

    /// Gives the layer the coordinate system and shared aesthetic scales it
    /// needs to draw. The coordinate system can differ per panel; the aesthetic
    /// scales are shared by the whole chart.
    fn inject_resolved_scales(
        &self,
        coord: Arc<dyn CoordinateTrait>,
        aesthetics: &GlobalAesthetics,
    );

    /// Partitions this layer's rows by the given facet `fields`.
    ///
    /// The result maps each combination of field values (in `fields` order) to
    /// the rows that carry it, so a panel can turn its `(field, value)` filter
    /// into a concrete set of rows via [`FacetPartition::row_indices`].
    ///
    /// Returns `Ok(None)` when the layer holds no facetable data (e.g. a pure
    /// annotation), in which case it is drawn unchanged on every panel.
    ///
    /// Implementations fail fast when a requested field is missing from their
    /// dataset, so a mistyped facet field is reported instead of silently
    /// leaving panels unfiltered.
    fn facet_partition(&self, fields: &[&str]) -> Result<Option<FacetPartition>, ChartonError> {
        let _ = fields;
        Ok(None)
    }

    /// Returns a copy of this layer containing only `rows`.
    ///
    /// This materializes one panel: the caller looks the panel's rows up in the
    /// partition returned by [`Layer::facet_partition`] and passes them here.
    ///
    /// Returns `Ok(None)` when the layer does not hold subsettable data.
    fn subset_rows(&self, rows: &[usize]) -> Result<Option<Arc<dyn Layer>>, ChartonError> {
        let _ = rows;
        Ok(None)
    }

    /// Returns a copy of this layer with its pre-statistic snapshot released.
    ///
    /// A statistic may keep the rows from before it ran so a faceted chart can
    /// re-run it per panel (see [`Layer::subset_rows`]). A chart with no facets
    /// never does that, so the snapshot is pure memory. The engine drops it from
    /// the mutable render path once it knows there are no facets.
    ///
    /// Layers that keep no snapshot may return `self` unchanged; they cannot be
    /// cloned through this trait, so `Chart<T>` is the only implementor and
    /// builds its copy directly.
    fn without_source_data(&self) -> Arc<dyn Layer>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(points: Vec<(Precision, Precision)>, topology: PathTopology) -> PathConfig {
        PathConfig {
            fill: SingleColor::none(),
            stroke: SingleColor::literal("black"),
            stroke_width: 1.0,
            ..PathConfig::new(points)
        }
        .with_topology(topology)
    }

    /// The GPU dash pattern follows the SVG rules: an odd pattern is repeated
    /// to alternate, non-positive entries clamp to zero, and a pattern with no
    /// positive entry collapses to a solid stroke (empty).
    #[test]
    fn normalized_dash_follows_svg_rules() {
        assert_eq!(
            path(vec![], PathTopology::Simple).normalized_dash(),
            Vec::<f32>::new()
        );

        let mut even = path(vec![], PathTopology::Simple);
        even.dash = vec![6.0, 4.0];
        assert_eq!(even.normalized_dash(), vec![6.0, 4.0]);

        let mut odd = path(vec![], PathTopology::Simple);
        odd.dash = vec![6.0, 4.0, 2.0];
        assert_eq!(odd.normalized_dash(), vec![6.0, 4.0, 2.0, 6.0, 4.0, 2.0]);

        let mut zero = path(vec![], PathTopology::Simple);
        zero.dash = vec![0.0, 0.0];
        assert!(zero.normalized_dash().is_empty());
    }

    /// A closed (`Complex` or `Convex`) path must have its first point
    /// re-appended for a segment-extruding backend, an open path must not, and
    /// an already-closed vertex loop must not get a duplicate.
    #[test]
    fn closed_path_stroke_closes_each_loop() {
        let open = vec![(0.0, 0.0), (1.0, 0.0), (0.5, 1.0)];
        assert!(PathConfig::stroke_closes(PathTopology::Complex, &open));
        assert!(PathConfig::stroke_closes(PathTopology::Convex, &open));
        assert!(!PathConfig::stroke_closes(PathTopology::Simple, &open));

        let closed = vec![(0.0, 0.0), (1.0, 0.0), (0.5, 1.0), (0.0, 0.0)];
        assert!(!PathConfig::stroke_closes(PathTopology::Complex, &closed));

        assert!(!PathConfig::stroke_closes(
            PathTopology::Complex,
            &[(0.0, 0.0)]
        ));

        // Every ring is closed independently.
        let mut config = PathConfig::from_subpaths(vec![
            vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 0.0)],
            vec![(2.0, 2.0), (4.0, 2.0), (4.0, 4.0)],
        ]);
        config.topology = PathTopology::Complex;
        assert!(PathConfig::stroke_closes(
            PathTopology::Complex,
            &config.subpaths[1]
        ));
    }
}
