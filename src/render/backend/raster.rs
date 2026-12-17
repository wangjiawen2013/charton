//! Draws a chart into an RGBA pixel buffer (PNG output).
//!
//! The backend keeps the common drawing operations fast without changing what
//! they mean:
//!
//! - solid axis-aligned rectangles are filled and stroked analytically;
//! - repeated markers reuse a pre-rendered stamp, so a scatter only touches the
//!   pixels each marker actually covers;
//! - dense solid polylines are painted as a union of round-capped segments
//!   instead of building one huge stroked path;
//! - text reuses cached glyph outlines and small coverage masks;
//! - anything unusual (rotation, soft clip edges, dashes, long segments) falls
//!   back to tiny-skia, so these fast routes change speed, not appearance.
//!
use crate::Precision;
use crate::core::font::{em_scale, line_metrics, run_width, shape};
use crate::core::layer::{
    GradientRectConfig, LineConfig, PathConfig, PathTopology, RectConfig, RectRun, RenderBackend,
    ShapeId, ShapePlacement, ShapeRun, ShapeTemplate, TextConfig,
};
use crate::core::semantic::Group;
use crate::error::ChartonError;
use crate::visual::color::SingleColor;
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, Pixmap, Rect as SkiaRect,
    Stroke, Transform,
};

/// Draws a chart into a pixel buffer.
///
/// Shapes are rasterised by tiny-skia. Repeated markers reuse a pre-drawn
/// version of the same shape at the same size, which makes large scatters and
/// bar charts much faster.
pub struct RasterBackend<'a> {
    /// The target pixel buffer to draw upon.
    pub pixmap: &'a mut Pixmap,
    /// Scales logical coordinates to output pixels.
    pub transform: Transform,
    /// The current clip rectangle in output pixels, or `None` when unclipped.
    ///
    /// The soft-edged mask for it is only built when a shape crosses the edge.
    clip: Option<ClipRect>,
    /// The mask for `clip`, built when a shape first crosses the edge.
    /// It is rebuilt when the clip rectangle changes.
    mask: Option<(ClipRect, Mask)>,
    /// Outer clip rectangles, restored when a group closes.
    clip_stack: Vec<Option<ClipRect>>,
    /// Shapes and pre-drawn copies reused during this drawing.
    shapes: ShapeCache,
    /// Scratch coverage buffer and touched-pixel list for direct dense
    /// polyline stroking. Sized lazily, reused across paths in one drawing.
    path_mask: Vec<u8>,
    path_touched: Vec<u32>,
}

impl<'a> RasterBackend<'a> {
    /// Creates a backend that draws into `pixmap` at `scale` pixels per unit.
    pub fn new(pixmap: &'a mut Pixmap, scale: Precision) -> Self {
        Self {
            pixmap,
            transform: Transform::from_scale(scale, scale),
            clip: None,
            mask: None,
            clip_stack: Vec::new(),
            shapes: ShapeCache::new(),
            path_mask: Vec::new(),
            path_touched: Vec::new(),
        }
    }

    /// Converts a clip rectangle to output pixels.
    fn device_clip(rect: &crate::coordinate::Rect, transform: &Transform) -> ClipRect {
        ClipRect {
            left: (rect.x as f32) * transform.sx,
            top: (rect.y as f32) * transform.sy,
            right: ((rect.x + rect.width) as f32) * transform.sx,
            bottom: ((rect.y + rect.height) as f32) * transform.sy,
        }
    }

    /// Builds the soft-edged mask for a clip rectangle.
    fn build_clip_mask(width: u32, height: u32, clip: ClipRect) -> Option<Mask> {
        let mut mask = Mask::new(width, height)?;
        let mut builder = PathBuilder::new();
        builder.push_rect(SkiaRect::from_ltrb(
            clip.left,
            clip.top,
            clip.right,
            clip.bottom,
        )?);
        let path = builder.finish()?;
        mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
        Some(mask)
    }

    /// Decides whether a shape is outside, inside or across the clip.
    fn clip_decision(&mut self, bounds: Bounds) -> Clip {
        let Some(clip) = self.clip else {
            return Clip::Inside;
        };
        if !bounds.intersects(clip) {
            return Clip::Cull;
        }
        if bounds.inside(clip) {
            return Clip::Inside;
        }
        // The shape crosses the edge, so use the soft mask. It is built once
        // for the whole clip rectangle, not for every shape.
        if self.mask.as_ref().map(|(rect, _)| *rect) != Some(clip) {
            self.mask = Self::build_clip_mask(self.pixmap.width(), self.pixmap.height(), clip)
                .map(|mask| (clip, mask));
        }
        if self.mask.is_some() {
            Clip::Masked
        } else {
            // If the mask cannot be allocated, draw unclipped.
            Clip::Inside
        }
    }

    /// The mask to use, or `None` for tiny-skia's faster unclipped path.
    fn clip_ref(decision: Clip, mask: &Option<(ClipRect, Mask)>) -> Option<&Mask> {
        if decision == Clip::Masked {
            mask.as_ref().map(|(_, mask)| mask)
        } else {
            None
        }
    }

    /// Returns the cached outline for `key`, building it on first use.
    fn outline_index(
        &mut self,
        key: ShapeKey,
        build: impl FnOnce() -> Option<(Path, FillRule)>,
    ) -> Option<usize> {
        if let Some(index) = self
            .shapes
            .outlines
            .iter()
            .position(|outline| outline.key == key)
        {
            return Some(index);
        }
        let (path, rule) = build()?;
        let bounds = path.bounds();
        self.shapes.outlines.push(Outline {
            key,
            path,
            rule,
            bounds: Bounds {
                left: bounds.left(),
                top: bounds.top(),
                right: bounds.right(),
                bottom: bounds.bottom(),
            },
        });
        Some(self.shapes.outlines.len() - 1)
    }

    /// The pixel bounds of one copy of a shape.
    fn placement_bounds(&self, outline: &Outline, item: ShapePlacement) -> Bounds {
        let transform = &self.transform;
        Bounds {
            left: (item.x + outline.bounds.left * item.scale) * transform.sx,
            top: (item.y + outline.bounds.top * item.scale) * transform.sy,
            right: (item.x + outline.bounds.right * item.scale) * transform.sx,
            bottom: (item.y + outline.bounds.bottom * item.scale) * transform.sy,
        }
    }

    /// Draws one copy of a shape.
    ///
    /// A shape outside the clip is skipped, a frequent shape fully inside is
    /// blitted from the cache, and everything else is drawn directly.
    #[allow(clippy::too_many_arguments)]
    fn paint_item(
        &mut self,
        key: ShapeKey,
        outline: usize,
        item: ShapePlacement,
        fill: Option<Color>,
        stroke: Option<Color>,
        stroke_width: Precision,
        solid: &Solid,
        paint: &mut Option<StampPaint>,
        tabulate: bool,
    ) {
        if item.scale <= 0.0 {
            return;
        }
        let bounds = {
            let outline = &self.shapes.outlines[outline];
            self.placement_bounds(outline, item)
        };
        let decision = self.clip_decision(bounds);
        if decision == Clip::Cull {
            return;
        }
        if decision == Clip::Inside
            && stroke.is_none()
            && fill.is_some()
            && self.try_stamp(key, outline, item, solid, paint, tabulate)
        {
            return;
        }

        let Self {
            pixmap,
            transform,
            mask,
            shapes,
            ..
        } = self;
        let outline = &shapes.outlines[outline];
        let clip = Self::clip_ref(decision, mask);
        let placed = transform
            .pre_translate(item.x, item.y)
            .pre_scale(item.scale, item.scale);

        if let Some(color) = fill {
            fill_path(pixmap, &outline.path, outline.rule, color, placed, clip);
        }
        if let Some(color) = stroke {
            // Scale the shape before stroking so the outline width stays the
            // requested size.
            let Some(path) = outline
                .path
                .clone()
                .transform(Transform::from_scale(item.scale, item.scale))
            else {
                return;
            };
            let style = Stroke {
                width: stroke_width,
                ..Default::default()
            };
            stroke_path(
                pixmap,
                &path,
                color,
                &style,
                transform.pre_translate(item.x, item.y),
                clip,
            );
        }
    }

    /// Draws one copy from the cached shape when one is ready.
    fn try_stamp(
        &mut self,
        key: ShapeKey,
        outline: usize,
        item: ShapePlacement,
        solid: &Solid,
        paint: &mut Option<StampPaint>,
        tabulate: bool,
    ) -> bool {
        let sx = self.transform.sx;
        let sy = self.transform.sy;
        // The cached copy depends on the shape size in pixels; the position
        // only picks which small offset inside it to use.
        let size = item.scale * sx;
        let (x, px) = phase_of(item.x * sx);
        let (y, py) = phase_of(item.y * sy);
        let phase = py * PHASES + px;

        let Self { pixmap, shapes, .. } = self;
        let Some(stamp) = shapes.stamp(key, size, size, outline) else {
            return false;
        };
        if tabulate {
            let table = paint.get_or_insert_with(|| StampPaint::new(solid));
            blit(pixmap, stamp, phase, x, y, table);
        } else {
            blit(pixmap, stamp, phase, x, y, solid);
        }
        true
    }

    /// Fills and strokes one path, shared by all path drawing.
    #[allow(clippy::too_many_arguments)]
    fn paint_path(
        &mut self,
        path: &Path,
        has_fill: bool,
        fill: &SingleColor,
        stroke: &SingleColor,
        stroke_width: Precision,
        opacity: Precision,
        dash: &[Precision],
        decision: Clip,
    ) {
        let fill = has_fill
            .then(|| self.to_skia_color(fill, opacity))
            .flatten();
        let stroke = if !stroke.is_none() && stroke_width > 0.0 {
            self.to_skia_color(stroke, opacity)
        } else {
            None
        };
        if fill.is_none() && stroke.is_none() {
            return;
        }

        let Self {
            pixmap,
            transform,
            mask,
            ..
        } = self;
        let clip = Self::clip_ref(decision, mask);

        if let Some(color) = fill {
            // Closed regions use even-odd so an inner ring punches a hole.
            fill_path(pixmap, path, FillRule::EvenOdd, color, *transform, clip);
        }

        if let Some(color) = stroke {
            let mut style = Stroke {
                width: stroke_width,
                // Match SVG's stroke-linejoin="round" / linecap="round".
                line_join: LineJoin::Round,
                line_cap: LineCap::Round,
                ..Default::default()
            };
            if !dash.is_empty() {
                style.dash = tiny_skia::StrokeDash::new(dash.to_vec(), 0.0);
            }
            stroke_path(pixmap, path, color, &style, *transform, clip);
        }
    }

