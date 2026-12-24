//! Draws chart shapes with the GPU and collects text for the caller.
//!
//! Geometry is staged in flat arrays and uploaded to persistent GPU buffers.
//! Shader, layouts and pipelines live in `GpuShared`, so a retained renderer
//! builds them once. The vertex stage reads each instance and passes only the
//! values the fragment stage needs as flat varyings.

use crate::Precision;
use crate::core::layer::{
    GradientRectConfig, LineConfig, PathConfig, PathTopology, RectConfig, RenderBackend, ShapeId,
    ShapeRun, ShapeTemplate, TextConfig,
};
use crate::core::semantic::Group;
use crate::error::ChartonError;
use crate::visual::color::SingleColor;
use bytemuck::{Pod, Zeroable};
use std::sync::Arc;
use wgpu::util::DeviceExt;

/// Stencil state for pipelines that do not use the stencil buffer.
const NO_STENCIL: wgpu::StencilState = wgpu::StencilState {
    front: wgpu::StencilFaceState::IGNORE,
    back: wgpu::StencilFaceState::IGNORE,
    read_mask: 0,
    write_mask: 0,
};

/// Depth and stencil state shared by every pipeline.
///
/// Drawing order determines what is on top, so depth testing is off. The
/// stencil buffer is used only by paths with holes.
const fn depth_stencil(stencil: wgpu::StencilState) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: wgpu::TextureFormat::Depth24PlusStencil8,
        depth_write_enabled: Some(false),
        depth_compare: Some(wgpu::CompareFunction::Always),
        stencil,
        bias: wgpu::DepthBiasState::default(),
    }
}

// Data layouts that match the shader.

/// One shared paint record for the frame's style table.
///
/// Colours are packed as RGBA8, which is the precision of the render target, and
/// the fill/stroke widths are shared by every instance that references the
/// style. Geometry instances therefore carry only a small style index instead of
/// repeating a full paint record per copy.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable, PartialEq, Eq)]
pub struct GpuStyle {
    pub fill: u32,
    pub stroke: u32,
    pub stroke_width: u32,
    /// Optional geometry offset: the template boundary base used by the
    /// instanced path pipeline (zero for primitives that do not need one).
    pub aux: u32,
}

impl GpuStyle {
    fn stroke_width(self) -> f32 {
        f32::from_bits(self.stroke_width)
    }

    fn is_fill_only(self) -> bool {
        self.stroke_width() <= 0.0 || (self.stroke >> 24) == 0
    }
}

fn pack_rgba(rgba: [f32; 4]) -> u32 {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    channel(rgba[0]) | (channel(rgba[1]) << 8) | (channel(rgba[2]) << 16) | (channel(rgba[3]) << 24)
}

fn make_style(
    fill: SingleColor,
    stroke: SingleColor,
    stroke_width: Precision,
    opacity: Precision,
) -> GpuStyle {
    let fill = fill.rgba();
    let stroke = stroke.rgba();
    GpuStyle {
        fill: pack_rgba([fill[0], fill[1], fill[2], fill[3] * opacity]),
        stroke: pack_rgba([stroke[0], stroke[1], stroke[2], stroke[3] * opacity]),
        stroke_width: stroke_width.to_bits(),
        aux: 0,
    }
}

/// One circle's or template copy's data, matching `PointData` in the shader.
///
/// `radius` is the uniform scale of the shape template. `aux` is the offset of
/// the copy's boundary points when the copy is drawn by the instanced path
/// pipeline; circles leave it at zero.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct GpuPoint {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub style: u32,
}

/// One rectangle's data, matching `RectData` in the shader.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct GpuRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub style: u32,
}

/// One line's data, matching `LineData` in the shader.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct GpuLine {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub style: u32,
}

/// One vertex of a unit template mesh, matching the mesh vertex layout.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct MeshVertex {
    pub position: [f32; 2],
}

