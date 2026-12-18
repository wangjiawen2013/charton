//! Draws chart shapes with the GPU and collects text for the caller to draw.
//!
//! Geometry is collected into flat per-kind arrays and uploaded to persistent
//! buffers once per frame; the pipeline state and shader module live in a
//! `GpuShared` so a long-lived renderer (or a sequence of exports) builds them
//! once instead of once per image. The shader reads each instance's data in
//! the vertex stage and passes the values the fragment stage needs as flat
//! varyings, so a pixel never fetches an unrelated instance from a storage
//! buffer.

use crate::Precision;
use crate::core::layer::{
    GradientRectConfig, LineConfig, PathConfig, PathTopology, RectConfig, RenderBackend, ShapeRun,
    ShapeTemplate, TextConfig,
};
use crate::core::semantic::Group;
use crate::error::ChartonError;
use crate::visual::color::SingleColor;
use bytemuck::{Pod, Zeroable};
use std::sync::Arc;
use wgpu::util::DeviceExt;

/// Stencil state for drawing that does not use the stencil buffer.
const NO_STENCIL: wgpu::StencilState = wgpu::StencilState {
    front: wgpu::StencilFaceState::IGNORE,
    back: wgpu::StencilFaceState::IGNORE,
    read_mask: 0,
    write_mask: 0,
};

/// The depth and stencil setup shared by every pipeline.
///
/// Drawing order decides what is on top, so depth testing is off. The buffer is
/// still declared because the render pass has one; only shapes with holes need
/// the stencil part.
fn depth_stencil(stencil: wgpu::StencilState) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: wgpu::TextureFormat::Depth24PlusStencil8,
        depth_write_enabled: Some(false),
        depth_compare: Some(wgpu::CompareFunction::Always),
        stencil,
        bias: wgpu::DepthBiasState::default(),
    }
}

// Data layouts that match the shader.

/// One circle's data, matching `PointData` in the shader.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct GpuPoint {
    pub x: f32,
    pub y: f32,
    pub fill_r: f32,
    pub fill_g: f32,
    pub fill_b: f32,
    pub fill_a: f32,
    pub stroke_r: f32,
    pub stroke_g: f32,
    pub stroke_b: f32,
    pub stroke_a: f32,
    pub radius: f32,
    pub stroke_width: f32,
}

/// One rectangle's data, matching `RectData` in the shader.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct GpuRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub fill_r: f32,
    pub fill_g: f32,
    pub fill_b: f32,
    pub fill_a: f32,
    pub stroke_r: f32,
    pub stroke_g: f32,
    pub stroke_b: f32,
    pub stroke_a: f32,
    pub stroke_width: f32,
    pub corner_radius: f32,
}

/// One line's data, matching `LineData` in the shader.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct GpuLine {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
    pub width: f32,
    pub _pad1: f32,
    pub _pad2: f32,
    pub _pad3: f32,
}

/// One gradient rectangle's data, matching `GradientRectData` in the shader.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct GpuGradientRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    start_r: f32,
    start_g: f32,
    start_b: f32,
    start_a: f32,
    end_r: f32,
    end_g: f32,
    end_b: f32,
    end_a: f32,
    pub angle: f32,
    pub opacity: f32,
}

// Path data. Points are stored once and referenced by styles and arguments.

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuPathPoint {
    pub x: f32,
    pub y: f32,
    /// Cumulative arc length from the start of the path, in logical units.
    /// The dashed stroke measures the dash pattern against this.
    pub len: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuPathStyle {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
    pub thickness: f32,
    /// Offset into the shared dash-pattern buffer, and its length. `dash_len`
    /// of `0` means a solid stroke.
    pub dash_start: f32,
    pub dash_len: f32,
    pub dash_offset: f32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuPathArgs {
    pub start_point_idx: u32,
    pub style_idx: u32,
    pub _pad0: u32,
    pub _pad1: u32,
}

/// One polygon vertex.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct PathVertex {
    pub position: [f32; 2],
    pub color: [f32; 4],
    pub is_fill: f32,
}

impl PathVertex {
    pub const DESC: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x2,
            },
            wgpu::VertexAttribute {
                offset: std::mem::size_of::<[f32; 2]>() as wgpu::BufferAddress,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x4,
            },
            wgpu::VertexAttribute {
                offset: (std::mem::size_of::<[f32; 2]>() + std::mem::size_of::<[f32; 4]>())
                    as wgpu::BufferAddress,
                shader_location: 2,
                format: wgpu::VertexFormat::Float32,
            },
        ],
    };
}

/// Global uniform data for all shaders (strict std140 alignment)
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct Uniforms {
    pub screen_width: f32,
    pub screen_height: f32,
    pub scale_factor: f32,
    pub _padding: f32,
}