    /// Strokes a dense, simple polyline directly through a reusable coverage
    /// mask instead of building a stroked path.
    ///
    /// This is the generic path primitive's fast route for solid, axis-aligned
    /// open strokes with many short segments (line charts, trajectories, path
    /// marks). Each segment contributes a capsule (the round-join/round-cap
    /// stroke region); the union is accumulated in a scratch mask and blended
    /// once, so transparency never double-blends at joins. Large segments or
    /// complex work fall back to the general stroker.
    fn try_dense_polyline_stroke(
        &mut self,
        subpaths: &[Vec<(Precision, Precision)>],
        stroke: &SingleColor,
        stroke_width: Precision,
        opacity: Precision,
    ) -> bool {
        const MIN_POINTS: usize = 64;
        const MAX_SEGMENT_CELLS: f64 = 65_536.0;
        const MAX_TOTAL_CELLS: f64 = 8_000_000.0;

        let total_points: usize = subpaths.iter().map(Vec::len).sum();
        if total_points < MIN_POINTS {
            return false;
        }
        if stroke.is_none() || stroke_width <= 0.0 {
            return false;
        }
        let transform = self.transform;
        if transform.kx != 0.0
            || transform.ky != 0.0
            || transform.sx <= 0.0
            || (transform.sx - transform.sy).abs() > f32::EPSILON * transform.sx.max(1.0)
        {
            return false;
        }

        let sx = transform.sx;
        let sy = transform.sy;
        let tx = transform.tx;
        let ty = transform.ty;
        let radius = stroke_width * sx / 2.0;
        let cover = radius + 0.5;

        // One prepass: device bounds and a work estimate. Reject unusual
        // geometry so the general path stroker keeps handling long segments.
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut total_cells = 0.0_f64;
        for points in subpaths {
            let mut previous: Option<(f32, f32)> = None;
            for &(lx, ly) in points {
                let x = lx * sx + tx;
                let y = ly * sy + ty;
                if !x.is_finite() || !y.is_finite() {
                    return false;
                }
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                if let Some((x0, y0)) = previous {
                    let cells_x = ((x - x0).abs() + 2.0 * cover).ceil().max(1.0) as f64;
                    let cells_y = ((y - y0).abs() + 2.0 * cover).ceil().max(1.0) as f64;
                    let cells = cells_x * cells_y;
                    if cells > MAX_SEGMENT_CELLS {
                        return false;
                    }
                    total_cells += cells;
                    if total_cells > MAX_TOTAL_CELLS {
                        return false;
                    }
                }
                previous = Some((x, y));
            }
        }
        if !min_x.is_finite() {
            return false;
        }
        let decision = self.clip_decision(Bounds {
            left: min_x - radius,
            top: min_y - radius,
            right: max_x + radius,
            bottom: max_y + radius,
        });
        if decision == Clip::Cull {
            return true;
        }
        if decision != Clip::Inside {
            return false;
        }

        let pixmap_width = self.pixmap.width() as i32;
        let pixmap_height = self.pixmap.height() as i32;
        let width_usize = pixmap_width as usize;
        let mask_len = width_usize * pixmap_height as usize;
        if self.path_mask.len() < mask_len {
            self.path_mask.resize(mask_len, 0);
        }
        self.path_touched.clear();

        // Rasterise the union of capsules into the scratch mask.
        for points in subpaths {
            let mut previous: Option<(f32, f32)> = None;
            for &(lx, ly) in points {
                let x1 = lx * sx + tx;
                let y1 = ly * sy + ty;
                if let Some((x0, y0)) = previous {
                    let seg_min_x = x0.min(x1) - cover;
                    let seg_max_x = x0.max(x1) + cover;
                    let seg_min_y = y0.min(y1) - cover;
                    let seg_max_y = y0.max(y1) + cover;
                    let px0 = (seg_min_x.floor() as i32).max(0);
                    let px1 = (seg_max_x.ceil() as i32).min(pixmap_width);
                    let py0 = (seg_min_y.floor() as i32).max(0);
                    let py1 = (seg_max_y.ceil() as i32).min(pixmap_height);
                    if px0 >= px1 || py0 >= py1 {
                        previous = Some((x1, y1));
                        continue;
                    }
                    let dx = x1 - x0;
                    let dy = y1 - y0;
                    let len2 = dx * dx + dy * dy;
                    let inv_len2 = if len2 > 0.0 { 1.0 / len2 } else { 0.0 };
                    for py in py0..py1 {
                        let cy = py as f32 + 0.5;
                        let row = py as usize * width_usize;
                        for px in px0..px1 {
                            let cx = px as f32 + 0.5;
                            let t = if len2 > 0.0 {
                                (((cx - x0) * dx + (cy - y0) * dy) * inv_len2).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            let qx = x0 + t * dx;
                            let qy = y0 + t * dy;
                            let dist_x = cx - qx;
                            let dist_y = cy - qy;
                            let distance = (dist_x * dist_x + dist_y * dist_y).sqrt();
                            let coverage = (cover - distance).clamp(0.0, 1.0);
                            if coverage <= 0.0 {
                                continue;
                            }
                            let value = (coverage * 255.0 + 0.5) as u8;
                            if value == 0 {
                                continue;
                            }
                            let index = row + px as usize;
                            let slot = &mut self.path_mask[index];
                            if *slot == 0 {
                                self.path_touched.push(index as u32);
                            }
                            if value > *slot {
                                *slot = value;
                            }
                        }
                    }
                }
                previous = Some((x1, y1));
            }
        }

        // Composite the accumulated coverage once with the stroke's paint.
        let solid = Solid::new(stroke.rgba(), opacity);
        if solid.alpha == 0 {
            for &index in &self.path_touched {
                self.path_mask[index as usize] = 0;
            }
            self.path_touched.clear();
            return true;
        }
        let table = StampPaint::new(&solid);
        let Self {
            pixmap,
            path_mask,
            path_touched,
            ..
        } = self;
        let data = pixmap.data_mut();
        for &index in path_touched.iter() {
            let index = index as usize;
            let coverage = path_mask[index];
            path_mask[index] = 0;
            if coverage == 0 {
                continue;
            }
            let (source, alpha) = table.source(coverage as usize);
            if alpha == 0 {
                continue;
            }
            let offset = index * 4;
            let target = &mut data[offset..offset + 4];
            if alpha == 255 {
                target[0] = source[0] as u8;
                target[1] = source[1] as u8;
                target[2] = source[2] as u8;
                target[3] = 255;
                continue;
            }
            let inverse = 255 - alpha;
            for (channel, source) in source.iter().enumerate() {
                target[channel] =
                    (*source + (u32::from(target[channel]) * inverse + 127) / 255).min(255) as u8;
            }
            target[3] = (alpha + (u32::from(target[3]) * inverse + 127) / 255).min(255) as u8;
        }
        path_touched.clear();
        true
    }

    /// Draws one rectangle with paint state already resolved by the caller.
    fn draw_rect_prepared(&mut self, config: RectConfig, paint: &RectPaint) {
        if paint.fill_color.is_none() && paint.stroke_color.is_none() {
            return;
        }
        let Some(rect) = SkiaRect::from_xywh(config.x, config.y, config.width, config.height)
        else {
            return;
        };

        let bounds = Bounds {
            left: config.x * self.transform.sx,
            top: config.y * self.transform.sy,
            right: (config.x + config.width) * self.transform.sx,
            bottom: (config.y + config.height) * self.transform.sy,
        };
        let decision = self.clip_decision(bounds);
        if decision == Clip::Cull {
            return;
        }

        // A solid rectangle inside the clip can use a cached stamp when one is
        // ready. Large or arbitrary-sized rectangles fall through to the direct
        // raster path below.
        if paint.fill_color.is_some()
            && paint.stroke_color.is_none()
            && decision == Clip::Inside
            && let Some(outline) = self.outline_index(ShapeKey::Rect, unit_square)
        {
            let transform = self.transform;
            let width = config.width * transform.sx;
            let height = config.height * transform.sy;
            let solid = paint
                .fill_solid
                .as_ref()
                .expect("a present fill colour has a solid");
            let centre_x = (config.x + config.width / 2.0) * transform.sx;
            let centre_y = (config.y + config.height / 2.0) * transform.sy;
            let Self { pixmap, shapes, .. } = self;
            if let Some(stamp) = shapes.stamp(ShapeKey::Rect, width, height, outline) {
                let (x, px) = phase_of(centre_x);
                let (y, py) = phase_of(centre_y);
                blit(pixmap, stamp, py * PHASES + px, x, y, solid);
                return;
            }
        }

        // Axis-aligned solid rectangles are rasterised analytically with the
        // same coverage model as tiny-skia, without building a path per shape.
        if decision == Clip::Inside && self.transform.kx == 0.0 && self.transform.ky == 0.0 {
            let t = self.transform;
            let ax = config.x * t.sx + t.tx;
            let bx = (config.x + config.width) * t.sx + t.tx;
            let ay = config.y * t.sy + t.ty;
            let by = (config.y + config.height) * t.sy + t.ty;
            let (left, right) = (ax.min(bx), ax.max(bx));
            let (top, bottom) = (ay.min(by), ay.max(by));
            if let Some(solid) = &paint.fill_solid {
                fill_solid_device_rect(self.pixmap, left, top, right, bottom, solid);
            }
            if paint.stroke_color.is_some()
                && config.stroke_width > 0.0
                && let Some(solid) = &paint.stroke_solid
            {
                let half_x = config.stroke_width * t.sx / 2.0;
                let half_y = config.stroke_width * t.sy / 2.0;
                stroke_solid_device_rect(
                    self.pixmap,
                    left,
                    top,
                    right,
                    bottom,
                    half_x,
                    half_y,
                    solid,
                );
            }
            return;
        }

        if let Some(color) = paint.fill_color {
            let mut skia_paint = Paint::default();
            skia_paint.set_color(color);
            skia_paint.anti_alias = true;
            let clip = Self::clip_ref(decision, &self.mask);
            self.pixmap
                .fill_rect(rect, &skia_paint, self.transform, clip);
        }

        if let Some(color) = paint.stroke_color {
            let style = Stroke {
                width: config.stroke_width,
                line_join: LineJoin::Miter,
                ..Default::default()
            };
            let path = PathBuilder::from_rect(rect);
            let clip = Self::clip_ref(decision, &self.mask);
            stroke_path(self.pixmap, &path, color, &style, self.transform, clip);
        }
    }

    /// Converts a `SingleColor` and a `Precision` opacity into a tiny-skia `Color`.
    /// Returns `None` if the color is set to "none".
    #[inline]
    fn to_skia_color(&self, color: &SingleColor, opacity: Precision) -> Option<Color> {
        if color.is_none() {
            return None;
        }

        let rgba = color.rgba();
        Color::from_rgba(rgba[0], rgba[1], rgba[2], rgba[3] * opacity)
    }
}

/// A box in output pixels.
#[derive(Copy, Clone, Debug)]
struct Bounds {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Bounds {
    /// Whether the box touches the clip rectangle.
    fn intersects(self, clip: ClipRect) -> bool {
        self.right > clip.left
            && self.left < clip.right
            && self.bottom > clip.top
            && self.top < clip.bottom
    }

