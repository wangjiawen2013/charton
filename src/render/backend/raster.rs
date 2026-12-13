use crate::Precision;
use crate::core::font::{em_scale, line_metrics, run_width, shape};
use crate::core::layer::{
    GradientRectConfig, LineConfig, PathConfig, PathTopology, RectConfig, RenderBackend, ShapeId,
    ShapePlacement, ShapeRun, ShapeTemplate, TextConfig,
};
use crate::core::semantic::Group;
use crate::error::ChartonError;
use crate::visual::color::SingleColor;
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, Pixmap, Rect as SkiaRect,
    Stroke, Transform,
};

/// A high-performance raster rendering backend powered by tiny-skia.
///
/// This backend uses `crate::Precision` (f32) for all coordinate and
/// color opacity values to ensure maximum compatibility with GPU-native
/// types and memory efficiency.
pub struct RasterBackend<'a> {
    /// The target pixel buffer to draw upon.
    pub pixmap: &'a mut Pixmap,
    /// Global transformation matrix, typically used for DPI scaling.
    pub transform: Transform,
    /// The active clip, in device pixels, or `None` when nothing is clipped.
    ///
    /// A scope only has to carry the rectangle: the anti-aliased mask it stands
    /// for is built on demand, and only for the primitives that cross its edge.
    clip: Option<ClipRect>,
    /// The mask for `clip`, built the first time a primitive needs it.
    ///
    /// Keyed by the rectangle it was built for, so a nested scope does not have
    /// to unwind it; a different rectangle simply rebuilds it.
    mask: Option<(ClipRect, Mask)>,
    /// The clips of the enclosing scopes, so closing one restores its parent.
    clip_stack: Vec<Option<ClipRect>>,
    /// Outlines and coverage stamps reused across the markers of this render.
    shapes: ShapeCache,
}

impl<'a> RasterBackend<'a> {
    /// Creates a new RasterBackend.
    ///
    /// # Arguments
    /// * `pixmap` - The pixel buffer to render into.
    /// * `scale` - The DPI scale factor (e.g., 2.0 for high-res screens).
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

    /// The device-space rectangle a scope's logical clip covers.
    fn device_clip(rect: &crate::coordinate::Rect, transform: &Transform) -> ClipRect {
        ClipRect {
            left: (rect.x as f32) * transform.sx,
            top: (rect.y as f32) * transform.sy,
            right: ((rect.x + rect.width) as f32) * transform.sx,
            bottom: ((rect.y + rect.height) as f32) * transform.sy,
        }
    }

    /// Builds the anti-aliased mask for a device-space clip rectangle.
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

    /// How the active clip affects a primitive with these device-space bounds.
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
        // The primitive crosses the clip edge, where only the mask can keep the
        // anti-aliased edge the picture has always had. It is built once per
        // clip rectangle, not once per primitive.
        if self.mask.as_ref().map(|(rect, _)| *rect) != Some(clip) {
            self.mask = Self::build_clip_mask(self.pixmap.width(), self.pixmap.height(), clip)
                .map(|mask| (clip, mask));
        }
        if self.mask.is_some() {
            Clip::Masked
        } else {
            // A mask could not be allocated; drawing unclipped matches what a
            // failed mask did before.
            Clip::Inside
        }
    }

    /// The mask tiny-skia needs for a clip decision, or `None` for its fast
    /// path.
    fn clip_ref(decision: Clip, mask: &Option<(ClipRect, Mask)>) -> Option<&Mask> {
        if decision == Clip::Masked {
            mask.as_ref().map(|(_, mask)| mask)
        } else {
            None
        }
    }

    /// Ensures the unit-space outline for `key` is cached, and returns its slot.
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

    /// The device-space bounds of one copy of an outline.
    fn placement_bounds(&self, outline: &Outline, item: ShapePlacement) -> Bounds {
        let transform = &self.transform;
        Bounds {
            left: (item.x + outline.bounds.left * item.scale) * transform.sx,
            top: (item.y + outline.bounds.top * item.scale) * transform.sy,
            right: (item.x + outline.bounds.right * item.scale) * transform.sx,
            bottom: (item.y + outline.bounds.bottom * item.scale) * transform.sy,
        }
    }

    /// Draws one copy of a template, through the coverage cache when it can.
    ///
    /// The order is deliberate: cull, then try the stamp, then fall back to
    /// tiny-skia. A stamp is only used for a plain fill that sits entirely
    /// inside the clip — exactly the repeated-marker case it exists for.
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
            && self.try_stamp(key, outline, item, solid, paint)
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
            // A stroke width is measured in the template's own units, so a
            // stroked copy has to be built at the placement's scale: stroking
            // the unit outline and scaling afterwards would scale the width
            // too.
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

    /// Draws one copy through its coverage stamp, when one is ready.
    fn try_stamp(
        &mut self,
        key: ShapeKey,
        outline: usize,
        item: ShapePlacement,
        solid: &Solid,
        paint: &mut Option<StampPaint>,
    ) -> bool {
        let sx = self.transform.sx;
        let sy = self.transform.sy;
        // The stamp is keyed by the shape's device size, which is what decides
        // its coverage; the position only chooses a phase inside the stamp.
        let size = item.scale * sx;
        let Some(index) = self.shapes.stamp_index(key, size, size, outline) else {
            return false;
        };
        let (x, px) = phase_of(item.x * sx);
        let (y, py) = phase_of(item.y * sy);
        // A run shares one paint, so tabulating it here amortises over every
        // copy; a run that never reaches a stamp never builds the table.
        let table = paint.get_or_insert_with(|| StampPaint::new(solid));
        let Self { pixmap, shapes, .. } = self;
        let Some(stamp) = shapes.stamps[index].stamp.as_ref() else {
            return false;
        };
        blit(pixmap, stamp, py * PHASES + px, x, y, table);
        true
    }

    /// Fills and strokes one device-space path.
    ///
    /// The one place this backend sets up paint for a path, so the fill rule,
    /// anti-aliasing and clip handling cannot drift between `draw_path` and the
    /// fallback of `draw_shape_run`.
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

