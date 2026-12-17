//! Draws a chart directly into a PDF page through krilla.
//!
//! The backend writes shapes, text and groups straight to the page content.
//! Consecutive opaque rectangles with the same fill can be merged into one
//! compound path; translucent or stroked rectangles stay separate so their
//! blending and joins are unchanged. Font faces are cached process-wide and
//! reused across documents (each document still embeds only what it uses).
//!
use crate::Precision;
use crate::core::font::{FontRequest, line_metrics, run_width, shape};
use crate::core::layer::{
    GradientRectConfig, LineConfig, PathConfig, PathTopology, RectConfig, RectRun, RenderBackend,
    ShapePlacement, ShapeRun, ShapeTemplate, TextConfig,
};
use crate::core::semantic::{Group, Structure};
use crate::error::ChartonError;
use crate::visual::color::SingleColor;
use ab_glyph::FontArc;
use krilla::color::rgb;
use krilla::geom::{Path, PathBuilder, Point, Rect, Transform};
use krilla::num::NormalizedF32;
use krilla::paint::{
    Fill, FillRule, LineCap, LineJoin, LinearGradient, SpreadMethod, Stop, Stroke, StrokeDash,
};
use krilla::surface::Surface;
use krilla::tagging::{Artifact, ArtifactType, ContentTag, Tag, TagGroup, TagTree};
use krilla::text::{Font, GlyphId, KrillaGlyph};
use std::collections::HashMap;
use std::sync::Arc;

/// Bézier constant that approximates a quarter circle.
const KAPPA: f32 = 0.552_284_8;

/// One family's ordered font fallback chain: a krilla font for embedding text
/// and an `ab_glyph` font for measuring it. The first pair is the primary face.
type FontChain = Arc<Vec<(Font, FontArc)>>;

/// Draws a chart directly into a PDF page.
///
/// Coordinates match the other backends: `(0, 0)` is the top-left corner and y
/// grows down. The PDF library converts them to the page's own system.
pub struct PdfBackend<'a, 'p> {
    /// The page surface all drawing operations are sent to.
    surface: &'a mut Surface<'p>,
    /// Fonts already resolved for this document, keyed by family name and then
    /// face request. Each entry is the ordered fallback chain for that stack.
    fonts: HashMap<String, HashMap<FontRequest, FontChain>>,
    /// State for each open group.
    group_stack: Vec<GroupState>,
    /// When set, groups become tagged content collected into one figure for
    /// screen readers.
    tag: Option<TagBuilder>,
}

/// Settings that turn on accessibility tagging for a document.
pub struct PdfTagging {
    /// The figure's `/Alt` text: the chart title, then its description.
    pub alt_text: Option<String>,
}

/// What must be undone when a group closes.
#[derive(Clone, Copy)]
struct GroupState {
    /// The scope pushed a clip region (`surface.pop()`).
    clipped: bool,
    /// The scope started a tagged section (`surface.end_tagged()`).
    tagged: bool,
}

/// The tag tree under construction.
struct TagBuilder {
    /// The figure that collects the document's tagged content. Everything a
    /// reader should hear about the chart hangs off it.
    figure: TagGroup,
    /// Whether a tagged section is open. krilla forbids nesting them, so a
    /// scope inside an already-tagged unit simply joins it.
    open: bool,
}

impl<'a, 'p> PdfBackend<'a, 'p> {
    /// Creates a backend that draws onto the given page surface.
    ///
    /// `tagging` turns on the structure tree: decorative scopes become
    /// artifacts, the plot becomes the document's figure (described by the
    /// tagging's alternative text), and the axes and legend become text blocks.
    /// `None` writes a plain, untagged page.
    pub fn new(surface: &'a mut Surface<'p>, tagging: Option<PdfTagging>) -> Self {
        Self {
            surface,
            fonts: HashMap::new(),
            group_stack: Vec::new(),
            tag: tagging.map(|tagging| TagBuilder {
                figure: TagGroup::new(Tag::Figure(tagging.alt_text)),
                open: false,
            }),
        }
    }

    /// Consumes the backend and returns the collected structure tree.
    ///
    /// `None` when tagging is off or nothing tag-worthy was drawn, so the
    /// document never carries an empty structure tree.
    pub(crate) fn into_tag_tree(self) -> Option<TagTree> {
        let tag = self.tag?;
        if tag.figure.children.is_empty() {
            return None;
        }
        let mut tree = TagTree::new();
        tree.push(tag.figure);
        Some(tree)
    }