    /// Whether the box is fully inside the clip rectangle.
    fn inside(self, clip: ClipRect) -> bool {
        self.left >= clip.left
            && self.right <= clip.right
            && self.top >= clip.top
            && self.bottom <= clip.bottom
    }
}

/// A clip rectangle in output pixels.
#[derive(Copy, Clone, Debug, PartialEq)]
struct ClipRect {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl ClipRect {
    /// The overlap of two clips: nesting can only make it smaller.
    const fn intersect(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }
}

/// What the clip means for one shape.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Clip {
    /// Outside the clip: draw nothing.
    Cull,
    /// Fully inside: no mask needed.
    Inside,
    /// Crosses the edge: use the soft mask.
    Masked,
}

/// Which shape an outline belongs to.
///
/// A circle uses the same outline for every radius, because the copy is scaled
/// when drawn. Other shapes are keyed by their [`ShapeId`], and rectangles have
/// their own entry.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum ShapeKey {
    Circle,
    Path(ShapeId),
    Rect,
}

/// A reusable shape at unit size and how its inside is decided.
struct Outline {
    key: ShapeKey,
    path: Path,
    rule: FillRule,
    /// The outline's extent in the template's own units, before placement.
    bounds: Bounds,
}

/// The key for one shape at one pixel size.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct StampKey {
    shape: ShapeKey,
    /// Pixel width and height, rounded to `SIZE_STEP` steps.
    width: u32,
    height: u32,
}

/// A pre-drawn copy of one shape at one pixel size, stored at each small
/// position offset.
///
/// It stores only how much each pixel is covered, not the colour, so it can be
/// reused with any paint.
struct Stamp {
    /// Offset from the shape position to the cached copy's top-left pixel.
    left: i32,
    top: i32,
    /// Full cached-copy extent, used to select the unchecked blit loop.
    width: i32,
    height: i32,
    /// Covered pixels for each offset, packed as `dy << 16 | dx << 8 | coverage`.
    /// Only covered pixels are stored, so copying skips the empty area around
    /// a marker.
    pixels: Vec<Vec<u32>>,
    /// Memory this entry accounts for, used by the cache budget.
    bytes: usize,
    /// Last time this entry was used, for eviction.
    last_used: u64,
}

/// All shapes and cached copies kept during one drawing.
struct ShapeCache {
    outlines: Vec<Outline>,
    /// Stamp keys mapped to slots in `stamp_store`.
    stamps: HashMap<StampKey, usize>,
    /// Built stamps. Slots stay stable for the whole drawing, so a repeated
    /// size can bypass the map lookup.
    stamp_store: Vec<Option<Stamp>>,
    /// Free slots left by evicted stamps, reused before growing the store.
    free_slots: Vec<usize>,
    /// The stamp resolved by the previous copy, keyed by shape size.
    last_stamp: Option<(StampKey, usize)>,
    /// Request counts for sizes that do not have a cached copy yet.
    hits: HashMap<StampKey, u32>,
    stamp_bytes: usize,
    tick: u64,
}

/// Position steps per axis for cached shapes.
///
/// Cached copies snap the marker position to a quarter pixel. The tiny shift
/// is barely visible and makes repeated markers much faster.
const PHASES: usize = 4;

/// Shapes larger than this many square pixels are drawn directly.
///
/// A cached copy costs memory and time in proportion to its area, and large
/// shapes are rare, so caching them does not pay off.
const STAMP_MAX_AREA: f32 = 1024.0;

/// Total memory the cached copies may use.
const STAMP_MEMORY_BUDGET: usize = 8 * 1024 * 1024;

/// Most pending size counts kept before starting over.
const STAMP_PENDING_LIMIT: usize = 4096;

/// Size cache granularity per pixel.
const SIZE_STEP: f32 = 8.0;

/// A shape size must be drawn this many times before it is cached.
///
/// Building the cached copy is about as costly as a few dozen direct draws, so
/// a legend key or a single bubble is drawn directly while a scatter is cached.
const STAMP_BUILD_HITS: u32 = 32;

/// A short run uses the colour directly instead of building a lookup table.
const STAMP_PAINT_MIN_ITEMS: usize = 16;

impl ShapeCache {
    fn new() -> Self {
        Self {
            outlines: Vec::new(),
            stamps: HashMap::new(),
            stamp_store: Vec::new(),
            free_slots: Vec::new(),
            last_stamp: None,
            hits: HashMap::new(),
            stamp_bytes: 0,
            tick: 0,
        }
    }

    /// The cached copy for `key` at this size, if it is ready.
    /// `None` means draw directly this time.
    fn stamp(&mut self, key: ShapeKey, width: f32, height: f32, outline: usize) -> Option<&Stamp> {
        if !(width > 0.0 && height > 0.0) {
            return None;
        }
        let quantised_width = (width * SIZE_STEP).round() as u32;
        let quantised_height = (height * SIZE_STEP).round() as u32;
        if quantised_width == 0 || quantised_height == 0 {
            return None;
        }

        // The cap is on the shape's own extent, not on the scale: a circle's
        // bounding box is twice its radius while a square's is its side.
        let bounds = &self.outlines[outline].bounds;
        let extent_x = (bounds.right - bounds.left) * width;
        let extent_y = (bounds.bottom - bounds.top) * height;
        if extent_x * extent_y > STAMP_MAX_AREA {
            return None;
        }

        let stamp_key = StampKey {
            shape: key,
            width: quantised_width,
            height: quantised_height,
        };
        if let Some((last_key, index)) = self.last_stamp
            && last_key == stamp_key
            && self.stamp_store.get(index).is_some_and(Option::is_some)
        {
            self.tick = self.tick.wrapping_add(1);
            let tick = self.tick;
            if let Some(stamp) = self.stamp_store.get_mut(index).and_then(Option::as_mut) {
                stamp.last_used = tick;
            }
            return self.stamp_store.get(index).and_then(Option::as_ref);
        }
        self.prepare_stamp(stamp_key, outline, quantised_width, quantised_height);
        let index = *self.stamps.get(&stamp_key)?;
        self.last_stamp = Some((stamp_key, index));
        self.stamp_store.get(index).and_then(Option::as_ref)
    }

    /// Updates a stamp's use count and builds it once it has been drawn often
    /// enough. Returns nothing, so the cache borrow ends before the caller
    /// reads the stamp.
    fn prepare_stamp(
        &mut self,
        key: StampKey,
        outline: usize,
        quantised_width: u32,
        quantised_height: u32,
    ) {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;

        if let Some(&index) = self.stamps.get(&key)
            && let Some(stamp) = self.stamp_store.get_mut(index).and_then(Option::as_mut)
        {
            stamp.last_used = tick;
            return;
        }

        // Keep the hit count separate from the built copies: many different
        // sizes can be in use at once, and a size must keep its progress while
        // other sizes are being drawn.
        if !self.hits.contains_key(&key) && self.hits.len() >= STAMP_PENDING_LIMIT {
            self.hits.clear();
        }
        let hits = self.hits.entry(key).or_insert(0);
        *hits = hits.saturating_add(1);
        if *hits < STAMP_BUILD_HITS {
            return;
        }
        self.hits.remove(&key);

        let Some(mut stamp) = build_stamp(
            &self.outlines[outline],
            quantised_width as f32 / SIZE_STEP,
            quantised_height as f32 / SIZE_STEP,
        ) else {
            return;
        };
        stamp.last_used = tick;
        self.stamp_bytes = self.stamp_bytes.saturating_add(stamp.bytes);
        let index = if let Some(free) = self.free_slots.pop() {
            self.stamp_store[free] = Some(stamp);
            free
        } else {
            self.stamp_store.push(Some(stamp));
            self.stamp_store.len() - 1
        };
        self.stamps.insert(key, index);
        self.last_stamp = Some((key, index));
        self.evict_over_budget(key);
    }

    /// Drops the least recently used stamps until the cache fits its budget.
    fn evict_over_budget(&mut self, keep: StampKey) {
        while self.stamp_bytes > STAMP_MEMORY_BUDGET {
            let oldest = self
                .stamps
                .iter()
                .filter(|(entry_key, _)| **entry_key != keep)
                .filter_map(|(entry_key, &index)| {
                    self.stamp_store
                        .get(index)
                        .and_then(Option::as_ref)
                        .map(|stamp| (*entry_key, stamp.last_used))
                })
                .min_by_key(|(_, last_used)| *last_used)
                .map(|(entry_key, _)| entry_key);
            let Some(oldest) = oldest else {
                break;
            };
            if let Some(index) = self.stamps.remove(&oldest) {
                if let Some(removed) = self.stamp_store.get_mut(index).and_then(Option::take) {
                    self.stamp_bytes -= removed.bytes;
                    self.free_slots.push(index);
                }
                if self.last_stamp.is_some_and(|(key, _)| key == oldest) {
                    self.last_stamp = None;
                }
            }
        }
    }
}

/// Pre-draws one shape at one pixel size for every position offset.
///
/// The shape is filled with tiny-skia into a small pixmap and only the alpha
/// is kept, so the edges match a normal fill.
fn build_stamp(outline: &Outline, width: f32, height: f32) -> Option<Stamp> {
    // One extra pixel on each side leaves room for soft edges and the largest
    // position shift.
    let left = (outline.bounds.left * width).floor() as i32 - 2;
    let top = (outline.bounds.top * height).floor() as i32 - 2;
    let right = (outline.bounds.right * width).ceil() as i32 + 2;
    let bottom = (outline.bounds.bottom * height).ceil() as i32 + 2;
    let stamp_width = right - left;
    let stamp_height = bottom - top;
    if stamp_width <= 0 || stamp_height <= 0 {
        return None;
    }

    let mut phases = Vec::with_capacity(PHASES * PHASES);
    for py in 0..PHASES {
        for px in 0..PHASES {
            let mut pixmap = Pixmap::new(stamp_width as u32, stamp_height as u32)?;
            let mut paint = Paint::default();
            // White, so the alpha channel is the coverage itself.
            paint.set_color(Color::WHITE);
            paint.anti_alias = true;
            let transform = Transform::from_translate(
                -(left as f32) + px as f32 / PHASES as f32,
                -(top as f32) + py as f32 / PHASES as f32,
            )
            .pre_scale(width, height);
            pixmap.fill_path(&outline.path, &paint, outline.rule, transform, None);

            let mut covered = Vec::new();
            let (pixels, _) = pixmap.data().as_chunks::<4>();
            for (index, rgba) in pixels.iter().enumerate() {
                if rgba[3] == 0 {
                    continue;
                }
                let dx = index as i32 % stamp_width;
                let dy = index as i32 / stamp_width;
                covered.push(((dy as u32) << 16) | ((dx as u32) << 8) | u32::from(rgba[3]));
            }
            phases.push(covered);
        }
    }

    let bytes = phases
        .iter()
        .map(|phase| {
            phase.capacity() * std::mem::size_of::<u32>() + std::mem::size_of::<Vec<u32>>()
        })
        .sum();

    Some(Stamp {
        left,
        top,
        width: stamp_width,
        height: stamp_height,
        pixels: phases,
        bytes,
        last_used: 0,
    })
}

/// One colour ready to blend onto pixels.
struct Solid {
    /// Colour channels from 0 to 255.
    color: [u32; 3],
    /// Overall alpha from 0 to 255.
    alpha: u32,
}

