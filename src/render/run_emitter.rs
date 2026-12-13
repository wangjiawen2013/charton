//! Turning a row stream into [`ShapeRun`]s.
//!
//! Geometry code that draws the same shape again and again — a scatter, a strip
//! of ticks, a row of legend symbols — should not rebuild the shape's vertices
//! for every copy, and a backend should be able to see that the copies belong
//! together. [`RunEmitter`] is the single place that does both:
//!
//! * a template is built the first time a shape is used and then reused, so the
//!   per-copy cost is one [`ShapePlacement`] (three numbers);
//! * neighbouring copies with the same template and paint are collected into
//!   one run, and a run is flushed as soon as either changes.
//!
//! It deliberately does **not** regroup: items are emitted in the order the
//! caller pushes them. Reordering would change z-order and how translucent
//! marks stack (see the [`ShapeRun`] contract).

use crate::Precision;
use crate::core::layer::{
    PathTopology, RenderBackend, ShapeId, ShapePlacement, ShapeRun, ShapeTemplate,
};
use crate::visual::color::SingleColor;

/// The paint every item of a run shares.
///
/// Equality is what decides where one run ends and the next begins.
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

/// A template the emitter has built, kept alive for the rest of the drawing.
///
/// `key` is the producer's cheap name for the shape (a shape discriminant, not
/// a geometry hash); `id` is derived from the vertices the first time the shape
/// is built, so the identity a backend caches under always describes the
/// geometry it was given.
struct StoredTemplate {
    key: u32,
    id: ShapeId,
    subpaths: Vec<Vec<(Precision, Precision)>>,
    topology: PathTopology,
}

/// What the pending run is drawing. Circles need no stored template.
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

/// Collects consecutive same-template, same-paint items and emits them as runs.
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

    /// Adds one circle.
    ///
    /// Circles carry their size in the placement, so they share one template
    /// and the backend can cache one unit outline (or one coverage mask per
    /// device radius).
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

    /// Adds one copy of the shape named by `key`, building it on first use.
    ///
    /// `key` is a cheap, stable name for the shape (a discriminant is enough);
    /// `build` runs at most once per key for the lifetime of the emitter, so a
    /// producer can describe a shape inline without paying for it per point.
    /// The [`ShapeId`] a backend caches under is derived from the built
    /// vertices, never from the key, so identity always matches geometry.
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

    /// Emits the pending run, if any.
    ///
    /// Call this before drawing anything that is not part of the run (a
    /// rectangle, a text, another group) and once at the end of a group.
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

        // Keep the allocation for the next run.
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
    }

    impl RenderBackend for Runs {
        fn draw_shape_run(&mut self, run: &ShapeRun<'_>) {
            self.runs.push((
                matches!(run.template, ShapeTemplate::Circle),
                run.items.len(),
            ));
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

    /// The template is built once per key, and the copies after the first pay
    /// three numbers each — this is what removed the per-point vertex
    /// allocation from the geometry path.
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
