# Part 2: GPU Rendering with WGPU and Native Text

Building on Part 1, this chapter moves the chart geometry onto the GPU and leaves text to the browser's native Canvas 2D text renderer.

Generating an SVG string for every frame becomes expensive with large
datasets. This part moves the chart geometry to WGPU inside WebAssembly: the
vertex buffers are uploaded to the GPU, while text is returned as a ledger and
drawn by the browser's Canvas 2D text renderer.

## 0) Prerequisites

* You must complete **Part 1** and ensure your Rust WASM toolchain (`wasm-pack`, stable Rust) is fully operational.
* A WebGPU-capable browser (Chrome/Edge 113+, or Firefox/Safari with the
  required flags). `wgpu` falls back to WebGL 2 when WebGPU is unavailable.

## 1) Project Layout

We will modify the project layout from Part 1 to target an HTML `<canvas>` surface instead of an injected SVG `<div>`:

```text
wave
├── Cargo.toml
├── index.html
├── pkg
└── src
    └── lib.rs
```

## 2) `Cargo.toml`

We need to enable the `wgpu` feature flag for `charton` and include the mandatory browser dependencies (`web-sys` and `wasm-bindgen-futures` for handling async GPU device requests).

Update your `wave/Cargo.toml` to match the following configuration:

```toml
[package]
name = "wave"
version = "0.2.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[dependencies]
wasm-bindgen = "0.2"
wasm-bindgen-futures = "0.4" # Required for awaiting asynchronous GPU adapters
charton = { version = "0.9", features = ["wgpu"] } # Enable WGPU feature

# Required for web-native target handling and canvas contexts
web-sys = { version = "0.3", features = [
    "Window",
    "Document",
    "HtmlCanvasElement",
    "OffscreenCanvas",
    "CanvasRenderingContext2d"
] }

getrandom = { version = "0.3", features = ["wasm_js"] }

[profile.release]
opt-level = "s"
lto = true
codegen-units = 1
panic = "abort"
```

## 3) `src/lib.rs`

In this module, we expose an asynchronous `render_chart_gpu` function.

The Rust module gets the canvas from the DOM, renders geometry with WGPU and
composites the deferred text ledger through the browser's Canvas 2D renderer.

Replace the contents of `src/lib.rs` with the following implementation:

```rust
//! Charton WASM WGPU demo: instanced scatter plot rendering.

use wasm_bindgen::prelude::*;
use charton::prelude::*;

/// Render the scatter plot directly to the canvas with WGPU.
///
/// # Arguments
/// * `canvas_id` - The DOM ID of the target HTML `<canvas>` element.
/// * `xs` - X-axis data buffer
/// * `ys` - Y-axis data buffer
/// * `colors` - Continuous scale data mapped to colors
#[wasm_bindgen]
pub async fn render_chart_gpu(
    canvas_id: String,
    xs: Vec<f64>,
    ys: Vec<f64>,
    colors: Vec<f64>,
) -> Result<(), JsValue> {
    // 1. Build a high-capacity Charton Dataset from inputs
    let ds = Dataset::new()
        .with_column("x", xs)
        .map_err(|e| JsValue::from_str(&e.to_string()))?
        .with_column("y", ys)
        .map_err(|e| JsValue::from_str(&e.to_string()))?
        .with_column("color", colors)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    // 2. Formulate the declarative chart specifications
    let chart = Chart::build(ds)
        .map_err(|e| JsValue::from_str(&e.to_string()))?
        .mark_point() // Leverages pure GPU Instancing under the hood
        .map_err(|e| JsValue::from_str(&e.to_string()))?
        .configure_point(|p| p.with_size(1.0))
        .encode((
            alt::x("x"),
            alt::y("y"),
            alt::color("color"),
        ))
        .map_err(|e| JsValue::from_str(&e.to_string()))?
        .with_size(800, 400)
        .configure_theme(|t| {
            t.with_left_margin(0.01)
             .with_top_margin(0.12)
             .with_bottom_margin(0.05)
        });

    // 3. Drive the hybrid orchestration pipeline (WGPU Geometry + Canvas 2D Text)
    // This executes the safe OffscreenCanvas blit and deferred ledger rendering natively.
    chart
        .render_to_canvas(&canvas_id)
        .await
        .map_err(|e| JsValue::from_str(&e.to_string()))?;

    Ok(())
}
```

## 4) Build with `wasm-pack`

Recompile the project to re-generate your WebAssembly target and JavaScript glue bindings:

