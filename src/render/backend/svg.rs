//! Writes drawing commands as SVG elements.
//!
//! Shape and rectangle runs that share one paint are wrapped in a parent `<g>`
//! so repeated fill/stroke attributes are written once. Each shape stays its
//! own element, preserving drawing order, `data-value` scopes, group structure,
//! clip paths and gradients.
//!
use crate::Precision;
use crate::core::layer::{
    GradientRectConfig, LineConfig, PathConfig, PathTopology, RectConfig, RectRun, RenderBackend,
    ShapePlacement, ShapeRun, ShapeTemplate, TextConfig,
};
use crate::core::semantic::{A11y, Element, Group, Role};
use crate::error::ChartonError;
use crate::visual::color::SingleColor;
use std::fmt::Write;

/// Hex digits, for the short spelling of an opaque colour.
const HEX: &[u8; 16] = b"0123456789abcdef";

/// Writes a number with at most three decimals and no trailing zeros.
///
/// A thousandth of a pixel is smaller than anything can show, so three digits
/// are enough. Whole numbers are written directly, which keeps big files quick
/// to produce.
fn write_num<F: Into<f64>>(out: &mut String, value: F) {
    let value = value.into();
    if !value.is_finite() {
        // Keep invalid numbers visible instead of hiding the problem.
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

/// Writes an opacity attribute only when it is not the default `1`.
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

/// Writes a colour as `#rrggbb` when solid, or `rgba()` when see-through.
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

/// Copies text into an SVG document, escaping characters that would break XML.
pub(crate) fn write_escaped(out: &mut String, input: &str) {
    // Most labels contain nothing that needs escaping.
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

/// Draws a chart as SVG shapes and text.
///
/// Shapes are written straight into one output string instead of building a
/// temporary object for each one, which keeps large charts fast and memory
/// light. Clip paths and gradients are collected in a `<defs>` block that is
/// placed before the drawing.
///
/// Groups become `<g>` elements with role classes and optional `aria-*` text.
/// A value attached to a shape is written on that shape, so page CSS can style
/// it directly.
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
    /// The shared paint of the currently open `<g>`, if there is one.
    paint: Option<Paint>,
    /// Whether the drawing referenced an `id`, and so needs a namespace prefix.
    uses_prefix: bool,
}

/// The colours, outline and dash shared by one or more shapes.
///
/// When many shapes in a row use the same paint, it is written once on a parent
/// `<g>` instead of on every shape. SVG inherits these properties, so the result
/// is the same, and a page stylesheet still overrides them.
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
    /// One fill and one stroke using the same opacity.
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

    /// Separate fill and stroke opacities.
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

/// Writes paint attributes for one shape or for a group around several.
///
/// `fill` is always written because SVG's default fill is black.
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
            uses_prefix: false,
        }
    }

    /// Whether the drawing wrote an id that starts with the prefix.
    ///
    /// When nothing did, the prefix never reaches the output, so the document
    /// does not need to derive one from the finished drawing.
    pub(crate) const fn uses_prefix(&self) -> bool {
        self.uses_prefix
    }

    /// Consumes the backend and returns the collected definition block.
    pub fn into_defs(mut self) -> String {
        self.close_paint();
        self.defs
    }

    /// Opens a shared-paint group when it holds at least two shapes.
    ///
    /// Returns true when the paint moved onto the group, so the caller leaves
    /// it off the shapes. For a single shape the attributes stay inline, since
    /// a wrapper would be larger.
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

    /// Writes one `<circle>`; `grouped` means the paint is on the parent `<g>`.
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

    /// Writes one `<rect>`; `grouped` means the paint is on the parent `<g>`.
    fn write_rect_element(
        &mut self,
        x: Precision,
        y: Precision,
        width: Precision,
        height: Precision,
        paint: &Paint,
        grouped: bool,
    ) {
        let _ = self.body.write_str(r#"<rect x=""#);
        write_num(self.body, x);
        let _ = self.body.write_str(r#"" y=""#);
        write_num(self.body, y);
        let _ = self.body.write_str(r#"" width=""#);
        write_num(self.body, width);
        let _ = self.body.write_str(r#"" height=""#);
        write_num(self.body, height);
        self.body.push('"');
        if !grouped {
            write_paint_attrs(self.body, paint);
        }
        self.write_element_value();
        let _ = self.body.write_str(" />\n");
    }

    /// Writes one `<polygon>`, moved and scaled when `placement` is set.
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

    /// Writes one `<path>`, moved and scaled when `placement` is set.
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
        // A hole is made by the fill rule, not by the paint.
        if has_fill {
            let _ = self.body.write_str(r#" fill-rule="evenodd""#);
        }
        // Use round ends and corners on the outline.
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
    // Groups and element values.

    fn begin_group(&mut self, group: &Group<'_>) {
        // A new group ends the current paint run.
        self.close_paint();
        // A clip needs a definition in `<defs>` and a reference on the group.
        let clip = group.clip.map(|rect| {
            self.uses_prefix = true;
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
            // Write all class names inside one attribute.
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
        // Reuse the text buffers instead of allocating per mark.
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

    // Shapes and text.

    fn draw_shape_run(&mut self, run: &ShapeRun<'_>) {
        if run.items.is_empty() {
            return;
        }
        let paint = Paint::shape(run.fill, run.stroke, run.stroke_width, run.opacity);
        if paint.fill.is_none() && paint.stroke.is_none() {
            return;
        }
        // All copies share one paint, so write it once on a group and keep
        // every copy as its own element for styling and overlap order.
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
        self.close_paint();
        // The fill fades with the opacity; the outline stays solid, matching
        // the other backends.
        let paint = Paint::of(fill, opacity, stroke, 1.0, stroke_width);
        self.write_rect_element(x, y, width, height, &paint, false);
    }

    fn draw_rect_run(&mut self, run: &RectRun<'_>) {
        if run.items.is_empty() {
            return;
        }
        let paint = Paint::of(run.fill, run.opacity, run.stroke, 1.0, run.stroke_width);
        if paint.fill.is_none() && paint.stroke.is_none() {
            return;
        }
        let grouped = self.open_paint(&paint, run.items.len());
        for (index, item) in run.items.iter().enumerate() {
            let element = run
                .elements
                .and_then(|elements| elements.get(index))
                .copied()
                .flatten();
            if let Some(element) = element {
                self.begin_element(element);
            }
            self.write_rect_element(item.x, item.y, item.width, item.height, &paint, grouped);
            if element.is_some() {
                self.end_element();
            }
        }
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

        // A simple closed shape is shorter as a `<polygon>`.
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
        self.uses_prefix = true;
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

    /// A one-item rectangle run must write exactly what `draw_rect` writes.
    #[test]
    fn one_item_rect_run_matches_draw_rect() {
        let config = RectConfig {
            x: 5.25,
            y: 6.5,
            width: 12.0,
            height: 8.0,
            fill: SingleColor::literal("#abcdef"),
            stroke: SingleColor::literal("#111111"),
            stroke_width: 1.0,
            opacity: 0.75,
        };
        let placed = crate::core::layer::RectPlacement {
            x: config.x,
            y: config.y,
            width: config.width,
            height: config.height,
        };

        let mut primitive = String::new();
        {
            let mut sink = backend(&mut primitive);
            sink.begin_element(Element::new("v"));
            sink.draw_rect(config);
            sink.end_element();
        }

        let mut run = String::new();
        {
            let mut sink = backend(&mut run);
            sink.begin_element(Element::new("v"));
            sink.draw_rect_run(&RectRun {
                fill: SingleColor::literal("#abcdef"),
                stroke: SingleColor::literal("#111111"),
                stroke_width: 1.0,
                opacity: 0.75,
                items: &[placed],
                elements: Some(&[Some(Element::new("v"))]),
            });
            sink.end_element();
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
