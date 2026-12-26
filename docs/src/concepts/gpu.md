# GPU Architecture & the WgpuRenderer

`WgpuRenderer` is Charton's standalone GPU renderer for headless and decoupled
use. It takes a declarative chart and returns premultiplied RGBA pixels.

## When to use it

`WgpuRenderer` is self-contained: data in, pixels out. It fits CLI tools,
server rendering, background workers and GUI frameworks that want an image
buffer instead of sharing Charton's GPU types.

> **Do not use it for every frame of a 60 FPS loop.** `render` waits for a
> GPU→CPU readback and composites text on the CPU, which is too much per-frame
> work for an interactive canvas. For a live view, keep one `WgpuBackend` and
> call `chart.render_to_surface(&mut backend, view)` instead; see
> [Zero-Copy Rendering](../gui/zero_copy.md).

## Marks to primitives

| Chart element | Primitive | GPU path |
|---|---|---|
| Scatter | `draw_circle`, `draw_rect`, `draw_path` | Instanced SDF for circles and rectangles, instanced triangulated template mesh plus instanced boundary stroke for any single-ring shape |
| Line | `draw_path` (`Simple`) | Vertex-shader stroke extrusion |
| Area | `draw_path` (`Complex` fill, `Simple` stroke) | Shared fill geometry triangulates monotone/simple rings without overlap; instanced or direct mesh plus boundary AA |
| Map / geo | `draw_path` (`Complex`, multiple subpaths) | Non-overlapping triangulation for simple rings; stencil-then-cover remains the fallback for multi-ring/hole paths |
| Text | `draw_text` | Deferred `TextConfig` ledger |

## Resource reuse

A wgpu device and its pipelines are much more expensive to create than a frame
is to draw. Charton creates one process-wide context for `WgpuRenderer` and
reuses it. `GpuShared` holds the shader, layouts and pipelines; a `GpuFrame`
keeps the frame backend, target texture and readback buffer for one viewport.
Changing the viewport rebuilds only the size-dependent parts.

`WgpuBackend::new` still creates its own pipeline set because it is meant for a
host that supplies the `wgpu::Device` and `wgpu::Queue`. Create it once and keep
it across frames.

## Readback and text

Readback rows must be aligned to 256 bytes (`COPY_BYTES_PER_ROW_ALIGNMENT`).
`Readback` keeps one staging buffer, copies the rendered texture into it, waits
for completion and strips the padding into a contiguous RGBA vector.

Text is deferred because matching platform text rendering on the GPU is
fragile and would force host applications into a fixed font pipeline. The
geometry pass collects `TextConfig` entries into a ledger. On desktop
`WgpuRenderer` moves the read-back pixels into a tiny-skia `Pixmap` and
composites the ledger in place; in the browser `render_to_canvas` draws the same
ledger with Canvas 2D.

## Architectural boundary

Charton stops at the RGBA pixel buffer. Saving it, streaming it or uploading it
into another application's UI is the caller's choice, and a plain byte array
works across framework and wgpu versions.

## Why not CPU tessellation?

Chart data is mostly regular: scatter markers, rectangle bars and axis-aligned
boxes. Expanding those in vertex shaders keeps the CPU free to stream structured
instance buffers. General vector tessellation is reserved for paths that need
it: concave shapes and shapes with holes use stencil-then-cover instead of CPU
triangulation.

## See also

- [Rendering Primitives & Backend Contract](rendering.md) — the `RenderBackend`
  contract and how each backend maps primitives.
- [Zero-Copy Rendering](../gui/zero_copy.md) — sharing a host GPU context.
- [WGPU Rendering in the Browser](../web/wasm_gpu_wgpu.md) — the WASM walkthrough.
