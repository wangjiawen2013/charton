//! Moves a finished chart to another position on the page.
//!
//! A chart is always laid out starting at `(0, 0)` of its own canvas. A
//! composition needs each cell somewhere else, so this wrapper shifts every
//! coordinate on the way to the real backend. Sizes, colours, text and group
//! names are passed through unchanged; only positions and clip rectangles move.
//!
//! The wrapped backend is used through a trait object so one wrapper can sit
//! around any format without the compiler trying to nest wrapper types.

use crate::Precision;
use crate::coordinate::Rect;
use crate::core::layer::{
    GradientRectConfig, LineConfig, PathConfig, RectConfig, RenderBackend, ShapePlacement,
    ShapeRun, TextConfig,
};
use crate::core::semantic::{Element, Group};
use crate::error::ChartonError;

/// A drawing target that moves everything it receives by `(dx, dy)`.
///
/// Create one per cell of a composition:
///
/// ```rust,ignore
/// let mut target = OffsetBackend::new(backend, cell_rect.x, cell_rect.y);
/// chart.render(&mut target)?;          // the chart now sits at cell_rect
/// ```
pub(crate) struct OffsetBackend<'a> {
    /// The backend the shifted drawing is forwarded to.
    inner: &'a mut dyn RenderBackend,
    /// How far right every coordinate moves, in the page's pixels.
    dx: f64,
    /// How far down every coordinate moves, in the page's pixels.
    dy: f64,
}

impl<'a> OffsetBackend<'a> {
    /// Wraps `inner`, so that `(0, 0)` in the drawing becomes `(dx, dy)` on the
    /// page.
    pub(crate) fn new(inner: &'a mut dyn RenderBackend, dx: f64, dy: f64) -> Self {
        Self { inner, dx, dy }
    }

    /// One x coordinate, moved.
    fn shift_x(&self, x: Precision) -> Precision {
        (x as f64 + self.dx) as Precision
    }

    /// One y coordinate, moved.
    fn shift_y(&self, y: Precision) -> Precision {
        (y as f64 + self.dy) as Precision
    }

    /// One rectangle, moved. Its width and height are what they were.
    fn shift_rect(&self, rect: Rect) -> Rect {
        Rect::new(rect.x + self.dx, rect.y + self.dy, rect.width, rect.height)
    }
}

