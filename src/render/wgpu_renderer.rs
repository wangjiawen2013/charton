#![cfg(all(feature = "wgpu", feature = "png", not(target_arch = "wasm32")))]

use crate::core::composite::LayeredChart;
use crate::core::conversion::IntoLayered;
use crate::core::layer::{RenderBackend, TextConfig};
use crate::error::ChartonError;
use crate::render::backend::raster::{RasterBackend, RasterPlan};
use crate::render::backend::wgpu::{GpuShared, WgpuBackend};
use std::cell::RefCell;
use std::sync::{Arc, OnceLock, mpsc};

/// The process-wide GPU device and shared pipeline set used by the paths where
/// Charton owns the device (`WgpuRenderer` and `Chart::save`).
///
/// Creating a wgpu device is far more expensive than drawing a frame, and
/// pipelines are immutable once built, so both are created once and reused.
pub(crate) struct GpuContext {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) shared: Arc<GpuShared>,
}

static GPU_CONTEXT: OnceLock<Result<GpuContext, String>> = OnceLock::new();

/// Returns the shared device, initialising it on first use.
pub(crate) fn global_context() -> Result<&'static GpuContext, ChartonError> {
    GPU_CONTEXT
        .get_or_init(|| {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends: wgpu::Backends::all(),
                flags: wgpu::InstanceFlags::default(),
                backend_options: wgpu::BackendOptions::default(),
                memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
                display: None,
            });

            let adapter =
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: None,
                    force_fallback_adapter: false,
                    apply_limit_buckets: false,
                }))
                .map_err(|_| "charton: no suitable GPU adapter found".to_string())?;

            let (device, queue) =
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                    label: Some("charton WgpuRenderer"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                    ..Default::default()
                }))
                .map_err(|e| format!("charton: failed to create wgpu device: {e}"))?;

            let shared = Arc::new(GpuShared::new(&device));
            Ok(GpuContext {
                device,
                queue,
                shared,
            })
        })
        .as_ref()
        .map_err(|e| ChartonError::Render(e.clone()))
}

/// A reusable GPU-to-CPU staging buffer for reading a rendered texture back.
pub(crate) struct Readback {
    buffer: Option<wgpu::Buffer>,
    capacity: u64,
}

impl Readback {
    pub(crate) const fn new() -> Self {
        Self {
            buffer: None,
            capacity: 0,
        }
    }

    /// Copies `texture` into the staging buffer, waits for completion and
    /// returns tightly packed premultiplied RGBA rows.
    pub(crate) fn read(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, ChartonError> {
        let unpadded_bytes = (width as usize) * 4;
        // Copy rows must be aligned to 256 bytes.
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize;
        let padded_bytes = unpadded_bytes.div_ceil(align) * align;
        let buffer_size = (padded_bytes * height as usize) as u64;

        if self.capacity < buffer_size {
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("charton readback"),
                size: buffer_size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.capacity = buffer_size;
        }
        let buffer = self
            .buffer
            .as_ref()
            .expect("readback buffer allocated above");

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("charton readback encoder"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes as u32),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(std::iter::once(encoder.finish()));

        let slice = buffer.slice(0..buffer_size);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv()
            .map_err(|_| ChartonError::Render("readback channel closed".to_string()))?
            .map_err(|e| ChartonError::Render(format!("buffer map failed: {e:?}")))?;

        // Strip the WGPU alignment padding to return clean contiguous RGBA data.
        let data = slice
            .get_mapped_range()
            .map_err(|e| ChartonError::Render(format!("buffer map range failed: {e:?}")))?;
        let mut pixels = Vec::with_capacity(unpadded_bytes * height as usize);
        for row in 0..height as usize {
            let start = row * padded_bytes;
            pixels.extend_from_slice(&data[start..start + unpadded_bytes]);
        }
        drop(data);
        buffer.unmap();
        Ok(pixels)
    }
}

/// Draws the deferred text ledger over premultiplied RGBA pixels in place.
///
/// tiny-skia pixmaps use the same premultiplied layout the GPU blend produces,
/// so the pixel buffer is moved into the pixmap and moved back instead of being
/// copied or converted.
pub(crate) fn composite_text(
    rgba: &mut Vec<u8>,
    width: u32,
    height: u32,
    scale_factor: f32,
    ledger: Vec<TextConfig>,
) -> Result<(), ChartonError> {
    if ledger.is_empty() {
        return Ok(());
    }
    let buffer = std::mem::take(rgba);
    let mut pixmap = tiny_skia::Pixmap::from_vec(
        buffer,
        tiny_skia::IntSize::from_wh(width, height)
            .ok_or_else(|| ChartonError::Render("invalid pixmap size".to_string()))?,
    )
    .ok_or_else(|| ChartonError::Render("failed to create pixmap".to_string()))?;

    {
        let mut backend = RasterBackend::new(&mut pixmap, scale_factor);
        for config in ledger {
            backend.draw_text(config)?;
        }
    }

    *rgba = pixmap.take();
    Ok(())
}

/// A reusable offscreen render target.
struct Target {
    width: u32,
    height: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

/// One long-lived GPU drawing context: shared device/pipelines plus the frame
/// recorder, target texture and readback buffer for one viewport.
///
/// Both the standalone renderer and the PNG export path use this, so they
/// share the same caching and text-compositing behaviour.
pub(crate) struct GpuFrame {
    device: wgpu::Device,
    queue: wgpu::Queue,
    shared: Arc<GpuShared>,
    backend: Option<WgpuBackend>,
    viewport: Option<(u32, u32, u32)>,
    target: Option<Target>,
    readback: Readback,
}

impl GpuFrame {
    pub(crate) fn new() -> Result<Self, ChartonError> {
        let context = global_context()?;
        Ok(Self {
            device: context.device.clone(),
            queue: context.queue.clone(),
            shared: context.shared.clone(),
            backend: None,
            viewport: None,
            target: None,
            readback: Readback::new(),
        })
    }