impl Solid {
    fn new(rgba: [f32; 4], opacity: Precision) -> Self {
        let channel = |value: f32| (value * 255.0).round().clamp(0.0, 255.0) as u32;
        let color = [channel(rgba[0]), channel(rgba[1]), channel(rgba[2])];
        let alpha = channel(rgba[3] * opacity);
        Self { color, alpha }
    }

    /// The colour and alpha after applying one coverage value.
    #[inline]
    fn source(&self, coverage: usize) -> ([u32; 3], u32) {
        let alpha = (coverage as u32 * self.alpha + 127) / 255;
        let color = self.color.map(|channel| (channel * alpha + 127) / 255);
        (color, alpha)
    }
}

/// One run's colour, precomputed for every coverage value.
struct StampPaint {
    /// Effective alpha for each coverage value.
    alpha: [u8; 256],
    /// Premultiplied colour for each effective alpha.
    source: [[u8; 256]; 3],
}

impl StampPaint {
    fn new(solid: &Solid) -> Self {
        let mut paint = Self {
            alpha: [0; 256],
            source: [[0; 256]; 3],
        };
        for coverage in 0..256 {
            let (source, alpha) = solid.source(coverage);
            paint.alpha[coverage] = alpha as u8;
            for (channel, value) in source.iter().enumerate() {
                paint.source[channel][alpha as usize] = *value as u8;
            }
        }
        paint
    }

    #[inline]
    fn source(&self, coverage: usize) -> ([u32; 3], u32) {
        let alpha = self.alpha[coverage];
        (
            [
                u32::from(self.source[0][alpha as usize]),
                u32::from(self.source[1][alpha as usize]),
                u32::from(self.source[2][alpha as usize]),
            ],
            u32::from(alpha),
        )
    }
}

/// The colour data a cached-copy blit needs.
trait CoveragePaint {
    /// The colour and alpha to blend for one coverage value.
    fn source(&self, coverage: usize) -> ([u32; 3], u32);
}

impl CoveragePaint for Solid {
    #[inline]
    fn source(&self, coverage: usize) -> ([u32; 3], u32) {
        Solid::source(self, coverage)
    }
}

impl CoveragePaint for StampPaint {
    #[inline]
    fn source(&self, coverage: usize) -> ([u32; 3], u32) {
        StampPaint::source(self, coverage)
    }
}

/// Splits a pixel coordinate into a whole pixel and a position step.
fn phase_of(value: f32) -> (i32, usize) {
    let base = value.floor();
    let mut phase = ((value - base) * PHASES as f32).round() as usize;
    let mut origin = base as i32;
    if phase == PHASES {
        phase = 0;
        origin += 1;
    }
    (origin, phase)
}

/// Draws a cached shape copy onto the pixmap.
fn blit<P: CoveragePaint>(
    pixmap: &mut Pixmap,
    stamp: &Stamp,
    phase: usize,
    x: i32,
    y: i32,
    paint: &P,
) {
    let x0 = x + stamp.left;
    let y0 = y + stamp.top;
    let width = pixmap.width() as i32;
    let height = pixmap.height() as i32;
    let data = pixmap.data_mut();
    let stride = width as usize;

    // Most copies lie fully inside the canvas; the unchecked loop skips two
    // bounds comparisons per covered pixel.
    let fully_inside =
        x0 >= 0 && y0 >= 0 && x0 + stamp.width <= width && y0 + stamp.height <= height;
    if fully_inside {
        for &pixel in &stamp.pixels[phase] {
            let dx = ((pixel >> 8) & 0xff) as i32;
            let dy = ((pixel >> 16) & 0xff) as i32;
            let px = (x0 + dx) as usize;
            let py = (y0 + dy) as usize;
            let coverage = (pixel & 0xff) as usize;
            let (source, alpha) = paint.source(coverage);
            let inverse = 255 - alpha;
            let index = (py * stride + px) * 4;
            let target = &mut data[index..index + 4];
            for (channel, source) in source.iter().enumerate() {
                target[channel] =
                    (*source + (u32::from(target[channel]) * inverse + 127) / 255).min(255) as u8;
            }
            target[3] = (alpha + (u32::from(target[3]) * inverse + 127) / 255).min(255) as u8;
        }
        return;
    }

    for &pixel in &stamp.pixels[phase] {
        let dx = ((pixel >> 8) & 0xff) as i32;
        let dy = ((pixel >> 16) & 0xff) as i32;
        let px = x0 + dx;
        let py = y0 + dy;
        if px < 0 || py < 0 || px >= width || py >= height {
            continue;
        }
        let coverage = (pixel & 0xff) as usize;
        let (source, alpha) = paint.source(coverage);
        let inverse = 255 - alpha;
        let index = (py as usize * width as usize + px as usize) * 4;
        let target = &mut data[index..index + 4];
        for (channel, source) in source.iter().enumerate() {
            target[channel] =
                (*source + (u32::from(target[channel]) * inverse + 127) / 255).min(255) as u8;
        }
        target[3] = (alpha + (u32::from(target[3]) * inverse + 127) / 255).min(255) as u8;
    }
}

/// Draws a cached glyph mask at an integer pixel origin.
fn blit_glyph_mask(
    pixmap: &mut Pixmap,
    mask: &CachedGlyphMask,
    base_x: i32,
    base_y: i32,
    paint: &StampPaint,
) {
    let x0 = base_x + mask.left;
    let y0 = base_y + mask.top;
    let width = pixmap.width() as i32;
    let height = pixmap.height() as i32;
    let stride = width as usize;
    let data = pixmap.data_mut();
    let fully_inside = x0 >= 0 && y0 >= 0 && x0 + mask.width <= width && y0 + mask.height <= height;
    if fully_inside {
        for &pixel in &mask.pixels {
            let dx = ((pixel >> 8) & 0xff) as i32;
            let dy = ((pixel >> 16) & 0xff) as i32;
            let px = (x0 + dx) as usize;
            let py = (y0 + dy) as usize;
            let coverage = (pixel & 0xff) as usize;
            let (source, alpha) = paint.source(coverage);
            let inverse = 255 - alpha;
            let index = (py * stride + px) * 4;
            let target = &mut data[index..index + 4];
            for (channel, source) in source.iter().enumerate() {
                target[channel] =
                    (*source + (u32::from(target[channel]) * inverse + 127) / 255).min(255) as u8;
            }
            target[3] = (alpha + (u32::from(target[3]) * inverse + 127) / 255).min(255) as u8;
        }
    } else {
        for &pixel in &mask.pixels {
            let dx = ((pixel >> 8) & 0xff) as i32;
            let dy = ((pixel >> 16) & 0xff) as i32;
            let px = x0 + dx;
            let py = y0 + dy;
            if px < 0 || py < 0 || px >= width || py >= height {
                continue;
            }
            let coverage = (pixel & 0xff) as usize;
            let (source, alpha) = paint.source(coverage);
            let inverse = 255 - alpha;
            let index = (py as usize * width as usize + px as usize) * 4;
            let target = &mut data[index..index + 4];
            for (channel, source) in source.iter().enumerate() {
                target[channel] =
                    (*source + (u32::from(target[channel]) * inverse + 127) / 255).min(255) as u8;
            }
            target[3] = (alpha + (u32::from(target[3]) * inverse + 127) / 255).min(255) as u8;
        }
    }
}

/// A circle of radius 1.
fn unit_circle() -> Option<(Path, FillRule)> {
    let mut builder = PathBuilder::new();
    builder.push_circle(0.0, 0.0, 1.0);
    Some((builder.finish()?, FillRule::Winding))
}

/// A square from (0, 0) to (1, 1).
fn unit_square() -> Option<(Path, FillRule)> {
    let rect = SkiaRect::from_ltrb(-0.5, -0.5, 0.5, 0.5)?;
    let mut builder = PathBuilder::new();
    builder.push_rect(rect);
    Some((builder.finish()?, FillRule::Winding))
}

/// A closed path at unit size and how its inside is decided.
fn unit_path(
    subpaths: &[Vec<(Precision, Precision)>],
    topology: PathTopology,
) -> Option<(Path, FillRule)> {
    let path = build_path(subpaths, None, true)?;
    let rule = if matches!(topology, PathTopology::Complex) {
        // An inner ring is a hole, which needs the parity rule.
        FillRule::EvenOdd
    } else {
        // A single convex ring fills the same under either rule.
        FillRule::Winding
    };
    Some((path, rule))
}

/// Builds a path from parts, moved and scaled when `placement` is set.
fn build_path(
    subpaths: &[Vec<(Precision, Precision)>],
    placement: Option<ShapePlacement>,
    close: bool,
) -> Option<Path> {
    let mut builder = PathBuilder::new();
    let mut has_points = false;
    for points in subpaths {
        if points.is_empty() {
            continue;
        }
        has_points = true;
        for (index, (x, y)) in points.iter().enumerate() {
            let (x, y) = placement.map_or((*x, *y), |placement| placement.place(*x, *y));
            if index == 0 {
                builder.move_to(x, y);
            } else {
                builder.line_to(x, y);
            }
        }
        if close {
            builder.close();
        }
    }
    has_points.then(|| builder.finish()).flatten()
}

/// Fills a path.
fn fill_path(
    pixmap: &mut Pixmap,
    path: &Path,
    rule: FillRule,
    color: Color,
    transform: Transform,
    clip: Option<&Mask>,
) {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pixmap.fill_path(path, &paint, rule, transform, clip);
}

/// Draws a path's outline.
fn stroke_path(
    pixmap: &mut Pixmap,
    path: &Path,
    color: Color,
    stroke: &Stroke,
    transform: Transform,
    clip: Option<&Mask>,
) {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pixmap.stroke_path(path, &paint, stroke, transform, clip);
}

/// The colours and cached solids for one rectangle paint, prepared once per
/// rectangle or once per run.
struct RectPaint {
    fill_color: Option<Color>,
    stroke_color: Option<Color>,
    fill_solid: Option<Solid>,
    stroke_solid: Option<Solid>,
}

impl RectPaint {
    fn new(
        fill: &SingleColor,
        stroke: &SingleColor,
        stroke_width: Precision,
        opacity: Precision,
    ) -> Self {
        let color_of = |color: &SingleColor, factor: Precision| -> Option<Color> {
            if color.is_none() {
                return None;
            }
            let rgba = color.rgba();
            Color::from_rgba(rgba[0], rgba[1], rgba[2], rgba[3] * factor)
        };
        let fill_color = color_of(fill, opacity);
        let stroke_color = if stroke_width > 0.0 {
            color_of(stroke, 1.0)
        } else {
            None
        };
        Self {
            fill_solid: fill_color.map(|_| Solid::new(fill.rgba(), opacity)),
            stroke_solid: stroke_color.map(|_| Solid::new(stroke.rgba(), 1.0)),
            fill_color,
            stroke_color,
        }
    }
}

