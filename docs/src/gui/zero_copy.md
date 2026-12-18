# Zero-Copy Rendering (Shared WGPU Context)

The most performant way to integrate Charton into an existing application is to inject your app's existing `wgpu::Device` and `wgpu::Queue` directly into Charton's rendering pipeline.

With `render_to_surface`, Charton records GPU commands into a `TextureView`
provided by your render loop. Geometry stays on the GPU; only the text ledger is
returned to the caller.

## The Integration Flow

Initialize: Wrap your app's `wgpu::Device` and `Queue` in Charton's `WgpuBackend`.

Provide Target: Give Charton a `TextureView` (often an offscreen texture or the swapchain surface).

Render: Await `chart.render_to_surface(...)`.

## Example: a retained render loop

Create the backend once, when the device and canvas size are known, and reuse it
for every frame:

```rust
use charton::prelude::*;
use charton::render::WgpuBackend;

// Build the chart once, or when the data changes.
let mut chart: LayeredChart = Chart::build(&dataset)
    .unwrap()
    .mark_line()
    .unwrap()
    .encode((alt::x("time"), alt::y("value")))
    .unwrap()
    .with_size(800, 600);

// Create the backend once for this viewport; device and queue come from
// the host framework.
let mut backend = WgpuBackend::new(device.clone(), queue.clone(), 800, 600, 1.0).await;

// Each frame, render into the host's target view.
let text_ledger = chart
    .render_to_surface(&mut backend, &target_view)
    .await
    .expect("charton failed to render to surface");
// Draw text_ledger with the host's text renderer (for example egui's painter).
```

Keep both `chart` and `backend` alive: the chart holds the scales and layers, and
the backend holds the pipelines and reusable GPU buffers.

> *Important Constraint: To use `render_to_surface`, your application's `Cargo.toml` must depend on the exact same version of `wgpu` that Charton uses. If they mismatch, Rust's type system will reject the `wgpu::Device` injection.*