    fn ensure_target(&mut self, width: u32, height: u32) {
        let matches = self
            .target
            .as_ref()
            .is_some_and(|t| t.width == width && t.height == height);
        if matches {
            return;
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("charton render target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.target = Some(Target {
            width,
            height,
            texture,
            view,
        });
    }

    /// Renders `chart` at `width × height` logical units and returns the
    /// tightly packed premultiplied RGBA pixels after text compositing.
    pub(crate) fn render_chart(
        &mut self,
        chart: &mut LayeredChart,
        width: u32,
        height: u32,
        scale_factor: f32,
    ) -> Result<Vec<u8>, ChartonError> {
        let plan = RasterPlan::new(width, height, scale_factor);
        self.ensure_target(plan.width, plan.height);

        // 1. Keep the frame recorder while the logical viewport stays the same
        //    so its vertex and instance buffers are reused too.
        let viewport = (width, height, scale_factor.to_bits());
        if self.backend.is_none() || self.viewport != Some(viewport) {
            self.backend = Some(WgpuBackend::from_shared(
                self.device.clone(),
                self.queue.clone(),
                self.shared.clone(),
                width,
                height,
                scale_factor,
            ));
            self.viewport = Some(viewport);
        }
        let backend = self.backend.as_mut().expect("backend created above");
        let text_ledger = {
            let view = &self.target.as_ref().expect("target created above").view;
            chart.render_gpu_frame(backend, view)?
        };

        // 2. Read the rendered pixels back from the GPU.
        let texture = &self.target.as_ref().expect("target created above").texture;
        let mut pixels =
            self.readback
                .read(&self.device, &self.queue, texture, plan.width, plan.height)?;

        // 3. Composite deferred text in place when the ledger is non-empty.
        composite_text(
            &mut pixels,
            plan.width,
            plan.height,
            scale_factor,
            text_ledger,
        )?;

        Ok(pixels)
    }
}

thread_local! {
    /// Per-thread export frame, so repeated `save` calls reuse their GPU
    /// resources without contending with other threads.
    static SAVE_FRAME: RefCell<Option<GpuFrame>> = const { RefCell::new(None) };
}

/// Runs `f` with this thread's reusable PNG-export frame.
pub(crate) fn with_save_frame<R>(
    f: impl FnOnce(&mut GpuFrame) -> Result<R, ChartonError>,
) -> Result<R, ChartonError> {
    SAVE_FRAME.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = Some(GpuFrame::new()?);
        }
        f(slot.as_mut().expect("save frame initialised above"))
    })
}

/// Draws a chart into pixels with the GPU and returns them as premultiplied
/// RGBA bytes.
///
/// The renderer reuses one device, one pipeline set, one frame recorder, one
/// target texture and one readback buffer across calls, so repeated frames do
/// not rebuild GPU state. Text is composited on the CPU after the readback
/// because the GPU shader draws shapes only.
///
/// For a GUI or game, pass your own GPU texture to
/// `chart.render_to_surface(...)` instead, so the image stays on the GPU.
///
/// # Example
/// ```ignore
/// let mut renderer = WgpuRenderer::new();
/// let pixels = renderer.render(&chart, 512, 512, 1.0)?;
/// std::fs::write("output.rgba", pixels);
/// ```
pub struct WgpuRenderer {
    frame: GpuFrame,
}

impl WgpuRenderer {
    /// Creates a renderer sharing the process-wide GPU device.
    pub fn new() -> Self {
        Self {
            frame: GpuFrame::new().expect("charton: failed to create wgpu device"),
        }
    }

    /// Renders the chart and returns raw premultiplied RGBA pixel data.
    ///
    /// `scale_factor` is used for DPI scaling; the returned image is
    /// `round(width * scale_factor) × round(height * scale_factor)` pixels,
    /// the same dimensions `to_png` and `save` produce for the same chart.
    pub fn render<C>(
        &mut self,
        chart: &C,
        width: u32,
        height: u32,
        scale_factor: f32,
    ) -> Result<Vec<u8>, ChartonError>
    where
        C: IntoLayered + Clone,
    {
        let mut layered: LayeredChart = chart.clone().into();
        self.frame
            .render_chart(&mut layered, width, height, scale_factor)
    }
}

impl Default for WgpuRenderer {
    fn default() -> Self {
        Self::new()
    }
}