impl RenderBackend for OffsetBackend<'_> {
    fn draw_shape_run(&mut self, run: &ShapeRun<'_>) {
        // The template is local geometry in the shape's own space, so it does
        // not move; only the placements live on the page. One allocation per
        // run, not per copy.
        let items: Vec<ShapePlacement> = run
            .items
            .iter()
            .map(|item| ShapePlacement {
                x: self.shift_x(item.x),
                y: self.shift_y(item.y),
                scale: item.scale,
            })
            .collect();
        self.inner.draw_shape_run(&ShapeRun {
            template: run.template,
            fill: run.fill,
            stroke: run.stroke,
            stroke_width: run.stroke_width,
            opacity: run.opacity,
            items: &items,
        });
    }

    fn draw_rect(&mut self, mut config: RectConfig) {
        config.x = self.shift_x(config.x);
        config.y = self.shift_y(config.y);
        self.inner.draw_rect(config);
    }

    fn draw_path(&mut self, mut config: PathConfig) {
        for subpath in &mut config.subpaths {
            for point in subpath.iter_mut() {
                point.0 = self.shift_x(point.0);
                point.1 = self.shift_y(point.1);
            }
        }
        self.inner.draw_path(config);
    }

    fn draw_text(&mut self, mut config: TextConfig) -> Result<(), ChartonError> {
        config.x = self.shift_x(config.x);
        config.y = self.shift_y(config.y);
        self.inner.draw_text(config)
    }

    fn draw_line(&mut self, mut config: LineConfig) {
        config.x1 = self.shift_x(config.x1);
        config.y1 = self.shift_y(config.y1);
        config.x2 = self.shift_x(config.x2);
        config.y2 = self.shift_y(config.y2);
        self.inner.draw_line(config);
    }

    fn draw_gradient_rect(&mut self, mut config: GradientRectConfig) {
        config.x = self.shift_x(config.x);
        config.y = self.shift_y(config.y);
        self.inner.draw_gradient_rect(config);
    }

    fn begin_group(&mut self, group: &Group<'_>) {
        // Everything about the scope travels unchanged except its clip, which is
        // geometry and therefore belongs to the shifted coordinate space.
        let moved = Group {
            role: group.role,
            layer: group.layer,
            series: group.series,
            mark: group.mark,
            label: group.label,
            clip: group.clip.map(|rect| self.shift_rect(rect)),
        };
        self.inner.begin_group(&moved);
    }

    fn end_group(&mut self) {
        self.inner.end_group();
    }

    fn begin_element(&mut self, element: Element<'_>) {
        self.inner.begin_element(element);
    }

    fn end_element(&mut self) {
        self.inner.end_element();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::layer::ShapeTemplate;

    /// A backend that remembers what reached it, so the shift can be checked
    /// without going through a document format.
    #[derive(Default)]
    struct Recorder {
        rects: Vec<(f64, f64, f64, f64)>,
        circles: Vec<(f64, f64)>,
        texts: Vec<(f64, f64, String)>,
        clip: Option<Rect>,
    }

    impl RenderBackend for Recorder {
        fn draw_shape_run(&mut self, run: &ShapeRun<'_>) {
            if let ShapeTemplate::Circle = run.template {
                for item in run.items {
                    self.circles.push((item.x as f64, item.y as f64));
                }
            }
        }
        fn draw_rect(&mut self, config: RectConfig) {
            self.rects.push((
                config.x as f64,
                config.y as f64,
                config.width as f64,
                config.height as f64,
            ));
        }
        fn draw_path(&mut self, _: PathConfig) {}
        fn draw_text(&mut self, config: TextConfig) -> Result<(), ChartonError> {
            self.texts
                .push((config.x as f64, config.y as f64, config.text));
            Ok(())
        }
        fn draw_line(&mut self, _: LineConfig) {}
        fn draw_gradient_rect(&mut self, _: GradientRectConfig) {}
        fn begin_group(&mut self, group: &Group<'_>) {
            if let Some(rect) = group.clip {
                self.clip = Some(rect);
            }
        }
    }

    fn rect_at(x: f32, y: f32) -> RectConfig {
        RectConfig {
            x,
            y,
            width: 10.0,
            height: 5.0,
            fill: crate::visual::color::SingleColor::literal("black"),
            stroke: crate::visual::color::SingleColor::none(),
            stroke_width: 0.0,
            opacity: 1.0,
        }
    }

    #[test]
    fn primitives_move_by_the_offset_and_keep_their_size() {
        let mut recorder = Recorder::default();
        {
            let mut page = OffsetBackend::new(&mut recorder, 100.0, 40.0);
            page.draw_rect(rect_at(5.0, 6.0));
        }
        assert_eq!(recorder.rects, vec![(105.0, 46.0, 10.0, 5.0)]);
    }

    #[test]
    fn a_group_keeps_its_identity_and_moves_its_clip() {
        let mut recorder = Recorder::default();
        {
            let mut page = OffsetBackend::new(&mut recorder, 100.0, 40.0);
            page.begin_group(
                &Group::new(crate::core::semantic::Role::Plot)
                    .clip(Rect::new(1.0, 2.0, 30.0, 20.0)),
            );
            page.end_group();
        }
        let clip = recorder.clip.expect("the clip is forwarded, not dropped");
        assert_eq!(
            (clip.x, clip.y, clip.width, clip.height),
            (101.0, 42.0, 30.0, 20.0),
            "the clip moves with the drawing; its size is unchanged"
        );
    }

    #[test]
    fn an_offset_of_zero_changes_nothing() {
        let mut recorder = Recorder::default();
        {
            let mut page = OffsetBackend::new(&mut recorder, 0.0, 0.0);
            page.draw_rect(rect_at(5.0, 6.0));
        }
        assert_eq!(recorder.rects, vec![(5.0, 6.0, 10.0, 5.0)]);
    }
}
