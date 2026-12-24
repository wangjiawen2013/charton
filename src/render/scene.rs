#![cfg_attr(not(feature = "wgpu"), allow(dead_code))]
//! A backend-neutral recording of one chart frame.
//!
//! Marks already speak to backends through [`RenderBackend`]. Recording that
//! stream produces an owned, ordered list of drawing operations, which any
//! backend can replay. A retained chart keeps the recording keyed by its
//! viewport, so a redraw skips scale training, layout measurement, mark grouping
//! and primitive emission while preserving exact draw order, clips, semantic
//! groups and text.
//!
//! Invalidation is explicit and owned by the chart: any builder/mutator clears
//! the cached recording, and the cache is keyed by the logical canvas size.

use crate::Precision;
use crate::coordinate::Rect;
use crate::core::layer::{
    GradientRectConfig, LineConfig, PathConfig, RectConfig, RectPlacement, RectRun, RenderBackend,
    ShapeId, ShapePlacement, ShapeRun, ShapeTemplate, TextConfig,
};
use crate::core::semantic::{Element, Group, Role};
use crate::error::ChartonError;
use crate::visual::color::SingleColor;

#[derive(Clone, Debug)]
struct OwnedGroup {
    role: Role,
    layer: Option<usize>,
    series: Option<String>,
    mark: Option<String>,
    label: Option<String>,
    clip: Option<Rect>,
}

impl OwnedGroup {
    fn from_group(group: &Group<'_>) -> Self {
        Self {
            role: group.role,
            layer: group.layer,
            series: group.series.map(str::to_owned),
            mark: group.mark.map(str::to_owned),
            label: group.label.map(str::to_owned),
            clip: group.clip,
        }
    }

    fn as_group(&self) -> Group<'_> {
        Group {
            role: self.role,
            layer: self.layer,
            series: self.series.as_deref(),
            mark: self.mark.as_deref(),
            label: self.label.as_deref(),
            clip: self.clip,
        }
    }
}

#[derive(Clone, Debug)]
struct OwnedElement {
    value: String,
    series: Option<String>,
}

impl OwnedElement {
    fn from_element(element: Element<'_>) -> Self {
        Self {
            value: element.value.to_owned(),
            series: element.series.map(str::to_owned),
        }
    }

    fn as_element(&self) -> Element<'_> {
        Element {
            value: self.value.as_str(),
            series: self.series.as_deref(),
        }
    }
}

#[derive(Clone, Debug)]
enum OwnedTemplate {
    Circle,
    Path {
        subpaths: Vec<Vec<(Precision, Precision)>>,
        topology: crate::core::layer::PathTopology,
        id: ShapeId,
    },
}

#[derive(Clone, Debug)]
enum SceneOp {
    BeginGroup(OwnedGroup),
    EndGroup,
    BeginElement(OwnedElement),
    EndElement,
    ShapeRun {
        template: OwnedTemplate,
        fill: SingleColor,
        stroke: SingleColor,
        stroke_width: Precision,
        opacity: Precision,
        items: Vec<ShapePlacement>,
    },
    Rect(RectConfig),
    RectRun {
        fill: SingleColor,
        stroke: SingleColor,
        stroke_width: Precision,
        opacity: Precision,
        items: Vec<RectPlacement>,
        elements: Option<Vec<Option<OwnedElement>>>,
    },
    Line(LineConfig),
    GradientRect(GradientRectConfig),
    Path(PathConfig),
    Text(TextConfig),
}

/// An owned, ordered frame that can be replayed into any backend.
#[derive(Clone, Debug, Default)]
pub(crate) struct RecordedScene {
    ops: Vec<SceneOp>,
}