/// Blends one pixel of a solid colour with a coverage value (0..=255).
#[inline]
fn blend_pixel(
    data: &mut [u8],
    width: usize,
    height: usize,
    px: i32,
    py: i32,
    solid: &Solid,
    coverage: u32,
) {
    if coverage == 0 {
        return;
    }
    debug_assert!(px >= 0 && py >= 0 && px < width as i32 && py < height as i32);
    let (source, alpha) = solid.source(coverage as usize);
    if alpha == 0 {
        return;
    }
    let index = (py as usize * width + px as usize) * 4;
    let target = &mut data[index..index + 4];
    if alpha == 255 {
        target[0] = source[0] as u8;
        target[1] = source[1] as u8;
        target[2] = source[2] as u8;
        target[3] = 255;
        return;
    }
    let inverse = 255 - alpha;
    for (channel, src) in source.iter().enumerate() {
        target[channel] =
            (*src + (u32::from(target[channel]) * inverse + 127) / 255).min(255) as u8;
    }
    target[3] = (alpha + (u32::from(target[3]) * inverse + 127) / 255).min(255) as u8;
}

/// Fraction of pixel `p` covered by the interval `[a, b]`.
#[inline]
fn span_coverage(a: f32, b: f32, p: i32) -> f32 {
    let left = a.max(p as f32);
    let right = b.min(p as f32 + 1.0);
    (right - left).clamp(0.0, 1.0)
}

#[inline]
fn span_coverage_u8(a: f32, b: f32, p: i32) -> u32 {
    (span_coverage(a, b, p) * 255.0 + 0.5) as u32
}

/// Fills an axis-aligned device-space rectangle with analytic coverage.
fn fill_solid_device_rect(
    pixmap: &mut Pixmap,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    solid: &Solid,
) {
    if !(left.is_finite() && top.is_finite() && right.is_finite() && bottom.is_finite()) {
        return;
    }
    if right <= left || bottom <= top {
        return;
    }
    let width = pixmap.width() as i32;
    let height = pixmap.height() as i32;
    let x0 = (left.floor() as i32).max(0);
    let x1 = (right.ceil() as i32).min(width);
    let y0 = (top.floor() as i32).max(0);
    let y1 = (bottom.ceil() as i32).min(height);
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    let data = pixmap.data_mut();
    for px in x0..x1 {
        let cx = span_coverage_u8(left, right, px);
        if cx == 0 {
            continue;
        }
        for py in y0..y1 {
            let cy = span_coverage_u8(top, bottom, py);
            if cy == 0 {
                continue;
            }
            let coverage = (cx * cy + 127) / 255;
            blend_pixel(
                data,
                width as usize,
                height as usize,
                px,
                py,
                solid,
                coverage,
            );
        }
    }
}

/// Strokes an axis-aligned rectangle as the ring between its outer and inner
/// device-space bounds.
#[allow(clippy::too_many_arguments)]
fn stroke_solid_device_rect(
    pixmap: &mut Pixmap,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    half_x: f32,
    half_y: f32,
    solid: &Solid,
) {
    if half_x <= 0.0 || half_y <= 0.0 || right <= left || bottom <= top {
        return;
    }
    let ol = left - half_x;
    let ot = top - half_y;
    let or = right + half_x;
    let ob = bottom + half_y;
    let il = left + half_x;
    let ir = right - half_x;
    let it = top + half_y;
    let ib = bottom - half_y;
    let has_hole = ir > il && ib > it;
    if !has_hole {
        fill_solid_device_rect(pixmap, ol, ot, or, ob, solid);
        return;
    }

    let width = pixmap.width() as i32;
    let height = pixmap.height() as i32;
    let x0 = (ol.floor() as i32).max(0);
    let x1 = (or.ceil() as i32).min(width);
    let y0 = (ot.floor() as i32).max(0);
    let y1 = (ob.ceil() as i32).min(height);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let inner_full_x0 = (il.ceil() as i32).max(x0);
    let inner_full_x1 = (ir.floor() as i32).min(x1);

    let data = pixmap.data_mut();
    let blend = |data: &mut [u8], px: i32, py: i32, cy_out: u32, cy_in: u32| {
        let cx_out = span_coverage_u8(ol, or, px);
        let cov_out = (cx_out * cy_out + 127) / 255;
        if cov_out == 0 {
            return;
        }
        let cov_in = if cy_in > 0 {
            let cx_in = span_coverage_u8(il, ir, px);
            (cx_in * cy_in + 127) / 255
        } else {
            0
        };
        let coverage = cov_out.saturating_sub(cov_in);
        blend_pixel(
            data,
            width as usize,
            height as usize,
            px,
            py,
            solid,
            coverage,
        );
    };

    for py in y0..y1 {
        let cy_out = span_coverage_u8(ot, ob, py);
        if cy_out == 0 {
            continue;
        }
        let cy_in = span_coverage_u8(it, ib, py);
        if cy_in == 255 && inner_full_x0 < inner_full_x1 {
            for px in x0..inner_full_x0 {
                blend(data, px, py, cy_out, cy_in);
            }
            for px in inner_full_x1..x1 {
                blend(data, px, py, cy_out, cy_in);
            }
        } else {
            for px in x0..x1 {
                blend(data, px, py, cy_out, cy_in);
            }
        }
    }
}

/// Identity of one rasterised glyph outline: resolved font chain, face in
/// that chain, glyph id and the exact pixel scale.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct GlyphKey {
    stack: u64,
    face: usize,
    glyph: u16,
    scale_x: u32,
    scale_y: u32,
}

/// A glyph outline built once and reused by every later text draw.
struct CachedGlyph {
    path: Path,
    bounds: Bounds,
}

/// Bound on cached glyph outlines so many one-off fonts/sizes cannot grow the
/// process-wide cache without limit.
const GLYPH_CACHE_LIMIT: usize = 8192;

static GLYPH_CACHE: OnceLock<RwLock<HashMap<GlyphKey, Arc<CachedGlyph>>>> = OnceLock::new();

fn glyph_cache() -> &'static RwLock<HashMap<GlyphKey, Arc<CachedGlyph>>> {
    GLYPH_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Key for one glyph outline.
const fn glyph_key(
    stack: u64,
    face_index: usize,
    glyph_id: ab_glyph::GlyphId,
    scale: PxScale,
) -> GlyphKey {
    GlyphKey {
        stack,
        face: face_index,
        glyph: glyph_id.0,
        scale_x: scale.x.to_bits(),
        scale_y: scale.y.to_bits(),
    }
}

/// Returns the cached outline for one glyph, building it on first use.
fn cached_glyph(
    key: GlyphKey,
    font: &FontArc,
    glyph_id: ab_glyph::GlyphId,
    scale: PxScale,
) -> Option<Arc<CachedGlyph>> {
    if let Some(hit) = glyph_cache().read().unwrap().get(&key) {
        return Some(hit.clone());
    }

    let path = build_glyph_path(font, glyph_id, scale)?;
    let local = path.bounds();
    let entry = Arc::new(CachedGlyph {
        path,
        bounds: Bounds {
            left: local.left(),
            top: local.top(),
            right: local.right(),
            bottom: local.bottom(),
        },
    });
    let mut cache = glyph_cache().write().unwrap();
    if cache.len() >= GLYPH_CACHE_LIMIT {
        cache.clear();
    }
    cache.insert(key, entry.clone());
    Some(entry)
}

/// Identity of a glyph rasterised at one subpixel phase and one canvas scale.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct GlyphMaskKey {
    glyph: GlyphKey,
    phase: u8,
    canvas_x: u32,
    canvas_y: u32,
}

/// One glyph's analytic coverages, ready to blit at an integer pixel origin.
struct CachedGlyphMask {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    pixels: Vec<u32>,
}

const GLYPH_MASK_CACHE_LIMIT: usize = 8192;
/// Glyphs larger than this are drawn through the outline path directly.
const GLYPH_MASK_MAX_AREA: i64 = 262_144;

static GLYPH_MASK_CACHE: OnceLock<RwLock<HashMap<GlyphMaskKey, Arc<CachedGlyphMask>>>> =
    OnceLock::new();

fn glyph_mask_cache() -> &'static RwLock<HashMap<GlyphMaskKey, Arc<CachedGlyphMask>>> {
    GLYPH_MASK_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Returns the cached coverage mask for one glyph at one subpixel phase,
/// rasterising it with tiny-skia on first use.
fn cached_glyph_mask(
    key: GlyphMaskKey,
    glyph: &CachedGlyph,
    sx: f32,
    sy: f32,
    phase_x: usize,
    phase_y: usize,
) -> Option<Arc<CachedGlyphMask>> {
    if let Some(hit) = glyph_mask_cache().read().unwrap().get(&key) {
        return Some(hit.clone());
    }

    let fx = phase_x as f32 / PHASES as f32;
    let fy = phase_y as f32 / PHASES as f32;
    let b = glyph.bounds;
    let left = (b.left * sx + fx).floor() as i32 - 1;
    let top = (b.top * sy + fy).floor() as i32 - 1;
    let right = (b.right * sx + fx).ceil() as i32 + 1;
    let bottom = (b.bottom * sy + fy).ceil() as i32 + 1;
    let width = right - left;
    let height = bottom - top;
    if width <= 0 || height <= 0 || i64::from(width) * i64::from(height) > GLYPH_MASK_MAX_AREA {
        return None;
    }

    let mut pixmap = Pixmap::new(width as u32, height as u32)?;
    let mut paint = Paint::default();
    paint.set_color(Color::WHITE);
    paint.anti_alias = true;
    let transform =
        Transform::from_translate(-left as f32 + fx, -top as f32 + fy).pre_scale(sx, sy);
    pixmap.fill_path(&glyph.path, &paint, FillRule::Winding, transform, None);

    let mut pixels = Vec::new();
    let (chunks, _) = pixmap.data().as_chunks::<4>();
    for (index, rgba) in chunks.iter().enumerate() {
        if rgba[3] == 0 {
            continue;
        }
        let dx = index as i32 % width;
        let dy = index as i32 / width;
        pixels.push(((dy as u32) << 16) | ((dx as u32) << 8) | u32::from(rgba[3]));
    }

    let entry = Arc::new(CachedGlyphMask {
        left,
        top,
        width,
        height,
        pixels,
    });
    let mut cache = glyph_mask_cache().write().unwrap();
    if cache.len() >= GLYPH_MASK_CACHE_LIMIT {
        cache.clear();
    }
    cache.insert(key, entry.clone());
    Some(entry)
}

impl<'a> RenderBackend for RasterBackend<'a> {
    // Groups.

    fn begin_group(&mut self, group: &Group<'_>) {
        // Remember the enclosing clip, then narrow it if the scope carries one.
        // Nesting constrains, so a scope with no clip changes nothing.
        self.clip_stack.push(self.clip);
        if let Some(rect) = group.clip {
            let device = Self::device_clip(&rect, &self.transform);
            self.clip = Some(match self.clip {
                Some(current) => current.intersect(device),
                None => device,
            });
        }
    }

    fn end_group(&mut self) {
        self.clip = self.clip_stack.pop().flatten();
    }

    // Shapes and text.

