# Rendering Primitives & Backend Contract

This chapter defines the unified backend contract that powers all Charton backends (SVG, PNG/Raster, PDF, WGPU, and the terminal's character grid). These primitives are the backend-implementer API, not the chart-author API: chart authors work with marks, while backends translate those marks into pixels, vectors, or characters.

The design follows strict principles of semantic clarity, cross-backend consistency, performance optimization, and implementation simplicity. Every method has a single, well-defined responsibility.

## Core Design Principles

Charton’s `RenderBackend` is engineered around five non-negotiable constraints:

1. Backend Agnosticism: A single implementation of marks (Point, Line, Boxplot, Area) must work identically across vector (SVG, PDF) and raster (PNG, WGPU) targets without modification. The same input produces identical visual output regardless of backend. This is a claim about *meaning*, and the terminal backend is the one target where it must be read that way — see [Semantics, not fidelity](#semantics-not-fidelity).

2. Semantic Separation & Data-Driven Routing: Each drawing method corresponds to a distinct geometric category. We do not force primitives to guess intents. Complex geometries are routed automatically via lightweight topology hints (e.g., `PathTopology`), ensuring the backend always selects the optimal hardware pathway.

3. Cross-Backend Semantic Consistency: All backends must implement exactly the same set of primitives with identical semantics. What `draw_path` means in SVG is exactly what it means in PNG and WGPU. This is the foundation of Charton's reliability.

4. Performance by Design (The 4-Tier Architecture): Primitives are optimized for their intended use cases: instanced SDF for circles on GPU, line extrusion for fast strokes, hardware triangle fans for convex paths, and stencil-then-cover for concave or multi-ring paths.

5. Deferred Typography: Font rendering and glyph layout are highly platform-dependent. The backend contract treats text as a "Deferred Ledger," collecting text commands during the geometric pass and executing them natively via the host environment (HTML5 Canvas 2D or CPU-composited Skia) to guarantee pixel-perfect legibility and zero GPU-atlas overhead.

## The RenderBackend Primitives: Semantics & Usage

Below is the formal definition of each primitive, its semantic role, performance characteristics, and intended use cases across all backends.

1. `draw_circle(&mut self, config: CircleConfig)`
- Semantics: Renders a perfect circle defined by a center point and radius.
- Implementation:
    - Vector: Native `<circle>` primitive.
    - CPU Raster: Path-built vector circles rendered via anti-aliased scan-conversion.
    - GPU Raster (WGPU): Instanced SDF (Signed Distance Field) shader evaluated on a single quad.

- Performance: Extremely fast. Constant-time shader math on GPU. Ideal for millions of scatter plot markers.
- Use Cases: Scatter points, outlier dots in boxplots, radar chart vertices.

2. `draw_rect(&mut self, config: RectConfig)`
- Semantics: Draws an axis-aligned rectangle from position, width, and height, with optional rounded corners.
- Implementation:
    - Vector: Native `<rect>` primitive with `rx/ry` attributes.
    - CPU Raster: Optimized direct pixel bounding-box fill.
    - GPU Raster (WGPU): Instanced quad with fragment shader clipping for rounded corners.
- Performance: Near-optimal. Simple bounds check, zero complex geometry generation. Supports millions of instances.
- Use Cases: Bar marks, boxplot bodies, heatmap cells, UI backgrounds.

3. `draw_line(&mut self, config: LineConfig)`
- Semantics: Draws a single, straight line segment between two explicit points.
- Implementation:
    - Vector: Native `<line>` primitive.
    - GPU Raster (WGPU): Expanded directly to an instanced quad in the WGSL vertex shader.
- Performance: Minimal overhead. Bypasses traditional line width limitations.
- Use Cases: Boxplot whiskers, axis ticks, grid strokes, error bars.

4. `draw_gradient_rect(&mut self, config: GradientRectConfig)`
- Semantics: Fills an axis-aligned rectangle with a seamless linear gradient.
- Implementation:
    - Vector: Context-linked `<linearGradient>`.
    - GPU Raster (WGPU): Custom fragment shader computing interpolations directly on instanced quads.

5. `draw_path(&mut self, config: PathConfig)`
- Semantics: The universal vector-path primitive. A path contains one or more subpaths (rings). Its behavior is dictated by the `topology` hint:
    - `PathTopology::Simple`: open polylines. Every subpath is stroked independently; nothing is closed or filled.
    - `PathTopology::Convex`: one closed, convex ring. Backends may use a triangle fan or another convex fast path.
    - `PathTopology::Complex`: one or more closed rings, filled with the even-odd rule. Concave shapes, self-intersections and holes are all expressed by the subpath list; an inner ring simply flips the parity to zero.
- Implementation:
    - Vector: `<path>` for multi-subpath paths, or a smaller `<polygon>` for a single convex ring.
    - GPU Raster (WGPU): Acts as a dispatcher:
        - `Simple` -> normal-extrusion stroke shader.
        - `Convex` -> direct triangle-fan fill (the convex fast path).
        - `Complex` -> stencil-then-cover, one stencil fan per ring and one cover pass for the combined bounding box.
- Use Cases: Line marks, area fill and boundary, point glyphs (convex or star), violins, maps, and any path with holes.

6. `draw_text(&mut self, config: TextConfig)`
- Semantics: Registers formatted text with strict layout attributes (text-anchor, dominant-baseline) into a Deferred Text Ledger.
- Implementation:
    - Vector (SVG/PDF): Native `<text>` nodes.
    - Desktop/Headless (WGPU + PNG): Text commands are collected and bypassed during the WGPU pass. After reading the WGPU rendered buffer back to the CPU, `tiny-skia` handles the typography compositing.
    - WASM/Web (WGPU + Canvas2D): The WGPU virtual surface renders the geometry. Text is deferred to an absolute-positioned HTML5 `<canvas>` overlay, utilizing the browser's highly optimized `CanvasRenderingContext2D` for pixel-perfect native font rendering.
- Performance: Eliminates WebAssembly-to-JS font glyph memory roundtrips, avoids GPU atlas bloat, and guarantees pristine native text antialiasing across all operating systems.
- Use Cases: Data labels, axis labels, titles, and legends.

## Mark-to-Primitive Routing Rules
The real power of this design is how high-level declarative marks map to low-level primitives. This routing is deterministic, optimized, and identical across all backends:

| Mark Type       | Primary Primitive Mapping                              | Backend Execution Strategy                                                                 |
| --------------- | ------------------------------------------------------ | ------------------------------------------------------------------------------------------ |
| PointMark       | `draw_circle`, `draw_rect`, `draw_path`                | Instanced SDF for circles, rect fast path for squares, triangle fan for convex glyphs, STC for the concave star. |
| LineMark        | `draw_path` (`Simple`)                                 | GPU on-chip vertex extrusion (stroke only).                                                |
| AreaMark        | `draw_path` (`Complex` fill, `Simple` top stroke)       | Even-odd fill for the closed area; the top boundary is a separate open path.                |
| BoxplotMark     | `draw_rect`, `draw_line`, `draw_circle`                | Decomposed cleanly into atomic backend shape calls.                                        |
| BarMark         | `draw_rect`                                            | Highly optimized direct bounding-box rectangle fills.                                      |
| Geographic      | `draw_path` (`Complex`)                                | Multi-ring STC fill: outer ring plus holes as separate subpaths.                           |
| TextMark        | `draw_text` (Deferred Ledger)                          | Geometry rendered via GPU, typography composited via host native environment (HTML5 Canvas 2D / tiny-skia). |

## WGPU Implementation Notes (For Backend Developers)
The WGPU backend (`WgpuBackend`) strictly adheres to a 4-Tier Geometry Architecture mixed with a Deferred Compositing pipeline:

1. Tier 1 (SDF Instancing): `circle_pipeline`, `rect_pipeline` for mathematically perfect, zero-tessellation primitives.
2. Tier 2 (Vertex Extrusion): the `Simple` path pipeline uses normal-expansion in WGSL to create resolution-independent thick lines.
3. Tier 3 (Convex Fast-Path): `draw_path` with `PathTopology::Convex` uses a triangle fan for blindingly fast fills. The mark layer guarantees the single ring is convex.
4. Tier 4 (STC Heavy Weapon): `draw_path` with `PathTopology::Complex` uses `wgpu::StencilState` with `StencilOperation::Invert` (odd-even winding). One stencil fan per ring makes holes and arbitrary concave shapes fall out of the parity rule.

**The Deferred Text Ledger:**

To decouple heavy font-shaping from the GPU, `render_primitive_only` collects all `TextConfig` calls into a `Vec<TextConfig>`. This ledger is returned to the host runner (`save_wgpu_png` or `render_to_canvas`), which then safely overlays the text using the most optimal native 2D API available to the platform. Font families, fallback and error handling for that overlay are described in [Fonts & Text Rendering](fonts.md).
## Semantic Scopes: the Sixth Contract

The six drawing methods above answer *what shape* and *where*. They cannot
answer *what it means*: `draw_line` draws a grid line, a tick, an axis spine and
a data mark identically. Structuring the document therefore needs one more
concept, and it deliberately is not a new primitive.

```rust
fn begin_group(&mut self, group: &Group<'_>);
fn end_group(&mut self);
```

A `Group` (see `core::semantic`) carries a `Role` — `Axis(X)`, `TickLabel`,
`Grid`, `Mark`, `Legend`, … — plus optional identity (`layer`, `mark_type`,
`series`) and an optional clip rectangle. Every group opened is closed, and
groups nest.

What each backend does with it:

| Backend | Effect |
|---|---|
| SVG | `<g class="charton-…" data-… aria-… clip-path="…">` |
| PDF | applies the clip rectangle and, when `PdfOptions` enables tagging, starts a marked-content section for each whole accessible unit (see `Role::structure`) |
| Raster | swaps the clipping mask, restoring the enclosing one on close |
| WGPU | narrows the scissor rectangle, restoring the enclosing one on close |

Two properties keep this compatible with the streaming design:

* **Roles are groups, not per-primitive tags.** The number of groups is
  O(ticks + layers), not O(points), so nothing is allocated per data point.
* **A clip is a property of a group.** There is exactly one way to isolate a
  region, and therefore exactly one `<defs>` block per document.

Per-observation identity is the one piece that does travel on a primitive
(`begin_element`/`end_element` → `data-value`): a bar or a tick label is exactly
the element a stylesheet wants to address, and a value on a wrapping group could
not override the presentation attributes of the element it wraps.

Because the semantics live in the pipeline rather than in the SVG backend, the
same stream drives PDF tagging and can never drift between backends.

See [Semantic Output: CSS, Accessibility & Tagging](../export/semantic_output.md)
for the class grammar, the `SvgOptions`/`PdfOptions` APIs and the PDF structure
mapping.

## The Terminal Backend: Drawing on the Character Grid

`LayeredChart::to_terminal(cols, rows)` draws through `TerminalBackend`
(`src/render/backend/terminal.rs`), the sixth implementation of the trait above
and the only one whose unit of ink is a character cell. It is the default for
`charton --inline` because it asks nothing of the terminal beyond UTF-8 and
24-bit colour: no image protocol, no queryable capability, no font file, no pixel
geometry.

Everything this chapter says about semantics still holds — the same mark code
calls the same primitives in the same order. What changes is the substrate, and
with it the fidelity.

### The canvas is the grid

A pixel backend's canvas comes from `with_size`. A terminal's canvas is also a
grid, but it is fitted to the chart's own aspect ratio instead of stretching to
fill the terminal:

```text
cell   = (0.6 em, 1.15 em) of the chart's *smallest* text size  →  terminal::text_cell
grid   = largest (cols, rows) that fits the terminal at the chart aspect  →  terminal::fit_text_grid
canvas = (cols × cell width, rows × cell height)                 →  LayeredChart::to_terminal
```

That derivation keeps the two halves of the layout honest: the space the layout
reserves for a five-character label is exactly five cells, at any
`--font-scale`, and filling the terminal does not turn a 4:3 chart into a
different shape from the one the image backends draw. The *smallest* text size
is the binding one — a cell sized for the narrowest label holds every larger
label with slack, while a cell sized for the title would let tick labels overflow
the space allotted to them.

The grid itself comes from `terminal::cell_budget`, which reserves one column and
two rows (the prompt must stay on screen, and the frame's closing carriage return
needs the last column) and floors at 20×6, so a bogus `$COLUMNS` cannot produce
an unreadable chart.

### Three layers, one glyph per cell

| Layer | Characters | Written by |
|---|---|---|
| glyphs | `█` and the label's own characters | `draw_rect` fills, `fill_rings`, `draw_text` |
| rules | `─ │ ┌ ┬ ┼ ┐ └ ┴ ┘` | axis spines, tick marks, frames |
| dots | U+2800–28FF (braille, including `⣿` when all eight dots are set) | everything smaller than a cell: curves, diagonals, points, circles, grid lines |

A cell shows the highest layer that wrote to it, so a label beats a mark and a
mark beats a rule. Two deliberately encoded exceptions keep that order from
hiding data:

- **Grid lines are dot-layer.** A data point sharing a cell with a grid line
  stays visible; a rule-glyph grid would erase it. `begin_group(Role::Grid)` is
  what routes them there.
- **Axis spines and tick marks own their cells.** Their scopes are drawn after
  the marks in every backend, so the text backend clears a mark glyph that rounds
  into the spine's cell; otherwise a bar could hide the horizontal axis.
- **The dot layer is braille only.** A cell whose eight dots are all set is
  `⣿` (U+28FF), never `█`. The block glyph belongs to the glyph layer, so a
  filled rectangle or path still has a solid interior, while a dense crowd of
  points or a steep line cannot collapse into a solid square.

Rules carry connected-edge bits (`TOP|RIGHT|BOTTOM|LEFT`), so two lines crossing
in one cell become `┼` instead of the last one overwriting the first.

### What each primitive becomes

| Primitive | Terminal rendering |
|---|---|
| `draw_rect` | `█` over the cell span; a border only when it is thicker than half a cell (`stroke_is_visible`), because a thinner one is indistinguishable from the fill's own edge. A rectangle thinner than half a cell in one axis is stroked on its centre line **in the dot layer** — a tick mark must not turn into `┼`. |
| `draw_line`, `draw_path` (`Simple`) | dots, walked one step per dot along the dominant axis; dash patterns resolved along the segment |
| `draw_path` (`Convex`, `Complex`) | `█` in every cell whose centre is inside the rings by the even-odd rule, so holes and self-intersections fall out of the parity rule as they do on the GPU |
| `draw_circle` | filled: every dot inside the radius; unfilled: a polygonal approximation, stroked |
| `draw_gradient_rect` | the ramp sampled at each cell centre — a terminal colour bar is a step function |
| `draw_text` | its own characters, positioned on the cell grid |

### Where a character cell cannot follow

The backend never silently drops what it cannot express; it substitutes the
nearest thing a grid can show.

| Vector feature | What the terminal does |
|---|---|
| rotation | ≥ 15° becomes a staircase, one column per character; > 45° stacks the characters vertically. The y-axis title is the exception: because a cell cannot rotate a glyph, it is drawn horizontally above the plot, with the layout reserving that line. Other vertical labels read bottom to top and keep their own forms |
| font family, weight, style | one terminal face; weight ≥ 600 maps to SGR bold, everything else to normal |
| anti-aliasing, sub-cell geometry | none — but also no resampling blur, because the geometry is rasterised *at* cell resolution instead of being downscaled into it |
| alpha and opacity | composited over the chart's own background before reaching a cell, so a 50% mark looks as it does in the SVG |
| East Asian wide characters | occupy two cells; the covered cell is emitted as nothing (`'\0'`), which is what keeps the row aligned |
| a label the layout placed closer to its axis than a cell is tall | nudged down a row, inside `TickLabel`/`AxisTitle`/`AxisLine` scopes |
| control characters in a data label | replaced with spaces (`sanitize`): a category name is user data, and an `ESC` inside it would break the frame and could drive the terminal |

Colour is 24-bit ANSI foreground (`ESC[38;2;r;g;bm`), emitted only when it
changes, so an 80×24 chart costs a few kilobytes instead of the hundreds a
bitmap transport costs. Ink that must follow the screen rather than a preset —
the theme's labels, axes and the default mark colour — is emitted as the
terminal's default foreground instead, which is the one ink guaranteed to
contrast with the terminal's own background. Series, grids and fills keep their
explicit RGB values.

### Two ways to colour a cell: `text` versus `halfblock`

Only one renderer puts *two* colours in a cell, and it is not this backend:

| Renderer | Mechanism | Resolution |
|---|---|---|
| `text` | draws the chart on the character grid | one cell for fills, 2×4 dots per cell for line art; labels are real characters |
| `halfblock` | rasterises a PNG, then averages it down to 1×2 colours per cell behind `▀` | two colours per cell, no text |
| `kitty`, `iterm2`, `sixel` | sends the PNG bytes for the terminal to decode | the image's own pixels |

`halfblock` is therefore **not a backend**: it is a transport for the raster
backend's output, which is why it lives in `charton::terminal` beside the
protocol encoders rather than in `render/backend`. Its weighted per-cell average
keeps thin strokes from flickering cell to cell, but text produced this way is
pixels — unselectable, unsearchable, and soft at any terminal font.

The rule of thumb: **`text` for marks and labels, `halfblock` for dense colour
fields.** A line, bar, scatter or box plot is better on the grid; a heatmap or a
continuous colour bar loses almost everything to one colour per cell, and that
is the trade `halfblock` exists to make.

### Semantics, not fidelity

The first principle above is a statement about meaning, and the terminal is the
one backend where it must be read that way. A 12 px tick label cannot be drawn in
a 9 px cell without either shrinking the layout or letting glyphs overlap, so the
terminal backend re-lays the chart out *at cell resolution*: same marks, same
scales, same data, different ink.

Do not expect `to_terminal` to agree with `to_svg` pixel for pixel, and do not
use it to judge the vector output. Do expect it to stay legible at any terminal
size, over SSH, in `tmux`, in a CI log, or in an agent's transcript — and to be
copy-pasteable, which no pixel renderer is.

### The frame: one contract for five renderers

Fitting, protocol choice and cursor handling belong to `charton::terminal`, not
to the backend:

- `Presentation` — canvas, raster density, font scale, cell size, theme. Shared
  by every entry point, so the CLI, `--inline` and the MCP server draw the same
  document the same way.
- `frame_for(style, png, …)` and `frame_for_text(chart, …)` — fit the chart to
  the cell budget and return a `Frame`.
- `Frame` — `CR payload (CR LF × rows) CR`, so every renderer starts at the left
  margin and leaves the prompt on the line below the chart. The per-protocol
  reasoning is in the `charton::terminal` API docs (`frame_for`, `Frame`).
- `charton::delivery` — whether to draw at all (a TTY? not stdio mode?).

The renderer is a property of the machine, not of a command: `CHARTON_INLINE_STYLE`
is the default, with `--inline STYLE` choosing one for a single command and
`--inline` alone only deciding whether to draw. See [The Command Line](../getting_started/cli.md) for the CLI surface.
