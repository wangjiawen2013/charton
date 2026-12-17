//! Groups repeated drawing primitives into batched runs.
//!
//! Use this when drawing the same shape or rectangle many times, such as
//! points, ticks, bars or legend keys. Each shape template is built once, and
//! neighbouring copies with the same paint are sent to the backend together as
//! one [`ShapeRun`] or [`RectRun`].
//!
//! Copies always stay in the order they were added, because reordering would
//! change which mark is on top and how see-through marks overlap.

use crate::Precision;
use crate::core::layer::{
    PathTopology, RectPlacement, RectRun, RenderBackend, ShapeId, ShapePlacement, ShapeRun,
    ShapeTemplate,
};
use crate::core::semantic::Element;
use crate::visual::color::SingleColor;

/// The colour and outline shared by every copy in a run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShapeStyle {
    pub fill: SingleColor,
    pub stroke: SingleColor,
    pub stroke_width: Precision,
    pub opacity: Precision,
}

impl ShapeStyle {
    pub(crate) const fn new(
        fill: SingleColor,
        stroke: SingleColor,
        stroke_width: Precision,
        opacity: Precision,
    ) -> Self {
        Self {
            fill,
            stroke,
            stroke_width,
            opacity,
        }
    }
}

/// A shape built by the emitter, kept for the rest of the drawing.
///
/// `key` is a cheap name used by the mark; `id` is computed from the points so
/// a backend cache always matches the real shape.
struct StoredTemplate {
    key: u32,
    id: ShapeId,
    subpaths: Vec<Vec<(Precision, Precision)>>,
    topology: PathTopology,
}

/// The shape of the run being collected. Circles need no stored points.
#[derive(Copy, Clone, PartialEq)]
enum TemplateKey {
    Circle,
    Path(u32),
}

/// The run being filled.
struct Pending {
    template: TemplateKey,
    style: ShapeStyle,
}

/// Collects neighbouring copies of the same shape and paint into runs.
pub(crate) struct RunEmitter {
    templates: Vec<StoredTemplate>,
    pending: Option<Pending>,
    items: Vec<ShapePlacement>,
}

impl RunEmitter {
    pub(crate) const fn new() -> Self {
        Self {
            templates: Vec::new(),
            pending: None,
            items: Vec::new(),
        }
    }

    /// Adds one circle of the given radius.
    pub(crate) fn circle(
        &mut self,
        backend: &mut dyn RenderBackend,
        style: ShapeStyle,
        x: Precision,
        y: Precision,
        radius: Precision,
    ) {
        self.push(
            backend,
            TemplateKey::Circle,
            style,
            ShapePlacement {
                x,
                y,
                scale: radius,
            },
        );
    }

    /// Adds one copy of a shape, building it the first time `key` is seen.
    ///
    /// `build` runs once per key, so a mark can describe its shape inline
    /// without rebuilding it for every point.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn path(
        &mut self,
        backend: &mut dyn RenderBackend,
        key: u32,
        build: impl FnOnce() -> (Vec<Vec<(Precision, Precision)>>, PathTopology),
        style: ShapeStyle,
        x: Precision,
        y: Precision,
        scale: Precision,
    ) {
        if !self.templates.iter().any(|template| template.key == key) {
            let (subpaths, topology) = build();
            let id = ShapeId::of(&subpaths, topology);
            self.templates.push(StoredTemplate {
                key,
                id,
                subpaths,
                topology,
            });
        }
        self.push(
            backend,
            TemplateKey::Path(key),
            style,
            ShapePlacement { x, y, scale },
        );
    }

    /// Sends the collected run to the backend, if any.
    ///
    /// Call this before drawing something else and at the end of every group,
    /// so copies are never reordered.
    pub(crate) fn flush(&mut self, backend: &mut dyn RenderBackend) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        if self.items.is_empty() {
            return;
        }

        let items = std::mem::take(&mut self.items);
        let template = match pending.template {
            TemplateKey::Circle => ShapeTemplate::Circle,
            TemplateKey::Path(key) => {
                let stored = self
                    .templates
                    .iter()
                    .find(|template| template.key == key)
                    .expect("a run is only started for a registered template");
                ShapeTemplate::Path {
                    subpaths: stored.subpaths.as_slice(),
                    topology: stored.topology,
                    id: stored.id,
                }
            }
        };
        backend.draw_shape_run(&ShapeRun {
            template,
            fill: pending.style.fill,
            stroke: pending.style.stroke,
            stroke_width: pending.style.stroke_width,
            opacity: pending.style.opacity,
            items: &items,
        });

        // Reuse the buffer for the next run.
        self.items = items;
        self.items.clear();
    }

    /// Starts a new run when the template or the paint changes, then appends.
    fn push(
        &mut self,
        backend: &mut dyn RenderBackend,
        template: TemplateKey,
        style: ShapeStyle,
        placement: ShapePlacement,
    ) {
        let continues = matches!(
            &self.pending,
            Some(pending) if pending.template == template && pending.style == style
        );
        if !continues {
            self.flush(backend);
            self.pending = Some(Pending { template, style });
        }
        self.items.push(placement);
    }
}

