use crate::Precision;
use crate::core::font::{em_scale, line_metrics, run_width, shape};
use crate::core::layer::{
    GradientRectConfig, LineConfig, PathConfig, PathTopology, RectConfig, RenderBackend, ShapeId,
    ShapePlacement, ShapeRun, ShapeTemplate, TextConfig,
};
use crate::core::semantic::Group;
use crate::error::ChartonError;
use crate::visual::color::SingleColor;
use std::collections::HashMap;
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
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
    stamps: HashMap<StampKey, Stamp>,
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
            hits: HashMap::new(),
            stamp_bytes: 0,
            tick: 0,
        }
    }

    /// The cached copy for `key` at this size, if it is ready.
    /// `None` means draw directly this time.
    fn stamp(
        &mut self,
        key: ShapeKey,
        width: f32,
        height: f32,
        outline: usize,
    ) -> Option<&Stamp> {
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

        let key = StampKey {
            shape: key,
            width: quantised_width,
            height: quantised_height,
        };
        self.prepare_stamp(key, outline, quantised_width, quantised_height);
        self.stamps.get(&key)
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

        if let Some(stamp) = self.stamps.get_mut(&key) {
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
        self.stamps.insert(key, stamp);
        self.evict_over_budget(key);
    }

    /// Drops the least recently used stamps until the cache fits its budget.
    fn evict_over_budget(&mut self, keep: StampKey) {
        while self.stamp_bytes > STAMP_MEMORY_BUDGET {
            let oldest = self
                .stamps
                .iter()
                .filter(|(entry_key, _)| **entry_key != keep)
                .min_by_key(|(_, stamp)| stamp.last_used)
                .map(|(&entry_key, _)| entry_key);
            let Some(oldest) = oldest else {
                break;
            };
            if let Some(removed) = self.stamps.remove(&oldest) {
                self.stamp_bytes -= removed.bytes;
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
        .map(|phase| phase.capacity() * std::mem::size_of::<u32>() + std::mem::size_of::<Vec<u32>>())
        .sum();

    Some(Stamp {
        left,
        top,
        pixels: phases,
        bytes,
        last_used: 0,
    })
}

/// One colour ready to blend onto pixels.
///
/// Every path that blends a colour uses this, so cached copies, runs and
/// single shapes mix colours the same way.
struct Solid {
    /// Colour channels before coverage is applied.
    color: [u32; 3],
    /// The paint's overall alpha, 0 to 255.
    alpha: u32,
    /// Colour already multiplied by the overall alpha, and the inverse alpha.
    full: [u32; 3],
}

impl Solid {
    fn new(rgba: [f32; 4], opacity: Precision) -> Self {
        let channel = |value: f32| (value * 255.0).round().clamp(0.0, 255.0) as u32;
        let color = [channel(rgba[0]), channel(rgba[1]), channel(rgba[2])];
        let alpha = channel(rgba[3] * opacity);
        Self {
            color,
            alpha,
            full: color.map(|channel| (channel * alpha + 127) / 255),
        }
    }

    /// Source bytes for one coverage value and the inverse alpha.
    #[inline]
    fn source(&self, coverage: usize) -> ([u32; 3], u32, u32) {
        if coverage == 255 {
            return (self.full, self.alpha, 255 - self.alpha);
        }
        let coverage = coverage as u32;
        let alpha = (coverage * self.alpha + 127) / 255;
        let color = self.color.map(|channel| (channel * alpha + 127) / 255);
        let source_alpha = (self.alpha * coverage + 127) / 255;
        (color, source_alpha, 255 - alpha)
    }
}

/// One run's colour, precomputed for every coverage value.
struct StampPaint {
    /// The effective alpha, indexed by coverage.
    alpha: [u8; 256],
    /// `255 - alpha`, indexed by effective alpha.
    inverse: [u8; 256],
    /// The premultiplied source colour, indexed by effective alpha.
    source: [[u8; 256]; 3],
    /// The premultiplied source alpha, indexed by coverage.
    source_alpha: [u8; 256],
}

impl StampPaint {
    fn new(solid: &Solid) -> Self {
        let mut paint = Self {
            alpha: [0; 256],
            inverse: [0; 256],
            source: [[0; 256]; 3],
            source_alpha: [0; 256],
        };
        for coverage in 0..256 {
            let (source, source_alpha, inverse) = solid.source(coverage);
            let alpha = 255 - inverse as usize;
            paint.alpha[coverage] = alpha as u8;
            paint.inverse[alpha] = inverse as u8;
            for (channel, value) in source.iter().enumerate() {
                paint.source[channel][alpha] = *value as u8;
            }
            paint.source_alpha[coverage] = source_alpha as u8;
        }
        paint
    }

    #[inline]
    fn source(&self, coverage: usize) -> ([u32; 3], u32, u32) {
        let alpha = self.alpha[coverage] as usize;
        (
            [
                u32::from(self.source[0][alpha]),
                u32::from(self.source[1][alpha]),
                u32::from(self.source[2][alpha]),
            ],
            u32::from(self.source_alpha[coverage]),
            u32::from(self.inverse[alpha]),
        )
    }
}

/// The colour data a cached-copy blit needs.
trait CoveragePaint {
    fn source(&self, coverage: usize) -> ([u32; 3], u32, u32);
}

impl CoveragePaint for Solid {
    #[inline]
    fn source(&self, coverage: usize) -> ([u32; 3], u32, u32) {
        Solid::source(self, coverage)
    }
}

impl CoveragePaint for StampPaint {
    #[inline]
    fn source(&self, coverage: usize) -> ([u32; 3], u32, u32) {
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
    for &pixel in &stamp.pixels[phase] {
        let dx = ((pixel >> 8) & 0xff) as i32;
        let dy = ((pixel >> 16) & 0xff) as i32;
        let px = x0 + dx;
        let py = y0 + dy;
        if px < 0 || py < 0 || px >= width || py >= height {
            continue;
        }
        let coverage = (pixel & 0xff) as usize;
        let (source, source_alpha, inverse) = paint.source(coverage);
        let index = (py as usize * width as usize + px as usize) * 4;
        let target = &mut data[index..index + 4];
        for (channel, source) in source.iter().enumerate() {
            target[channel] =
                (*source + (u32::from(target[channel]) * inverse + 127) / 255).min(255) as u8;
        }
        target[3] = (source_alpha + (u32::from(target[3]) * inverse + 127) / 255).min(255) as u8;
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
        // 1. Early exit: if color is None or line is invisible, do nothing.
        if config.color.is_none() || config.width <= 0.0 {
            return;
        }
        let Some(color) = self.to_skia_color(&config.color, config.opacity) else {
            return;
        };

        // 2. The bounds of a line include half its width, in the line's own
        //    units, before the density transform.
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
        // 1. Early exit: Matches SVG backend's combined check
        if config.fill.is_none() && config.stroke.is_none() {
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

        // 2. Fill uses `config.opacity` as per SVG fill-opacity. The stroke is
        //    intentionally opaque (stroke-opacity 1.0), and a zero width means
        //    "no stroke", so the rasteriser cannot leave a hairline between
        //    adjacent cells.
        let fill = self.to_skia_color(&config.fill, config.opacity);
        let stroke = if config.stroke_width > 0.0 {
            self.to_skia_color(&config.stroke, 1.0)
        } else {
            None
        };
        if fill.is_none() && stroke.is_none() {
            return;
        }

        // A solid rectangle that sits inside the clip is a rectangle-shaped
        // stamp: tiny-skia builds a raster pipeline for every `fill_rect`, and
        // that pipeline costs far more than the handful of pixels a cell or a
        // square marker covers. A rectangle too large or too rarely drawn for a
        // stamp, a stroked one, or one whose edge the clip cuts, still goes
        // through tiny-skia — the only thing that can anti-alias an outline or
        // a mask.
        if fill.is_some() && stroke.is_none() && decision == Clip::Inside {
            let Some(outline) = self.outline_index(ShapeKey::Rect, unit_square) else {
                return;
            };
            let transform = self.transform;
            let width = config.width * transform.sx;
            let height = config.height * transform.sy;
            let solid = Solid::new(config.fill.rgba(), config.opacity);
            // A rectangle is placed by its centre, like every other template.
            let centre_x = (config.x + config.width / 2.0) * transform.sx;
            let centre_y = (config.y + config.height / 2.0) * transform.sy;
            let Self { pixmap, shapes, .. } = self;
            if let Some(stamp) = shapes.stamp(ShapeKey::Rect, width, height, outline) {
                let (x, px) = phase_of(centre_x);
                let (y, py) = phase_of(centre_y);
                blit(pixmap, stamp, py * PHASES + px, x, y, &solid);
                return;
            }
        }

        if let Some(color) = fill {
            let mut paint = Paint::default();
            paint.set_color(color);
            paint.anti_alias = true;
            let clip = Self::clip_ref(decision, &self.mask);
            self.pixmap.fill_rect(rect, &paint, self.transform, clip);
        }

        if let Some(color) = stroke {
            let style = Stroke {
                width: config.stroke_width,
                line_join: LineJoin::Miter, // Default SVG behavior
                ..Default::default()
            };
            // Stroke requires converting the rect to a path
            let path = PathBuilder::from_rect(rect);
            let clip = Self::clip_ref(decision, &self.mask);
            stroke_path(self.pixmap, &path, color, &style, self.transform, clip);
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

        // 1. Lay the run out in em pixels. `font_size` is an em size, the same
        //    one the SVG and PDF backends use; `shape` picks a face for every
        //    character and returns its advance and kerning. This one layout
        //    drives both the anchor arithmetic and the drawing below.
        let placements = shape(faces, &config.text, config.font_size);
        let width = run_width(&placements);

        let anchor_x = config.x;
        let anchor_y = config.y;

        // 2. Horizontal anchor, matching SVG's `text-anchor`: `middle` and
        //    `end` shift the run by its own width.
        let mut dx = 0.0;
        match config.text_anchor.as_str() {
            "middle" => dx -= width / 2.0,
            "end" => dx -= width,
            _ => {}
        }

        // 3. Vertical anchor, matching SVG's `dominant-baseline`. The default
        //    (alphabetic) baseline sits at `config.y`; `middle` centres the
        //    line box on the anchor, and descent is negative.
        let mut dy = 0.0;
        let metrics = line_metrics(&faces[0], config.font_size);
        match config.dominant_baseline.as_str() {
            "hanging" => dy += metrics.ascent,
            "central" | "middle" => dy += (metrics.ascent + metrics.descent) / 2.0,
            _ => {}
        }

        // 4. Rotation, matching SVG's transform="rotate(angle, x, y)".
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

        // 5. Draw. Every face gets its own em scale, so a glyph supplied by a
        //    fallback face is exactly as large as the primary face's glyphs.
        let scales: Vec<PxScale> = faces
            .iter()
            .map(|face| em_scale(face, config.font_size))
            .collect();

        for placement in &placements {
            current_x += placement.kern;

            if let Some(path) = build_glyph_path(
                &faces[placement.face],
                placement.glyph,
                scales[placement.face],
            ) {
                // Rotation first, then move the glyph to its pen position.
                let glyph_transform = global_transform.pre_translate(current_x, draw_y);

                // A glyph is its own primitive for clipping: one inside the
                // panel needs no mask, one outside is dropped, and only a
                // glyph on the edge pays for the anti-aliased clip.
                let bounds = {
                    let local = path.bounds();
                    let mut left = f32::INFINITY;
                    let mut top = f32::INFINITY;
                    let mut right = f32::NEG_INFINITY;
                    let mut bottom = f32::NEG_INFINITY;
                    for (x, y) in [
                        (local.left(), local.top()),
                        (local.right(), local.top()),
                        (local.right(), local.bottom()),
                        (local.left(), local.bottom()),
                    ] {
                        let mut corner = tiny_skia::Point::from_xy(x, y);
                        glyph_transform.map_point(&mut corner);
                        left = left.min(corner.x);
                        top = top.min(corner.y);
                        right = right.max(corner.x);
                        bottom = bottom.max(corner.y);
                    }
                    Bounds {
                        left,
                        top,
                        right,
                        bottom,
                    }
                };
                let decision = self.clip_decision(bounds);
                if decision == Clip::Cull {
                    current_x += placement.advance;
                    continue;
                }
                let Self { pixmap, mask, .. } = self;
                pixmap.fill_path(
                    &path,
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

            // 1. Prepare Gradient Stops
            let skia_stops: Vec<tiny_skia::GradientStop> = stops
                .into_iter()
                .filter_map(|(offset, color)| {
                    // Reuse the to_skia_color helper (opacity 1.0 for gradients usually)
                    self.to_skia_color(&color, 1.0)
                        .map(|c| tiny_skia::GradientStop::new(offset, c))
                })
                .collect();

            // 2. Early return if no valid stops are available
            if skia_stops.is_empty() {
                return;
            }

            // 3. Define Gradient Points (Absolute canvas coordinates)
            let start = tiny_skia::Point::from_xy(x, y);
            let end = if skia_stops.len() == 1 {
                // If there is only 1 stop, set the end point identical to start.
                start
            } else if is_vertical {
                tiny_skia::Point::from_xy(x, y + height) // Vertical: Top to Bottom
            } else {
                tiny_skia::Point::from_xy(x + width, y) // Horizontal: Left to Right
            };

            // 4. Set Shader with Identity Transform
            // Pass tiny_skia::Transform::default() here instead of self.transform.
            // The canvas global transform will already be applied in fill_rect below.
            if let Some(shader) = tiny_skia::LinearGradient::new(
                start,
                end,
                skia_stops,
                tiny_skia::SpreadMode::Pad, // Matches SVG default behavior
                tiny_skia::Transform::default(),
            ) {
                paint.shader = shader;
            }

            // 5. Render to Pixmap
            // The self.transform matrix correctly scales both the rect geometry
            // and the shader once.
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
