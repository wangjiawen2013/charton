use crate::Precision;
use crate::core::layer::{
    GradientRectConfig, LineConfig, PathConfig, PathTopology, RectConfig, RenderBackend,
    ShapePlacement, ShapeRun, ShapeTemplate, TextConfig,
};
use crate::core::semantic::{A11y, Element, Group, Role};
use crate::error::ChartonError;
use crate::visual::color::SingleColor;
use std::fmt::Write;

/// Hex digits, for the short spelling of an opaque colour.
const HEX: &[u8; 16] = b"0123456789abcdef";

/// Writes a coordinate with at most three decimals, without trailing zeros.
///
/// Three decimals is a thousandth of a pixel, which is far below anything a
/// renderer can resolve, so a fixed budget of three digits is what the document
/// needs. The cases that are actually common — a whole number, a radius of `3`,
/// a label sitting on an integer — come out as integers through the digit path
/// and never reach the float formatter, which is what makes writing a hundred
/// thousand of them affordable.
fn write_num<F: Into<f64>>(out: &mut String, value: F) {
    let value = value.into();
    if !value.is_finite() {
        // Not a legal SVG number. Write it as it is, so a reader sees the
        // problem instead of a silently misplaced element.
        let _ = write!(out, "{value}");
        return;
    }

    let scaled = (value * 1000.0).round();
    if scaled.abs() >= 1e15 {
        // Too large for the fixed-point path to be exact.
        let _ = write!(out, "{value}");
        return;
    }

    let scaled = scaled as i64;
    if scaled < 0 {
        out.push('-');
    }
    let magnitude = scaled.unsigned_abs();
    write_u64(out, magnitude / 1000);

    let fraction = (magnitude % 1000) as u32;
    if fraction == 0 {
        return;
    }
    out.push('.');
    let hundreds = (fraction / 100) as u8;
    let tens = ((fraction / 10) % 10) as u8;
    let units = (fraction % 10) as u8;
    out.push((b'0' + hundreds) as char);
    if tens != 0 || units != 0 {
        out.push((b'0' + tens) as char);
    }
    if units != 0 {
        out.push((b'0' + units) as char);
    }
}

/// Writes an unsigned integer in decimal.
fn write_u64(out: &mut String, mut value: u64) {
    let mut digits = [0u8; 20];
    let mut cursor = digits.len();
    loop {
        cursor -= 1;
        digits[cursor] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    for digit in &digits[cursor..] {
        out.push(*digit as char);
    }
}

/// Writes ` name="value"` for a number.
fn write_num_attr(out: &mut String, name: &str, value: Precision) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    write_num(out, value);
    out.push('"');
}

/// Writes an opacity attribute only when it changes what the element looks like.
///
/// `1` is the initial value of both `fill-opacity` and `stroke-opacity`, and a
/// stylesheet overrides the attribute whether it is there or not, so restating
/// the default is bytes spent for nothing.
fn write_opacity_attr(out: &mut String, name: &str, value: Precision) {
    if value != 1.0 {
        write_num_attr(out, name, value);
    }
}

/// Writes ` stroke-dasharray="…"` for a mark that has a dash pattern.
fn write_dash_attr(out: &mut String, dash: &[Precision]) {
    if dash.is_empty() {
        return;
    }
    out.push_str(" stroke-dasharray=\"");
    for (index, value) in dash.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        write_num(out, *value);
    }
    out.push('"');
}

/// Writes a colour: `#rrggbb` when it is opaque, `rgba()` when it is not.
///
/// The two spellings are the same CSS colour. The hex form is what a reader of
/// the document expects to see and it is less than half the bytes, so it is
/// used wherever the alpha channel has nothing to say.
fn write_color(out: &mut String, color: &SingleColor) {
    if color.is_none() {
        out.push_str("none");
        return;
    }

    let c = color.rgba();
    let r = (c[0] * 255.0).round() as u8;
    let g = (c[1] * 255.0).round() as u8;
    let b = (c[2] * 255.0).round() as u8;
    if c[3] >= 1.0 {
        out.push('#');
        for byte in [r, g, b] {
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0xf) as usize] as char);
        }
        return;
    }

    let _ = write!(out, "rgba({r},{g},{b},");
    write_num(out, c[3]);
    out.push(')');
}