impl RecordedScene {
    pub(crate) fn replay(&self, backend: &mut dyn RenderBackend) -> Result<(), ChartonError> {
        for op in &self.ops {
            match op {
                SceneOp::BeginGroup(group) => backend.begin_group(&group.as_group()),
                SceneOp::EndGroup => backend.end_group(),
                SceneOp::BeginElement(element) => backend.begin_element(element.as_element()),
                SceneOp::EndElement => backend.end_element(),
                SceneOp::ShapeRun {
                    template,
                    fill,
                    stroke,
                    stroke_width,
                    opacity,
                    items,
                } => {
                    let template = match template {
                        OwnedTemplate::Circle => ShapeTemplate::Circle,
                        OwnedTemplate::Path {
                            subpaths,
                            topology,
                            id,
                        } => ShapeTemplate::Path {
                            subpaths: subpaths.as_slice(),
                            topology: *topology,
                            id: *id,
                        },
                    };
                    backend.draw_shape_run(&ShapeRun {
                        template,
                        fill: *fill,
                        stroke: *stroke,
                        stroke_width: *stroke_width,
                        opacity: *opacity,
                        items: items.as_slice(),
                    });
                }
                SceneOp::Rect(config) => backend.draw_rect(*config),
                SceneOp::RectRun {
                    fill,
                    stroke,
                    stroke_width,
                    opacity,
                    items,
                    elements,
                } => {
                    let owned: Option<Vec<Option<Element<'_>>>> = elements.as_ref().map(|els| {
                        els.iter()
                            .map(|element| element.as_ref().map(OwnedElement::as_element))
                            .collect()
                    });
                    backend.draw_rect_run(&RectRun {
                        fill: *fill,
                        stroke: *stroke,
                        stroke_width: *stroke_width,
                        opacity: *opacity,
                        items: items.as_slice(),
                        elements: owned.as_deref().map(|e| e as &[Option<Element<'_>>]),
                    });
                }
                SceneOp::Line(config) => backend.draw_line(config.clone()),
                SceneOp::GradientRect(config) => backend.draw_gradient_rect(config.clone()),
                SceneOp::Path(config) => backend.draw_path(config.clone()),
                SceneOp::Text(config) => backend.draw_text(config.clone())?,
            }
        }
        Ok(())
    }
}

/// A backend that records every call instead of drawing.
pub(crate) struct SceneRecorder {
    ops: Vec<SceneOp>,
}

impl SceneRecorder {
    pub(crate) fn new() -> Self {
        Self {
            ops: Vec::with_capacity(256),
        }
    }

    pub(crate) fn finish(self) -> RecordedScene {
        RecordedScene { ops: self.ops }
    }
}

impl RenderBackend for SceneRecorder {
    fn draw_shape_run(&mut self, run: &ShapeRun<'_>) {
        let template = match run.template {
            ShapeTemplate::Circle => OwnedTemplate::Circle,
            ShapeTemplate::Path {
                subpaths,
                topology,
                id,
            } => OwnedTemplate::Path {
                subpaths: subpaths.to_vec(),
                topology,
                id,
            },
        };
        self.ops.push(SceneOp::ShapeRun {
            template,
            fill: run.fill,
            stroke: run.stroke,
            stroke_width: run.stroke_width,
            opacity: run.opacity,
            items: run.items.to_vec(),
        });
    }

    fn draw_rect(&mut self, config: RectConfig) {
        self.ops.push(SceneOp::Rect(config));
    }

    fn draw_rect_run(&mut self, run: &RectRun<'_>) {
        let elements = run.elements.map(|elements| {
            elements
                .iter()
                .map(|element| element.map(OwnedElement::from_element))
                .collect()
        });
        self.ops.push(SceneOp::RectRun {
            fill: run.fill,
            stroke: run.stroke,
            stroke_width: run.stroke_width,
            opacity: run.opacity,
            items: run.items.to_vec(),
            elements,
        });
    }

    fn draw_line(&mut self, config: LineConfig) {
        self.ops.push(SceneOp::Line(config));
    }

    fn draw_path(&mut self, config: PathConfig) {
        self.ops.push(SceneOp::Path(config));
    }

    fn draw_text(&mut self, config: TextConfig) -> Result<(), ChartonError> {
        self.ops.push(SceneOp::Text(config));
        Ok(())
    }

    fn draw_gradient_rect(&mut self, config: GradientRectConfig) {
        self.ops.push(SceneOp::GradientRect(config));
    }

    fn begin_group(&mut self, group: &Group<'_>) {
        self.ops
            .push(SceneOp::BeginGroup(OwnedGroup::from_group(group)));
    }

    fn end_group(&mut self) {
        self.ops.push(SceneOp::EndGroup);
    }

    fn begin_element(&mut self, element: Element<'_>) {
        self.ops
            .push(SceneOp::BeginElement(OwnedElement::from_element(element)));
    }

    fn end_element(&mut self) {
        self.ops.push(SceneOp::EndElement);
    }
}