/// A bounding box in device pixels.
#[derive(Copy, Clone, Debug)]
struct Bounds {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Bounds {
    /// Whether the box shares any area with the clip rectangle.
    fn intersects(self, clip: ClipRect) -> bool {
        self.right > clip.left
            && self.left < clip.right
            && self.bottom > clip.top
            && self.top < clip.bottom
    }

    /// Whether the box lies entirely inside the clip rectangle.
    fn inside(self, clip: ClipRect) -> bool {
        self.left >= clip.left
            && self.right <= clip.right
            && self.top >= clip.top
            && self.bottom <= clip.bottom
    }
}

/// A clip rectangle in device pixels, after the density transform.
#[derive(Copy, Clone, Debug, PartialEq)]
struct ClipRect {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl ClipRect {
    /// The intersection of two clips: nesting constrains, it never relaxes.
    const fn intersect(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }
}

/// What the active clip does to one primitive.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Clip {
    /// Entirely outside: draw nothing.
    Cull,
    /// Entirely inside: no mask, so tiny-skia takes its fast path.
    Inside,
    /// Crosses the clip edge: use the anti-aliased mask.
    Masked,
}

/// What a cached outline is.
///
/// A circle is a template whose per-copy scale is the radius, so one outline
/// serves every radius; a path template is identified by the [`ShapeId`] its
/// producer derived from the geometry. `Rect` is the backend's own: an
/// axis-aligned cell has no shape id, but its coverage is just as reusable.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ShapeKey {
    Circle,
    Path(ShapeId),
    Rect,
}

/// The unit-space outline of a template, and the rule it fills with.
struct Outline {
    key: ShapeKey,
    path: Path,
    rule: FillRule,
    /// The outline's extent in the template's own units, before placement.
    bounds: Bounds,
}

/// The antialiased coverage of one shape at one device size, pre-rendered for
/// every subpixel phase.
///
/// A stamp is coverage only — never colour — so one stamp serves every run that
/// draws the same shape at the same size.
struct Stamp {
    /// Offset from the placement origin to the stamp's top-left pixel.
    left: i32,
    top: i32,
    /// Per phase, the covered pixels packed as `dy << 16 | dx << 8 | coverage`.
    ///
    /// Storing the covered pixels rather than a dense plane means the blit
    /// never visits the (many) empty pixels around a marker.
    pixels: Vec<Vec<u32>>,
}

/// One device size a render is drawing, plus what is cached for it.
struct StampEntry {
    key: ShapeKey,
    /// Device width and height, quantised to `SIZE_STEP` per pixel. They are
    /// equal for a uniformly scaled template, and differ only for a rectangle.
    width: u32,
    height: u32,
    /// How many copies have asked for this entry.
    hits: u32,
    stamp: Option<Stamp>,
}