/// Writes `input` into `out`, escaping the characters that are unsafe in XML.
///
/// This applies to *both* text nodes and attribute values, because either can
/// carry user text: a title may contain `<`, and a theme's `font-family` may
/// contain `&` or `"`. Only four characters ever need escaping there — `&`, `<`,
/// `>` and `"` — and every attribute charton writes is quoted with `"`, so `'`
/// and `/` can be written as they are.
pub(crate) fn write_escaped(out: &mut String, input: &str) {
    // Fast path: the vast majority of labels contain nothing to escape.
    if !input
        .bytes()
        .any(|b| matches!(b, b'&' | b'<' | b'>' | b'"'))
    {
        out.push_str(input);
        return;
    }

    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
}

/// `SvgBackend` implements the `RenderBackend` trait with a focus on performance.
///
/// Traditional SVG generators often create many temporary `String` objects (e.g.,
/// via `format!`). This implementation streams XML fragments and numbers straight
/// into a pre-allocated `String`, which is what keeps a chart with tens of
/// thousands of points off the allocator.
///
/// Definitions (`<clipPath>`, `<linearGradient>`) are the exception: they must
/// live in a single `<defs>` block that the document assembly emits *before* the
/// body, so they are accumulated separately.
///
/// # Semantics
///
/// A scope ([`RenderBackend::begin_group`]) becomes `<g class="charton-…">` with
/// its identity attributes and, when the accessibility mode asks for it, the
/// `aria-*` attributes; a clip rectangle on the scope becomes a `clip-path`
/// reference plus one `<clipPath>` in `defs`. A per-element annotation
/// ([`RenderBackend::begin_element`]) writes its value **on the primitive**,
/// because a rule that matches a parent container cannot override the
/// presentation attributes the primitive already carries.
pub struct SvgBackend<'a> {
    /// Target buffer where the SVG body is appended.
    body: &'a mut String,
    /// Accumulated `<clipPath>` / `<linearGradient>` definitions.
    defs: String,
    /// Namespace for every emitted `id`, so several charts can be inlined into
    /// one HTML document without their `url(#…)` references colliding.
    prefix: &'a str,
    /// Whether semantic classes are emitted.
    classes: bool,
    /// How much accessibility metadata to emit.
    a11y: A11y,
    clip_id: usize,
    gradient_id: usize,
    /// The value of the open element scope, reused across elements so that
    /// per-bar identity does not allocate.
    element_value: String,
    /// The series of the open element scope, for marks drawn as a flat stream.
    element_series: String,
    in_element: bool,
    /// The paint written on the open `<g>`, when one is open.
    ///
    /// Consecutive primitives that share a paint are wrapped in one `<g>`; see
    /// [`Paint`] for what "share a paint" means and why the attributes are
    /// exactly the ones a group can carry.
    paint: Option<Paint>,
}

/// The paint a primitive carries, as a value.
///
/// Consecutive primitives with equal paint are written once on a `<g>` and then
/// bare: for a scatter that is one attribute run instead of a hundred thousand.
/// Every attribute here is inherited in SVG, so the group is exactly equivalent
/// to repeating them on each child, and a stylesheet still wins — presentation
/// attributes, on the element or inherited, are weaker than an author rule.
///
/// Fill and stroke carry separate opacities because SVG does: a rectangle's
/// stroke is opaque in every backend of this crate, while a mark's outline
/// fades with its fill.
#[derive(Clone, Debug, PartialEq)]
struct Paint {
    fill: SingleColor,
    fill_opacity: Precision,
    stroke: SingleColor,
    stroke_opacity: Precision,
    stroke_width: Precision,
    dash: Vec<Precision>,
}

impl Paint {
    /// A fill and a stroke at one opacity: what a mark carries.
    const fn shape(
        fill: SingleColor,
        stroke: SingleColor,
        stroke_width: Precision,
        opacity: Precision,
    ) -> Self {
        Self {
            fill,
            fill_opacity: opacity,
            stroke,
            stroke_opacity: opacity,
            stroke_width,
            dash: Vec::new(),
        }
    }