impl MeshVertex {
    const DESC: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[wgpu::VertexAttribute {
            offset: 0,
            shader_location: 0,
            format: wgpu::VertexFormat::Float32x2,
        }],
    };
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
    Circle {
        start: u32,
        count: u32,
        fill_only: bool,
    },
    Rect {
        start: u32,
        count: u32,
        fill_only: bool,
    },
    Line {
        start: u32,
        count: u32,
    },
    Mesh {
        instance_start: u32,
        instance_count: u32,
        index_start: u32,
        index_count: u32,
    },
    ShapeStroke {
        instance_start: u32,
        instance_count: u32,
        segment_count: u32,
    },
    Polygon {
        index_start: u32,
        index_count: u32,
    },
    GradientRect {
        start: u32,
        count: u32,
    },
    PathSimple {
        path_start: u32,
        path_count: u32,
        point_count: u32,
    },
    PathComplexStencil {
        index_start: u32,
        index_count: u32,
    },
    PathComplexCover {
        index_start: u32,
        index_count: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchType {
    Circle(bool),
    Rect(bool),
    Line,
    Polygon,
    GradientRect,
    PathComplexStencil,
    PathComplexCover,
}

/// Device-independent state shared by every frame: layouts and pipelines.
/// Building these is the expensive part of `WgpuBackend::new`, so callers that
/// own the device keep one and reuse it.
pub(crate) struct GpuShared {
    global_bind_group_layout: wgpu::BindGroupLayout,
    /// Single-buffer layout for gradient rectangles.
    instance_bind_group_layout: wgpu::BindGroupLayout,
    /// Instance buffer plus the shared style table.
    styled_instance_bind_group_layout: wgpu::BindGroupLayout,
    /// Instance buffer, style table and template boundary points.
    instanced_path_bind_group_layout: wgpu::BindGroupLayout,
    path_bind_group_layout: wgpu::BindGroupLayout,

    circle_fill_pipeline: wgpu::RenderPipeline,
    circle_pipeline: wgpu::RenderPipeline,
    rect_fill_pipeline: wgpu::RenderPipeline,
    rect_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    mesh_pipeline: wgpu::RenderPipeline,
    path_instanced_pipeline: wgpu::RenderPipeline,
    polygon_pipeline: wgpu::RenderPipeline,
    gradient_rect_pipeline: wgpu::RenderPipeline,
    path_simple_pipeline: wgpu::RenderPipeline,
    complex_stencil_pipeline: wgpu::RenderPipeline,
    complex_cover_pipeline: wgpu::RenderPipeline,
}

impl GpuShared {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("chart.wgsl"));

        // Group 0 holds screen settings; group 1 holds shape data.
        let global_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Screen settings layout"),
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

        let storage_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };

        // Gradient rectangles keep their own plain instance layout.
        let instance_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Instance layout"),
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

        // Shapes and lines reference the shared style table at binding 1.
        let styled_instance_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Styled instance layout"),
                entries: &[storage_entry(0), storage_entry(1)],
            });

        // Instanced template strokes also read the frame's boundary points.
        let instanced_path_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Instanced path layout"),
                entries: &[storage_entry(0), storage_entry(1), storage_entry(2)],
            });

        // Explicit paths: points, styles, arguments and the dash pattern.
        let path_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Path layout"),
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

        let styled_groups = [
            &global_bind_group_layout,
            &styled_instance_bind_group_layout,
        ];
        let plain_groups = [&global_bind_group_layout, &instance_bind_group_layout];

        let circle_fill_pipeline = Self::create_pipeline_entries(
            device,
            &shader,
            "Circle fill",
            "circle_fill_vs",
            "circle_fill_fs",
            &styled_groups,
            &[],
            wgpu::PrimitiveTopology::TriangleStrip,
        );
        let circle_pipeline = Self::create_pipeline(
            device,
            &shader,
            "Circle",
            "circle",
            &styled_groups,
            &[],
            wgpu::PrimitiveTopology::TriangleStrip,
        );
        let line_pipeline = Self::create_pipeline(
            device,
            &shader,
            "Line",
            "line",
            &styled_groups,
            &[],
            wgpu::PrimitiveTopology::TriangleStrip,
        );
        let rect_fill_pipeline = Self::create_pipeline_entries(
            device,
            &shader,
            "Rect fill",
            "rect_fill_vs",
            "rect_fill_fs",
            &styled_groups,
            &[],
            wgpu::PrimitiveTopology::TriangleStrip,
        );
        let rect_pipeline = Self::create_pipeline(
            device,
            &shader,
            "Rect",
            "rect",
            &styled_groups,
            &[],
            wgpu::PrimitiveTopology::TriangleStrip,
        );
        let mesh_pipeline = Self::create_pipeline_entries(
            device,
            &shader,
            "Template mesh",
            "mesh_vs",
            "mesh_fs",
            &styled_groups,
            &[Some(MeshVertex::DESC)],
            wgpu::PrimitiveTopology::TriangleList,
        );
        let path_instanced_pipeline = Self::create_pipeline_entries(
            device,
            &shader,
            "Instanced path",
            "path_instanced_vs",
            "path_instanced_fs",
            &[&global_bind_group_layout, &instanced_path_bind_group_layout],
            &[],
            wgpu::PrimitiveTopology::TriangleList,
        );
        // Polygons come from a vertex buffer and need only the screen group.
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
            &plain_groups,
            &[],
            wgpu::PrimitiveTopology::TriangleStrip,
        );

        let path_simple_pipeline = Self::create_pipeline(
            device,
            &shader,
            "Path Hardware Extrusion",
            "path_simple",
            &[&global_bind_group_layout, &path_bind_group_layout],
            &[],
            wgpu::PrimitiveTopology::TriangleList,
        );

        let complex_path_pipeline_layout =
            GpuShared::pipeline_layout(device, "Complex path layout", &[&global_bind_group_layout]);

        // Stencil pass: invert coverage for each ring, with no colour output.
        let complex_stencil_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Complex path stencil pipeline"),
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
                        write_mask: wgpu::ColorWrites::empty(),
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    ..Default::default()
                },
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

        // Cover pass: paint where the stencil is non-zero, then clear it.
        let complex_cover_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Complex path cover pipeline"),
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
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    ..Default::default()
                },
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
            styled_instance_bind_group_layout,
            instanced_path_bind_group_layout,
            path_bind_group_layout,
            circle_fill_pipeline,
            circle_pipeline,
            rect_fill_pipeline,
            rect_pipeline,
            line_pipeline,
            mesh_pipeline,
            path_instanced_pipeline,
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

    /// Builds one render pipeline with the shared blend and depth/stencil setup.
    /// The two passes for paths with holes are built separately because they
    /// use different stencil settings.
    fn create_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        label: &str,
        entry: &str,
        bind_group_layouts: &[&wgpu::BindGroupLayout],
        vertex_buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
        topology: wgpu::PrimitiveTopology,
    ) -> wgpu::RenderPipeline {
        let vs = format!("{entry}_vs");
        let fs = format!("{entry}_fs");
        Self::create_pipeline_entries(
            device,
            shader,
            label,
            &vs,
            &fs,
            bind_group_layouts,
            vertex_buffers,
            topology,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn create_pipeline_entries(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        label: &str,
        vs: &str,
        fs: &str,
        bind_group_layouts: &[&wgpu::BindGroupLayout],
        vertex_buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
        topology: wgpu::PrimitiveTopology,
    ) -> wgpu::RenderPipeline {
        let pipeline_layout = Self::pipeline_layout(device, label, bind_group_layouts);

        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(vs),
                buffers: vertex_buffers,
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(fs),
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

/// A CPU staging array plus a GPU buffer that grows to fit it.
///
/// The CPU vector keeps its capacity between frames and the GPU buffer is
/// rewritten in place with `queue.write_buffer`, reallocating only when a frame
/// needs more room than any previous frame.
struct GrowBuffer<T: Pod> {
    data: Vec<T>,
    buffer: wgpu::Buffer,
    capacity: usize,
    usage: wgpu::BufferUsages,
    /// True when the CPU vector changed since the last upload.
    dirty: bool,
}

impl<T: Pod> GrowBuffer<T> {
    fn new(device: &wgpu::Device, label: &str, usage: wgpu::BufferUsages) -> Self {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        // Storage bindings cannot be empty, so every buffer starts with one
        // zero element.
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
            dirty: false,
        }
    }

    fn push(&mut self, value: T) {
        self.data.push(value);
        self.dirty = true;
    }

    fn extend<I: IntoIterator<Item = T>>(&mut self, values: I) {
        self.data.extend(values);
        self.dirty = true;
    }

    const fn len(&self) -> usize {
        self.data.len()
    }

    const fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    fn clear(&mut self) {
        if !self.data.is_empty() {
            self.data.clear();
            self.dirty = true;
        }
    }

    /// Sends the staged data to the GPU when it changed. Returns whether the GPU
    /// buffer had to be reallocated, so bind groups can be rebuilt only when
    /// needed.
    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        if self.data.is_empty() {
            self.dirty = false;
            return false;
        }
        if !self.dirty {
            return false;
        }
        self.dirty = false;
        if self.data.len() > self.capacity {
            let capacity = self
                .data
                .len()
                .next_power_of_two()
                .max(self.capacity.saturating_mul(2));
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Chart data buffer"),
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

fn styled_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    instances: &wgpu::Buffer,
    styles: &wgpu::Buffer,
    label: &str,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(instances.as_entire_buffer_binding()),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Buffer(styles.as_entire_buffer_binding()),
            },
        ],
    })
}