    /// Clamps an opacity to the 0..=1 range that krilla expects.
    fn opacity(value: f32) -> NormalizedF32 {
        NormalizedF32::new(value.clamp(0.0, 1.0)).unwrap_or(NormalizedF32::ONE)
    }

    /// Converts a chart color to an RGB triple.
    fn rgb(color: &SingleColor) -> rgb::Color {
        let c = color.rgba();
        rgb::Color::new(
            (c[0] * 255.0).round() as u8,
            (c[1] * 255.0).round() as u8,
            (c[2] * 255.0).round() as u8,
        )
    }

    /// Builds a solid fill with the requested fill rule.
    fn fill_with_rule(color: &SingleColor, opacity: Precision, rule: FillRule) -> Option<Fill> {
        if color.is_none() {
            return None;
        }
        let alpha = color.rgba()[3] * opacity;
        Some(Fill {
            paint: Self::rgb(color).into(),
            opacity: Self::opacity(alpha),
            rule,
        })
    }

    /// Builds a solid fill, or `None` when the color is "none".
    fn fill(color: &SingleColor, opacity: Precision) -> Option<Fill> {
        Self::fill_with_rule(color, opacity, FillRule::NonZero)
    }

    /// Builds one path from several independent subpaths.
    ///
    /// `placement` turns the subpaths into a *template* copy: every vertex is
    /// scaled and moved. `None` uses the vertices as they are.
    fn path_from_subpaths(
        subpaths: &[Vec<(Precision, Precision)>],
        close: bool,
        placement: Option<ShapePlacement>,
    ) -> Option<Path> {
        let mut builder = PathBuilder::new();
        let mut has_points = false;
        for points in subpaths {
            if points.is_empty() {
                continue;
            }
            has_points = true;
            Self::append_ring(&mut builder, points, placement)?;
            if close {
                builder.close();
            }
        }
        has_points.then(|| builder.finish()).flatten()
    }

    /// Appends one ring to a builder, placing a template copy when asked.
    fn append_ring(
        builder: &mut PathBuilder,
        points: &[(Precision, Precision)],
        placement: Option<ShapePlacement>,
    ) -> Option<()> {
        let (first_x, first_y) = *points.first()?;
        let (x, y) = placement.map_or((first_x, first_y), |placement| {
            placement.place(first_x, first_y)
        });
        builder.move_to(x, y);
        for &(x, y) in &points[1..] {
            let (x, y) = placement.map_or((x, y), |placement| placement.place(x, y));
            builder.line_to(x, y);
        }
        Some(())
    }

    /// Builds a stroke, or `None` when the color is "none" or the width is zero.
    fn stroke(
        color: &SingleColor,
        width: Precision,
        opacity: Precision,
        line_cap: LineCap,
        line_join: LineJoin,
        dash: &[Precision],
    ) -> Option<Stroke> {
        if color.is_none() || width <= 0.0 {
            return None;
        }
        let alpha = color.rgba()[3] * opacity;
        Some(Stroke {
            paint: Self::rgb(color).into(),
            width,
            miter_limit: 10.0,
            line_cap,
            line_join,
            opacity: Self::opacity(alpha),
            dash: if dash.is_empty() {
                None
            } else {
                Some(StrokeDash {
                    array: dash.to_vec(),
                    offset: 0.0,
                })
            },
        })
    }

    /// Sets the paint state used by the next path or text draw.
    fn set_paint(&mut self, fill: Option<Fill>, stroke: Option<Stroke>) {
        self.surface.set_fill(fill);
        self.surface.set_stroke(stroke);
    }

    /// Builds a rectangle path.
    fn rect_path(x: f32, y: f32, width: f32, height: f32) -> Option<Path> {
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let rect = Rect::from_xywh(x, y, width, height)?;
        let mut builder = PathBuilder::new();
        builder.push_rect(rect);
        builder.finish()
    }

    /// Builds a path from a point sequence, optionally closing the contour.
    fn line_path(points: &[(Precision, Precision)], close: bool) -> Option<Path> {
        if points.is_empty() {
            return None;
        }
        let mut builder = PathBuilder::new();
        builder.move_to(points[0].0, points[0].1);
        for &(x, y) in &points[1..] {
            builder.line_to(x, y);
        }
        if close {
            builder.close();
        }
        builder.finish()
    }