```bash
wasm-pack build --release --target web --out-dir pkg
```

## 5) `index.html` - The Million-Point Stress Test

Now let's construct the interactive frontend wrapper. To demonstrate the crushing performance advantage of the GPU, we will configure the simulation loop to initialize and render 50,000 points simultaneously right from the start, update a sliding window at 60 frames per second, and benchmark the frame timing.

Create or update `index.html` in your project root:

```html
<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <title>Charton WASM — GPU WGPU Pipeline</title>
    <style>
        body {
            font-family: system-ui, sans-serif;
            display: flex;
            flex-direction: column;
            align-items: center;
            margin: 0;
            padding-top: 2rem;
            background: #0d1117;
            color: #c9d1d9;
        }
        #canvas-container {
            position: relative;
            width: 800px;
            height: 400px;
            border-radius: 12px;
            background: #161b22;
            border: 1px solid #30363d;
            box-shadow: 0 4px 16px rgba(0,0,0,0.6);
            overflow: hidden;
        }
        /* High-performance hardware canvas surface */
        #chart-canvas {
            width: 800px;
            height: 400px;
            display: block;
        }
        .tag {
            margin-top: 1rem;
            font-size: 0.9rem;
            color: #8b949e;
        }
        #fps-counter {
            font-weight: bold;
            color: #58a6ff;
        }
    </style>
</head>
<body>
    <h2>⚡ Charton + WGPU — GPU Hardware Multi-Point Stress Test</h2>
    <div id="canvas-container">
        <canvas id="chart-canvas"></canvas>
    </div>
    <div class="tag">
        Active GPU Primitives: <span id="point-count">0</span> points | 
        Performance: <span id="fps-counter">Calculating...</span>
    </div>

    <script type="module">
        import init, { render_chart_gpu } from './pkg/wave.js';

        async function run() {
            // Boot the compiled WebAssembly package
            await init();

            const pointCountElement = document.getElementById('point-count');
            const fpsCounterElement = document.getElementById('fps-counter');

            // Point count.
            const TOTAL_POINTS = 50_000; 
            
            let xs = new Float64Array(TOTAL_POINTS);
            let ys = new Float64Array(TOTAL_POINTS);
            let colors = new Float64Array(TOTAL_POINTS);

            // Populate the initial point buffers.
            for (let i = 0; i < TOTAL_POINTS; i++) {
                xs[i] = i * 0.01;
                ys[i] = Math.sin(i * 0.05) * Math.cos(i * 0.002);
                colors[i] = ys[i];
            }
            
            pointCountElement.textContent = TOTAL_POINTS.toLocaleString();

            let lastCalledTime;
            let fps;
            let offset = 0;

            // Locked 60 FPS requestAnimationFrame simulation loop
            async function frameLoop() {
                // Calculate real-time FPS metrics
                if (!lastCalledTime) {
                    lastCalledTime = performance.now();
                    fps = 0;
                } else {
                    let delta = (performance.now() - lastCalledTime) / 1000;
                    lastCalledTime = performance.now();
                    fps = Math.round(1 / delta);
                    fpsCounterElement.textContent = `${fps} FPS`;
                }

                // Dynamic simulation shift: mutate data values slightly over time
                offset += 0.02;
                for (let i = 0; i < TOTAL_POINTS; i++) {
                    // Update y and color buffers dynamically per frame
                    ys[i] = Math.sin(i * 0.05 + offset) * Math.cos(i * 0.002 + offset * 0.5);
                    colors[i] = ys[i];
                }

                try {
                    // Stream this frame's data from JS into the WGPU vertex pipeline
                    await render_chart_gpu("chart-canvas", xs, ys, colors);
                } catch (e) {
                    console.error("GPU Rendering Error:", e);
                }

                requestAnimationFrame(frameLoop);
            }

            // Fire up the GPU engine
            requestAnimationFrame(frameLoop);
        }

        run();
    </script>
</body>
</html>
```

## 6) Run and Compare

Start your local static HTTP server:

```bash
python -m http.server 8080
```

The page should now show the 50,000-point scatter plot moving smoothly. Geometry
is drawn by WGPU; labels and ticks are drawn by Canvas 2D using the returned
`TextConfig` ledger, so text keeps browser-native anti-aliasing at any display
scale.

## 7) Summary

The browser example separates the pipeline into two parts: GPU instancing for
geometry and a deferred ledger for typography. This keeps the data path compact
while preserving native text rendering. More complete examples are in the Case
Studies chapter.