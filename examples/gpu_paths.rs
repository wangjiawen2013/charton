//! The three ways pixels come out of the GPU backend.
//!
//! ```sh
//! cargo run --features png,wgpu --example gpu_paths
//! ```
//!
//! 1. [`WgpuRenderer`] — charton owns the device, you get RGBA back.
//! 2. `.save("name.png")` — the same pipeline, with text composited, written out.
//! 3. `render_to_surface` — the zero-copy path: the host owns the texture and
//!    draws the text charton hands back.
//!
//! (1) and (3) write a 24-bit BMP, which needs no encoder; (2) writes a PNG.
//! Everything lands in `target/example-output/`.

#[cfg(all(feature = "wgpu", feature = "png"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    gpu::run()
}

#[cfg(not(all(feature = "wgpu", feature = "png")))]
fn main() {
    eprintln!("this example draws on the GPU: cargo run --features png,wgpu --example gpu_paths");
}

#[cfg(all(feature = "wgpu", feature = "png"))]
mod gpu {
    use charton::prelude::*;
    use charton::render::{WgpuBackend, WgpuRenderer};
    use charton::wgpu;
    use std::sync::mpsc;

    /// Every frame this example draws is this big.
    const WIDTH: u32 = 640;
    const HEIGHT: u32 = 480;

    pub(super) fn run() -> Result<(), Box<dyn std::error::Error>> {
        let out = std::path::Path::new("target/example-output");
        std::fs::create_dir_all(out)?;

        let chart = Chart::build(load_dataset("mtcars")?)?
            .mark_point()?
            .encode((
                alt::x("wt"),
                alt::y("mpg"),
                alt::color("gear").with_scale(Scale::Discrete),
                alt::shape("gear").with_scale(Scale::Discrete),
            ))?
            .with_title("Car Performance")
            .with_x_label("Weight")
            .with_y_label("Miles per gallon");

        // 1. A renderer of its own: device in, RGBA out.
        let mut renderer = WgpuRenderer::new();
        let rgba = renderer.render(&chart, WIDTH, HEIGHT, 1.0)?;
        write_bmp(&out.join("1_renderer.bmp"), WIDTH, HEIGHT, &rgba)?;
        println!("1. WgpuRenderer::render  -> 1_renderer.bmp");

        // 2. The same pipeline through the file extension.
        chart.save(out.join("2_save.png"))?;
        println!("2. chart.save(*.png)     -> 2_save.png");

        // 3. The host's texture: charton issues the draw calls into a view it
        //    did not create, and returns the text it could not draw.
        let instance = wgpu::Instance::default();
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("charton: no suitable GPU adapter found");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("charton: failed to create a wgpu device");

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("gpu_paths target"),
            size: wgpu::Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // The pipelines are built for this format; anything else is a
            // validation error, not a colour shift.
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let mut backend = pollster::block_on(WgpuBackend::new(
            device.clone(),
            queue.clone(),
            WIDTH,
            HEIGHT,
            1.0,
        ));
        let deferred = pollster::block_on(chart.render_to_surface(&mut backend, &view))?;
        let rgba = read_texture(&device, &queue, &texture, WIDTH, HEIGHT);
        write_bmp(&out.join("3_surface.bmp"), WIDTH, HEIGHT, &rgba)?;
        println!(
            "3. render_to_surface     -> 3_surface.bmp ({} text runs left to the host; \
             a zero-copy frame has geometry only)",
            deferred.len()
        );

        Ok(())
    }

    /// Copies the finished texture back to CPU memory, stripping the 256-byte
    /// row alignment `copy_texture_to_buffer` requires.
    fn read_texture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
    ) -> Vec<u8> {
        let row_bytes = width as usize * 4;
        let aligned = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize;
        let padded = row_bytes.div_ceil(aligned) * aligned;

        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gpu_paths readback"),
            size: (padded * height as usize) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded as u32),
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

        let slice = buffer.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv().expect("map callback").expect("map the texture");

        let data = slice.get_mapped_range().expect("map range");
        let mut pixels = Vec::with_capacity(row_bytes * height as usize);
        for row in 0..height as usize {
            let start = row * padded;
            pixels.extend_from_slice(&data[start..start + row_bytes]);
        }
        drop(data);
        buffer.unmap();
        pixels
    }

    /// Writes RGBA pixels as a 24-bit BMP, composited over white.
    ///
    /// A BMP is a 54-byte header and bottom-up rows padded to four bytes, which
    /// is cheaper than a PNG encoder when the point is to look at the frame.
    fn write_bmp(
        path: &std::path::Path,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> std::io::Result<()> {
        let row_bytes = width as usize * 3;
        let padding = (4 - row_bytes % 4) % 4;
        let pixels_bytes = (row_bytes + padding) * height as usize;
        let file_bytes = 54 + pixels_bytes;

        let mut out = Vec::with_capacity(file_bytes);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(file_bytes as u32).to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(width as i32).to_le_bytes());
        out.extend_from_slice(&(height as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(pixels_bytes as u32).to_le_bytes());
        out.extend_from_slice(&2835u32.to_le_bytes());
        out.extend_from_slice(&2835u32.to_le_bytes());
        out.extend_from_slice(&[0; 8]);

        for row in (0..height as usize).rev() {
            for column in 0..width as usize {
                let at = (row * width as usize + column) * 4;
                let alpha = u32::from(rgba[at + 3]);
                let over_white = |channel: u8| {
                    let value = u32::from(channel);
                    ((value * alpha + 255 * (255 - alpha)) / 255) as u8
                };
                // BMP stores blue first.
                out.push(over_white(rgba[at + 2]));
                out.push(over_white(rgba[at + 1]));
                out.push(over_white(rgba[at]));
            }
            out.extend_from_slice(&[0u8; 3][..padding]);
        }

        std::fs::write(path, out)
    }
}