    /// Whether all copies can be drawn as one combined path.
    ///
    /// This is only the same picture for a solid fill with no outline and a
    /// shape that has no holes.
    fn can_merge(run: &ShapeRun<'_>) -> bool {
        if run.items.len() < 2 || !run.stroke.is_none() || run.fill.is_none() {
            return false;
        }
        if run.opacity < 1.0 || run.fill.rgba()[3] < 1.0 {
            return false;
        }
        match run.template {
            ShapeTemplate::Circle => true,
            // A shape with holes or self-crossings stays on the per-copy path.
            ShapeTemplate::Path {
                subpaths, topology, ..
            } => subpaths.len() == 1 && matches!(topology, PathTopology::Convex),
        }
    }

    /// Adds every copy in a run to one combined path.
    fn compound_path(run: &ShapeRun<'_>) -> Option<Path> {
        let mut builder = PathBuilder::new();
        match run.template {
            ShapeTemplate::Circle => {
                for item in run.items {
                    Self::append_circle(&mut builder, item.x, item.y, item.scale)?;
                }
            }
            ShapeTemplate::Path { subpaths, .. } => {
                for item in run.items {
                    for points in subpaths {
                        Self::append_ring(&mut builder, points, Some(*item))?;
                        builder.close();
                    }
                }
            }
        }
        builder.finish()
    }

    /// Builds a circle from four curves.
    fn circle_path(cx: f32, cy: f32, radius: f32) -> Option<Path> {
        let mut builder = PathBuilder::new();
        Self::append_circle(&mut builder, cx, cy, radius)?;
        builder.finish()
    }

    /// Adds one circle to a path as four curves.
    fn append_circle(builder: &mut PathBuilder, cx: f32, cy: f32, radius: f32) -> Option<()> {
        if radius <= 0.0 {
            return None;
        }
        let k = KAPPA * radius;
        builder.move_to(cx + radius, cy);
        builder.cubic_to(cx + radius, cy + k, cx + k, cy + radius, cx, cy + radius);
        builder.cubic_to(cx - k, cy + radius, cx - radius, cy + k, cx - radius, cy);
        builder.cubic_to(cx - radius, cy - k, cx - k, cy - radius, cx, cy - radius);
        builder.cubic_to(cx + k, cy - radius, cx + radius, cy - k, cx + radius, cy);
        builder.close();
        Some(())
    }

    /// Returns the fonts for a family and style, loading them on first use.
    fn font(&mut self, family: &str, request: FontRequest) -> Result<FontChain, ChartonError> {
        if let Some(by_request) = self.fonts.get(family)
            && let Some(entry) = by_request.get(&request)
        {
            return Ok(entry.clone());
        }
        let resolved = crate::core::font::resolve_pdf_fonts(family, request)?;
        self.fonts
            .entry(family.to_string())
            .or_default()
            .insert(request, resolved.clone());
        Ok(resolved)
    }
}

impl RenderBackend for PdfBackend<'_, '_> {
    fn begin_group(&mut self, group: &Group<'_>) {
        let Self {
            surface,
            group_stack,
            tag,
            ..
        } = self;

        let clipped = group
            .clip
            .and_then(|rect| {
                Self::rect_path(
                    rect.x as f32,
                    rect.y as f32,
                    rect.width as f32,
                    rect.height as f32,
                )
            })
            .map(|path| surface.push_clip_path(&path, &FillRule::NonZero))
            .is_some();

        let mut tagged = false;
        if let Some(tag) = tag
            && !tag.open
            && let Some(structure) = group.role.structure()
        {
            match structure {
                Structure::Artifact => {
                    // Cosmetic scaffolding: excluded from the logical structure.
                    surface.start_tagged(ContentTag::Artifact(Artifact::with_kind(
                        ArtifactType::Layout,
                    )));
                }
                Structure::Figure => {
                    // The chart body itself. It is the figure's own content, so
                    // its identifier is a direct child.
                    let id = surface.start_tagged(ContentTag::Other);
                    tag.figure.push(id);
                }
                Structure::Caption => {
                    let id = surface.start_tagged(ContentTag::Other);
                    tag.figure
                        .push(TagGroup::with_children(Tag::Caption, vec![id.into()]));
                }
                Structure::Paragraph => {
                    let id = surface.start_tagged(ContentTag::Other);
                    tag.figure
                        .push(TagGroup::with_children(Tag::P, vec![id.into()]));
                }
            }
            tag.open = true;
            tagged = true;
        }

        group_stack.push(GroupState { clipped, tagged });
    }