    /// Explicit opacities, for the primitives whose fill and stroke differ.
    const fn of(
        fill: SingleColor,
        fill_opacity: Precision,
        stroke: SingleColor,
        stroke_opacity: Precision,
        stroke_width: Precision,
    ) -> Self {
        Self {
            fill,
            fill_opacity,
            stroke,
            stroke_opacity,
            stroke_width,
            dash: Vec::new(),
        }
    }

    fn with_dash(mut self, dash: &[Precision]) -> Self {
        self.dash = dash.to_vec();
        self
    }
}

/// Writes the paint attributes for one element or for a group wrapping many.
///
/// `fill` is always spelled out: the initial value is black, which is not what
/// a chart means by "no fill".
fn write_paint_attrs(out: &mut String, paint: &Paint) {
    out.push_str(r#" fill=""#);
    write_color(out, &paint.fill);
    out.push('"');
    if !paint.fill.is_none() {
        write_opacity_attr(out, "fill-opacity", paint.fill_opacity);
    }
    if !paint.stroke.is_none() {
        out.push_str(r#" stroke=""#);
        write_color(out, &paint.stroke);
        out.push('"');
        if paint.stroke_width != 1.0 {
            write_num_attr(out, "stroke-width", paint.stroke_width);
        }
        write_opacity_attr(out, "stroke-opacity", paint.stroke_opacity);
    }
    write_dash_attr(out, &paint.dash);
}

impl<'a> SvgBackend<'a> {
    /// Creates a new `SvgBackend` writing into `body`.
    ///
    /// `prefix` namespaces every `id`; it must satisfy the XML `Name`
    /// production (letters, digits, `-`, `_`, `.`).
    pub const fn new(body: &'a mut String, prefix: &'a str, classes: bool, a11y: A11y) -> Self {
        Self {
            body,
            defs: String::new(),
            prefix,
            classes,
            a11y,
            clip_id: 0,
            gradient_id: 0,
            element_value: String::new(),
            element_series: String::new(),
            in_element: false,
            paint: None,
        }
    }

    /// Consumes the backend and returns the collected definition block.
    pub fn into_defs(mut self) -> String {
        self.close_paint();
        self.defs
    }

    /// Opens a paint group when it will carry more than one primitive.
    ///
    /// Returns whether the paint is on the group, so the caller knows whether
    /// to leave it off the primitives. A single primitive keeps its attributes
    /// inline: a `<g>` around one element is larger than the attributes it
    /// would save, which is exactly the case for a legend symbol, an axis
    /// circle, or a chart where every point has its own colour.
    fn open_paint(&mut self, paint: &Paint, copies: usize) -> bool {
        self.close_paint();
        if copies < 2 {
            return false;
        }
        self.body.push_str("<g");
        write_paint_attrs(self.body, paint);
        self.body.push_str(">\n");
        self.paint = Some(paint.clone());
        true
    }

    /// Closes the paint group, if one is open.
    fn close_paint(&mut self) {
        if self.paint.take().is_some() {
            self.body.push_str("</g>\n");
        }
    }

    /// Appends ` value` escaped, for an attribute.
    fn attr(&mut self, value: &str) {
        write_escaped(self.body, value);
    }

    /// Writes `data-value="…"` when an element scope is open.
    fn write_element_value(&mut self) {
        if !self.in_element {
            return;
        }
        let _ = self.body.write_str(r#" data-value=""#);
        write_escaped(self.body, &self.element_value);
        self.body.push('"');
        if !self.element_series.is_empty() {
            let _ = self.body.write_str(r#" data-series=""#);
            write_escaped(self.body, &self.element_series);
            self.body.push('"');
        }
    }

    /// Writes one `<circle>`.
    ///
    /// `grouped` says the paint is already on the enclosing `<g>`.
    fn write_circle(
        &mut self,
        x: Precision,
        y: Precision,
        radius: Precision,
        paint: &Paint,
        grouped: bool,
    ) {
        if paint.fill.is_none() && paint.stroke.is_none() {
            return;
        }

        let _ = self.body.write_str(r#"<circle cx=""#);
        write_num(self.body, x);
        let _ = self.body.write_str(r#"" cy=""#);
        write_num(self.body, y);
        let _ = self.body.write_str(r#"" r=""#);
        write_num(self.body, radius);
        self.body.push('"');
        if !grouped {
            write_paint_attrs(self.body, paint);
        }
        self.write_element_value();
        let _ = self.body.write_str(" />\n");
    }

    /// Writes one `<polygon>`, placing the template when `placement` is set.
    ///
    /// An unplaced polygon is a one-off path (a legend symbol, a composed
    /// shape); a placed one is a copy of a run's template. Both share the
    /// attribute spelling, so a one-item run is byte-identical to `draw_path`.
    fn write_polygon_element(
        &mut self,
        points: &[(Precision, Precision)],
        placement: Option<ShapePlacement>,
        paint: &Paint,
        grouped: bool,
    ) {
        let _ = self.body.write_str(r#"<polygon points=""#);
        for (index, (x, y)) in points.iter().enumerate() {
            if index > 0 {
                self.body.push(' ');
            }
            let (x, y) = placement.map_or((*x, *y), |placement| placement.place(*x, *y));
            write_num(self.body, x);
            self.body.push(',');
            write_num(self.body, y);
        }
        self.body.push('"');
        if !grouped {
            write_paint_attrs(self.body, paint);
        }
        self.write_element_value();
        let _ = self.body.write_str(" />\n");
    }

    /// Writes one `<path>`, placing the template when `placement` is set.
    ///
    /// Each subpath is an independent `M…L…Z` run; even-odd filling turns an
    /// inner ring into a hole.
    fn write_path_element(
        &mut self,
        subpaths: &[Vec<(Precision, Precision)>],
        placement: Option<ShapePlacement>,
        closed: bool,
        has_fill: bool,
        paint: &Paint,
        grouped: bool,
    ) {
        let _ = self.body.write_str(r#"<path d=""#);
        for points in subpaths {
            if points.is_empty() {
                continue;
            }
            for (index, (x, y)) in points.iter().enumerate() {
                let _ = self.body.write_str(if index == 0 { "M " } else { " L " });
                let (x, y) = placement.map_or((*x, *y), |placement| placement.place(*x, *y));
                write_num(self.body, x);
                self.body.push(' ');
                write_num(self.body, y);
            }
            if closed {
                let _ = self.body.write_str(" Z");
            }
        }
        self.body.push('"');
        if !grouped {
            write_paint_attrs(self.body, paint);
        }
        // The fill rule is a property of the path, not of its paint.
        if has_fill {
            let _ = self.body.write_str(r#" fill-rule="evenodd""#);
        }
        // Round joins are how this document has always drawn a path outline.
        if !paint.stroke.is_none() {
            let _ = self
                .body
                .write_str(r#" stroke-linejoin="round" stroke-linecap="round""#);
        }

        self.write_element_value();
        let _ = self.body.write_str(" />\n");
    }
}

impl RenderBackend for SvgBackend<'_> {
    // =========================================================================
    // SEMANTIC SCOPES
    // =========================================================================

    fn begin_group(&mut self, group: &Group<'_>) {
        // A scope is a new nesting level, so the paint run cannot cross it.
        self.close_paint();
        // A clip is a document-level definition plus a reference on the group.
        let clip = group.clip.map(|rect| {
            let id = self.clip_id;
            self.clip_id += 1;
            let _ = write!(
                self.defs,
                r#"<clipPath id="{}-clip-{}"><rect x=""#,
                self.prefix, id
            );
            write_num(&mut self.defs, rect.x);
            self.defs.push_str("\" y=\"");
            write_num(&mut self.defs, rect.y);
            self.defs.push_str("\" width=\"");
            write_num(&mut self.defs, rect.width);
            self.defs.push_str("\" height=\"");
            write_num(&mut self.defs, rect.height);
            self.defs.push_str("\" /></clipPath>\n");
            id
        });

        let _ = self.body.write_str("<g");
        if self.classes {
            // The class list is built first and closed once, so every token
            // ends up inside the attribute.
            let _ = self.body.write_str(r#" class=""#);
            self.body.push_str(group.role.class());
            if let Some(qualifier) = group.role.qualifier() {
                let _ = write!(self.body, " {qualifier}");
            }
            if matches!(group.role, Role::Mark) {
                if let Some(layer) = group.layer {
                    let _ = write!(self.body, " charton-mark-{layer}");
                }
                if let Some(mark) = group.mark.filter(|mark| !mark.is_empty()) {
                    let _ = self.body.write_str(" charton-mark-");
                    self.attr(mark);
                }
            }
            self.body.push('"');
        }

        if let Role::Axis(kind) = group.role {
            let _ = write!(self.body, r#" data-axis="{}""#, kind.data_value());
        }
        if let Some(layer) = group.layer {
            let _ = write!(self.body, r#" data-layer="{layer}""#);
        }
        if let Some(mark) = group.mark.filter(|mark| !mark.is_empty()) {
            let _ = self.body.write_str(r#" data-mark=""#);
            self.attr(mark);
            self.body.push('"');
        }
        if let Some(series) = group.series {
            let _ = self.body.write_str(r#" data-series=""#);
            self.attr(series);
            self.body.push('"');
        }
        if self.a11y.hides_decorative() {
            if group.role.is_decorative() {
                let _ = self.body.write_str(r#" aria-hidden="true""#);
            }
            if matches!(group.role, Role::Mark) {
                let _ = self.body.write_str(r#" role="graphics-object""#);
            }
            if let Some(label) = group.label {
                let _ = self.body.write_str(r#" aria-label=""#);
                self.attr(label);
                self.body.push('"');
            }
        }
        if let Some(id) = clip {
            let _ = write!(
                self.body,
                r#" clip-path="url(#{}-clip-{})""#,
                self.prefix, id
            );
        }
        let _ = self.body.write_str(">\n");
    }

    fn end_group(&mut self) {
        self.close_paint();
        let _ = self.body.write_str("</g>\n");
    }

    fn begin_element(&mut self, element: Element<'_>) {
        // Reuse the buffers: a per-bar value must not allocate.
        self.element_value.clear();
        self.element_value.push_str(element.value);
        self.element_series.clear();
        if let Some(series) = element.series {
            self.element_series.push_str(series);
        }
        self.in_element = true;
    }

    fn end_element(&mut self) {
        self.in_element = false;
    }

    // =========================================================================
    // 🎨 SHAPE DRAWING METHODS
    // =========================================================================

    fn draw_shape_run(&mut self, run: &ShapeRun<'_>) {
        if run.items.is_empty() {
            return;
        }
        let paint = Paint::shape(run.fill, run.stroke, run.stroke_width, run.opacity);
        if paint.fill.is_none() && paint.stroke.is_none() {
            return;
        }
        // The whole run shares one paint, so it is written once on a group and
        // every copy stays its own element: a stylesheet can address a copy,
        // and translucent copies keep stacking one by one.
        let grouped = self.open_paint(&paint, run.items.len());

        match run.template {
            ShapeTemplate::Circle => {
                for item in run.items {
                    self.write_circle(item.x, item.y, item.scale, &paint, grouped);
                }
            }
            ShapeTemplate::Path {
                subpaths, topology, ..
            } => {
                let has_fill = !run.fill.is_none();
                let polygon = matches!(topology, PathTopology::Convex)
                    && subpaths.len() == 1
                    && !subpaths[0].is_empty();
                for item in run.items {
                    if polygon {
                        self.write_polygon_element(&subpaths[0], Some(*item), &paint, grouped);
                    } else {
                        self.write_path_element(
                            subpaths,
                            Some(*item),
                            true,
                            has_fill,
                            &paint,
                            grouped,
                        );
                    }
                }
            }
        }
    }

    fn draw_rect(&mut self, config: RectConfig) {
        let RectConfig {
            x,
            y,
            width,
            height,
            fill,
            stroke,
            stroke_width,
            opacity,
        } = config;
        if fill.is_none() && stroke.is_none() {
            return;
        }

        let _ = self.body.write_str(r#"<rect x=""#);
        write_num(self.body, x);
        let _ = self.body.write_str(r#"" y=""#);
        write_num(self.body, y);
        let _ = self.body.write_str(r#"" width=""#);
        write_num(self.body, width);
        let _ = self.body.write_str(r#"" height=""#);
        write_num(self.body, height);
        self.body.push('"');
        // The fill takes the opacity; the stroke stays opaque, as it does in the
        // raster and PDF backends.
        write_paint_attrs(
            self.body,
            &Paint::of(fill, opacity, stroke, 1.0, stroke_width),
        );
        self.write_element_value();
        let _ = self.body.write_str(" />\n");
    }

    fn draw_path(&mut self, config: PathConfig) {
        let PathConfig {
            subpaths,
            fill,
            stroke,
            stroke_width,
            opacity,
            dash,
            topology,
        } = config;

        let closed = matches!(topology, PathTopology::Convex | PathTopology::Complex);
        let has_fill = closed && !fill.is_none();
        if subpaths.iter().all(|points| points.is_empty()) || (!has_fill && stroke.is_none()) {
            return;
        }

        let paint = Paint::shape(fill, stroke, stroke_width, opacity).with_dash(&dash);

        // A convex single ring has a smaller and more direct SVG spelling.
        if matches!(topology, PathTopology::Convex) && subpaths.len() == 1 {
            if subpaths[0].is_empty() {
                return;
            }
            self.write_polygon_element(&subpaths[0], None, &paint, false);
            return;
        }

        self.write_path_element(&subpaths, None, closed, has_fill, &paint, false);
    }

    fn draw_text(&mut self, config: TextConfig) -> Result<(), ChartonError> {
        let TextConfig {
            x,
            y,
            text,
            font_size,
            font_family,
            color,
            text_anchor,
            font_weight,
            font_style,
            dominant_baseline,
            opacity,
            angle,
        } = config;

        let _ = self.body.write_str(r#"<text x=""#);
        write_num(self.body, x);
        let _ = self.body.write_str(r#"" y=""#);
        write_num(self.body, y);
        let _ = self.body.write_str(r#"" font-size=""#);
        write_num(self.body, font_size);
        let _ = self.body.write_str(r#"" font-family=""#);
        self.attr(&font_family);
        self.body.push('"');
        write_paint_attrs(
            self.body,
            &Paint::of(color, opacity, SingleColor::none(), 1.0, 0.0),
        );

        // Only what differs from the SVG initial value is written; a stylesheet
        // overrides any of these whether the attribute is present or not.
        if text_anchor != "start" {
            let _ = self.body.write_str(r#" text-anchor=""#);
            self.attr(&text_anchor);
            self.body.push('"');
        }
        if font_weight != "normal" {
            let _ = self.body.write_str(r#" font-weight=""#);
            self.attr(&font_weight);
            self.body.push('"');
        }
        if font_style != "normal" {
            let _ = self.body.write_str(r#" font-style=""#);
            self.attr(&font_style);
            self.body.push('"');
        }
        let _ = self.body.write_str(r#" dominant-baseline=""#);
        self.attr(&dominant_baseline);
        self.body.push('"');

        if angle != 0.0 {
            let _ = self.body.write_str(r#" transform="rotate("#);
            write_num(self.body, angle);
            self.body.push(' ');
            write_num(self.body, x);
            self.body.push(' ');
            write_num(self.body, y);
            let _ = self.body.write_str(")\"");
        }
        self.write_element_value();
        self.body.push('>');

        // Character escaping for XML safety
        write_escaped(self.body, &text);

        let _ = self.body.write_str("</text>\n");
        Ok(())
    }

    fn draw_line(&mut self, config: LineConfig) {
        let LineConfig {
            x1,
            y1,
            x2,
            y2,
            color,
            width,
            opacity,
            dash,
        } = config;

        let _ = self.body.write_str(r#"<line x1=""#);
        write_num(self.body, x1);
        let _ = self.body.write_str(r#"" y1=""#);
        write_num(self.body, y1);
        let _ = self.body.write_str(r#"" x2=""#);
        write_num(self.body, x2);
        let _ = self.body.write_str(r#"" y2=""#);
        write_num(self.body, y2);
        self.body.push('"');
        write_paint_attrs(
            self.body,
            &Paint::of(SingleColor::none(), 1.0, color, opacity, width).with_dash(&dash),
        );

        self.write_element_value();
        let _ = self.body.write_str(" />\n");
    }

    fn draw_gradient_rect(&mut self, config: GradientRectConfig) {
        let GradientRectConfig {
            x,
            y,
            width,
            height,
            stops,
            is_vertical,
            field,
        } = config;
        let (x2, y2) = if is_vertical {
            ("0%", "100%")
        } else {
            ("100%", "0%")
        };

        // A gradient is a definition, not a paint: it goes into the shared defs
        // block with a namespaced id, and the rect only references it.
        self.close_paint();
        let id = self.gradient_id;
        self.gradient_id += 1;
        let _ = write!(
            self.defs,
            r#"<linearGradient id="{}-grad-{}" x1="0%" y1="0%" x2="{}" y2="{}""#,
            self.prefix, id, x2, y2
        );
        let _ = write!(self.defs, r#" data-field=""#);
        write_escaped(&mut self.defs, &field);
        self.defs.push_str(r#"">"#);
        for (offset, color) in stops {
            let _ = self.defs.write_str(r#"<stop offset=""#);
            write_num(&mut self.defs, offset * 100.0);
            self.defs.push_str("%\" stop-color=\"");
            write_color(&mut self.defs, &color);
            self.defs.push_str(r#"" />"#);
        }
        self.defs.push_str("</linearGradient>");

        let _ = write!(
            self.body,
            r#"<rect x="{:.3}" y="{:.3}" width="{:.3}" height="{:.3}" fill="url(#{}-grad-{})" />"#,
            x, y, width, height, self.prefix, id
        );
        self.body.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::layer::{CircleConfig, ShapeId, ShapePlacement};

    fn backend(body: &mut String) -> SvgBackend<'_> {
        SvgBackend::new(body, "test", true, A11y::default())
    }

    fn circle(x: Precision, y: Precision, radius: Precision) -> CircleConfig {
        CircleConfig {
            x,
            y,
            radius,
            fill: SingleColor::literal("#123456"),
            stroke: SingleColor::literal("#000000"),
            stroke_width: 1.5,
            opacity: 0.75,
        }
    }

    /// A one-item circle run is the reference for the circle primitive: the
    /// default `draw_circle` and an explicit run must write the same bytes.
    #[test]
    fn one_item_circle_run_matches_the_circle_primitive() {
        let placed = circle(12.5, 7.25, 3.0);
        let config = circle(12.5, 7.25, 3.0);

        let mut primitive = String::new();
        backend(&mut primitive).draw_circle(config);

        let mut run = String::new();
        {
            let mut sink = backend(&mut run);
            let items = [ShapePlacement {
                x: placed.x,
                y: placed.y,
                scale: placed.radius,
            }];
            sink.draw_shape_run(&ShapeRun {
                template: ShapeTemplate::Circle,
                fill: placed.fill,
                stroke: placed.stroke,
                stroke_width: placed.stroke_width,
                opacity: placed.opacity,
                items: &items,
            });
        }

        assert_eq!(primitive, run);
    }

    /// A one-item path run is the reference for the path arm: placing the
    /// template by hand and drawing it as a path must write the same bytes as
    /// the run.
    #[test]
    fn one_item_path_run_matches_the_equivalent_path() {
        let template: Vec<Vec<(Precision, Precision)>> = vec![vec![
            (0.0, -1.0),
            (0.951_056_5, -0.309_017),
            (0.587_785_3, 0.809_017),
            (-0.587_785_3, 0.809_017),
            (-0.951_056_5, -0.309_017),
        ]];
        let placement = ShapePlacement {
            x: 40.0,
            y: 25.0,
            scale: 2.5,
        };

        let mut path = String::new();
        backend(&mut path).draw_path(PathConfig {
            subpaths: vec![
                template[0]
                    .iter()
                    .map(|&(x, y)| placement.place(x, y))
                    .collect(),
            ],
            fill: SingleColor::literal("#abcdef"),
            stroke: SingleColor::literal("#111111"),
            stroke_width: 0.5,
            opacity: 0.5,
            dash: vec![],
            topology: PathTopology::Convex,
        });

        let mut run = String::new();
        {
            let mut sink = backend(&mut run);
            let items = [placement];
            sink.draw_shape_run(&ShapeRun {
                template: ShapeTemplate::Path {
                    subpaths: &template,
                    topology: PathTopology::Convex,
                    id: ShapeId::of(&template, PathTopology::Convex),
                },
                fill: SingleColor::literal("#abcdef"),
                stroke: SingleColor::literal("#111111"),
                stroke_width: 0.5,
                opacity: 0.5,
                items: &items,
            });
        }

        assert_eq!(path, run);
    }
}