/// Collects neighbouring rectangles with the same paint into runs.
///
/// This is the rectangle counterpart of [`RunEmitter`]. It preserves drawing
/// order by flushing whenever the paint changes, and keeps the optional
/// per-rectangle element scope alongside each placement so semantic SVG output
/// stays unchanged.
pub(crate) struct RectRunEmitter<'a> {
    pending: Option<ShapeStyle>,
    items: Vec<RectPlacement>,
    elements: Vec<Option<Element<'a>>>,
    has_elements: bool,
}

impl<'a> RectRunEmitter<'a> {
    pub(crate) const fn new() -> Self {
        Self {
            pending: None,
            items: Vec::new(),
            elements: Vec::new(),
            has_elements: false,
        }
    }

    /// Adds one rectangle with its paint and optional element identity.
    pub(crate) fn push(
        &mut self,
        backend: &mut dyn RenderBackend,
        style: ShapeStyle,
        placement: RectPlacement,
        element: Option<Element<'a>>,
    ) {
        if self.pending != Some(style) {
            self.flush(backend);
            self.pending = Some(style);
        }
        self.items.push(placement);
        self.has_elements |= element.is_some();
        self.elements.push(element);
    }

    /// Sends the collected run to the backend, if any.
    pub(crate) fn flush(&mut self, backend: &mut dyn RenderBackend) {
        let Some(style) = self.pending.take() else {
            return;
        };
        if self.items.is_empty() {
            self.elements.clear();
            self.has_elements = false;
            return;
        }

        let items = std::mem::take(&mut self.items);
        let elements = std::mem::take(&mut self.elements);
        backend.draw_rect_run(&RectRun {
            fill: style.fill,
            stroke: style.stroke,
            stroke_width: style.stroke_width,
            opacity: style.opacity,
            items: &items,
            elements: self.has_elements.then_some(elements.as_slice()),
        });

        self.items = items;
        self.items.clear();
        self.elements = elements;
        self.elements.clear();
        self.has_elements = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::layer::{GradientRectConfig, LineConfig, PathConfig, RectConfig, TextConfig};
    use crate::error::ChartonError;
    use std::cell::Cell;

    /// Records each emitted run as `(is_circle, item count)`.
    #[derive(Default)]
    struct Runs {
        runs: Vec<(bool, usize)>,
        rect_runs: Vec<(usize, Vec<String>)>,
    }

    impl RenderBackend for Runs {
        fn draw_shape_run(&mut self, run: &ShapeRun<'_>) {
            self.runs.push((
                matches!(run.template, ShapeTemplate::Circle),
                run.items.len(),
            ));
        }
        fn draw_rect_run(&mut self, run: &crate::core::layer::RectRun<'_>) {
            let elements = run
                .elements
                .map(|elements| {
                    elements
                        .iter()
                        .map(|element| {
                            element
                                .map(|element| element.value.to_string())
                                .unwrap_or_default()
                        })
                        .collect()
                })
                .unwrap_or_default();
            self.rect_runs.push((run.items.len(), elements));
        }
        fn draw_rect(&mut self, _: RectConfig) {}
        fn draw_path(&mut self, _: PathConfig) {}
        fn draw_text(&mut self, _: TextConfig) -> Result<(), ChartonError> {
            Ok(())
        }
        fn draw_line(&mut self, _: LineConfig) {}
        fn draw_gradient_rect(&mut self, _: GradientRectConfig) {}
    }

    fn style(color: &str) -> ShapeStyle {
        ShapeStyle::new(SingleColor::literal(color), SingleColor::none(), 0.0, 1.0)
    }

    fn triangle() -> (Vec<Vec<(Precision, Precision)>>, PathTopology) {
        (
            vec![vec![(0.0, -1.0), (0.866, 0.5), (-0.866, 0.5)]],
            PathTopology::Convex,
        )
    }

    #[test]
    fn neighbouring_copies_with_one_style_form_one_run() {
        let mut backend = Runs::default();
        let mut emitter = RunEmitter::new();
        for i in 0..10 {
            emitter.circle(&mut backend, style("#ff0000"), i as Precision, 2.0, 3.0);
        }
        emitter.flush(&mut backend);
        assert_eq!(backend.runs, vec![(true, 10)]);
    }

    #[test]
    fn a_paint_change_starts_a_new_run() {
        let mut backend = Runs::default();
        let mut emitter = RunEmitter::new();
        for i in 0..3 {
            emitter.circle(&mut backend, style("#ff0000"), i as Precision, 0.0, 1.0);
        }
        for i in 0..2 {
            emitter.circle(&mut backend, style("#0000ff"), i as Precision, 0.0, 1.0);
        }
        emitter.flush(&mut backend);
        assert_eq!(backend.runs, vec![(true, 3), (true, 2)]);
    }

    /// The shape is built once, and every later copy only adds its position,
    /// size and rotation.
    #[test]
    fn a_template_is_built_once_per_key() {
        let builds = Cell::new(0);
        let mut backend = Runs::default();
        let mut emitter = RunEmitter::new();
        for _ in 0..5 {
            emitter.path(
                &mut backend,
                7,
                || {
                    builds.set(builds.get() + 1);
                    triangle()
                },
                style("#00ff00"),
                0.0,
                0.0,
                1.0,
            );
        }
        emitter.flush(&mut backend);
        assert_eq!(builds.get(), 1);
        assert_eq!(backend.runs, vec![(false, 5)]);
    }

    #[test]
    fn rectangles_with_one_paint_form_one_run_and_keep_their_elements() {
        let mut backend = Runs::default();
        let mut emitter = RectRunEmitter::new();
        for i in 0..3 {
            emitter.push(
                &mut backend,
                style("#ff0000"),
                RectPlacement {
                    x: i as Precision,
                    y: 0.0,
                    width: 1.0,
                    height: 1.0,
                },
                Some(Element::new(if i == 1 { "b" } else { "a" })),
            );
        }
        emitter.push(
            &mut backend,
            style("#0000ff"),
            RectPlacement {
                x: 3.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            },
            None,
        );
        emitter.flush(&mut backend);
        assert_eq!(backend.rect_runs.len(), 2);
        assert_eq!(backend.rect_runs[0].0, 3);
        assert_eq!(backend.rect_runs[0].1, vec!["a", "b", "a"]);
        assert_eq!(backend.rect_runs[1].0, 1);
    }

    #[test]
    fn a_flush_is_a_run_boundary() {
        let mut backend = Runs::default();
        let mut emitter = RunEmitter::new();
        emitter.circle(&mut backend, style("#ff0000"), 0.0, 0.0, 1.0);
        emitter.circle(&mut backend, style("#ff0000"), 1.0, 0.0, 1.0);
        emitter.flush(&mut backend);
        emitter.circle(&mut backend, style("#ff0000"), 2.0, 0.0, 1.0);
        emitter.flush(&mut backend);
        assert_eq!(backend.runs, vec![(true, 2), (true, 1)]);
    }
}