fn instanced_path_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    instances: &wgpu::Buffer,
    styles: &wgpu::Buffer,
    points: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Instanced path storage"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(instances.as_entire_buffer_binding()),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Buffer(styles.as_entire_buffer_binding()),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Buffer(points.as_entire_buffer_binding()),
            },
        ],
    })
}

fn path_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    points: &wgpu::Buffer,
    styles: &wgpu::Buffer,
    args: &wgpu::Buffer,
    dash: &wgpu::Buffer,
) -> wgpu::BindGroup {
    let entries = [points, styles, args, dash];
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Path storage"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(entries[0].as_entire_buffer_binding()),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Buffer(entries[1].as_entire_buffer_binding()),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Buffer(entries[2].as_entire_buffer_binding()),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Buffer(entries[3].as_entire_buffer_binding()),
            },
        ],
    })
}

/// One kind of instance data with a plain single-buffer bind group.
struct InstanceBatch<T: Pod> {
    buffer: GrowBuffer<T>,
    bind_group: wgpu::BindGroup,
}

impl<T: Pod> InstanceBatch<T> {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, label: &str) -> Self {
        let buffer = GrowBuffer::new(device, label, wgpu::BufferUsages::STORAGE);
        let bind_group = storage_bind_group(device, layout, &buffer.buffer, label);
        Self { buffer, bind_group }
    }

    fn push(&mut self, value: T) {
        self.buffer.push(value);
    }

    const fn len(&self) -> usize {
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

/// Instance data that shares the frame's style table.
struct StyledInstanceBatch<T: Pod> {
    buffer: GrowBuffer<T>,
    bind_group: wgpu::BindGroup,
}

impl<T: Pod> StyledInstanceBatch<T> {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        styles: &wgpu::Buffer,
        label: &str,
    ) -> Self {
        let buffer = GrowBuffer::new(device, label, wgpu::BufferUsages::STORAGE);
        let bind_group = styled_bind_group(device, layout, &buffer.buffer, styles, label);
        Self { buffer, bind_group }
    }

    fn push(&mut self, value: T) {
        self.buffer.push(value);
    }

    const fn len(&self) -> usize {
        self.buffer.len()
    }

    fn clear(&mut self) {
        self.buffer.clear();
    }
}