#[derive(Debug, Clone, Copy)]
pub enum DrawBatch {
    Circle { start: u32, count: u32 },
    Rect { start: u32, count: u32 },
    Line { start: u32, count: u32 },
    Polygon { index_start: u32, index_count: u32 },
    GradientRect { start: u32, count: u32 },
    PathSimple {
        path_start: u32,
        path_count: u32,
        point_count: u32,
    },
    PathComplexStencil { index_start: u32, index_count: u32 },
    PathComplexCover { index_start: u32, index_count: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchType {
    Circle,
    Rect,
    Line,
    Polygon,
    GradientRect,
    PathComplexStencil,
    PathComplexCover,
}

/// The device-independent state shared by every frame: layouts, shader and
/// pipelines. Building these is the expensive part of `WgpuBackend::new`, so
/// callers that own the device keep one of these and reuse it.
pub(crate) struct GpuShared {
    global_bind_group_layout: wgpu::BindGroupLayout,
    instance_bind_group_layout: wgpu::BindGroupLayout,
    path_bind_group_layout: wgpu::BindGroupLayout,

    circle_pipeline: wgpu::RenderPipeline,
    rect_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    polygon_pipeline: wgpu::RenderPipeline,
    gradient_rect_pipeline: wgpu::RenderPipeline,
    path_simple_pipeline: wgpu::RenderPipeline,
    complex_stencil_pipeline: wgpu::RenderPipeline,
    complex_cover_pipeline: wgpu::RenderPipeline,
}

impl GpuShared {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("chart.wgsl"));

        // Bind group 0 holds screen settings; group 1 holds shape data.

        let global_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Global Environment Bind Group Layout 0"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        // Shape data for circles, rectangles, lines and gradients.
        let instance_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Universal Instance Bind Group Layout 1"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        // Path drawing needs points, styles, arguments and dash data.
        let path_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Path Storage Bind Group Layout 1"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    // Dash patterns are read in the fragment stage, where the
                    // dash/gap decision is made.
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });

        // Create one pipeline for each kind of shape.
        let instance_groups = [&global_bind_group_layout, &instance_bind_group_layout];
        let circle_pipeline = Self::create_pipeline(
            device,
            &shader,
            "Circle",
            "circle",
            &instance_groups,
            &[],
            wgpu::PrimitiveTopology::TriangleStrip,
        );
        let line_pipeline = Self::create_pipeline(
            device,
            &shader,
            "Line",
            "line",
            &instance_groups,
            &[],
            wgpu::PrimitiveTopology::TriangleStrip,
        );
        let rect_pipeline = Self::create_pipeline(
            device,
            &shader,
            "Rect",
            "rect",
            &instance_groups,
            &[],
            wgpu::PrimitiveTopology::TriangleStrip,
        );
        // The polygon pass reads its vertices from a vertex buffer, and only
        // needs the global group.
        let polygon_pipeline = Self::create_pipeline(
            device,
            &shader,
            "Polygon",
            "polygon",
            &[&global_bind_group_layout],
            &[Some(PathVertex::DESC)],
            wgpu::PrimitiveTopology::TriangleList,
        );
        let gradient_rect_pipeline = Self::create_pipeline(
            device,
            &shader,
            "Gradient Rect",
            "grad_rect",
            &instance_groups,
            &[],
            wgpu::PrimitiveTopology::TriangleStrip,
        );

        // Path Simple Pipeline
        let path_simple_pipeline = Self::create_pipeline(
            device,
            &shader,
            "Path Hardware Extrusion",
            "path_simple",
            &[&global_bind_group_layout, &path_bind_group_layout],
            &[],
            wgpu::PrimitiveTopology::TriangleList,
        );

        // Complex Path Pipeline
        // Shared pipeline layout utilizing only global environment uniforms
        let complex_path_pipeline_layout = GpuShared::pipeline_layout(
            device,
            "Complex Path Pipeline Layout",
            &[&global_bind_group_layout],
        );

        // PASS 1: STENCIL PIPELINE - Generates the polygon mask via odd-even inversion (Color write disabled)
        let complex_stencil_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Complex Path - Stencil Pass Pipeline"),
                layout: Some(&complex_path_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("polygon_vs"),
                    buffers: &[Some(PathVertex::DESC)],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("polygon_fs"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: None,
                        write_mask: wgpu::ColorWrites::empty(), // No color writes completely for the stencil pass
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    ..Default::default()
                },
                // Invert bits on pass to natively resolve self-intersections and concavity.
                depth_stencil: Some(depth_stencil(wgpu::StencilState {
                    front: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::Always,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::Invert,
                    },
                    back: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::Always,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::Invert,
                    },
                    read_mask: 0xFF,
                    write_mask: 0xFF,
                })),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });

        // PASS 2: COVER PIPELINE - Rasterizes the bounding color quad, filling and auto-clearing the masked region
        let complex_cover_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Complex Path - Cover Pass Pipeline"),
                layout: Some(&complex_path_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("polygon_vs"),
                    buffers: &[Some(PathVertex::DESC)],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("polygon_fs"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL, // Restore color channel writing
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    ..Default::default()
                },
                // Render colour where the stencil is non-zero, resetting it to zero.
                depth_stencil: Some(depth_stencil(wgpu::StencilState {
                    front: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::NotEqual,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::Zero,
                    },
                    back: wgpu::StencilFaceState {
                        compare: wgpu::CompareFunction::NotEqual,
                        fail_op: wgpu::StencilOperation::Keep,
                        depth_fail_op: wgpu::StencilOperation::Keep,
                        pass_op: wgpu::StencilOperation::Zero,
                    },
                    read_mask: 0xFF,
                    write_mask: 0xFF,
                })),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });

        Self {
            global_bind_group_layout,
            instance_bind_group_layout,
            path_bind_group_layout,
            circle_pipeline,
            rect_pipeline,
            line_pipeline,
            polygon_pipeline,
            gradient_rect_pipeline,
            path_simple_pipeline,
            complex_stencil_pipeline,
            complex_cover_pipeline,
        }
    }

    fn pipeline_layout(
        device: &wgpu::Device,
        label: &str,
        bind_group_layouts: &[&wgpu::BindGroupLayout],
    ) -> wgpu::PipelineLayout {
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &bind_group_layouts
                .iter()
                .map(|layout| Some(*layout))
                .collect::<Vec<_>>(),
            immediate_size: 0,
        })
    }

    /// Builds one render pipeline.
    ///
    /// All pipelines share the same blend, depth and stencil setup. Only the
    /// name, shader entry points, bind groups, vertex layout and topology are
    /// given here. The two passes for shapes with holes are built separately
    /// because they use different stencil settings.
    fn create_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        label: &str,
        entry: &str,
        bind_group_layouts: &[&wgpu::BindGroupLayout],
        vertex_buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
        topology: wgpu::PrimitiveTopology,
    ) -> wgpu::RenderPipeline {
        let pipeline_layout = Self::pipeline_layout(
            device,
            &format!("{label} Pipeline Layout"),
            bind_group_layouts,
        );

        let vs = format!("{entry}_vs");
        let fs = format!("{entry}_fs");

        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(&format!("{label} Render Pipeline")),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(&vs),
                buffers: vertex_buffers,
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(&fs),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: Some(depth_stencil(NO_STENCIL)),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    }
}