    fn draw_line(&mut self, config: LineConfig) {
        if config.color.is_none() || config.width <= 0.0 {
            return;
        }
        let Some(color) = self.to_skia_color(&config.color, config.opacity) else {
            return;
        };

        let half = config.width / 2.0;
        let bounds = Bounds {
            left: (config.x1.min(config.x2) - half) * self.transform.sx,
            top: (config.y1.min(config.y2) - half) * self.transform.sy,
            right: (config.x1.max(config.x2) + half) * self.transform.sx,
            bottom: (config.y1.max(config.y2) + half) * self.transform.sy,
        };
        let decision = self.clip_decision(bounds);
        if decision == Clip::Cull {
            return;
        }

        let mut builder = PathBuilder::new();
        builder.move_to(config.x1, config.y1);
        builder.line_to(config.x2, config.y2);
        let Some(path) = builder.finish() else {
            return;
        };

        let mut style = Stroke {
            width: config.width,
            line_cap: LineCap::Butt, // Aligns with SVG default
            ..Default::default()
        };
        // 3. Handle dash array for dashed lines (e.g. grid lines)
        if !config.dash.is_empty() {
            style.dash = tiny_skia::StrokeDash::new(config.dash, 0.0);
        }

        let Self {
            pixmap,
            transform,
            mask,
            ..
        } = self;
        stroke_path(
            pixmap,
            &path,
            color,
            &style,
            *transform,
            Self::clip_ref(decision, mask),
        );
    }

    fn draw_rect(&mut self, config: RectConfig) {
        let paint = RectPaint::new(
            &config.fill,
            &config.stroke,
            config.stroke_width,
            config.opacity,
        );
        self.draw_rect_prepared(config, &paint);
    }

    fn draw_rect_run(&mut self, run: &RectRun<'_>) {
        if run.items.is_empty() {
            return;
        }
        let paint = RectPaint::new(&run.fill, &run.stroke, run.stroke_width, run.opacity);
        if paint.fill_color.is_none() && paint.stroke_color.is_none() {
            return;
        }
        for item in run.items {
            self.draw_rect_prepared(
                RectConfig {
                    x: item.x,
                    y: item.y,
                    width: item.width,
                    height: item.height,
                    fill: run.fill,
                    stroke: run.stroke,
                    stroke_width: run.stroke_width,
                    opacity: run.opacity,
                },
                &paint,
            );
        }
    }

    fn draw_shape_run(&mut self, run: &ShapeRun<'_>) {
        if run.items.is_empty() {
            return;
        }
        let fill = self.to_skia_color(&run.fill, run.opacity);
        let stroke = self.to_skia_color(&run.stroke, run.opacity);
        if fill.is_none() && stroke.is_none() {
            return;
        }

        // Every copy in a run shares the paint, so the colour is prepared once
        // for the whole run rather than once per copy.
        let solid = Solid::new(run.fill.rgba(), run.opacity);
        let mut paint: Option<StampPaint> = None;
        let tabulate = run.items.len() >= STAMP_PAINT_MIN_ITEMS;

        match run.template {
            ShapeTemplate::Circle => {
                // The outline is a property of the *unit* circle; the radius is
                // a per-copy scale, so every circle shares it.
                let key = ShapeKey::Circle;
                let Some(outline) = self.outline_index(key, unit_circle) else {
                    return;
                };
                for item in run.items {
                    self.paint_item(
                        key,
                        outline,
                        *item,
                        fill,
                        stroke,
                        run.stroke_width,
                        &solid,
                        &mut paint,
                        tabulate,
                    );
                }
            }
            ShapeTemplate::Path {
                subpaths,
                topology,
                id,
            } => {
                let key = ShapeKey::Path(id);
                let Some(outline) = self.outline_index(key, || unit_path(subpaths, topology))
                else {
                    return;
                };
                for item in run.items {
                    self.paint_item(
                        key,
                        outline,
                        *item,
                        fill,
                        stroke,
                        run.stroke_width,
                        &solid,
                        &mut paint,
                        tabulate,
                    );
                }
            }
        }
    }

    fn draw_path(&mut self, config: PathConfig) {
        // A path may contain several rings; an empty document has nothing to do.
        let closed = config.is_closed();
        let has_fill = closed && !config.fill.is_none();
        if config.subpaths.iter().all(|points| points.is_empty())
            || (!has_fill && config.stroke.is_none())
        {
            return;
        }
        if matches!(config.topology, PathTopology::Simple)
            && !has_fill
            && config.dash.is_empty()
            && self.try_dense_polyline_stroke(
                &config.subpaths,
                &config.stroke,
                config.stroke_width,
                config.opacity,
            )
        {
            return;
        }
        let Some(path) = build_path(&config.subpaths, None, closed) else {
            return;
        };

        let local = path.bounds();
        let decision = self.clip_decision(Bounds {
            left: local.left() * self.transform.sx,
            top: local.top() * self.transform.sy,
            right: local.right() * self.transform.sx,
            bottom: local.bottom() * self.transform.sy,
        });
        if decision == Clip::Cull {
            return;
        }

        self.paint_path(
            &path,
            has_fill,
            &config.fill,
            &config.stroke,
            config.stroke_width,
            config.opacity,
            &config.dash,
            decision,
        );
    }

    fn draw_text(&mut self, config: TextConfig) -> Result<(), ChartonError> {
        if config.color.is_none() || config.text.is_empty() {
            return Ok(());
        }

        let request =
            crate::core::font::FontRequest::from_css(&config.font_weight, &config.font_style);
        let stack = crate::core::font::get_raster_fonts(&config.font_family, request)?;
        let faces = stack.faces();

        // Lay out the text once to get each glyph's face and advance.
        let placements = shape(faces, &config.text, config.font_size);
        let width = run_width(&placements);

        let anchor_x = config.x;
        let anchor_y = config.y;

        let mut dx = 0.0;
        match config.text_anchor.as_str() {
            "middle" => dx -= width / 2.0,
            "end" => dx -= width,
            _ => {}
        }

        let mut dy = 0.0;
        let metrics = line_metrics(&faces[0], config.font_size);
        match config.dominant_baseline.as_str() {
            "hanging" => dy += metrics.ascent,
            "central" | "middle" => dy += (metrics.ascent + metrics.descent) / 2.0,
            _ => {}
        }

        let mut global_transform = self.transform;
        if config.angle != 0.0 {
            global_transform = global_transform
                .pre_translate(anchor_x, anchor_y)
                .pre_rotate(config.angle)
                .pre_translate(-anchor_x, -anchor_y);
        }

        let mut current_x = anchor_x + dx;
        let draw_y = anchor_y + dy;

        let base_color = self.to_skia_color(&config.color, config.opacity).unwrap();
        let mut paint = tiny_skia::Paint::default();
        paint.set_color(base_color);
        paint.anti_alias = true;

        // Each fallback face gets its own scale so all glyphs have the same
        // em size.
        let scales: Vec<PxScale> = faces
            .iter()
            .map(|face| em_scale(face, config.font_size))
            .collect();
        let stack_id = stack.id();
        let axis_aligned_text = config.angle == 0.0
            && self.transform.kx == 0.0
            && self.transform.ky == 0.0
            && self.transform.sx > 0.0
            && self.transform.sy > 0.0;
        let text_solid = Solid::new(config.color.rgba(), config.opacity);
        let text_paint = StampPaint::new(&text_solid);

        for placement in &placements {
            current_x += placement.kern;

            let scale = scales[placement.face];
            let key = glyph_key(stack_id, placement.face, placement.glyph, scale);
            if let Some(glyph) = cached_glyph(key, &faces[placement.face], placement.glyph, scale) {
                // Rotation first, then move the glyph to its pen position.
                let glyph_transform = global_transform.pre_translate(current_x, draw_y);

                // A glyph is its own primitive for clipping: one inside the
                // panel needs no mask, one outside is dropped, and only a
                // glyph on the edge pays for the anti-aliased clip.
                let local = glyph.bounds;
                let mut left = f32::INFINITY;
                let mut top = f32::INFINITY;
                let mut right = f32::NEG_INFINITY;
                let mut bottom = f32::NEG_INFINITY;
                for (x, y) in [
                    (local.left, local.top),
                    (local.right, local.top),
                    (local.right, local.bottom),
                    (local.left, local.bottom),
                ] {
                    let mut corner = tiny_skia::Point::from_xy(x, y);
                    glyph_transform.map_point(&mut corner);
                    left = left.min(corner.x);
                    top = top.min(corner.y);
                    right = right.max(corner.x);
                    bottom = bottom.max(corner.y);
                }
                let bounds = Bounds {
                    left,
                    top,
                    right,
                    bottom,
                };
                let decision = self.clip_decision(bounds);
                if decision == Clip::Cull {
                    current_x += placement.advance;
                    continue;
                }

                if axis_aligned_text && decision == Clip::Inside {
                    let mut origin = tiny_skia::Point::from_xy(0.0, 0.0);
                    glyph_transform.map_point(&mut origin);
                    let (base_x, phase_x) = phase_of(origin.x);
                    let (base_y, phase_y) = phase_of(origin.y);
                    let mask_key = GlyphMaskKey {
                        glyph: key,
                        phase: (phase_y * PHASES + phase_x) as u8,
                        canvas_x: self.transform.sx.to_bits(),
                        canvas_y: self.transform.sy.to_bits(),
                    };
                    if let Some(mask) = cached_glyph_mask(
                        mask_key,
                        &glyph,
                        self.transform.sx,
                        self.transform.sy,
                        phase_x,
                        phase_y,
                    ) {
                        blit_glyph_mask(self.pixmap, &mask, base_x, base_y, &text_paint);
                        current_x += placement.advance;
                        continue;
                    }
                }

                let Self { pixmap, mask, .. } = self;
                pixmap.fill_path(
                    &glyph.path,
                    &paint,
                    tiny_skia::FillRule::Winding,
                    glyph_transform,
                    Self::clip_ref(decision, mask),
                );
            }

            current_x += placement.advance;
        }

        Ok(())
    }

    fn draw_gradient_rect(&mut self, config: GradientRectConfig) {
        let GradientRectConfig {
            x,
            y,
            width,
            height,
            stops,
            is_vertical,
            .. // the field name matters only to formats with definitions
        } = config;

        if let Some(rect) = SkiaRect::from_xywh(x, y, width, height) {
            let mut paint = Paint {
                anti_alias: true,
                ..Default::default()
            };

            let skia_stops: Vec<tiny_skia::GradientStop> = stops
                .into_iter()
                .filter_map(|(offset, color)| {
                    self.to_skia_color(&color, 1.0)
                        .map(|c| tiny_skia::GradientStop::new(offset, c))
                })
                .collect();
            if skia_stops.is_empty() {
                return;
            }

            let start = tiny_skia::Point::from_xy(x, y);
            let end = if skia_stops.len() == 1 {
                start
            } else if is_vertical {
                tiny_skia::Point::from_xy(x, y + height)
            } else {
                tiny_skia::Point::from_xy(x + width, y)
            };

            // The gradient uses canvas coordinates; fill_rect applies the
            // output scale to both the rectangle and the gradient.
            if let Some(shader) = tiny_skia::LinearGradient::new(
                start,
                end,
                skia_stops,
                tiny_skia::SpreadMode::Pad,
                tiny_skia::Transform::default(),
            ) {
                paint.shader = shader;
            }

            let decision = self.clip_decision(Bounds {
                left: x * self.transform.sx,
                top: y * self.transform.sy,
                right: (x + width) * self.transform.sx,
                bottom: (y + height) * self.transform.sy,
            });
            if decision == Clip::Cull {
                return;
            }
            let Self {
                pixmap,
                transform,
                mask,
                ..
            } = self;
            pixmap.fill_rect(rect, &paint, *transform, Self::clip_ref(decision, mask));
        }
    }
}