/// One prepared unit template shared by every copy in a shape run.
#[derive(Copy, Clone, Debug)]
struct TemplateRecord {
    index_start: u32,
    index_count: u32,
    boundary_base: u32,
    segment_count: u32,
}

struct TemplateEntry {
    id: ShapeId,
    record: TemplateRecord,
}

pub struct WgpuBackend {
    device: wgpu::Device,
    queue: wgpu::Queue,
    shared: Arc<GpuShared>,

    // Screen settings. The bind group keeps the uniform buffer alive.
    _uniform_buffer: wgpu::Buffer,
    global_bind_group: wgpu::BindGroup,

    // Instance storage. Shapes, rectangles and lines reference the frame's
    // style table; gradient rectangles keep a plain single-buffer record.
    shapes: StyledInstanceBatch<GpuPoint>,
    rects: StyledInstanceBatch<GpuRect>,
    lines: StyledInstanceBatch<GpuLine>,
    gradient_rects: InstanceBatch<GpuGradientRect>,
    styles: GrowBuffer<GpuStyle>,
    last_style: Option<(GpuStyle, u32)>,

    // Template meshes and boundary paths for instanced Path shape runs. These
    // buffers persist across frames; a new template is appended once per id.
    mesh_vertices: GrowBuffer<MeshVertex>,
    mesh_indices: GrowBuffer<u32>,
    shape_path_points: GrowBuffer<GpuPathPoint>,
    shape_templates: Vec<TemplateEntry>,
    path_instanced_bind_group: Option<wgpu::BindGroup>,

    // Polygon geometry.
    polygon_vertices: GrowBuffer<PathVertex>,
    /// Indices are 32-bit because a layer can exceed 65,535 vertices.
    polygon_indices: GrowBuffer<u32>,

    // Path storage. A path is an argument record referring to a range of
    // points and one style record.
    path_points: GrowBuffer<GpuPathPoint>,
    path_styles: GrowBuffer<GpuPathStyle>,
    path_args: GrowBuffer<GpuPathArgs>,
    /// Flattened dash patterns shared by all paths in the frame. Each path
    /// references a slice via `GpuPathStyle::dash_start` / `dash_len`.
    path_dash: GrowBuffer<f32>,
    path_bind_group: Option<wgpu::BindGroup>,

    /// Text calls deferred until the caller composites them.
    pub(crate) collected_texts: Vec<TextConfig>,
    // Draw batches with the clip rectangle active when each was recorded.
    #[allow(clippy::type_complexity)]
    batches: Vec<(DrawBatch, Option<(u32, u32, u32, u32)>)>,
    /// Current clip rectangle in pixels.
    current_scissor: Option<(u32, u32, u32, u32)>,
    /// Clip rectangles saved by enclosing groups.
    scissor_stack: Vec<Option<(u32, u32, u32, u32)>>,
    /// Target width in device pixels.
    physical_width: u32,
    /// Target height in device pixels.
    physical_height: u32,
    scale_factor: f32,