fn data_usage() -> wgpu::BufferUsages {
    wgpu::BufferUsages::STORAGE
        | wgpu::BufferUsages::COPY_DST
        | wgpu::BufferUsages::VERTEX
        | wgpu::BufferUsages::INDEX
}

/// A CPU staging array plus a GPU buffer that grows to fit it.
///
/// The CPU vector keeps its capacity between frames and the GPU buffer is
/// rewritten in place with `queue.write_buffer`, reallocating only when the
/// frame needs more room than any previous frame.
struct GrowBuffer<T: Pod> {
    data: Vec<T>,
    buffer: wgpu::Buffer,
    capacity: usize,
    usage: wgpu::BufferUsages,
}

impl<T: Pod> GrowBuffer<T> {
    fn new(device: &wgpu::Device, label: &str, usage: wgpu::BufferUsages) -> Self {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        // A storage binding must not be empty, so every buffer starts with one
        // zero element. Frames that use the buffer overwrite it.
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(&[T::zeroed()]),
            usage,
        });
        Self {
            data: Vec::new(),
            buffer,
            capacity: 1,
            usage,
        }
    }

    fn push(&mut self, value: T) {
        self.data.push(value);
    }

    fn extend<I: IntoIterator<Item = T>>(&mut self, values: I) {
        self.data.extend(values);
    }

    fn len(&self) -> usize {
        self.data.len()
    }

    fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    fn clear(&mut self) {
        self.data.clear();
    }

    /// Sends the staged data to the GPU. Returns whether the GPU buffer had to
    /// be reallocated, so bind groups can be rebuilt only when needed.
    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        if self.data.is_empty() {
            return false;
        }
        if self.data.len() > self.capacity {
            let capacity = self
                .data
                .len()
                .next_power_of_two()
                .max(self.capacity.saturating_mul(2));
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Chart instance buffer"),
                size: (capacity * std::mem::size_of::<T>()) as u64,
                usage: self.usage,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&self.data));
            self.buffer = buffer;
            self.capacity = capacity;
            true
        } else {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&self.data));
            false
        }
    }
}

fn storage_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
    label: &str,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(buffer.as_entire_buffer_binding()),
        }],
    })
}

/// One kind of instance data: the staging array and the bind group that reads
/// its GPU buffer.
struct InstanceBatch<T: Pod> {
    buffer: GrowBuffer<T>,
    bind_group: wgpu::BindGroup,
}

impl<T: Pod> InstanceBatch<T> {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, label: &str) -> Self {
        let buffer = GrowBuffer::new(device, label, data_usage());
        let bind_group = storage_bind_group(device, layout, &buffer.buffer, label);
        Self {
            buffer,
            bind_group,
        }
    }

    fn push(&mut self, value: T) {
        self.buffer.push(value);
    }

    fn len(&self) -> usize {
        self.buffer.len()
    }

    fn clear(&mut self) {
        self.buffer.clear();
    }

    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        label: &str,
    ) {
        if self.buffer.upload(device, queue) {
            self.bind_group = storage_bind_group(device, layout, &self.buffer.buffer, label);
        }
    }
}

pub struct WgpuBackend {
    device: wgpu::Device,
    queue: wgpu::Queue,
    shared: Arc<GpuShared>,

    // Per-frame screen settings. The bind group keeps the uniform buffer alive.
    _uniform_buffer: wgpu::Buffer,
    global_bind_group: wgpu::BindGroup,

    // Primitive instance storage.
    circles: InstanceBatch<GpuPoint>,
    rects: InstanceBatch<GpuRect>,
    lines: InstanceBatch<GpuLine>,
    gradient_rects: InstanceBatch<GpuGradientRect>,

    // Polygon vertex and index storage.
    polygon_vertices: GrowBuffer<PathVertex>,
    /// Polygon indices. Large layers can have more than 65,535 vertices, which
    /// a `u16` cannot address, so 32 bits are stored.
    polygon_indices: GrowBuffer<u32>,

    // Path storage. Points are shared by all paths in a frame through flat
    // arrays; a path is an argument record referencing a point range and a
    // style record.
    path_points: GrowBuffer<GpuPathPoint>,
    path_styles: GrowBuffer<GpuPathStyle>,
    path_args: GrowBuffer<GpuPathArgs>,
    /// Flattened dash patterns shared by all paths in the frame. Each path
    /// references a slice via `GpuPathStyle::dash_start` / `dash_len`.
    path_dash: GrowBuffer<f32>,
    path_bind_group: Option<wgpu::BindGroup>,

    /// Text calls collected for the caller to draw, since the shader has no text.
    pub(crate) collected_texts: Vec<TextConfig>,
    // Each batch and the clip rectangle active when it was recorded.
    #[allow(clippy::type_complexity)]
    batches: Vec<(DrawBatch, Option<(u32, u32, u32, u32)>)>,
    /// The current clip rectangle in pixels.
    current_scissor: Option<(u32, u32, u32, u32)>,
    /// Clip rectangles saved by enclosing groups.
    scissor_stack: Vec<Option<(u32, u32, u32, u32)>>,
    /// Target size in device pixels.
    physical_width: u32,
    /// Target size in device pixels.
    physical_height: u32,
    scale_factor: f32,

    // Off-screen buffer used to fill shapes with holes.
    depth_stencil_view: wgpu::TextureView,
}