/// Builds the path for one glyph at `(0, 0)` on its baseline, with y growing
/// downwards.
///
/// `scale` must come from [`crate::core::font::em_scale`] for the face that
/// provides the glyph, so the outline matches the measured width.
fn build_glyph_path(
    font: &FontArc,
    glyph_id: ab_glyph::GlyphId,
    scale: PxScale,
) -> Option<tiny_skia::Path> {
    let outline = font.outline(glyph_id)?;
    let factor = font.as_scaled(scale).scale_factor();

    let mut pb = tiny_skia::PathBuilder::new();
    // ab_glyph points up; tiny-skia points down.
    let map_p = |p: ab_glyph::Point| (p.x * factor.horizontal, -p.y * factor.vertical);

    let mut current_pen: Option<ab_glyph::Point> = None;
    for curve in outline.curves {
        let (start, end) = match curve {
            ab_glyph::OutlineCurve::Line(p1, p2) => (p1, p2),
            ab_glyph::OutlineCurve::Quad(p1, _, p3) => (p1, p3),
            ab_glyph::OutlineCurve::Cubic(p1, _, _, p4) => (p1, p4),
        };

        // A change of contour start point means the previous contour ended;
        // within one contour curves are chained start-to-end.
        if current_pen != Some(start) {
            let (sx, sy) = map_p(start);
            pb.move_to(sx, sy);
        }

        match curve {
            ab_glyph::OutlineCurve::Line(_, p2) => {
                let (px, py) = map_p(p2);
                pb.line_to(px, py);
            }
            ab_glyph::OutlineCurve::Quad(_, p2, p3) => {
                let (p2x, p2y) = map_p(p2);
                let (p3x, p3y) = map_p(p3);
                pb.quad_to(p2x, p2y, p3x, p3y);
            }
            ab_glyph::OutlineCurve::Cubic(_, p2, p3, p4) => {
                let (p2x, p2y) = map_p(p2);
                let (p3x, p3y) = map_p(p3);
                let (p4x, p4y) = map_p(p4);
                pb.cubic_to(p2x, p2y, p3x, p3y, p4x, p4y);
            }
        }
        current_pen = Some(end);
    }

    pb.finish()
}

/// The pixel size one bitmap export draws into.
///
/// The logical chart size is multiplied by the requested density, so the output
/// buffer has exactly the dimensions the caller asked for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RasterPlan {
    /// Buffer width in pixels.
    pub(crate) width: u32,
    /// Buffer height in pixels.
    pub(crate) height: u32,
    /// Pixels per logical unit.
    pub(crate) density: f32,
}

impl RasterPlan {
    /// Resolves the plan for a logical canvas size and pixel density.
    pub(crate) fn new(width: u32, height: u32, scale_factor: f32) -> Self {
        // Both axes derive from the density rather than from a per-axis ratio,
        // which is what the WGPU backend turns into its scissor rectangle and
        // NDC mapping; the two paths therefore cover the same pixels.
        RasterPlan {
            width: (width as f32 * scale_factor).round().max(1.0) as u32,
            height: (height as f32 * scale_factor).round().max(1.0) as u32,
            density: scale_factor,
        }
    }
}

