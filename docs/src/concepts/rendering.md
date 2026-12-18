# Rendering Primitives & Backend Contract

This chapter defines the unified backend contract that powers all Charton backends (SVG, PNG/Raster, PDF, WGPU, and the terminal's character grid). These primitives are the backend-implementer API, not the chart-author API: chart authors work with marks, while backends translate those marks into pixels, vectors, or characters.

The design follows strict principles of semantic clarity, cross-backend consistency, performance optimization, and implementation simplicity. Every method has a single, well-defined responsibility.

## Core Design Principles

`RenderBackend` has six drawing primitives plus groups. The same mark code runs
on SVG, PDF, raster (PNG), WGPU and the terminal renderer.

1. **Backends share meaning.** A primitive means the same thing in every
   backend; the terminal renderer keeps the semantics while changing the ink.
2. **Geometry is explicit.** Positions, fills and strokes arrive as primitives.
   A lightweight topology hint (`PathTopology`) tells a backend whether a path
   is open, convex or multi-ring without making it guess.
3. **Text is deferred.** Drawing primitives never rasterise glyphs. Backends that
   draw on a GPU or a terminal collect `TextConfig` entries and let the host or
   its native 2D engine composite them.

## The RenderBackend primitives

1. `draw_circle(&mut self, config: CircleConfig)`
- Draws a circle from a centre, radius, fill and stroke.
- SVG/PDF use a native circle; raster backends draw an anti-aliased outline;
  WGPU evaluates a signed-distance field on an instanced quad.

2. `draw_rect(&mut self, config: RectConfig)`
- Draws an axis-aligned rectangle with optional corners and stroke.
- Used for bars, boxplot bodies, heatmap cells and backgrounds.

3. `draw_line(&mut self, config: LineConfig)`
- Draws one straight segment. WGPU expands it into a quad in the vertex shader.

4. `draw_gradient_rect(&mut self, config: GradientRectConfig)`
- Fills an axis-aligned rectangle with a linear colour ramp.

5. `draw_path(&mut self, config: PathConfig)`
- The general vector path primitive.
  - `Simple`: open subpaths, stroked independently.
  - `Convex`: one closed convex ring, filled with a triangle fan or native path.
  - `Complex`: one or more closed rings filled with the even-odd rule, so inner
    rings become holes and concave shapes need no winding convention.

6. `draw_text(&mut self, config: TextConfig)`
- Registers text with position, anchor, baseline, font and colour. Vector
  backends emit native text; GPU and terminal backends defer it to the host or a
  native 2D renderer.

## How marks reach primitives

| Mark | Primitives | Notes |
|---|---|---|
| Point | `draw_circle`, `draw_rect`, `draw_path` | One shape run per group; the backend chooses the primitive from the marker template. |
| Line | `draw_path` (`Simple`) | One open path per group, optionally interpolated. |
| Area | `draw_path` (`Complex` fill, `Simple` stroke) | Closed fill plus an open boundary. |
| Boxplot | `draw_rect`, `draw_line`, `draw_circle` | Whiskers, box and outliers are separate primitives. |
| Bar | `draw_rect` | One rectangle per bar, or a batched rectangle run. |
| Geographic | `draw_path` (`Complex`) | An outer ring plus one ring per hole. |
| Text | `draw_text` | Deferred ledger on GPU and terminal targets. |

## WGPU implementation

`WgpuBackend` stages geometry in flat arrays and records draw batches together
with the clip rectangle active when each batch was recorded. Pipelines and
bind-group layouts live in `GpuShared`, so a retained backend builds them once.
GPU buffers grow to fit and are rewritten with `queue.write_buffer`.

Each primitive has its own pipeline:

- circles and rectangles are instanced quads with signed-distance anti-aliasing;
  the vertex stage reads instance data and passes flat varyings to the fragment
  stage;
- lines and open paths are extruded in the vertex shader;
- a single convex ring is filled with a triangle fan;
- multi-ring or concave paths use stencil-then-cover: one stencil fan per ring
  with inverted coverage, then one cover quad for the ordinary even-odd fill.

Text is deferred. `LayeredChart::render_gpu_frame` collects `TextConfig` entries
while drawing geometry. `save_wgpu_png` composites them with tiny-skia after the
readback, `render_to_canvas` draws them with Canvas 2D, and an embedding host
receives the same ledger from `render_to_surface`. Font handling is described in
[Fonts & Text Rendering](fonts.md).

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