impl WgpuBackend {
    pub async fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        screen_width: u32,
        screen_height: u32,
        scale_factor: f32,
    ) -> Self {
        let shared = Arc::new(GpuShared::new(&device));
        Self::from_shared(
            device,
            queue,
            shared,
            screen_width,
            screen_height,
            scale_factor,
        )
    }

    /// Builds a frame recorder on an existing shared pipeline set.
    pub(crate) fn from_shared(
        device: wgpu::Device,
        queue: wgpu::Queue,
        shared: Arc<GpuShared>,
        screen_width: u32,
        screen_height: u32,
        scale_factor: f32,
    ) -> Self {
        let uniforms = Uniforms {
            screen_width: screen_width as f32,
            screen_height: screen_height as f32,
            scale_factor,
            _padding: 0.0,
        };
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Uniform Buffer - Group 0"),
            contents: bytemuck::cast_slice(&[uniforms]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let global_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Global Environment Bind Group 0"),
            layout: &shared.global_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(
                    uniform_buffer.as_entire_buffer_binding(),
                ),
            }],
        });

        let circles = InstanceBatch::new(
            &device,
            &shared.instance_bind_group_layout,
            "Circle Instance Group 1",
        );
        let rects = InstanceBatch::new(
            &device,
            &shared.instance_bind_group_layout,
            "Rect Instance Group 1",
        );
        let lines = InstanceBatch::new(
            &device,
            &shared.instance_bind_group_layout,
            "Line Instance Group 1",
        );
        let gradient_rects = InstanceBatch::new(
            &device,
            &shared.instance_bind_group_layout,
            "Gradient Rect Instance Group 1",
        );

        let polygon_vertices = GrowBuffer::new(&device, "Polygon Vertex Buffer", data_usage());
        let polygon_indices = GrowBuffer::new(&device, "Polygon Index Buffer", data_usage());

        let path_points = GrowBuffer::new(&device, "Path Points Buffer", data_usage());
        let path_styles = GrowBuffer::new(&device, "Path Styles Buffer", data_usage());
        let path_args = GrowBuffer::new(&device, "Path Args Buffer", data_usage());
        let path_dash = GrowBuffer::new(&device, "Path Dash Buffer", data_usage());

        // STENCIL MASK BUFFER FOR HETEROGENEOUS VECTOR FILLS
        let physical_width = (screen_width as f32 * scale_factor).round() as u32;
        let physical_height = (screen_height as f32 * scale_factor).round() as u32;
        let depth_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("2D Vector Stencil Texture"),
            size: wgpu::Extent3d {
                width: physical_width.max(1),
                height: physical_height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth24PlusStencil8,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let depth_stencil_view = depth_texture.create_view(&wgpu::TextureViewDescriptor::default());

        Self {
            device,
            queue,
            shared,
            _uniform_buffer: uniform_buffer,
            global_bind_group,
            circles,
            rects,
            lines,
            gradient_rects,
            polygon_vertices,
            polygon_indices,
            path_points,
            path_styles,
            path_args,
            path_dash,
            path_bind_group: None,
            collected_texts: Vec::new(),
            batches: Vec::with_capacity(1024),
            current_scissor: None,
            scissor_stack: Vec::new(),
            physical_width,
            physical_height,
            scale_factor,
            depth_stencil_view,
        }
    }

    /// Adds a draw command, merging it into the previous batch when possible,
    /// so many shapes become one GPU draw call.
    fn push_batch(&mut self, batch_type: BatchType, count: u32) {
        if count == 0 {
            return;
        }
        // BATCH MERGING: Only merge if the primitive type AND the scissor clipping state are identical.
        if self
            .batches
            .last()
            .is_some_and(|(_, scissor)| *scissor == self.current_scissor)
            && let Some((last_batch, _)) = self.batches.last_mut()
        {
            match (last_batch, batch_type) {
                (DrawBatch::Circle { count: c, .. }, BatchType::Circle)
                | (DrawBatch::Rect { count: c, .. }, BatchType::Rect)
                | (DrawBatch::Line { count: c, .. }, BatchType::Line)
                | (DrawBatch::GradientRect { count: c, .. }, BatchType::GradientRect) => {
                    *c += count;
                    return;
                }
                (DrawBatch::Polygon { index_count: c, .. }, BatchType::Polygon)
                | (
                    DrawBatch::PathComplexStencil { index_count: c, .. },
                    BatchType::PathComplexStencil,
                )
                | (
                    DrawBatch::PathComplexCover { index_count: c, .. },
                    BatchType::PathComplexCover,
                ) => {
                    *c += count;
                    return;
                }
                _ => {}
            }
        }

        // FALLBACK / ISOLATION: Create a new draw batch paired with the current active scissor state.
        let new_batch = match batch_type {
            BatchType::Circle => DrawBatch::Circle {
                start: self.circles.len() as u32 - count,
                count,
            },
            BatchType::Rect => DrawBatch::Rect {
                start: self.rects.len() as u32 - count,
                count,
            },
            BatchType::Line => DrawBatch::Line {
                start: self.lines.len() as u32 - count,
                count,
            },
            BatchType::Polygon => DrawBatch::Polygon {
                index_start: self.polygon_indices.len() as u32 - count,
                index_count: count,
            },
            BatchType::GradientRect => DrawBatch::GradientRect {
                start: self.gradient_rects.len() as u32 - count,
                count,
            },
            BatchType::PathComplexStencil => DrawBatch::PathComplexStencil {
                index_start: self.polygon_indices.len() as u32 - count,
                index_count: count,
            },
            BatchType::PathComplexCover => DrawBatch::PathComplexCover {
                index_start: self.polygon_indices.len() as u32 - count,
                index_count: count,
            },
        };

        self.batches.push((new_batch, self.current_scissor));
    }

    /// Records one stroked path (one instance of the hardware extrusion
    /// pipeline), merging neighbouring paths that have the same segment count
    /// into one instanced draw.
    fn push_path_batch(&mut self, path_idx: u32, point_count: u32) {
        if let Some((last_batch, scissor)) = self.batches.last_mut()
            && *scissor == self.current_scissor
            && let DrawBatch::PathSimple {
                path_start,
                path_count,
                point_count: last_points,
            } = last_batch
            && *last_points == point_count
            && *path_start + *path_count == path_idx
        {
            *path_count += 1;
            return;
        }
        self.batches.push((
            DrawBatch::PathSimple {
                path_start: path_idx,
                path_count: 1,
                point_count,
            },
            self.current_scissor,
        ));
    }

    pub fn reset(&mut self) {
        self.batches.clear();
        self.current_scissor = None;
        self.scissor_stack.clear();

        self.circles.clear();
        self.rects.clear();
        self.lines.clear();
        self.gradient_rects.clear();
        self.polygon_vertices.clear();
        self.polygon_indices.clear();
        self.path_points.clear();
        self.path_styles.clear();
        self.path_args.clear();
        self.path_dash.clear();

        self.collected_texts.clear();
    }

    /// Appends one subpath's points, arc length and style, then records the
    /// stroke instance. `place` maps a template vertex into layer space.
    #[allow(clippy::too_many_arguments)]
    fn stroke_path_placed<P: Fn(Precision, Precision) -> (Precision, Precision)>(
        &mut self,
        subpaths: &[Vec<(Precision, Precision)>],
        topology: PathTopology,
        place: &P,
        stroke: SingleColor,
        stroke_width: Precision,
        opacity: Precision,
        dash: &[Precision],
    ) {
        let (dash_start, dash_len) = self.push_dash_pattern(dash);
        let has_dash = dash_len > 0.0;
        let stroke_color = stroke.rgba();
        let a = stroke_color[3] * opacity;

        for points in subpaths {
            if points.len() < 2 {
                continue;
            }

            // A closed subpath needs its first point re-appended: this shader
            // extrudes one quad per consecutive pair and never wraps.
            let close_loop = PathConfig::stroke_closes(topology, points);

            let start_point_idx = self.path_points.len() as u32;
            let mut point_count = 0u32;

            // Push the points while accumulating the arc length the dashed
            // stroke measures against. Solid strokes do not need the length.
            let mut arc_len = 0.0f32;
            let mut previous: Option<(f32, f32)> = None;
            for &(x, y) in points {
                let (x, y) = place(x, y);
                if has_dash
                    && let Some((px, py)) = previous
                {
                    arc_len += ((x - px).powi(2) + (y - py).powi(2)).sqrt();
                }
                self.path_points.push(GpuPathPoint { x, y, len: arc_len });
                point_count += 1;
                previous = Some((x, y));
            }
            if close_loop {
                let (x, y) = place(points[0].0, points[0].1);
                if has_dash
                    && let Some((px, py)) = previous
                {
                    arc_len += ((x - px).powi(2) + (y - py).powi(2)).sqrt();
                }
                self.path_points.push(GpuPathPoint { x, y, len: arc_len });
                point_count += 1;
            }

            let style_idx = self.path_styles.len() as u32;
            self.path_styles.push(GpuPathStyle {
                r: stroke_color[0],
                g: stroke_color[1],
                b: stroke_color[2],
                a,
                thickness: stroke_width,
                dash_start,
                dash_len,
                dash_offset: 0.0,
            });

            let path_idx = self.path_args.len() as u32;
            self.path_args.push(GpuPathArgs {
                start_point_idx,
                style_idx,
                _pad0: 0,
                _pad1: 0,
            });

            self.push_path_batch(path_idx, point_count);
        }
    }

    /// Writes the clamped dash pattern into the flat dash buffer once and
    /// returns its slice, following the SVG rules: negative entries clamp to
    /// zero, an odd list is repeated so it alternates dash/gap, and a pattern
    /// with no positive entry is a solid stroke (`len == 0`).
    fn push_dash_pattern(&mut self, dash: &[Precision]) -> (f32, f32) {
        let start = self.path_dash.len();
        for value in PathConfig::normalized_dash_iter(dash) {
            self.path_dash.push(value);
        }
        let len = self.path_dash.len() - start;
        (start as f32, len as f32)
    }

    /// Complex Path (Stencil-then-Cover universal concave polygon filler).
    ///
    /// Every subpath contributes a triangle fan to the stencil pass. The
    /// stencil inverts on every covered sample, so the cover pass fills the
    /// even-odd interior: an outer ring plus its inner rings becomes a region
    /// with holes. One cover quad over the combined bounding box paints the
    /// result.
    fn fill_path_complex_placed<P: Fn(Precision, Precision) -> (Precision, Precision)>(
        &mut self,
        subpaths: &[Vec<(Precision, Precision)>],
        place: &P,
        fill: SingleColor,
        opacity: Precision,
    ) {
        let mut stencil_index_count: u32 = 0;
        let mut min_x = f32::MAX;
        let mut max_x = f32::MIN;
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;

        for points in subpaths.iter().filter(|points| points.len() >= 3) {
            let base_vertex = self.polygon_vertices.len() as u32;

            for &(x, y) in points {
                let (x, y) = place(x, y);
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
                self.polygon_vertices.push(PathVertex {
                    position: [x, y],
                    color: [0.0, 0.0, 0.0, 0.0],
                    is_fill: 1.0,
                });
            }

            for i in 1..points.len() - 1 {
                self.polygon_indices.extend([
                    base_vertex,
                    base_vertex + i as u32,
                    base_vertex + (i + 1) as u32,
                ]);
                stencil_index_count += 3;
            }
        }
        if stencil_index_count == 0 {
            return;
        }

        self.push_batch(BatchType::PathComplexStencil, stencil_index_count);

        // Second pass: paint the marked pixels.
        let fill = fill.rgba();
        let fill_color = [fill[0], fill[1], fill[2], fill[3] * opacity];
        let cover_base = self.polygon_vertices.len() as u32;

        let bb_points = [
            (min_x, min_y),
            (max_x, min_y),
            (max_x, max_y),
            (min_x, max_y),
        ];
        for &(x, y) in &bb_points {
            self.polygon_vertices.push(PathVertex {
                position: [x, y],
                color: fill_color,
                is_fill: 1.0,
            });
        }
        self.polygon_indices.extend([
            cover_base,
            cover_base + 1,
            cover_base + 2,
            cover_base,
            cover_base + 2,
            cover_base + 3,
        ]);
        self.push_batch(BatchType::PathComplexCover, 6);
    }

    /// Convex path fast fill: a single triangle fan with direct colour writes.
    fn fill_path_convex_placed<P: Fn(Precision, Precision) -> (Precision, Precision)>(
        &mut self,
        subpaths: &[Vec<(Precision, Precision)>],
        place: &P,
        fill: SingleColor,
        opacity: Precision,
    ) {
        let Some(points) = subpaths.first() else {
            return;
        };
        if points.len() < 3 {
            return;
        }
        let fill = fill.rgba();
        let color = [fill[0], fill[1], fill[2], fill[3] * opacity];
        let base_vertex = self.polygon_vertices.len() as u32;
        let point_count = points.len();

        for &(x, y) in points {
            let (x, y) = place(x, y);
            self.polygon_vertices.push(PathVertex {
                position: [x, y],
                color,
                is_fill: 1.0,
            });
        }

        let index_count = ((point_count - 2) * 3) as u32;
        for i in 1..point_count - 1 {
            self.polygon_indices.extend([
                base_vertex,
                base_vertex + i as u32,
                base_vertex + (i + 1) as u32,
            ]);
        }
        self.push_batch(BatchType::Polygon, index_count);
    }

    /// Emits a path's fill and/or stroke once, with every vertex mapped by
    /// `place`. This is the shared path used by a one-off `draw_path` and by
    /// every copy in a `ShapeRun`, so both produce identical geometry without
    /// allocating intermediate placed copies.
    #[allow(clippy::too_many_arguments)]
    fn emit_path<P: Fn(Precision, Precision) -> (Precision, Precision)>(
        &mut self,
        subpaths: &[Vec<(Precision, Precision)>],
        topology: PathTopology,
        place: &P,
        fill: SingleColor,
        stroke: SingleColor,
        stroke_width: Precision,
        opacity: Precision,
        dash: &[Precision],
    ) {
        let closed = matches!(topology, PathTopology::Convex | PathTopology::Complex);
        let has_fill = closed && fill.rgba()[3] > 0.0 && opacity > 0.0;
        let has_stroke = stroke_width > 0.0 && stroke.rgba()[3] > 0.0;

        match topology {
            PathTopology::Simple => {
                if has_stroke {
                    self.stroke_path_placed(
                        subpaths,
                        topology,
                        place,
                        stroke,
                        stroke_width,
                        opacity,
                        dash,
                    );
                }
            }
            PathTopology::Convex if subpaths.len() == 1 => {
                if has_fill {
                    self.fill_path_convex_placed(subpaths, place, fill, opacity);
                }
                if has_stroke {
                    self.stroke_path_placed(
                        subpaths,
                        topology,
                        place,
                        stroke,
                        stroke_width,
                        opacity,
                        dash,
                    );
                } else if has_fill {
                    // Auto anti-aliasing fringe: a zero-width stroke in the
                    // fill colour relies on the shader's screen-space padding.
                    self.stroke_path_placed(
                        subpaths,
                        topology,
                        place,
                        fill,
                        0.0,
                        opacity,
                        &[],
                    );
                }
            }
            PathTopology::Convex | PathTopology::Complex => {
                // A multi-ring `Convex` path is not convex as a whole; the
                // even-odd stencil path is the correct fallback.
                if has_fill {
                    self.fill_path_complex_placed(subpaths, place, fill, opacity);
                }
                if has_stroke {
                    self.stroke_path_placed(
                        subpaths,
                        topology,
                        place,
                        stroke,
                        stroke_width,
                        opacity,
                        dash,
                    );
                } else if has_fill {
                    self.stroke_path_placed(
                        subpaths,
                        topology,
                        place,
                        fill,
                        0.0,
                        opacity,
                        &[],
                    );
                }
            }
        }
    }

    // Send the frame to the GPU.

    pub fn flush_and_render(
        &mut self,
        view: &wgpu::TextureView, // Required to bind the hardware stencil attachment
        output_ledger: &mut Vec<TextConfig>,
    ) {
        // Upload the collected shape data to the GPU. Buffers persist across
        // frames and are rewritten in place unless a frame needs more room.
        {
            let Self {
                device,
                queue,
                shared,
                circles,
                rects,
                lines,
                gradient_rects,
                ..
            } = self;
            let layout = &shared.instance_bind_group_layout;
            circles.upload(device, queue, layout, "Circle Instance Group 1");
            rects.upload(device, queue, layout, "Rect Instance Group 1");
            lines.upload(device, queue, layout, "Line Instance Group 1");
            gradient_rects.upload(
                device,
                queue,
                layout,
                "Gradient Rect Instance Group 1",
            );
        }

        // Shared buffer allocation for both standard polygons and complex path geometry
        self.polygon_vertices.upload(&self.device, &self.queue);
        self.polygon_indices.upload(&self.device, &self.queue);

        if !self.path_args.is_empty() {
            let mut recreated = self.path_bind_group.is_none();
            recreated |= self.path_points.upload(&self.device, &self.queue);
            recreated |= self.path_styles.upload(&self.device, &self.queue);
            recreated |= self.path_args.upload(&self.device, &self.queue);
            recreated |= self.path_dash.upload(&self.device, &self.queue);
            if recreated {
                self.path_bind_group = Some(self.device.create_bind_group(
                    &wgpu::BindGroupDescriptor {
                        label: Some("Path Bind Group 1"),
                        layout: &self.shared.path_bind_group_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::Buffer(
                                    self.path_points.buffer.as_entire_buffer_binding(),
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::Buffer(
                                    self.path_styles.buffer.as_entire_buffer_binding(),
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::Buffer(
                                    self.path_args.buffer.as_entire_buffer_binding(),
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 3,
                                resource: wgpu::BindingResource::Buffer(
                                    self.path_dash.buffer.as_entire_buffer_binding(),
                                ),
                            },
                        ],
                    },
                ));
            }
        }

        // Main descriptor incorporating the mandatory stencil target attachment
        let render_pass_desc = wgpu::RenderPassDescriptor {
            label: Some("Main Render Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            // Binds depth_stencil and clears the stencil buffer to 0 at the start of the frame
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth_stencil_view,
                depth_ops: None,
                stencil_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0),
                    store: wgpu::StoreOp::Store,
                }),
            }),
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        };

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Render Encoder"),
            });

        // Draw the collected batches, updating the scissor only when it changes.
        {
            let mut pass = encoder.begin_render_pass(&render_pass_desc);

            // Bind global environment once for the entire pass
            pass.set_bind_group(0, &self.global_bind_group, &[]);

            // Last scissor rectangle sent to the GPU.
            let mut active_scissor: Option<(u32, u32, u32, u32)> = None;

            for (batch, scissor) in &self.batches {
                if *scissor != active_scissor {
                    if let Some((x, y, w, h)) = scissor {
                        pass.set_scissor_rect(*x, *y, *w, *h);
                    } else {
                        // Restore to full-screen viewport when no clipping is active
                        pass.set_scissor_rect(0, 0, self.physical_width, self.physical_height);
                    }
                    active_scissor = *scissor;
                }

                match batch {
                    DrawBatch::Circle { start, count } => {
                        pass.set_pipeline(&self.shared.circle_pipeline);
                        pass.set_bind_group(1, &self.circles.bind_group, &[]);
                        pass.draw(0..4, *start..(*start + *count));
                    }
                    DrawBatch::Rect { start, count } => {
                        pass.set_pipeline(&self.shared.rect_pipeline);
                        pass.set_bind_group(1, &self.rects.bind_group, &[]);
                        pass.draw(0..4, *start..(*start + *count));
                    }
                    DrawBatch::Line { start, count } => {
                        pass.set_pipeline(&self.shared.line_pipeline);
                        pass.set_bind_group(1, &self.lines.bind_group, &[]);
                        pass.draw(0..4, *start..(*start + *count));
                    }
                    DrawBatch::GradientRect { start, count } => {
                        pass.set_pipeline(&self.shared.gradient_rect_pipeline);
                        pass.set_bind_group(1, &self.gradient_rects.bind_group, &[]);
                        pass.draw(0..4, *start..(*start + *count));
                    }
                    DrawBatch::Polygon {
                        index_start,
                        index_count,
                    } => {
                        pass.set_pipeline(&self.shared.polygon_pipeline);
                        // Polygon does not rely on Group 1 instance storage
                        pass.set_vertex_buffer(0, self.polygon_vertices.buffer.slice(..));
                        pass.set_index_buffer(
                            self.polygon_indices.buffer.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        pass.draw_indexed(*index_start..(*index_start + *index_count), 0, 0..1);
                    }
                    DrawBatch::PathSimple {
                        path_start,
                        path_count,
                        point_count,
                    } => {
                        if let Some(global_path_bg) = &self.path_bind_group {
                            pass.set_pipeline(&self.shared.path_simple_pipeline);
                            pass.set_bind_group(1, global_path_bg, &[]);

                            let virtual_vertex_count = (*point_count - 1) * 6;
                            pass.draw(
                                0..virtual_vertex_count,
                                *path_start..(*path_start + *path_count),
                            );
                        }
                    }
                    // COMPONENT 1: Stencil Pass - Carves the winding topology into the stencil target
                    DrawBatch::PathComplexStencil {
                        index_start,
                        index_count,
                    } => {
                        pass.set_pipeline(&self.shared.complex_stencil_pipeline);
                        pass.set_vertex_buffer(0, self.polygon_vertices.buffer.slice(..));
                        pass.set_index_buffer(
                            self.polygon_indices.buffer.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        pass.set_stencil_reference(0); // Sets baseline comparison reference
                        pass.draw_indexed(*index_start..(*index_start + *index_count), 0, 0..1);
                    }
                    // COMPONENT 2: Cover Pass - Fills pixels matching the mask, resetting the stencil to 0 inline
                    DrawBatch::PathComplexCover {
                        index_start,
                        index_count,
                    } => {
                        pass.set_pipeline(&self.shared.complex_cover_pipeline);
                        pass.set_vertex_buffer(0, self.polygon_vertices.buffer.slice(..));
                        pass.set_index_buffer(
                            self.polygon_indices.buffer.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        pass.set_stencil_reference(0);
                        pass.draw_indexed(*index_start..(*index_start + *index_count), 0, 0..1);
                    }
                }
            }
        }

        // Submit operational command buffer stream to the GPU graphics queue
        self.queue.submit(Some(encoder.finish()));

        // Offload UI text configurations for external composition passes
        output_ledger.clear();
        output_ledger.append(&mut self.collected_texts);

        // Reset temporary buffers and batch lists for the next rendering cycle
        self.reset();
    }
}

impl RenderBackend for WgpuBackend {
    fn begin_group(&mut self, group: &Group<'_>) {
        self.scissor_stack.push(self.current_scissor);
        let Some(rect) = group.clip else {
            return;
        };

        // Convert virtual logical coordinates into physical pixels
        let physical_x = ((rect.x as f32) * self.scale_factor).max(0.0) as u32;
        let physical_y = ((rect.y as f32) * self.scale_factor).max(0.0) as u32;
        let physical_w = ((rect.width as f32) * self.scale_factor).max(0.0) as u32;
        let physical_h = ((rect.height as f32) * self.scale_factor).max(0.0) as u32;

        // Clamp tightly to the safe physical boundaries to prevent WGPU panic/crashes
        let x = physical_x.min(self.physical_width);
        let y = physical_y.min(self.physical_height);
        let w = physical_w.min(self.physical_width.saturating_sub(x));
        let h = physical_h.min(self.physical_height.saturating_sub(y));

        self.current_scissor = Some(if w == 0 || h == 0 {
            (0, 0, 0, 0)
        } else {
            (x, y, w, h)
        });
    }

    fn end_group(&mut self) {
        // Restore the scissor of the enclosing scope (or the full viewport).
        self.current_scissor = self.scissor_stack.pop().flatten();
    }

    fn draw_shape_run(&mut self, run: &ShapeRun<'_>) {
        if run.items.is_empty() {
            return;
        }
        match run.template {
            // One instance per copy; all copies in the run share a paint, so
            // they are collected into a single merged draw call.
            ShapeTemplate::Circle => {
                let fill = run.fill.rgba();
                let stroke = run.stroke.rgba();
                let fill_a = fill[3] * run.opacity;
                let stroke_a = stroke[3];
                for item in run.items {
                    self.circles.push(GpuPoint {
                        x: item.x,
                        y: item.y,
                        fill_r: fill[0],
                        fill_g: fill[1],
                        fill_b: fill[2],
                        fill_a,
                        stroke_r: stroke[0],
                        stroke_g: stroke[1],
                        stroke_b: stroke[2],
                        stroke_a,
                        radius: item.scale,
                        stroke_width: run.stroke_width,
                    });
                }
                self.push_batch(BatchType::Circle, run.items.len() as u32);
            }
            ShapeTemplate::Path {
                subpaths, topology, ..
            } => {
                for item in run.items {
                    let item = *item;
                    let place = move |x: Precision, y: Precision| item.place(x, y);
                    self.emit_path(
                        subpaths,
                        topology,
                        &place,
                        run.fill,
                        run.stroke,
                        run.stroke_width,
                        run.opacity,
                        &[],
                    );
                }
            }
        }
    }

    fn draw_rect(&mut self, config: RectConfig) {
        let fill = config.fill.rgba();
        let stroke = config.stroke.rgba();
        self.rects.push(GpuRect {
            x: config.x,
            y: config.y,
            width: config.width,
            height: config.height,
            fill_r: fill[0],
            fill_g: fill[1],
            fill_b: fill[2],
            fill_a: fill[3] * config.opacity,
            stroke_r: stroke[0],
            stroke_g: stroke[1],
            stroke_b: stroke[2],
            stroke_a: stroke[3],
            stroke_width: config.stroke_width,
            corner_radius: 0.0,
        });
        self.push_batch(BatchType::Rect, 1);
    }

    fn draw_rect_run(&mut self, run: &crate::core::layer::RectRun<'_>) {
        if run.items.is_empty() {
            return;
        }
        let fill = run.fill.rgba();
        let stroke = run.stroke.rgba();
        let fill_a = fill[3] * run.opacity;
        let stroke_a = stroke[3];
        for item in run.items {
            self.rects.push(GpuRect {
                x: item.x,
                y: item.y,
                width: item.width,
                height: item.height,
                fill_r: fill[0],
                fill_g: fill[1],
                fill_b: fill[2],
                fill_a,
                stroke_r: stroke[0],
                stroke_g: stroke[1],
                stroke_b: stroke[2],
                stroke_a,
                stroke_width: run.stroke_width,
                corner_radius: 0.0,
            });
        }
        self.push_batch(BatchType::Rect, run.items.len() as u32);
    }

    fn draw_line(&mut self, config: LineConfig) {
        let color = config.color.rgba();
        self.lines.push(GpuLine {
            x1: config.x1,
            y1: config.y1,
            x2: config.x2,
            y2: config.y2,
            r: color[0],
            g: color[1],
            b: color[2],
            a: color[3] * config.opacity,
            width: config.width,
            _pad1: 0.0,
            _pad2: 0.0,
            _pad3: 0.0,
        });
        self.push_batch(BatchType::Line, 1);
    }

    /// Draws an axis-aligned rectangle filled with a linear gradient.
    fn draw_gradient_rect(&mut self, config: GradientRectConfig) {
        if config.stops.is_empty() {
            return;
        }

        if config.stops.len() == 1 {
            let start_rgba = config.stops[0].1.rgba();
            self.gradient_rects.push(GpuGradientRect {
                x: config.x,
                y: config.y,
                width: config.width,
                height: config.height,
                start_r: start_rgba[0],
                start_g: start_rgba[1],
                start_b: start_rgba[2],
                start_a: start_rgba[3],
                end_r: start_rgba[0],
                end_g: start_rgba[1],
                end_b: start_rgba[2],
                end_a: start_rgba[3],
                angle: 0.0,
                opacity: 1.0,
            });
            self.push_batch(BatchType::GradientRect, 1);
            return;
        }

        let mut count = 0;
        for window in config.stops.windows(2) {
            let (offset1, color1) = &window[0];
            let (offset2, color2) = &window[1];

            let (sub_x, sub_y, sub_width, sub_height) = if config.is_vertical {
                (
                    config.x,
                    config.y + offset1 * config.height,
                    config.width,
                    (offset2 - offset1) * config.height,
                )
            } else {
                (
                    config.x + offset1 * config.width,
                    config.y,
                    (offset2 - offset1) * config.width,
                    config.height,
                )
            };

            let start_rgba = color1.rgba();
            let end_rgba = color2.rgba();

            self.gradient_rects.push(GpuGradientRect {
                x: sub_x,
                y: sub_y,
                width: sub_width,
                height: sub_height,
                start_r: start_rgba[0],
                start_g: start_rgba[1],
                start_b: start_rgba[2],
                start_a: start_rgba[3],
                end_r: end_rgba[0],
                end_g: end_rgba[1],
                end_b: end_rgba[2],
                end_a: end_rgba[3],
                angle: if config.is_vertical {
                    std::f32::consts::FRAC_PI_2
                } else {
                    0.0
                },
                opacity: 1.0,
            });
            count += 1;
        }

        self.push_batch(BatchType::GradientRect, count);
    }

    /// Dispatches a path to the stroke, convex-fill or stencil-then-cover
    /// pipeline according to its topology.
    fn draw_path(&mut self, config: PathConfig) {
        let place = |x: Precision, y: Precision| (x, y);
        self.emit_path(
            &config.subpaths,
            config.topology,
            &place,
            config.fill,
            config.stroke,
            config.stroke_width,
            config.opacity,
            &config.dash,
        );
    }

    fn draw_text(&mut self, config: TextConfig) -> Result<(), ChartonError> {
        self.collected_texts.push(config);
        Ok(())
    }
}