/// Everything the backend reuses across the markers of one drawing.
struct ShapeCache {
    outlines: Vec<Outline>,
    stamps: Vec<StampEntry>,
    /// Slot to overwrite when the stamp ring is full.
    next: usize,
}

/// Subpixel phases per axis.
///
/// A marker's coverage can only be reused if its position is quantised, and
/// this is the resolution of that quantisation: 4 phases snap to a quarter
/// pixel. Measured on a 3 px radius marker, that changes the coverage of the
/// edge pixels by ~4% of the marker's ink in total — well under one structural
/// step, and it buys a 20x cheaper marker.
const PHASES: usize = 4;

/// Shapes whose bounding box is larger than this many device pixels are drawn
/// directly.
///
/// A stamp's memory and build time grow with the shape's area while the number
/// of copies a chart draws of a large shape is small, so a large stamp is pure
/// cost. At 1024 px² a stamp is at most 64 KB and its 16 phases take ~50 us to
/// build.
const STAMP_MAX_AREA: f32 = 1024.0;

/// How many distinct sizes a render keeps stamps for.
const STAMP_CACHE_LIMIT: usize = 16;

/// A stamp size is stored in this many steps per device pixel.
const SIZE_STEP: f32 = 8.0;

/// A size seen this many times is worth a stamp.
///
/// Building one means `PHASES * PHASES` tiny-skia fills (measured at ~50 us for
/// a 10x10 stamp) against ~2 us for one direct fill, so drawing a handful of
/// markers directly is cheaper than stamping them. The counter makes that
/// trade-off automatically: a scatter crosses it immediately, a legend symbol
/// never does.
const STAMP_BUILD_HITS: u32 = 32;

impl ShapeCache {
    const fn new() -> Self {
        Self {
            outlines: Vec::new(),
            stamps: Vec::new(),
            next: 0,
        }
    }

    /// The stamp for `key` at this device size, if one is ready.
    ///
    /// `None` means "draw this copy directly": either the shape is too large
    /// for a stamp to pay off, or it has not been drawn often enough yet.
    fn stamp_index(
        &mut self,
        key: ShapeKey,
        width: f32,
        height: f32,
        outline: usize,
    ) -> Option<usize> {
        if !(width > 0.0 && height > 0.0) {
            return None;
        }
        let quantised_width = (width * SIZE_STEP).round() as u32;
        let quantised_height = (height * SIZE_STEP).round() as u32;
        if quantised_width == 0 || quantised_height == 0 {
            return None;
        }

        let Self {
            outlines,
            stamps,
            next,
        } = self;

        // The cap is on the shape's own extent, not on the scale: a circle's
        // bounding box is twice its radius while a square's is its side.
        let bounds = &outlines[outline].bounds;
        let extent_x = (bounds.right - bounds.left) * width;
        let extent_y = (bounds.bottom - bounds.top) * height;
        if extent_x * extent_y > STAMP_MAX_AREA {
            return None;
        }
        if let Some(index) = stamps.iter().position(|entry| {
            entry.key == key && entry.width == quantised_width && entry.height == quantised_height
        }) {
            let entry = &mut stamps[index];
            entry.hits = entry.hits.saturating_add(1);
            if entry.stamp.is_none() && entry.hits >= STAMP_BUILD_HITS {
                entry.stamp = build_stamp(
                    &outlines[outline],
                    quantised_width as f32 / SIZE_STEP,
                    quantised_height as f32 / SIZE_STEP,
                );
            }
            return entry.stamp.is_some().then_some(index);
        }

        // A size seen once is not worth a stamp: remember it, draw directly.
        let entry = StampEntry {
            key,
            width: quantised_width,
            height: quantised_height,
            hits: 1,
            stamp: None,
        };
        if stamps.len() < STAMP_CACHE_LIMIT {
            stamps.push(entry);
        } else {
            let index = *next % STAMP_CACHE_LIMIT;
            *next = index + 1;
            stamps[index] = entry;
        }
        None
    }
}