    // Stencil attachment for paths with holes.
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
            label: Some("Screen uniforms"),
            contents: bytemuck::cast_slice(&[uniforms]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let global_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Screen settings"),
            layout: &shared.global_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(uniform_buffer.as_entire_buffer_binding()),
            }],
        });

        let styles = GrowBuffer::new(&device, "Styles", wgpu::BufferUsages::STORAGE);
        let shapes = StyledInstanceBatch::new(
            &device,
            &shared.styled_instance_bind_group_layout,
            &styles.buffer,
            "Shapes",
        );
        let rects = StyledInstanceBatch::new(
            &device,
            &shared.styled_instance_bind_group_layout,
            &styles.buffer,
            "Rects",
        );
        let lines = StyledInstanceBatch::new(
            &device,
            &shared.styled_instance_bind_group_layout,
            &styles.buffer,
            "Lines",
        );
        let gradient_rects = InstanceBatch::new(
            &device,
            &shared.instance_bind_group_layout,
            "Gradient rects",
        );
        let mesh_vertices = GrowBuffer::new(
            &device,
            "Template mesh vertices",
            wgpu::BufferUsages::VERTEX,
        );
        let mesh_indices =
            GrowBuffer::new(&device, "Template mesh indices", wgpu::BufferUsages::INDEX);
        let shape_path_points = GrowBuffer::new(
            &device,
            "Template boundary points",
            wgpu::BufferUsages::STORAGE,
        );

        let polygon_vertices =
            GrowBuffer::new(&device, "Polygon vertices", wgpu::BufferUsages::VERTEX);
        let polygon_indices =
            GrowBuffer::new(&device, "Polygon indices", wgpu::BufferUsages::INDEX);

        let path_points = GrowBuffer::new(&device, "Path points", wgpu::BufferUsages::STORAGE);
        let path_styles = GrowBuffer::new(&device, "Path styles", wgpu::BufferUsages::STORAGE);
        let path_args = GrowBuffer::new(&device, "Path arguments", wgpu::BufferUsages::STORAGE);
        let path_dash = GrowBuffer::new(&device, "Path dashes", wgpu::BufferUsages::STORAGE);

        let physical_width = (screen_width as f32 * scale_factor).round() as u32;
        let physical_height = (screen_height as f32 * scale_factor).round() as u32;
        let depth_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Stencil texture"),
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
            shapes,
            rects,
            lines,
            gradient_rects,
            styles,
            last_style: None,
            mesh_vertices,
            mesh_indices,
            shape_path_points,
            shape_templates: Vec::new(),
            path_instanced_bind_group: None,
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

    /// Records a draw command, merging it into the previous batch when both
    /// use the same primitive, pipeline variant and clip.
    fn push_batch(&mut self, batch_type: BatchType, count: u32) {
        if count == 0 {
            return;
        }
        if self
            .batches
            .last()
            .is_some_and(|(_, scissor)| *scissor == self.current_scissor)
            && let Some((last_batch, _)) = self.batches.last_mut()
        {
            match (last_batch, batch_type) {
                (
                    DrawBatch::Circle {
                        count: c,
                        fill_only: last,
                        ..
                    },
                    BatchType::Circle(fill_only),
                ) if *last == fill_only => {
                    *c += count;
                    return;
                }
                (
                    DrawBatch::Rect {
                        count: c,
                        fill_only: last,
                        ..
                    },
                    BatchType::Rect(fill_only),
                ) if *last == fill_only => {
                    *c += count;
                    return;
                }
                (DrawBatch::Line { count: c, .. }, BatchType::Line)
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

        let new_batch = match batch_type {
            BatchType::Circle(fill_only) => DrawBatch::Circle {
                start: self.shapes.len() as u32 - count,
                count,
                fill_only,
            },
            BatchType::Rect(fill_only) => DrawBatch::Rect {
                start: self.rects.len() as u32 - count,
                count,
                fill_only,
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

    /// Pushes a paint record and returns its index in the frame's style table.
    fn push_style(&mut self, style: GpuStyle) -> u32 {
        if let Some((last, index)) = self.last_style
            && last == style
        {
            return index;
        }
        let index = self.styles.len() as u32;
        self.styles.push(style);
        self.last_style = Some((style, index));
        index
    }

    /// Returns the prepared template for `id`, building it once if needed.
    ///
    /// Only single-ring paths are triangulated here. Multi-ring paths keep the
    /// generic stencil fallback, because combining copies with holes would
    /// change overlap semantics.
    fn ensure_template(
        &mut self,
        id: ShapeId,
        subpaths: &[Vec<(Precision, Precision)>],
    ) -> Option<TemplateRecord> {
        if let Some(entry) = self.shape_templates.iter().find(|entry| entry.id == id) {
            return Some(entry.record);
        }
        if subpaths.len() != 1 {
            return None;
        }
        let ring = &subpaths[0];
        if ring.len() < 3 {
            return None;
        }
        let tris = crate::render::geometry::triangulate_ring(ring)?;
        if tris.is_empty() {
            return None;
        }

        let vertex_base = self.mesh_vertices.len() as u32;
        for &(x, y) in ring {
            self.mesh_vertices.push(MeshVertex { position: [x, y] });
        }
        let index_start = self.mesh_indices.len() as u32;
        for tri in &tris {
            self.mesh_indices.extend([
                vertex_base + tri[0],
                vertex_base + tri[1],
                vertex_base + tri[2],
            ]);
        }
        let index_count = (tris.len() * 3) as u32;

        let boundary_base = self.shape_path_points.len() as u32;
        for &(x, y) in ring {
            self.shape_path_points.push(GpuPathPoint { x, y, len: 0.0 });
        }
        let mut boundary_len = ring.len() as u32;
        if ring.first() != ring.last() {
            let (x, y) = ring[0];
            self.shape_path_points.push(GpuPathPoint { x, y, len: 0.0 });
            boundary_len += 1;
        }
        let record = TemplateRecord {
            index_start,
            index_count,
            boundary_base,
            segment_count: boundary_len - 1,
        };
        self.shape_templates.push(TemplateEntry { id, record });
        Some(record)
    }

    /// Records one stroked path, merging neighbouring paths with the same
    /// segment count into one instanced draw.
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

        self.shapes.clear();
        self.rects.clear();
        self.lines.clear();
        self.gradient_rects.clear();
        self.styles.clear();
        self.last_style = None;
        self.polygon_vertices.clear();
        self.polygon_indices.clear();
        self.path_points.clear();
        self.path_styles.clear();
        self.path_args.clear();
        self.path_dash.clear();

        self.collected_texts.clear();
    }

    /// Emits a stroked path. `place` maps template vertices into layer space.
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

            // The shader extrudes one quad per consecutive pair, so a closed
            // subpath repeats its first point at the end.
            let close_loop = PathConfig::stroke_closes(topology, points);

            let start_point_idx = self.path_points.len() as u32;
            let mut point_count = 0u32;

            // Dashes measure against cumulative arc length; solid strokes skip it.
            let mut arc_len = 0.0f32;
            let mut previous: Option<(f32, f32)> = None;
            for &(x, y) in points {
                let (x, y) = place(x, y);
                if has_dash && let Some((px, py)) = previous {
                    arc_len += ((x - px).powi(2) + (y - py).powi(2)).sqrt();
                }
                self.path_points.push(GpuPathPoint { x, y, len: arc_len });
                point_count += 1;
                previous = Some((x, y));
            }
            if close_loop {
                let (x, y) = place(points[0].0, points[0].1);
                if has_dash && let Some((px, py)) = previous {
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

    /// Appends the normalized SVG dash pattern and returns its slice; length
    /// zero means a solid stroke.
    fn push_dash_pattern(&mut self, dash: &[Precision]) -> (f32, f32) {
        let start = self.path_dash.len();
        for value in PathConfig::normalized_dash_iter(dash) {
            self.path_dash.push(value);
        }
        let len = self.path_dash.len() - start;
        (start as f32, len as f32)
    }

    /// Fills a concave or multi-ring path with stencil-then-cover.
    ///
    /// Each ring contributes a triangle fan to the stencil pass, which inverts
    /// coverage for a pixel each time it is drawn. The cover pass then paints
    /// the even-odd interior, so inner rings become holes.
    fn fill_path_complex_placed<P: Fn(Precision, Precision) -> (Precision, Precision)>(
        &mut self,
        subpaths: &[Vec<(Precision, Precision)>],
        place: &P,
        fill: SingleColor,
        opacity: Precision,
    ) {
        // A single ring that triangulates cleanly is drawn as an exact,
        // non-overlapping mesh. The stencil pass below remains the generic
        // fallback for multi-ring paths, holes and self-intersecting input.
        if subpaths.len() == 1 && subpaths[0].len() >= 3 {
            if let Some(tris) = crate::render::geometry::triangulate_ring(&subpaths[0])
                && !tris.is_empty()
            {
                let fill = fill.rgba();
                let color = [fill[0], fill[1], fill[2], fill[3] * opacity];
                let base_vertex = self.polygon_vertices.len() as u32;
                for &(x, y) in &subpaths[0] {
                    let (x, y) = place(x, y);
                    self.polygon_vertices.push(PathVertex {
                        position: [x, y],
                        color,
                        is_fill: 1.0,
                    });
                }
                for tri in &tris {
                    self.polygon_indices.extend([
                        base_vertex + tri[0],
                        base_vertex + tri[1],
                        base_vertex + tri[2],
                    ]);
                }
                self.push_batch(BatchType::Polygon, (tris.len() * 3) as u32);
                return;
            }
        }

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

        // Cover pass: paint the marked pixels.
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

    /// Emits a path's fill and stroke once with every vertex mapped by `place`.
    /// Both `draw_path` and `ShapeRun` copies use this path, so the geometry is
    /// identical and no intermediate placed copies are allocated.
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
                    self.stroke_path_placed(subpaths, topology, place, fill, 0.0, opacity, &[]);
                }
            }
            PathTopology::Convex | PathTopology::Complex => {
                // Multiple rings are not a convex shape as a whole.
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
                    self.stroke_path_placed(subpaths, topology, place, fill, 0.0, opacity, &[]);
                }
            }
        }
    }

    pub fn flush_and_render(
        &mut self,
        view: &wgpu::TextureView, // Required to bind the hardware stencil attachment
        output_ledger: &mut Vec<TextConfig>,
    ) {
        // Upload staged geometry. Buffers persist across frames and are
        // rewritten in place unless a frame needs more room.
        let styles_reallocated = self.styles.upload(&self.device, &self.queue);
        let shapes_realloc = self.shapes.buffer.upload(&self.device, &self.queue);
        let rects_realloc = self.rects.buffer.upload(&self.device, &self.queue);
        let lines_realloc = self.lines.buffer.upload(&self.device, &self.queue);
        {
            let Self {
                device,
                queue,
                shared,
                shapes,
                rects,
                lines,
                gradient_rects,
                styles,
                ..
            } = self;
            let layout = &shared.styled_instance_bind_group_layout;
            if shapes_realloc || styles_reallocated {
                shapes.bind_group = styled_bind_group(
                    device,
                    layout,
                    &shapes.buffer.buffer,
                    &styles.buffer,
                    "Shapes",
                );
            }
            if rects_realloc || styles_reallocated {
                rects.bind_group = styled_bind_group(
                    device,
                    layout,
                    &rects.buffer.buffer,
                    &styles.buffer,
                    "Rects",
                );
            }
            if lines_realloc || styles_reallocated {
                lines.bind_group = styled_bind_group(
                    device,
                    layout,
                    &lines.buffer.buffer,
                    &styles.buffer,
                    "Lines",
                );
            }
            gradient_rects.upload(
                device,
                queue,
                &shared.instance_bind_group_layout,
                "Gradient rects",
            );
        }

        self.polygon_vertices.upload(&self.device, &self.queue);
        self.polygon_indices.upload(&self.device, &self.queue);

        // Template buffers are persistent: upload only when a new template was
        // appended, and rebuild the bind group only if one had to grow.
        let templates_dirty =
            self.mesh_vertices.dirty || self.mesh_indices.dirty || self.shape_path_points.dirty;
        if templates_dirty {
            self.mesh_vertices.upload(&self.device, &self.queue);
            self.mesh_indices.upload(&self.device, &self.queue);
        }
        let points_realloc = self.shape_path_points.upload(&self.device, &self.queue);
        if shapes_realloc
            || styles_reallocated
            || points_realloc
            || self.path_instanced_bind_group.is_none()
        {
            if !self.shape_path_points.is_empty() && !self.shapes.buffer.is_empty() {
                self.path_instanced_bind_group = Some(instanced_path_bind_group(
                    &self.device,
                    &self.shared.instanced_path_bind_group_layout,
                    &self.shapes.buffer.buffer,
                    &self.styles.buffer,
                    &self.shape_path_points.buffer,
                ));
            }
        }

        if !self.path_args.is_empty() {
            let mut recreated = self.path_bind_group.is_none();
            recreated |= self.path_points.upload(&self.device, &self.queue);
            recreated |= self.path_styles.upload(&self.device, &self.queue);
            recreated |= self.path_args.upload(&self.device, &self.queue);
            recreated |= self.path_dash.upload(&self.device, &self.queue);
            if recreated {
                self.path_bind_group = Some(path_bind_group(
                    &self.device,
                    &self.shared.path_bind_group_layout,
                    &self.path_points.buffer,
                    &self.path_styles.buffer,
                    &self.path_args.buffer,
                    &self.path_dash.buffer,
                ));
            }
        }

        let render_pass_desc = wgpu::RenderPassDescriptor {
            label: Some("Chart render pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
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
                label: Some("Chart encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&render_pass_desc);
            pass.set_bind_group(0, &self.global_bind_group, &[]);

            let mut active_scissor: Option<(u32, u32, u32, u32)> = None;

            for (batch, scissor) in &self.batches {
                if *scissor != active_scissor {
                    if let Some((x, y, w, h)) = scissor {
                        pass.set_scissor_rect(*x, *y, *w, *h);
                    } else {
                        pass.set_scissor_rect(0, 0, self.physical_width, self.physical_height);
                    }
                    active_scissor = *scissor;
                }

                match batch {
                    DrawBatch::Circle {
                        start,
                        count,
                        fill_only,
                    } => {
                        pass.set_pipeline(if *fill_only {
                            &self.shared.circle_fill_pipeline
                        } else {
                            &self.shared.circle_pipeline
                        });
                        pass.set_bind_group(1, &self.shapes.bind_group, &[]);
                        pass.draw(0..4, *start..(*start + *count));
                    }
                    DrawBatch::Rect {
                        start,
                        count,
                        fill_only,
                    } => {
                        pass.set_pipeline(if *fill_only {
                            &self.shared.rect_fill_pipeline
                        } else {
                            &self.shared.rect_pipeline
                        });
                        pass.set_bind_group(1, &self.rects.bind_group, &[]);
                        pass.draw(0..4, *start..(*start + *count));
                    }
                    DrawBatch::Line { start, count } => {
                        pass.set_pipeline(&self.shared.line_pipeline);
                        pass.set_bind_group(1, &self.lines.bind_group, &[]);
                        pass.draw(0..4, *start..(*start + *count));
                    }
                    DrawBatch::Mesh {
                        instance_start,
                        instance_count,
                        index_start,
                        index_count,
                    } => {
                        pass.set_pipeline(&self.shared.mesh_pipeline);
                        pass.set_bind_group(1, &self.shapes.bind_group, &[]);
                        pass.set_vertex_buffer(0, self.mesh_vertices.buffer.slice(..));
                        pass.set_index_buffer(
                            self.mesh_indices.buffer.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        pass.draw_indexed(
                            *index_start..(*index_start + *index_count),
                            0,
                            *instance_start..(*instance_start + *instance_count),
                        );
                    }
                    DrawBatch::ShapeStroke {
                        instance_start,
                        instance_count,
                        segment_count,
                    } => {
                        if let Some(path_bg) = &self.path_instanced_bind_group {
                            pass.set_pipeline(&self.shared.path_instanced_pipeline);
                            pass.set_bind_group(1, path_bg, &[]);
                            pass.draw(
                                0..(*segment_count * 6),
                                *instance_start..(*instance_start + *instance_count),
                            );
                        }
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
                        pass.set_stencil_reference(0);
                        pass.draw_indexed(*index_start..(*index_start + *index_count), 0, 0..1);
                    }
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

        self.queue.submit(Some(encoder.finish()));

        output_ledger.clear();
        output_ledger.append(&mut self.collected_texts);

        self.reset();
    }
}

impl RenderBackend for WgpuBackend {
    fn begin_group(&mut self, group: &Group<'_>) {
        self.scissor_stack.push(self.current_scissor);
        let Some(rect) = group.clip else {
            return;
        };

        let physical_x = ((rect.x as f32) * self.scale_factor).max(0.0) as u32;
        let physical_y = ((rect.y as f32) * self.scale_factor).max(0.0) as u32;
        let physical_w = ((rect.width as f32) * self.scale_factor).max(0.0) as u32;
        let physical_h = ((rect.height as f32) * self.scale_factor).max(0.0) as u32;

        // Clamp to the target bounds.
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
        self.current_scissor = self.scissor_stack.pop().flatten();
    }

    fn draw_shape_run(&mut self, run: &ShapeRun<'_>) {
        if run.items.is_empty() {
            return;
        }
        match run.template {
            // One instance per copy; the run shares one paint and one draw call.
            ShapeTemplate::Circle => {
                let style = make_style(run.fill, run.stroke, run.stroke_width, run.opacity);
                let fill_only = style.is_fill_only();
                let style_idx = self.push_style(style);
                let start = self.shapes.len() as u32;
                for item in run.items {
                    self.shapes.push(GpuPoint {
                        x: item.x,
                        y: item.y,
                        radius: item.scale,
                        style: style_idx,
                    });
                }
                self.push_batch(BatchType::Circle(fill_only), run.items.len() as u32);
                let _ = start;
            }
            ShapeTemplate::Path {
                subpaths,
                topology,
                id,
            } => {
                // Any single-ring template is triangulated once and drawn as an
                // instanced mesh plus an instanced boundary stroke. Multi-ring
                // or untriangulable templates keep the exact per-copy emitter as
                // a fallback, so no backend-visible semantics change.
                if let Some(record) = self.ensure_template(id, subpaths) {
                    let mut style = make_style(run.fill, run.stroke, run.stroke_width, run.opacity);
                    style.aux = record.boundary_base;
                    let style_idx = self.push_style(style);
                    let instance_start = self.shapes.len() as u32;
                    for item in run.items {
                        self.shapes.push(GpuPoint {
                            x: item.x,
                            y: item.y,
                            radius: item.scale,
                            style: style_idx,
                        });
                    }
                    let instance_count = run.items.len() as u32;
                    let scissor = self.current_scissor;
                    self.batches.push((
                        DrawBatch::Mesh {
                            instance_start,
                            instance_count,
                            index_start: record.index_start,
                            index_count: record.index_count,
                        },
                        scissor,
                    ));
                    self.batches.push((
                        DrawBatch::ShapeStroke {
                            instance_start,
                            instance_count,
                            segment_count: record.segment_count,
                        },
                        scissor,
                    ));
                } else {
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
    }

    fn draw_rect(&mut self, config: RectConfig) {
        let style = make_style(
            config.fill,
            config.stroke,
            config.stroke_width,
            config.opacity,
        );
        let fill_only = style.is_fill_only();
        let style_idx = self.push_style(style);
        self.rects.push(GpuRect {
            x: config.x,
            y: config.y,
            width: config.width,
            height: config.height,
            style: style_idx,
        });
        self.push_batch(BatchType::Rect(fill_only), 1);
    }

    fn draw_rect_run(&mut self, run: &crate::core::layer::RectRun<'_>) {
        if run.items.is_empty() {
            return;
        }
        let style = make_style(run.fill, run.stroke, run.stroke_width, run.opacity);
        let fill_only = style.is_fill_only();
        let style_idx = self.push_style(style);
        for item in run.items {
            self.rects.push(GpuRect {
                x: item.x,
                y: item.y,
                width: item.width,
                height: item.height,
                style: style_idx,
            });
        }
        self.push_batch(BatchType::Rect(fill_only), run.items.len() as u32);
    }

    fn draw_line(&mut self, config: LineConfig) {
        let style = make_style(
            config.color,
            SingleColor::none(),
            config.width,
            config.opacity,
        );
        let style_idx = self.push_style(style);
        self.lines.push(GpuLine {
            x1: config.x1,
            y1: config.y1,
            x2: config.x2,
            y2: config.y2,
            style: style_idx,
        });
        self.push_batch(BatchType::Line, 1);
    }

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

    /// Chooses the stroke, convex-fill or stencil-then-cover path by topology.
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
