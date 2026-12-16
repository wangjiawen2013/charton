//! Groups repeated copies of a shape into runs.
//!
//! Use this when drawing the same shape many times, such as points, ticks or
//! legend keys. Each shape is built once, and neighbouring copies with the same
//! shape and colour are sent to the backend together as one [`ShapeRun`].
//!
//! Copies are kept in the order they were added. Reordering them would change
//! which mark is on top and how see-through marks overlap.

use crate::Precision;
use crate::core::layer::{
    PathTopology, RenderBackend, ShapeId, ShapePlacement, ShapeRun, ShapeTemplate,
};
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