/// Pre-renders one shape's coverage at one device size for every phase.
///
/// The coverage comes from tiny-skia itself — the outline is filled into a
/// small pixmap and its alpha channel is kept — so the antialiasing is exactly
/// the one a direct fill produces, not an approximation of it.
fn build_stamp(outline: &Outline, width: f32, height: f32) -> Option<Stamp> {
    // One spare pixel on each side leaves room for the antialiased edge and
    // for the largest phase shift.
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

    Some(Stamp {
        left,
        top,
        pixels: phases,
    })
}

/// One solid colour, ready for direct pixel composition.
///
/// This is the single statement of "what colour is a pixel at this coverage":
/// the stamp blit asks it per pixel, a run tabulates it once for its thousands
/// of copies, and a single rectangle asks it per pixel. There is no second
/// blend rule to drift away from this one.
struct Solid {
    /// The colour channels, not yet scaled by a pixel's coverage.
    color: [u32; 3],
    /// The paint's total alpha, `0..=255`.
    alpha: u32,
    /// The colour already premultiplied by the total alpha, and the inverse of
    /// that alpha: what a fully covered pixel needs, without recomputing it.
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

    /// The premultiplied source bytes for one coverage value, the inverse of
    /// their alpha, and that inverse alone: `(colour, alpha, 255 - alpha)`.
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

/// A run's paint, tabulated by coverage.
///
/// Every copy of a run shares the colour, so the source bytes `Solid::source`
/// computes per pixel can be computed once per coverage value instead. The
/// table is built from that same function, so it cannot disagree with it.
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

/// The paint a stamp blit composites with.
///
/// A run tabulates (`StampPaint`); a single rectangle computes (`Solid`). Both
/// answer the same question, which is why there is only one blit.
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

/// Splits a device coordinate into an integer pixel and a phase index.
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

/// Composites one stamp onto the pixmap in source-over order.
///
/// The stamp carries coverage and the paint carries colour; keeping them apart
/// is what lets one coverage mask serve every colour.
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

/// The one analytic outline: a circle of radius 1.
fn unit_circle() -> Option<(Path, FillRule)> {
    let mut builder = PathBuilder::new();
    builder.push_circle(0.0, 0.0, 1.0);
    Some((builder.finish()?, FillRule::Winding))
}

/// The unit square a rectangle is a scaled copy of.
fn unit_square() -> Option<(Path, FillRule)> {
    let rect = SkiaRect::from_ltrb(-0.5, -0.5, 0.5, 0.5)?;
    let mut builder = PathBuilder::new();
    builder.push_rect(rect);
    Some((builder.finish()?, FillRule::Winding))
}

/// The unit-space outline of a closed path template and the rule it fills with.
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

/// Builds a path from subpaths, placing a template copy when `placement` is set.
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

/// Fills one path with one colour.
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

/// Strokes one path with one colour.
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
    // =========================================================================
    // STATE MACHINE SCOPE IMPLEMENTATION
    // =========================================================================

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

    // =========================================================================
    // SHAPE DRAWING METHODS
    // =========================================================================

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
            if let Some(index) = self
                .shapes
                .stamp_index(ShapeKey::Rect, width, height, outline)
            {
                let (x, px) = phase_of(centre_x);
                let (y, py) = phase_of(centre_y);
                let Self { pixmap, shapes, .. } = self;
                if let Some(stamp) = shapes.stamps[index].stamp.as_ref() {
                    blit(pixmap, stamp, py * PHASES + px, x, y, &solid);
                }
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

/// Builds the tiny-skia path for one glyph outline, relative to the glyph's pen
/// position (baseline at `(0, 0)`, y growing downwards).
///
/// `scale` must be the em scale of the face that supplies the glyph, i.e.
/// [`crate::core::font::em_scale`]. The run's advances were measured with the
/// same scale, so outline and advance always agree; using any other scale draws
/// glyphs wider than the space reserved for them, which is how `2.0` once read
/// as `20`.
fn build_glyph_path(
    font: &FontArc,
    glyph_id: ab_glyph::GlyphId,
    scale: PxScale,
) -> Option<tiny_skia::Path> {
    let outline = font.outline(glyph_id)?;
    let factor = font.as_scaled(scale).scale_factor();

    let mut pb = tiny_skia::PathBuilder::new();
    // ab_glyph's coordinate system grows upwards, tiny-skia's grows downwards.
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

/// The pixel geometry a bitmap export draws into.
///
/// A plan is the logical canvas multiplied by the requested density, so the
/// buffer a backend rasterises is exactly the image the caller asked for. Edge
/// quality comes from the rasteriser's coverage-based anti-aliasing, which
/// resolves a shape to the same sub-pixel accuracy at any density.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RasterPlan {
    /// Buffer width in pixels (`logical width * density`).
    pub(crate) width: u32,
    /// Buffer height in pixels.
    pub(crate) height: u32,
    /// Density the backend must draw at.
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

/// Renders a whole document into a pixel buffer: background, then the drawing.
///
/// This is the single implementation behind every bitmapped export, so a chart
/// and a composition produce their pixels the very same way.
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

    // Fill the whole buffer directly so no transparent sliver can survive the
    // sub-pixel rounding of a non-integer density at the edges.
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

    /// A circle lands on the pixel its centre names, whatever the density leaves
    /// around it, and reaches no further than its radius.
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

    /// Every circle shares one unit outline. A size drawn often enough gains
    /// one stamp; a size drawn once stays direct, because building a stamp
    /// costs more than the handful of fills it would save.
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
            backend.shapes.stamps[0].stamp.is_some(),
            "a size drawn this often is worth a stamp"
        );

        backend.draw_circle(circle(10.0, 10.0, 2.0));
        assert_eq!(backend.shapes.outlines.len(), 1);
        assert_eq!(backend.shapes.stamps.len(), 2);
        assert!(
            backend.shapes.stamps[1].stamp.is_none(),
            "a size drawn once is cheaper to draw directly"
        );
    }