    fn end_group(&mut self) {
        let Self {
            surface,
            group_stack,
            tag,
            ..
        } = self;
        let Some(state) = group_stack.pop() else {
            return;
        };
        if state.tagged {
            surface.end_tagged();
            if let Some(tag) = tag {
                tag.open = false;
            }
        }
        if state.clipped {
            surface.pop();
        }
    }

    fn draw_shape_run(&mut self, run: &ShapeRun<'_>) {
        if run.items.is_empty() {
            return;
        }
        let has_fill = !run.fill.is_none();
        if !has_fill && run.stroke.is_none() {
            return;
        }

        // All copies can share one path when they look the same drawn together:
        // the fill must be solid, with no outline, and the shape must have no
        // holes. See-through copies get darker where they overlap, so they stay
        // separate.
        if Self::can_merge(run)
            && let Some(path) = Self::compound_path(run)
        {
            self.set_paint(
                Self::fill_with_rule(&run.fill, run.opacity, FillRule::NonZero),
                None,
            );
            self.surface.draw_path(&path);
            return;
        }

        match run.template {
            // Circles use four curves; the placement scale is the radius.
            ShapeTemplate::Circle => {
                let fill = Self::fill(&run.fill, run.opacity);
                let stroke = Self::stroke(
                    &run.stroke,
                    run.stroke_width,
                    run.opacity,
                    LineCap::Butt,
                    LineJoin::Miter,
                    &[],
                );
                if fill.is_none() && stroke.is_none() {
                    return;
                }
                self.set_paint(fill, stroke);
                for item in run.items {
                    if let Some(path) = Self::circle_path(item.x, item.y, item.scale) {
                        self.surface.draw_path(&path);
                    }
                }
            }
            ShapeTemplate::Path {
                subpaths, topology, ..
            } => {
                // A shape with holes needs the fill rule that keeps holes open.
                let fill = Self::fill_with_rule(
                    &run.fill,
                    run.opacity,
                    if matches!(topology, PathTopology::Complex) {
                        FillRule::EvenOdd
                    } else {
                        FillRule::NonZero
                    },
                );
                let stroke = Self::stroke(
                    &run.stroke,
                    run.stroke_width,
                    run.opacity,
                    LineCap::Round,
                    LineJoin::Round,
                    &[],
                );
                self.set_paint(fill, stroke);
                for item in run.items {
                    if let Some(path) = Self::path_from_subpaths(subpaths, true, Some(*item)) {
                        self.surface.draw_path(&path);
                    }
                }
            }
        }
    }

    fn draw_rect(&mut self, config: RectConfig) {
        let fill = Self::fill(&config.fill, config.opacity);
        // Rectangle outlines stay solid, matching the other backends.
        let stroke = Self::stroke(
            &config.stroke,
            config.stroke_width,
            1.0,
            LineCap::Butt,
            LineJoin::Miter,
            &[],
        );
        if fill.is_none() && stroke.is_none() {
            return;
        }
        self.set_paint(fill, stroke);
        if let Some(path) = Self::rect_path(config.x, config.y, config.width, config.height) {
            self.surface.draw_path(&path);
        }
    }

    fn draw_rect_run(&mut self, run: &RectRun<'_>) {
        if run.items.is_empty() {
            return;
        }
        let fill = Self::fill_with_rule(&run.fill, run.opacity, FillRule::NonZero);
        let stroke = Self::stroke(
            &run.stroke,
            run.stroke_width,
            1.0,
            LineCap::Butt,
            LineJoin::Miter,
            &[],
        );
        if fill.is_none() && stroke.is_none() {
            return;
        }

        // Opaque, fill-only rectangles of one colour overlap identically whether
        // they are drawn one by one or as one non-zero compound path. Anything
        // translucent or stroked stays on the per-rectangle path so blending and
        // outline joins cannot change.
        let opaque = run.opacity >= 1.0 && run.fill.rgba()[3] >= 1.0;
        if opaque && stroke.is_none() && run.items.len() >= 2 {
            let mut builder = PathBuilder::new();
            let mut any = false;
            for item in run.items {
                if let Some(rect) = Rect::from_xywh(item.x, item.y, item.width, item.height) {
                    builder.push_rect(rect);
                    any = true;
                }
            }
            if any && let Some(path) = builder.finish() {
                self.set_paint(fill, None);
                self.surface.draw_path(&path);
                return;
            }
        }

        self.set_paint(fill, stroke);
        for item in run.items {
            if let Some(path) = Self::rect_path(item.x, item.y, item.width, item.height) {
                self.surface.draw_path(&path);
            }
        }
    }

