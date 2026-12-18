# GUI Integration Concepts

A native GUI framework (Bevy, egui, Iced, winit) already owns a `wgpu` device
and render loop. Charton offers two ways to put a chart into it:

| | Shared context (`render_to_surface`) | Standalone (`WgpuRenderer`) |
|---|---|---|
| Data flow | Charton records GPU commands into the host's texture view | Charton renders offscreen and returns RGBA bytes |
| Readback | None | One GPU → CPU readback per image |
| Text | Returned as a `TextConfig` ledger for the host to draw | Composited on CPU by Charton |
| wgpu version | Must match the host's `wgpu` | Independent of the host's `wgpu` |
| Best for | Interactive charts and dashboards | One-off images, background workers, GUI tools |

## Sharing the GPU context

`chart.render_to_surface(&mut backend, &view)` records geometry directly into a
host-owned `wgpu::TextureView`. The host keeps one `WgpuBackend` and calls it
each frame; text comes back in the returned ledger. This path has no readback
and is the right choice for a 60 FPS loop.

Because `WgpuBackend` exposes `wgpu::Device` types from Charton's dependency,
the host application and Charton must depend on the same `wgpu` version (for
example `wgpu 31`).

## Standalone rendering

`WgpuRenderer::render` owns a process-wide GPU device, renders offscreen,
composites text and returns premultiplied RGBA bytes (`Vec<u8>`). The bytes can
be uploaded as a texture by any framework, regardless of its `wgpu` version.
Use it when charts update infrequently or when version isolation matters more
than per-frame latency.
