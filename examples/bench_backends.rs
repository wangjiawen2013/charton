//! Temporary comparative benchmark: wgpu backend vs CPU raster backend.
//!
//! ```sh
//! cargo run --release --features png,wgpu --example bench_backends
//! ```

#[cfg(all(feature = "wgpu", feature = "png"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    bench::run()
}

#[cfg(not(all(feature = "wgpu", feature = "png")))]
fn main() {
    eprintln!("needs --features png,wgpu");
}

#[cfg(all(feature = "wgpu", feature = "png"))]
mod bench {
    use charton::core::layer::{RenderBackend, TextConfig};
    use charton::prelude::*;
    use charton::render::{RasterBackend, WgpuBackend, WgpuRenderer};
    use charton::wgpu;
    use std::error::Error;
    use std::hint::black_box;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    use tiny_skia::{Color, Pixmap};

    const WIDTH: u32 = 800;
    const HEIGHT: u32 = 600;
    const SCALE: f32 = 1.0;

    struct Stats {
        med: f64,
    }

    fn stats(mut v: Vec<f64>) -> Stats {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        Stats {
            med: v[v.len() / 2],
        }
    }

    fn ms(d: Duration) -> f64 {
        d.as_secs_f64() * 1000.0
    }

    // Deterministic pseudo-random sequence.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
        }
    }

    fn scatter(n: usize, colored: bool, shape: Option<PointShape>, size: f64) -> LayeredChart {
        let mut rng = Rng(0x1234_5678);
        let xs: Vec<f64> = (0..n).map(|_| rng.next() * 100.0).collect();
        let ys: Vec<f64> = (0..n).map(|_| rng.next() * 100.0).collect();
        let mut ds = Dataset::new()
            .with_column("x", xs)
            .unwrap()
            .with_column("y", ys)
            .unwrap();
        if colored {
            let cs: Vec<f64> = (0..n).map(|_| rng.next() * 100.0).collect();
            ds = ds.with_column("c", cs).unwrap();
        }
        let chart = Chart::build(&ds).unwrap().mark_point().unwrap();
        let chart = if let Some(shape) = shape {
            let size = size;
            chart.configure_point(move |p| p.with_shape(shape).with_size(size))
        } else {
            chart.configure_point(move |p| p.with_size(size))
        };
        let chart = if colored {
            chart
                .encode((alt::x("x"), alt::y("y"), alt::color("c")))
                .unwrap()
        } else {
            chart.encode((alt::x("x"), alt::y("y"))).unwrap()
        };
        chart
            .with_size(WIDTH, HEIGHT)
            .with_title("Scatter")
            .with_x_label("x")
            .with_y_label("y")
    }

    fn line(n: usize) -> LayeredChart {
        let xs: Vec<f64> = (0..n).map(|i| i as f64 * 100.0 / n as f64).collect();
        let ys: Vec<f64> = xs
            .iter()
            .enumerate()
            .map(|(i, x)| (x * 0.1).sin() * 10.0 + (i as f64 * 0.0001))
            .collect();
        let ds = Dataset::new()
            .with_column("x", xs)
            .unwrap()
            .with_column("y", ys)
            .unwrap();
        Chart::build(&ds)
            .unwrap()
            .mark_line()
            .unwrap()
            .encode((alt::x("x"), alt::y("y")))
            .unwrap()
            .with_size(WIDTH, HEIGHT)
            .with_title("Line")
            .with_x_label("x")
            .with_y_label("y")
            .into()
    }

    fn bars(n: usize) -> LayeredChart {
        let mut rng = Rng(99);
        let xs: Vec<String> = (0..n).map(|i| format!("b{i}")).collect();
        let ys: Vec<f64> = (0..n).map(|_| rng.next() * 100.0).collect();
        let ds = Dataset::new()
            .with_column("x", xs)
            .unwrap()
            .with_column("y", ys)
            .unwrap();
        Chart::build(&ds)
            .unwrap()
            .mark_bar()
            .unwrap()
            .encode((alt::x("x"), alt::y("y")))
            .unwrap()
            .with_size(WIDTH, HEIGHT)
            .with_title("Bars")
            .with_x_label("x")
            .with_y_label("y")
            .into()
    }

    fn heatmap(side: usize) -> LayeredChart {
        let mut xs = Vec::with_capacity(side * side);
        let mut ys = Vec::with_capacity(side * side);
        let mut cs = Vec::with_capacity(side * side);
        for i in 0..side {
            for j in 0..side {
                xs.push(i as f64);
                ys.push(j as f64);
                cs.push(((i * 7 + j * 13) % 97) as f64);
            }
        }
        let ds = Dataset::new()
            .with_column("x", xs)
            .unwrap()
            .with_column("y", ys)
            .unwrap()
            .with_column("c", cs)
            .unwrap();
        Chart::build(&ds)
            .unwrap()
            .mark_rect()
            .unwrap()
            .encode((alt::x("x"), alt::y("y"), alt::color("c")))
            .unwrap()
            .with_size(WIDTH, HEIGHT)
            .with_title("Heatmap")
            .into()
    }

    fn areas(groups: usize, per: usize) -> LayeredChart {
        let mut xs = Vec::with_capacity(groups * per);
        let mut ys = Vec::with_capacity(groups * per);
        let mut gs = Vec::with_capacity(groups * per);
        for g in 0..groups {
            for i in 0..per {
                let x = i as f64 * 100.0 / per as f64;
                xs.push(x);
                ys.push(5.0 + (x * 0.1 + g as f64).sin() * 2.0 + g as f64 * 0.2);
                gs.push(format!("g{g}"));
            }
        }
        let ds = Dataset::new()
            .with_column("x", xs)
            .unwrap()
            .with_column("y", ys)
            .unwrap()
            .with_column("g", gs)
            .unwrap();
        Chart::build(&ds)
            .unwrap()
            .mark_area()
            .unwrap()
            .encode((alt::x("x"), alt::y("y"), alt::color("g")))
            .unwrap()
            .with_size(WIDTH, HEIGHT)
            .with_title("Area")
            .into()
    }

    fn lorenz_like(n: usize) -> LayeredChart {
        let mut rng = Rng(0xfeed_beef);
        let xs: Vec<f64> = (0..n).map(|_| rng.next() * 100.0).collect();
        let ys: Vec<f64> = (0..n).map(|_| rng.next() * 100.0).collect();
        let cs: Vec<f64> = (0..n).map(|_| rng.next() * 100.0).collect();
        let ds = Dataset::new()
            .with_column("x", xs)
            .unwrap()
            .with_column("y", ys)
            .unwrap()
            .with_column("c", cs)
            .unwrap();
        Chart::build(&ds)
            .unwrap()
            .mark_point()
            .unwrap()
            .configure_point(|p| p.with_size(1.0).with_opacity(0.4))
            .encode((alt::x("x"), alt::y("y"), alt::color("c")))
            .unwrap()
            .configure_theme(|t| {
                t.with_background_color("#090d16")
                    .with_color_map(ColorMap::Plasma)
                    .with_show_axes(false)
                    .with_show_legend(false)
            })
            .with_size(WIDTH, HEIGHT)
            .into()
    }

    fn single_area(n: usize) -> LayeredChart {
        let xs: Vec<f64> = (0..n).map(|i| i as f64 * 100.0 / n as f64).collect();
        let ys: Vec<f64> = xs.iter().map(|x| 5.0 + (x * 0.1).sin() * 3.0).collect();
        let ds = Dataset::new()
            .with_column("x", xs)
            .unwrap()
            .with_column("y", ys)
            .unwrap();
        Chart::build(&ds)
            .unwrap()
            .mark_area()
            .unwrap()
            .encode((alt::x("x"), alt::y("y")))
            .unwrap()
            .with_size(WIDTH, HEIGHT)
            .with_title("Area")
            .into()
    }

    fn text_chart(n: usize) -> LayeredChart {
        let mut rng = Rng(7);
        let xs: Vec<f64> = (0..n).map(|_| rng.next() * 100.0).collect();
        let ys: Vec<f64> = (0..n).map(|_| rng.next() * 100.0).collect();
        let labels: Vec<String> = (0..n).map(|i| format!("label-{i}")).collect();
        let ds = Dataset::new()
            .with_column("x", xs)
            .unwrap()
            .with_column("y", ys)
            .unwrap()
            .with_column("label", labels)
            .unwrap();
        Chart::build(&ds)
            .unwrap()
            .mark_text()
            .unwrap()
            .encode((alt::x("x"), alt::y("y"), alt::text("label")))
            .unwrap()
            .with_size(WIDTH, HEIGHT)
            .with_title("Text")
            .into()
    }

    fn small_mtcars() -> LayeredChart {
        let ds = load_dataset("mtcars").unwrap();
        Chart::build(&ds)
            .unwrap()
            .mark_point()
            .unwrap()
            .configure_point(|p| p.with_size(5.0))
            .encode((
                alt::x("wt"),
                alt::y("mpg"),
                alt::color("gear").with_scale(Scale::Discrete),
                alt::shape("gear").with_scale(Scale::Discrete),
            ))
            .unwrap()
            .with_size(WIDTH, HEIGHT)
            .with_title("Car Performance")
            .with_x_label("Weight")
            .with_y_label("Miles per gallon")
            .into()
    }

    fn cpu_raster_ms(chart: &LayeredChart, iters: usize) -> f64 {
        let mut times = Vec::with_capacity(iters);
        for _ in 0..iters {
            let start = Instant::now();
            let mut work = chart.clone();
            let mut pixmap = Pixmap::new(WIDTH, HEIGHT).unwrap();
            pixmap.fill(Color::from_rgba8(255, 255, 255, 255));
            let mut backend = RasterBackend::new(&mut pixmap, SCALE);
            work.render(&mut backend).unwrap();
            black_box(pixmap.data());
            times.push(ms(start.elapsed()));
        }
        stats(times).med
    }

    struct ReadbackReuse {
        buffer: Option<wgpu::Buffer>,
        capacity: u64,
    }

    impl ReadbackReuse {
        fn new() -> Self {
            Self {
                buffer: None,
                capacity: 0,
            }
        }

        fn read(
            &mut self,
            device: &wgpu::Device,
            queue: &wgpu::Queue,
            texture: &wgpu::Texture,
        ) -> Vec<u8> {
            let unpadded = WIDTH as usize * 4;
            let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize;
            let padded = unpadded.div_ceil(align) * align;
            let size = (padded * HEIGHT as usize) as u64;
            if self.capacity < size {
                self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("bench readback"),
                    size,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
                self.capacity = size;
            }
            let buffer = self.buffer.as_ref().unwrap();
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("bench readback encoder"),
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
                        bytes_per_row: Some(padded as u32),
                        rows_per_image: Some(HEIGHT),
                    },
                },
                wgpu::Extent3d {
                    width: WIDTH,
                    height: HEIGHT,
                    depth_or_array_layers: 1,
                },
            );
            queue.submit(std::iter::once(encoder.finish()));
            let slice = buffer.slice(0..size);
            let (tx, rx) = mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
            rx.recv().unwrap().unwrap();
            let data = slice.get_mapped_range().unwrap();
            let mut pixels = Vec::with_capacity(unpadded * HEIGHT as usize);
            for row in 0..HEIGHT as usize {
                let start = row * padded;
                pixels.extend_from_slice(&data[start..start + unpadded]);
            }
            drop(data);
            buffer.unmap();
            pixels
        }
    }

    fn composite_text_ms(mut pixels: Vec<u8>, ledger: Vec<TextConfig>) -> (Vec<u8>, f64) {
        let start = Instant::now();
        if !ledger.is_empty() {
            let mut pixmap =
                Pixmap::from_vec(pixels, tiny_skia::IntSize::from_wh(WIDTH, HEIGHT).unwrap())
                    .unwrap();
            {
                let mut backend = RasterBackend::new(&mut pixmap, SCALE);
                for config in ledger {
                    backend.draw_text(config).unwrap();
                }
            }
            pixels = pixmap.take();
        }
        let elapsed = ms(start.elapsed());
        (pixels, elapsed)
    }

    pub(super) fn run() -> Result<(), Box<dyn Error>> {
        // ---- one shared GPU device / queue / backend ----
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            flags: wgpu::InstanceFlags::default(),
            backend_options: wgpu::BackendOptions::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))?;
        let info = adapter.get_info();
        println!(
            "Adapter: {} | backend={:?} | driver={}",
            info.name, info.backend, info.driver
        );
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("bench device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                ..Default::default()
            }))?;

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bench target"),
            size: wgpu::Extent3d {
                width: WIDTH,
                height: HEIGHT,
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

        let mut backend = pollster::block_on(WgpuBackend::new(
            device.clone(),
            queue.clone(),
            WIDTH,
            HEIGHT,
            SCALE,
        ));
        let mut renderer = WgpuRenderer::new();
        let mut readback = ReadbackReuse::new();

        let workloads: Vec<(&str, usize, usize, LayeredChart)> = vec![
            ("small mtcars(32) text/legend", 32, 15, small_mtcars()),
            (
                "scatter circle 1k",
                1_000,
                10,
                scatter(1_000, false, None, 3.0),
            ),
            (
                "scatter circle 50k",
                50_000,
                6,
                scatter(50_000, false, None, 3.0),
            ),
            (
                "scatter circle 100k",
                100_000,
                5,
                scatter(100_000, false, None, 3.0),
            ),
            (
                "scatter circle 1M",
                1_000_000,
                3,
                scatter(1_000_000, false, None, 3.0),
            ),
            (
                "scatter circle 1M size1.5",
                1_000_000,
                3,
                scatter(1_000_000, false, None, 1.5),
            ),
            (
                "scatter color-cont 100k",
                100_000,
                5,
                scatter(100_000, true, None, 3.0),
            ),
            (
                "scatter square 100k",
                100_000,
                5,
                scatter(100_000, false, Some(PointShape::Square), 2.0),
            ),
            (
                "scatter triangle 100k",
                100_000,
                5,
                scatter(100_000, false, Some(PointShape::Triangle), 2.0),
            ),
            (
                "scatter star 10k",
                10_000,
                5,
                scatter(10_000, false, Some(PointShape::Star), 3.0),
            ),
            ("line 10k", 10_000, 8, line(10_000)),
            ("line 100k", 100_000, 5, line(100_000)),
            ("bars 500", 500, 8, bars(500)),
            ("heatmap 100x100", 10_000, 5, heatmap(100)),
            ("area 10x1k", 10_000, 5, areas(10, 1_000)),
            (
                "lorenz-like 50k color size1",
                50_000,
                6,
                lorenz_like(50_000),
            ),
            ("area 1x10k", 10_000, 5, single_area(10_000)),
            ("text 400 labels", 400, 6, text_chart(400)),
        ];

        println!(
            "\n{:<30} {:>8} {:>9} {:>10} {:>10} {:>9} {:>8} {:>10} {:>6}",
            "workload",
            "cpu_r",
            "gpu_rec",
            "gpu_wait",
            "readback",
            "text_cpu",
            "gpu_full",
            "texts",
            "full/cpu"
        );
        println!("{}", "-".repeat(118));

        for (name, n, iters, chart) in workloads {
            // warm up each path
            let _ = cpu_raster_ms(&chart, 1);
            let _ = pollster::block_on(chart.render_to_surface(&mut backend, &view));
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
            let _ = renderer.render(&chart, WIDTH, HEIGHT, SCALE);

            let cpu_ms = cpu_raster_ms(&chart, iters);

            // Surface path: CPU record+submit and GPU completion, separately.
            let mut rec_times = Vec::new();
            let mut wait_times = Vec::new();
            let mut read_times = Vec::new();
            let mut text_times = Vec::new();
            for _ in 0..iters {
                let t0 = Instant::now();
                let ledger =
                    pollster::block_on(chart.render_to_surface(&mut backend, &view)).unwrap();
                let rec = t0.elapsed();
                let t1 = Instant::now();
                let _ = device.poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                });
                let wait = t1.elapsed();
                let t2 = Instant::now();
                let pixels = readback.read(&device, &queue, &texture);
                let read = t2.elapsed();
                let (pixels, text_ms) = composite_text_ms(pixels, ledger);
                black_box(&pixels);
                rec_times.push(ms(rec));
                wait_times.push(ms(wait));
                read_times.push(ms(read));
                text_times.push(text_ms);
            }

            // Full WgpuRenderer::render (clone + stage + submit + wait + readback + text).
            let mut full_times = Vec::new();
            for _ in 0..iters {
                let start = Instant::now();
                let pixels = renderer.render(&chart, WIDTH, HEIGHT, SCALE).unwrap();
                black_box(&pixels);
                full_times.push(ms(start.elapsed()));
            }

            // text ledger count on a fresh render
            let ledger_count = pollster::block_on(chart.render_to_surface(&mut backend, &view))
                .unwrap()
                .len();
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });

            let rec = stats(rec_times).med;
            let wait = stats(wait_times).med;
            let read = stats(read_times).med;
            let text = stats(text_times).med;
            let full = stats(full_times).med;
            let ratio = full / cpu_ms;
            println!(
                "{:<30} {:>8.2} {:>9.2} {:>10.2} {:>10.2} {:>9.2} {:>8.2} {:>10} {:>6.2}",
                format!("{name} [{n}]"),
                cpu_ms,
                rec,
                wait,
                read,
                text,
                full,
                ledger_count,
                ratio
            );
        }

        Ok(())
    }
}