/// Draws a background and then a chart into a new pixel buffer.
///
/// Charts and compositions both use this, so they produce pixels in the same
/// way.
pub(crate) fn render_document<F>(
    plan: &RasterPlan,
    background: SingleColor,
    draw: F,
) -> Result<Pixmap, ChartonError>
where
    F: FnOnce(&mut RasterBackend<'_>) -> Result<(), ChartonError>,
{
    let mut pixmap = Pixmap::new(plan.width, plan.height)
        .ok_or_else(|| ChartonError::Render("Failed to allocate the pixel buffer".to_string()))?;

    // Fill the entire buffer so rounding at the edges cannot leave a gap.
    let [r, g, b, a] = background.rgba();
    if let Some(color) = Color::from_rgba(r, g, b, a) {
        pixmap.fill(color);
    }

    let mut backend = RasterBackend::new(&mut pixmap, plan.density);
    draw(&mut backend)?;
    Ok(pixmap)
}

#[cfg(test)]
mod circle_tests {
    use super::*;
    use crate::core::layer::CircleConfig;

    const RED: SingleColor = SingleColor::from_rgba(1.0, 0.0, 0.0, 1.0);

    fn circle(x: Precision, y: Precision, radius: Precision) -> CircleConfig {
        CircleConfig {
            x,
            y,
            radius,
            fill: RED,
            stroke: SingleColor::none(),
            stroke_width: 0.0,
            opacity: 1.0,
        }
    }

    fn pixel(pixmap: &Pixmap, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * pixmap.width() + x) * 4) as usize;
        let data = pixmap.data();
        [data[i], data[i + 1], data[i + 2], data[i + 3]]
    }

    /// A circle is centred on its position and stays within its radius.
    #[test]
    fn circle_is_placed_on_its_centre() {
        let mut pixmap = Pixmap::new(40, 40).unwrap();
        {
            let mut backend = RasterBackend::new(&mut pixmap, 1.0);
            backend.draw_circle(circle(20.0, 20.0, 5.0));
        }

        assert_eq!(pixel(&pixmap, 20, 20), [255, 0, 0, 255]);
        assert_eq!(pixel(&pixmap, 26, 20)[3], 0);
        assert_eq!(pixel(&pixmap, 0, 0)[3], 0);
    }

    /// Circles share one outline. A size drawn many times gets a cached copy;
    /// a size drawn once is drawn directly.
    #[test]
    fn repeated_sizes_share_one_outline_and_gain_a_stamp() {
        let mut pixmap = Pixmap::new(40, 40).unwrap();
        let mut backend = RasterBackend::new(&mut pixmap, 1.0);
        for _ in 0..200 {
            backend.draw_circle(circle(20.0, 20.0, 4.0));
        }
        assert_eq!(
            backend.shapes.outlines.len(),
            1,
            "one unit outline for every radius"
        );
        assert_eq!(backend.shapes.stamps.len(), 1);
        assert!(
            backend.shapes.hits.is_empty(),
            "a size drawn this often is worth a stamp"
        );

        backend.draw_circle(circle(10.0, 10.0, 2.0));
        assert_eq!(backend.shapes.outlines.len(), 1);
        assert_eq!(backend.shapes.stamps.len(), 1);
        assert_eq!(
            backend.shapes.hits.len(),
            1,
            "a new size starts with a pending hit count"
        );
    }

    /// Many different sizes keep their own hit counts and all gain cached
    /// copies once each is drawn often enough.
    #[test]
    fn many_sizes_do_not_evict_each_other_before_caching() {
        let mut pixmap = Pixmap::new(40, 40).unwrap();
        let mut backend = RasterBackend::new(&mut pixmap, 1.0);
        let sizes: Vec<f32> = (0..24).map(|i| 2.0 + i as f32 * 0.25).collect();
        for _ in 0..80 {
            for &radius in &sizes {
                backend.draw_circle(circle(-500.0, -500.0, radius));
            }
        }
        assert_eq!(backend.shapes.stamps.len(), sizes.len());
        assert!(backend.shapes.hits.is_empty());
    }

    /// A cached copy looks the same as a direct fill, apart from a tiny shift
    /// from snapping the position to a quarter pixel.
    #[test]
    fn a_stamp_matches_a_direct_fill() {
        // Fill the cache with copies outside the canvas, so only the test
        // marker leaves pixels.
        let mut stamped = Pixmap::new(60, 60).unwrap();
        {
            let mut backend = RasterBackend::new(&mut stamped, 1.0);
            for i in 0..200 {
                backend.draw_circle(circle(-500.0 - i as f32, -500.0, 5.0));
            }
            assert_eq!(backend.shapes.stamps.len(), 1);
            backend.draw_circle(circle(30.25, 30.75, 5.0));
        }

        let mut direct = Pixmap::new(60, 60).unwrap();
        {
            let mut backend = RasterBackend::new(&mut direct, 1.0);
            backend.draw_circle(circle(30.25, 30.75, 5.0));
        }

        let mut difference = 0i64;
        let (direct_pixels, _) = direct.data().as_chunks::<4>();
        let (stamped_pixels, _) = stamped.data().as_chunks::<4>();
        for (a, b) in direct_pixels.iter().zip(stamped_pixels) {
            for channel in 0..3 {
                difference += (i64::from(a[channel]) - i64::from(b[channel])).abs();
            }
        }
        let average = difference as f64 / direct.data().len() as f64;
        assert!(
            average < 1.0,
            "a stamp should stay within one level per channel on average, got {average}"
        );

        let ink_of = |pixmap: &Pixmap| {
            let (pixels, _) = pixmap.data().as_chunks::<4>();
            pixels.iter().map(|rgba| i64::from(rgba[3])).sum::<i64>()
        };
        let direct_ink = ink_of(&direct);
        let stamped_ink = ink_of(&stamped);
        let drift = (direct_ink - stamped_ink).abs() as f64 / direct_ink as f64;
        assert!(
            drift < 0.02,
            "total coverage should be preserved, drift {drift}"
        );
    }

    /// The precomputed colour table matches blending one pixel at a time.
    #[test]
    fn a_tabulated_paint_answers_what_the_solid_does() {
        let solid = Solid::new([0.2, 0.4, 0.8, 0.6], 0.5);
        let table = StampPaint::new(&solid);
        for coverage in 0..=255 {
            assert_eq!(
                CoveragePaint::source(&table, coverage),
                CoveragePaint::source(&solid, coverage),
                "coverage {coverage}"
            );
        }
    }

    /// A cached rectangle matches tiny-skia's direct fill apart from the small
    /// position and size rounding.
    #[test]
    fn a_stamped_rect_matches_tiny_skia() {
        let (x, y, width, height) = (5.25f32, 6.75f32, 12.5f32, 9.5f32);
        let fill = |x: f32, y: f32| RectConfig {
            x,
            y,
            width,
            height,
            fill: RED,
            stroke: SingleColor::none(),
            stroke_width: 0.0,
            opacity: 0.5,
        };

        // Fill the cache outside the canvas, then draw the test rectangle.
        let mut stamped = Pixmap::new(40, 40).unwrap();
        {
            let mut backend = RasterBackend::new(&mut stamped, 1.0);
            for i in 0..200 {
                backend.draw_rect(fill(-500.0 - i as f32, -500.0));
            }
            assert!(
                !backend.shapes.stamps.is_empty(),
                "a rectangle drawn this often is worth a stamp"
            );
            backend.draw_rect(fill(x, y));
        }

        let mut reference = Pixmap::new(40, 40).unwrap();
        {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba(1.0, 0.0, 0.0, 0.5).unwrap());
            paint.anti_alias = true;
            reference.fill_rect(
                SkiaRect::from_xywh(x, y, width, height).unwrap(),
                &paint,
                Transform::identity(),
                None,
            );
        }

        let mut worst = 0i32;
        for (a, b) in stamped.data().iter().zip(reference.data()) {
            worst = worst.max((i32::from(*a) - i32::from(*b)).abs());
        }
        assert!(
            worst <= 1,
            "a stamped rectangle should match tiny-skia within a level, got {worst}"
        );
    }

    /// Repeated text draws share one built glyph outline.
    #[test]
    fn glyph_outlines_are_cached() {
        let stack = crate::core::font::get_raster_fonts(
            "sans-serif",
            crate::core::font::FontRequest::NORMAL,
        )
        .unwrap();
        let face = &stack.faces()[0];
        let scale = em_scale(face, 16.0);
        let glyph = face.glyph_id('A');
        let key = glyph_key(stack.id(), 0, glyph, scale);
        let first = cached_glyph(key, face, glyph, scale).unwrap();
        let second = cached_glyph(key, face, glyph, scale).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert!(!first.path.bounds().is_empty());
    }

    /// Repeated text draws reuse the rasterised glyph mask as well as its
    /// outline.
    #[test]
    fn glyph_masks_are_cached() {
        let stack = crate::core::font::get_raster_fonts(
            "sans-serif",
            crate::core::font::FontRequest::NORMAL,
        )
        .unwrap();
        let face = &stack.faces()[0];
        let scale = em_scale(face, 16.0);
        let glyph_id = face.glyph_id('A');
        let key = glyph_key(stack.id(), 0, glyph_id, scale);
        let glyph = cached_glyph(key, face, glyph_id, scale).unwrap();
        let mask_key = GlyphMaskKey {
            glyph: key,
            phase: 0,
            canvas_x: 1.0f32.to_bits(),
            canvas_y: 1.0f32.to_bits(),
        };
        let first = cached_glyph_mask(mask_key, &glyph, 1.0, 1.0, 0, 0).unwrap();
        let second = cached_glyph_mask(mask_key, &glyph, 1.0, 1.0, 0, 0).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert!(!first.pixels.is_empty());
    }

    /// Dense polyline stroking stays visually close to tiny-skia's general
    /// stroker for both hairline and thick widths.
    #[test]
    fn dense_polyline_stroke_matches_tiny_skia() {
        let points: Vec<(Precision, Precision)> = (0..200)
            .map(|i| {
                let x = 10.0 + i as f32 * 0.5;
                let y = 40.0 + (i as f32 * 0.11).sin() * 22.0;
                (x, y)
            })
            .collect();
        for width in [1.0f32, 2.0] {
            let mut actual = Pixmap::new(120, 80).unwrap();
            {
                let mut backend = RasterBackend::new(&mut actual, 1.0);
                backend.draw_path(PathConfig {
                    subpaths: vec![points.clone()],
                    fill: SingleColor::none(),
                    stroke: RED,
                    stroke_width: width,
                    opacity: 1.0,
                    dash: vec![],
                    topology: PathTopology::Simple,
                });
            }
            let mut reference = Pixmap::new(120, 80).unwrap();
            {
                let mut pb = PathBuilder::new();
                pb.move_to(points[0].0, points[0].1);
                for p in &points[1..] {
                    pb.line_to(p.0, p.1);
                }
                let path = pb.finish().unwrap();
                let mut paint = Paint::default();
                paint.set_color(Color::from_rgba(1.0, 0.0, 0.0, 1.0).unwrap());
                paint.anti_alias = true;
                reference.stroke_path(
                    &path,
                    &paint,
                    &Stroke {
                        width,
                        line_join: LineJoin::Round,
                        line_cap: LineCap::Round,
                        ..Default::default()
                    },
                    Transform::identity(),
                    None,
                );
            }
            let mut worst = 0i32;
            let mut sum = 0i64;
            for (a, b) in actual.data().iter().zip(reference.data()) {
                let diff = (i32::from(*a) - i32::from(*b)).abs();
                worst = worst.max(diff);
                sum += i64::from(diff);
            }
            let mean = sum as f64 / actual.data().len() as f64;
            assert!(
                mean < 2.0,
                "dense stroke w={width} mean channel diff {mean} too high (worst {worst})"
            );
        }
    }

    /// The analytic rectangle fill matches tiny-skia's direct fill apart from
    /// rounding at partially covered edges.
    #[test]
    fn analytic_rect_fill_matches_tiny_skia() {
        let (x, y, width, height) = (5.25f32, 6.75f32, 12.5f32, 9.5f32);
        let mut actual = Pixmap::new(40, 40).unwrap();
        {
            let mut backend = RasterBackend::new(&mut actual, 1.0);
            backend.draw_rect(RectConfig {
                x,
                y,
                width,
                height,
                fill: RED,
                stroke: SingleColor::none(),
                stroke_width: 0.0,
                opacity: 0.5,
            });
        }

        let mut reference = Pixmap::new(40, 40).unwrap();
        {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba(1.0, 0.0, 0.0, 0.5).unwrap());
            paint.anti_alias = true;
            reference.fill_rect(
                SkiaRect::from_xywh(x, y, width, height).unwrap(),
                &paint,
                Transform::identity(),
                None,
            );
        }

        let mut worst = 0i32;
        for (a, b) in actual.data().iter().zip(reference.data()) {
            worst = worst.max((i32::from(*a) - i32::from(*b)).abs());
        }
        assert!(
            worst <= 1,
            "analytic fill should match tiny-skia within a level, got {worst}"
        );
    }

    /// An axis-aligned stroked rectangle matches tiny-skia's general stroker.
    #[test]
    fn analytic_rect_stroke_matches_tiny_skia() {
        let (x, y, width, height) = (6.25f32, 7.75f32, 14.5f32, 10.5f32);
        let stroke_width = 1.5f32;
        let mut actual = Pixmap::new(40, 40).unwrap();
        {
            let mut backend = RasterBackend::new(&mut actual, 1.0);
            backend.draw_rect(RectConfig {
                x,
                y,
                width,
                height,
                fill: SingleColor::none(),
                stroke: RED,
                stroke_width,
                opacity: 1.0,
            });
        }

        let mut reference = Pixmap::new(40, 40).unwrap();
        {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba(1.0, 0.0, 0.0, 1.0).unwrap());
            paint.anti_alias = true;
            let path = PathBuilder::from_rect(SkiaRect::from_xywh(x, y, width, height).unwrap());
            reference.stroke_path(
                &path,
                &paint,
                &Stroke {
                    width: stroke_width,
                    line_join: LineJoin::Miter,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }

        let mut worst = 0i32;
        for (a, b) in actual.data().iter().zip(reference.data()) {
            worst = worst.max((i32::from(*a) - i32::from(*b)).abs());
        }
        assert!(
            worst <= 2,
            "analytic stroke should match tiny-skia within two levels, got {worst}"
        );
    }

    /// A shape outside the clip is skipped without building a clip mask.
    #[test]
    fn a_marker_outside_the_clip_is_culled() {
        let mut pixmap = Pixmap::new(60, 60).unwrap();
        {
            let mut backend = RasterBackend::new(&mut pixmap, 1.0);
            backend.begin_group(
                &Group::new(crate::core::semantic::Role::Plot)
                    .clip(crate::coordinate::Rect::new(0.0, 0.0, 20.0, 60.0)),
            );
            backend.draw_circle(circle(50.0, 30.0, 4.0));
            assert!(
                backend.mask.is_none(),
                "culling must not build the clip mask"
            );
            backend.end_group();
        }
        assert_eq!(pixel(&pixmap, 50, 30)[3], 0);
    }

    /// A marker across the clip edge is clipped with a soft edge.
    #[test]
    fn a_marker_crossing_the_clip_uses_the_mask() {
        let mut pixmap = Pixmap::new(60, 60).unwrap();
        {
            let mut backend = RasterBackend::new(&mut pixmap, 1.0);
            backend.begin_group(
                &Group::new(crate::core::semantic::Role::Plot)
                    .clip(crate::coordinate::Rect::new(0.0, 0.0, 20.0, 60.0)),
            );
            backend.draw_circle(circle(20.0, 30.0, 4.0));
            assert!(backend.mask.is_some(), "the edge needs the mask");
            backend.end_group();
        }
        // The marker's centre is on the clip edge: the left half is kept and
        // the right half is gone.
        assert!(pixel(&pixmap, 19, 30)[3] > 0);
        assert_eq!(pixel(&pixmap, 21, 30)[3], 0);
    }
}

#[cfg(test)]
mod font_tests;

#[cfg(test)]
mod glyph_path_tests {
    use super::*;
    use crate::core::font::{FontRequest, em_scale, get_raster_fonts};

    /// The bundled Inter face, so tests do not depend on installed fonts.
    fn inter() -> FontArc {
        let stack = get_raster_fonts("sans-serif", FontRequest::NORMAL).unwrap();
        stack.faces()[0].clone()
    }

    /// One em must be exactly `font_size` pixels, whatever the font's normal
    /// line height is.
    #[test]
    fn em_scale_makes_one_em_equal_font_size() {
        let font = inter();
        let font_size = 64.0_f32;
        let scale = em_scale(&font, font_size);
        let upm = font.units_per_em().expect("units_per_em");

        let em_pixels = font.as_scaled(scale).scale_factor().horizontal * upm;
        assert!(
            (em_pixels - font_size).abs() < 0.01,
            "one em should be {font_size}px, got {em_pixels}px"
        );

        // The conversion must change the value, because a font's line height is
        // not its em size.
        assert!(
            (scale.y - font_size).abs() > 1.0,
            "Inter's line box ({}) should not equal its em size ({font_size})",
            scale.y
        );
    }

    /// The drawn glyph path must match the font outline at the same scale and
    /// stay inside the measured width.
    #[test]
    fn path_matches_ab_glyph_scaled_outline() {
        let font = inter();
        let font_size = 100.0_f32;
        let scale = em_scale(&font, font_size);
        let scaled = font.as_scaled(scale);

        for c in ['M', 'W', 'g', '2', '.', '0'] {
            let gid = font.glyph_id(c);
            let path = build_glyph_path(&font, gid, scale)
                .unwrap_or_else(|| panic!("no glyph path for {c:?}"));
            let b = path.bounds();

            let glyph = gid.with_scale_and_position(scale, ab_glyph::point(0.0, 0.0));
            let outline = font.outline_glyph(glyph).expect("outline_glyph");
            let pb = outline.px_bounds();

            // px_bounds is floor/ceil rounded to whole pixels, so allow ~1px.
            let tol = 1.5;
            for (actual, expected, edge) in [
                (b.left(), pb.min.x, "left"),
                (b.right(), pb.max.x, "right"),
                (b.top(), pb.min.y, "top"),
                (b.bottom(), pb.max.y, "bottom"),
            ] {
                assert!(
                    (actual - expected).abs() <= tol,
                    "{c:?} {edge} {actual} vs {expected}"
                );
            }

            let advance = scaled.h_advance(gid);
            assert!(
                b.width() <= advance + 1.0,
                "{c:?} ink is {}px wide but its advance is only {advance}px",
                b.width()
            );
        }
    }
}