    fn draw_line(&mut self, config: LineConfig) {
        let stroke = Self::stroke(
            &config.color,
            config.width,
            config.opacity,
            LineCap::Butt,
            LineJoin::Miter,
            &config.dash,
        );
        if stroke.is_none() {
            return;
        }
        self.set_paint(None, stroke);
        let points = [(config.x1, config.y1), (config.x2, config.y2)];
        if let Some(path) = Self::line_path(&points, false) {
            self.surface.draw_path(&path);
        }
    }

    fn draw_path(&mut self, config: PathConfig) {
        let closed = config.is_closed();
        let has_fill = closed && !config.fill.is_none();
        if config.subpaths.iter().all(|points| points.is_empty())
            || (!has_fill && config.stroke.is_none())
        {
            return;
        }

        let fill = if has_fill {
            Self::fill_with_rule(&config.fill, config.opacity, FillRule::EvenOdd)
        } else {
            None
        };
        let stroke = Self::stroke(
            &config.stroke,
            config.stroke_width,
            config.opacity,
            LineCap::Round,
            LineJoin::Round,
            &config.dash,
        );

        self.set_paint(fill, stroke);
        if let Some(path) = Self::path_from_subpaths(&config.subpaths, closed, None) {
            self.surface.draw_path(&path);
        }
    }

    fn draw_text(&mut self, config: TextConfig) -> Result<(), ChartonError> {
        if config.color.is_none() || config.text.is_empty() {
            return Ok(());
        }
        let request = FontRequest::from_css(&config.font_weight, &config.font_style);
        let chain = self.font(&config.font_family, request)?;

        // Shape with the same em-based layout as the raster backend, so both
        // draw the text at the same size and spacing.
        let faces: Vec<FontArc> = chain.iter().map(|(_, metrics)| metrics.clone()).collect();
        let placements = shape(&faces, &config.text, config.font_size);
        let text_width = run_width(&placements);

        // Horizontal anchor, matching SVG's `text-anchor`.
        let start_x = match config.text_anchor.as_str() {
            "middle" => config.x - text_width / 2.0,
            "end" => config.x - text_width,
            _ => config.x,
        };

        // Vertical anchor, matching SVG's `dominant-baseline`.
        let metrics = line_metrics(&faces[0], config.font_size);
        let baseline_y = match config.dominant_baseline.as_str() {
            "hanging" => config.y + metrics.ascent,
            "central" | "middle" => config.y + (metrics.ascent + metrics.descent) / 2.0,
            _ => config.y,
        };

        self.set_paint(Self::fill(&config.color, config.opacity), None);

        let rotated = config.angle != 0.0;
        if rotated {
            self.surface.push_transform(&Transform::from_rotate_at(
                config.angle,
                config.x,
                config.y,
            ));
        }

        // krilla takes advances in em units and multiplies them by the font
        // size, so the pixel advances are converted back here.
        let to_em = |px: f32| px / config.font_size.max(f32::EPSILON);

        // The byte range of each character, in the order `shape` produced them;
        // krilla needs it to subset the embedded font.
        let byte_ranges: Vec<std::ops::Range<usize>> = config
            .text
            .char_indices()
            .map(|(start, c)| start..start + c.len_utf8())
            .collect();

        // krilla draws one font per `draw_glyphs` call, so consecutive
        // characters sharing a face become a single run.
        let mut run_start = 0usize;
        let mut run_x = start_x;
        while run_start < placements.len() {
            let face = placements[run_start].face;
            let mut run_end = run_start + 1;
            while run_end < placements.len() && placements[run_end].face == face {
                run_end += 1;
            }
            let run = &placements[run_start..run_end];

            let mut glyphs: Vec<KrillaGlyph> = Vec::with_capacity(run.len());
            for (i, p) in run.iter().enumerate() {
                // `kern` belongs to the gap before this glyph, i.e. it shortens
                // the advance of the glyph drawn just before it.
                if i > 0
                    && let Some(last) = glyphs.last_mut()
                {
                    last.x_advance += to_em(p.kern);
                }
                glyphs.push(KrillaGlyph::new(
                    GlyphId::new(p.glyph.0 as u32),
                    to_em(p.advance),
                    0.0,
                    0.0,
                    0.0,
                    byte_ranges[run_start + i].clone(),
                    None,
                ));
            }

            self.surface.draw_glyphs(
                Point::from_xy(run_x, baseline_y),
                &glyphs,
                chain[face].0.clone(),
                &config.text,
                config.font_size,
                false,
            );

            run_x += run.iter().map(|p| p.kern + p.advance).sum::<f32>();
            run_start = run_end;
        }

        if rotated {
            self.surface.pop();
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
            ..
        } = config;

        let color_stops: Vec<Stop> = stops
            .into_iter()
            .filter_map(|(offset, color)| {
                if color.is_none() {
                    return None;
                }
                Some(Stop {
                    offset: Self::opacity(offset),
                    color: Self::rgb(&color).into(),
                    opacity: Self::opacity(color.rgba()[3]),
                })
            })
            .collect();

        let Some(path) = Self::rect_path(x, y, width, height) else {
            return;
        };

        if color_stops.is_empty() {
            return;
        }

        // A single stop carries no direction, so paint it as a solid color.
        if color_stops.len() == 1 {
            self.set_paint(
                Some(Fill {
                    paint: color_stops[0].color.clone().into(),
                    opacity: color_stops[0].opacity,
                    rule: FillRule::NonZero,
                }),
                None,
            );
            self.surface.draw_path(&path);
            return;
        }

        let (x1, y1, x2, y2) = if is_vertical {
            (x, y, x, y + height)
        } else {
            (x, y, x + width, y)
        };

        let gradient = LinearGradient {
            x1,
            y1,
            x2,
            y2,
            transform: Transform::identity(),
            spread_method: SpreadMethod::Pad,
            stops: color_stops,
            anti_alias: true,
        };

        self.set_paint(
            Some(Fill {
                paint: gradient.into(),
                opacity: NormalizedF32::ONE,
                rule: FillRule::NonZero,
            }),
            None,
        );
        self.surface.draw_path(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::layer::ShapeId;

    fn run<'a>(
        subpaths: &'a [Vec<(Precision, Precision)>],
        topology: PathTopology,
        items: &'a [ShapePlacement],
        fill: SingleColor,
        stroke: SingleColor,
        opacity: Precision,
    ) -> ShapeRun<'a> {
        ShapeRun {
            template: ShapeTemplate::Path {
                subpaths,
                topology,
                id: ShapeId::of(subpaths, topology),
            },
            fill,
            stroke,
            stroke_width: 1.0,
            opacity,
            items,
        }
    }