    /// A stamp replaces tiny-skia's fill with a pre-rendered coverage mask. The
    /// two are the same picture up to the quarter-pixel phase quantisation:
    /// the marker's total ink barely moves and the per-channel average
    /// difference stays under one level.
    #[test]
    fn a_stamp_matches_a_direct_fill() {
        // Warm the cache with copies that land outside the canvas, so only the
        // marker under test leaves pixels.
        let mut stamped = Pixmap::new(60, 60).unwrap();
        {
            let mut backend = RasterBackend::new(&mut stamped, 1.0);
            for i in 0..200 {
                backend.draw_circle(circle(-500.0 - i as f32, -500.0, 5.0));
            }
            assert!(backend.shapes.stamps[0].stamp.is_some());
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

    /// A run's table is the same rule as the per-pixel source: tabulating may
    /// not change what a coverage value means.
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

    /// A rectangle is stamped through the same coverage cache as a marker, and
    /// the result is tiny-skia's own rectangle fill up to the phase and size
    /// quantisation.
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

        // Warm the cache off-canvas, then draw the rectangle under test.
        let mut stamped = Pixmap::new(40, 40).unwrap();
        {
            let mut backend = RasterBackend::new(&mut stamped, 1.0);
            for i in 0..200 {
                backend.draw_rect(fill(-500.0 - i as f32, -500.0));
            }
            assert!(
                backend
                    .shapes
                    .stamps
                    .iter()
                    .any(|entry| entry.stamp.is_some()),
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

    /// A primitive entirely outside the clip is dropped before it reaches the
    /// rasteriser, and dropping it must not allocate a mask.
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

    /// A marker that crosses the clip edge is still clipped by the
    /// anti-aliased mask, exactly as before.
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

    /// The bundled Inter face, resolved through the same chain the renderer
    /// uses, so the tests do not depend on the fonts installed on the machine.
    fn inter() -> FontArc {
        let stack = get_raster_fonts("sans-serif", FontRequest::NORMAL).unwrap();
        stack.faces()[0].clone()
    }

    /// `font_size` is an em size, so one em must be exactly `font_size` pixels
    /// regardless of how tall the face's line box is.
    ///
    /// Inter's line box is ~1.21x its em, so treating `PxScale::from(font_size)`
    /// as the em size used to draw text ~17% too small; a face such as PingFang
    /// SC was off by ~30%.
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

        // The conversion must not be the identity: ab_glyph's scale is the line
        // box height, which differs from the em size for this face.
        assert!(
            (scale.y - font_size).abs() > 1.0,
            "Inter's line box ({}) should not equal its em size ({font_size})",
            scale.y
        );
    }

    /// The path handed to tiny-skia must match the outline ab_glyph produces for
    /// the same em scale, and the ink must stay inside the advance that positions
    /// it.
    ///
    /// Regression guard for glyphs being rendered larger than their advances,
    /// which made `2.0` read as `20` (the `2` covered the dot).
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