    /// Merging is only the same picture when painting the copies once equals
    /// painting them one by one.
    #[test]
    fn only_an_opaque_unstroked_simple_ring_is_merged() {
        let ring = vec![vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)]];
        let items = [
            ShapePlacement {
                x: 0.0,
                y: 0.0,
                scale: 1.0,
            },
            ShapePlacement {
                x: 2.0,
                y: 0.0,
                scale: 1.0,
            },
        ];
        let black = SingleColor::literal("#000000");
        let none = SingleColor::none();

        assert!(PdfBackend::can_merge(&run(
            &ring,
            PathTopology::Convex,
            &items,
            black,
            none,
            1.0
        )));
        assert!(PdfBackend::can_merge(&ShapeRun {
            template: ShapeTemplate::Circle,
            fill: black,
            stroke: none,
            stroke_width: 0.0,
            opacity: 1.0,
            items: &items,
        }));

        assert!(
            !PdfBackend::can_merge(&run(&ring, PathTopology::Convex, &items, black, none, 0.5)),
            "translucent copies darken where they overlap"
        );
        assert!(
            !PdfBackend::can_merge(&run(
                &ring,
                PathTopology::Convex,
                &items,
                SingleColor::from_rgba(0.0, 0.0, 0.0, 0.5),
                none,
                1.0
            )),
            "a translucent fill has the same problem"
        );
        assert!(
            !PdfBackend::can_merge(&run(&ring, PathTopology::Convex, &items, black, black, 1.0)),
            "a stroke is painted per copy"
        );
        assert!(
            !PdfBackend::can_merge(&run(&ring, PathTopology::Complex, &items, black, none, 1.0)),
            "a self-intersecting ring fills differently under non-zero"
        );
        let two_rings = [ring[0].clone(), ring[0].clone()];
        assert!(
            !PdfBackend::can_merge(&run(
                &two_rings,
                PathTopology::Convex,
                &items,
                black,
                none,
                1.0
            )),
            "a ring inside a ring is a hole"
        );
        assert!(
            !PdfBackend::can_merge(&run(
                &ring,
                PathTopology::Convex,
                &items[..1],
                black,
                none,
                1.0
            )),
            "one copy is one draw either way"
        );
    }
}
