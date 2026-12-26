# Changelog

All notable changes to the `charton` library are documented here. The project
follows [Semantic Versioning](https://semver.org/). Releases before 0.7.0
predate this file.

## [0.10.1] - 2026-12-26

### Added

- **New MCP tools and CLI discovery commands.** The server exposes nine tools:
  `describe_data`, `list_recipes`, `list_marks`, `list_transforms`,
  `list_themes`, `get_schema`, `validate_spec`, `render_chart` and `render_spec`.
  `render_chart` is the short path (data + `mark` or `recipe` + CLI-named
  column flags + optional `output`, returning a PNG preview, the normalised
  spec and a `saved` report); `list_recipes` and `get_schema` carry renderable
  examples for every recipe, mark and transform, and `get_schema` gained
  `tier: "core" | "full"` (default `core`, under 20 KiB) plus `mark` focus.
  The CLI gained `charton describe DATA [--json]`, `charton recipe list
  [--json]`, `charton schema [--tier core|full] [--mark NAME]`,
  `charton mcp init` / `--print-config`, and a uniform
  `--json` failure envelope (`{ "ok": false, "errors": [...] }`, including clap
  errors) with `code / at / message / hint / expected` diagnostics.
- **MCP protocol metadata.** Tools carry `title`, annotations (`readOnlyHint`,
  `destructiveHint`, `idempotentHint`, `openWorldHint`) and an `outputSchema`
  covering both the success and failure shapes; results carry
  `structuredContent` on both paths.
- **`charton::spec::schema_core()` and `charton::spec::mark_note()`.** Read-only
  schema and catalogue helpers: the compact schema view is derived from
  `schema()` in the main crate, and the per-mark validator notes live beside
  `mark_requirements`.

### Changed

- **`charton mcp` paths and limits.** `--root` / `--allow-write` are gone;
  `--cwd DIR` is the base for relative paths and absolute paths plus `~/...`
  work anywhere. Input/output limits (data 64 MiB, document 4 MiB, inline 10k
  rows, 1M data points, canvas 1–8192, output 64 MiB, 8 MiB JSON-RPC line),
  stderr JSON audit lines, remote-URL refusal and no code execution bound the
  server. `render_chart` / `render_spec` write atomically, creating parents and
  reporting `overwritten`.
- **CLI and MCP share one engine in `charton-cli`'s library.** Table/document
  loading, flag parsing and compilation, presentation/validation/lowering and
  the failure type (`diag::Failure`) live in the library; the binary keeps
  argument parsing and terminal delivery. Duplicate helpers are merged and the
  unused `schemars` dependency is removed.

### Removed

- **Old MCP tools and flags.** `profile_data` and `export_spec` are replaced by
  `describe_data` and `output` on the render tools; `charton mcp --root` and
  `--allow-write` are replaced by `--cwd`.

## [0.10.0] - 2026-12-18

The performance release: SVG, PDF and PNG backends share more work per mark and
per document, making large scatters, dense charts and CLI exports much faster
than 0.9.3.

### Changed

- **Large drawings take less work in the shared SVG and raster backends.** The
  SVG document hashes its id namespace with four independent lanes, skips the
  namespace work entirely when the drawing has no ids, and uses a one-byte
  placeholder so the substitution scan stays cheap. The raster shape blit
  copies an opaque, fully covered pixel directly instead of running the blend
  arithmetic. A 1M-point scatter drops from 85 ms to 73 ms (SVG circle),
  146 ms to 128 ms (SVG triangle), 195 ms to 148 ms (PNG circle) and 201 ms to
  162 ms (PNG triangle).

- **Markers keep their size cache while other sizes are drawn.** The raster
  cache now counts requests separately from built shape masks and evicts only
  when a memory budget is reached, so a chart with many marker sizes no longer
  loses a size's progress before it can be cached. Short runs blend with the
  colour directly instead of building a lookup table they cannot amortise.
  A 150k-point iris scatter with colour and per-point size drops from 395 ms
  to 87 ms for PNG; the `grid_line` style drops from 267 ms to 109 ms.

- **Columns are read once and grouped by small integers.** The numeric and
  grouping helpers on `ColumnVector` now check a column's type once, then walk
  its values directly. Histograms, bars, areas, box plots, error bars, density
  curves and the renderers use these helpers instead of asking every row for a
  value and building a new category string. A 500k-row histogram (100 bins)
  dropped from 57.5 ms to 3.7 ms for SVG and from 64.8 ms to 11.7 ms for PNG;
  grouped transforms also avoid one hash-map string allocation per row.

- **An SVG run writes its paint once.** Consecutive primitives that share a
  paint now get one `<g fill="…" stroke="…">` and then carry only their
  geometry. Every attribute that moves onto the group is inherited in SVG, so
  the group is exactly equivalent to repeating them on each element, and a
  stylesheet still wins — presentation attributes, whether on the element or
  inherited, are weaker than an author rule. The group is only opened when it
  carries more than one element: a legend symbol, an axis circle, or a chart
  where every point has its own colour keeps its attributes inline, because a
  one-element group is larger than the attribute it saves. A 100k-point scatter
  goes from 5.75 MB to 4.25 MB and from 17.3 ms to 9.0 ms; a million points from
  174 ms to 90 ms.

- **The SVG document is assembled in one pass.** The body is reserved from the
  number of primitives the chart is about to draw (one allocation instead of
  doubling to tens of megabytes), the id namespace is substituted while the body
  is copied into the document instead of rewriting it twice, and the drawing
  hash behind that namespace reads eight bytes at a time instead of one. For a
  100k-point scatter those copies were the larger part of the remaining write
  time.

- **A PDF run is one compound path, not one draw per copy.** An opaque,
  unstroked run of one simple ring (a scatter of circles, a run of convex
  markers) now becomes a single path with one contour per copy, filled once
  with the non-zero rule. Painting that union once is what painting the copies
  one by one already looked like, because an opaque colour does not change
  where copies overlap; translucent copies keep one draw each, and so does a
  `Complex` template, whose parity rule and non-zero rule disagree where a ring
  self-intersects. A 100k-circle PDF goes from 100 000 fills to one and its
  content stream from 6.23 MB to 6.13 MB. The remaining cost is not the draw
  call: an uncompressed document of the same 100k circles costs about as much
  as one path of 100k points, so it is the geometry text and its compression
  that dominate — which is also why the reference library is in the same range.

- **The rasteriser reuses a shape's coverage instead of re-rasterising it.**
  tiny-skia has no primitive for a small filled shape, so every marker used to
  build an edge table and run a scanline over it — ~2.1 us for a 3 px radius
  circle, of which almost nothing was the marker. The backend now pre-renders
  one shape's antialiased coverage at one device size for 16 subpixel phases
  and composites copies of it, which is ~20x cheaper. The coverage is produced
  by tiny-skia itself, so the antialiasing is the same one a direct fill makes;
  the only difference is that a copy's position is quantised to a quarter
  pixel. A size is stamped only after it has been drawn 32 times (building a
  stamp costs about that many fills) and only up to 1024 device pixels², so a
  legend symbol, a bubble of a unique size and a large shape all keep the
  direct path. A rectangle is stamped through the same cache: its coverage is
  a scaled copy of the unit square, which is why bars, heat-map cells and
  square markers all reach the same compositor. 100k-point PNG: circle
  234 ms → 19 ms, square 100 → 28, triangle 210 → 21 (SVG is unchanged).

- **A clip is a rectangle until something crosses its edge.** A scope no longer
  pre-builds a full-canvas mask: primitives whose bounds fall inside the clip
  take tiny-skia's mask-free path, ones outside it are dropped before they are
  rasterised, and only a primitive crossing the edge pays for the
  anti-aliased mask, which is then built once per clip rectangle. This also
  means a legend block or a faceted panel no longer allocates a mask per scope.

- **The point mark's geometry is one pass, with one placement table.** The mark
  used to build a per-point config (88 B) and then copy it into a second table
  keyed by row (~80 B), and a polygon shape allocated three vertex vectors per
  point; it now resolves one row's paint into a template plus a placement.
  1M points: geometry 91 ms → 30 ms.

- **Only a discrete aesthetic starts a series scope.** A continuous colour
  scale gave every row its own value, so the point mark produced one group —
  and one `Vec`, one `String` and one SVG `<g data-series="...">` — per point,
  named after the float's bits. A continuous value is not a series; the mark is
  now one scope in drawing order.

- **A repeated shape reaches a backend as one run, not one primitive at a
  time.** `RenderBackend::draw_shape_run` takes a template (the unit circle, or
  a closed path) plus the placements it is copied to, under one paint. The
  point renderer emits whole runs, so a scatter no longer rebuilds three vertex
  vectors per point, and a backend can see that 100 000 copies are the same
  shape. `draw_circle` is now the one-item case of the same method; there is no
  method per marker shape, so adding a shape never touches a backend. The
  producer side is `render::run_emitter`, which builds each template once and
  only ever groups *neighbouring* copies, so z-order and translucent stacking
  are unchanged. A one-item run is byte-identical to the primitive it replaces
  (`render/backend/svg.rs` tests pin both the circle and the path case).

- **One implementation per repeated shape.** Several pieces of the internals
  were near-copies of each other, each added by the feature that needed it and
  never folded back afterwards:
  - the 17 `configure_<mark>` methods and the 17 `mark_<name>` constructors are
    generated from one list each (`src/chart/configure.rs` and `chart.rs`),
    behind one `into_mark` and one `configure_mark`. Seventeen single-purpose
    modules (`chart::point_chart`, `chart::bar_chart`, …) held nothing but that
    method, so they are gone;
  - the four composite marks (`density`, `violin`, `contour`, `density_2d`)
    share one renderer module and delegate through `Chart::redraw_as`, instead
    of four files that each rebuilt the same chart;
  - the five `wgpu` pipeline builders are one `create_pipeline` plus one shared
    depth/stencil attachment. The bytes it produces are unchanged;
  - `LayeredChart::save` and `Composition::save` share one format dispatch
    (`render::save_document`), so both name a bad extension the same way and a
    build without `png`/`pdf` reports the same missing feature;
  - the eleven renderers that each had their own one-line
    `resolve_color_from_value` forward call `render::resolve_color` directly.

- **The statistic a mark runs is one list.** `MarkStat` (in `chart.rs`) decides
  both the pre-statistic copy a facet needs and the transform that is
  dispatched, so a mark can no longer be wired into one and forgotten in the
  other. `errorbar` keeps its single exception (`y2` means the interval is
  per row, so there is nothing to compute).

- **`core::data` is two files.** `ColumnVector` and `Dataset` have a
  documentation chapter each — `engine/column_vector.md` and
  `engine/dataset_core.md` — and now a file each under `src/core/data/`, with
  every previous path re-exported unchanged.

- **`encode::color::with_expandsion` is `with_expansion`**, the spelling the
  other six channels use.

- **`pollster` is a native-only dependency.** Nothing in the browser backend
  blocks on a future, so the wasm build no longer compiles it — and no longer
  reports it as an unused dependency.

- **Bitmaps are drawn at exactly the requested density.** The raster exporters no
  longer render at 2x and box-downsample; edge quality comes from the
  rasteriser's coverage anti-aliasing. A 50k-point PNG at 1200×900 went from
  250 ms to 130 ms, its peak buffer from 17 MB to 4.3 MB, and 13px labels are
  crisper because they are no longer a box-filtered 2x render.

- **A circle reaches the rasteriser as one cached outline per radius.** A scatter
  draws the same radius thousands of times, so the outline is built once and
  placed by translation instead of per marker.

- **SVG documents are smaller and faster to write.** Properties are only written
  when they differ from the SVG initial value, opaque colours are spelled
  `#rrggbb`, and coordinates go through a fixed-point writer that drops trailing
  zeros. A 50 000-point scatter went from 7.6 MB / 49 ms to 2.9 MB / 13 ms. The
  semantic layer is unchanged — role classes, `data-*` attributes and `aria-*`
  hooks are all still emitted, which is what page CSS restyles.

### Removed

- **The threading layer.** `.with_threads(n)`, the worker budget it set and the
  internal `par` module are gone; every path is serial. Measured on twelve cores
  the chunked version was a net loss at every size — a million rows took 1050 ms
  instead of 1020 ms for SVG — because the time sits in per-primitive dispatch
  and rasterisation, which are sequential, while a thread spawn was paid on every
  fan-out.

### Fixed

- **Two CLI tests asserted the pre-`#rrggbb` colour spelling.**
  `theme_is_a_presentation_flag_on_both_commands` and
  `render_spec_uses_the_shared_terminal_presentation_by_default` looked for
  `rgba(30,30,46,1.000)`, which the smaller-SVG change above stopped emitting;
  they now name the preset's background (`#1e1e2e`) in either case. Both were
  failing on `main`.

## [0.9.3] - 2026-12-12

The shell release: one command-line front end, a terminal renderer that draws
the chart instead of a picture of it, and a dependency tree cut roughly in
half.

### Added

- **`charton::wgpu`, and one example that walks every GPU path.**
  `render_to_surface` takes a `wgpu::TextureView`, so a host application has to
  name the same `wgpu` version; it is re-exported, and `examples/gpu_paths.rs`
  uses it to run the two ways pixels come out (`WgpuRenderer::render` and the
  zero-copy `render_to_surface`) into files you can look at. The `wgpu` backend
  had not compiled since the colour rewrite — three `SingleColor::literal` calls
  sat where a `String` was wanted — and nothing noticed, which is what CI's new
  compile step is for.

- **`Chart::with_threads(n)` is the runtime threading control.** `0` uses every
  available core, `n` uses at most `n`, and an unset chart stays on one worker.
  The budget is scoped to the chart (and to a page, for compositions) rather
  than to a process, so two charts rendering concurrently do not share it. It
  covers both data preparation and rendering for work that starts after the
  call; set it before the first `.encode(...)`/`.mark_*()` to include binning and
  domain scans. Results are chunk-ordered, so one worker and many produce the
  same bytes.

- **Colours are checked where they are written.** A colour in a document is now
  a validated type rather than a string, so `"color": "facade"` is `E_COLOR` at
  `/mark/color` instead of a pink mark: six hex digits without a `#` used to be
  a colour. The grammar is published and closed — a named colour, `#rgb`,
  `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `hsl()`, `hwb()`, `oklab()`,
  `oklch()`, `none`, `transparent` — and `lab()`, `lch()`, `hsv()` and the
  relative-colour syntax are `E_UNSUPPORTED_FIELD`, because a misspelling and a
  form this build does not implement need different fixes. A bad palette entry
  is reported at its own `/config/palette/3`, not at the palette.
- **`charton recipe <name>`**, the discovery half of the ladder: ten named charts
  (`dumbbell`, `candlestick`, `range`, `lollipop`, `slope`, `ecdf`, `bump`,
  `ridgeline`, `violin-box`, `raincloud`) drawn from the columns they need.
  A recipe is a document template plus its inputs — data, not a code path — so
  `--emit-spec` prints the document it expanded to, and adding the next named
  chart is a row in `charton-cli/src/recipes.rs`. `charton recipe list` prints the
  catalogue.
- **Facet panels can fit their own ranges.** `charton.facetStrategy`
  (`fixed`, `free`, `free-x`, `free-y`) lowers to the core's `FacetStrategy`;
  `--facet-strategy` writes it, and `--facet-wrap`/`--facet-row`/`--facet-col`
  keep the default shared scales.
- **A two-word mark accepts the hyphen spelling.** `charton density-2d` is the
  same command as `charton density_2d`; help lists the document's name.

- **A text renderer for terminals** (`InlineStyle::Text`,
  `LayeredChart::to_terminal`). It draws the chart rather than a picture of it:
  it implements `RenderBackend` alongside SVG, PNG, PDF and GPU, so it sees the
  same rects, lines, paths, circles and text and turns them into characters.
  Three layers decide each cell — `█` fills and the label's own characters,
  box-drawing rules for horizontal and vertical lines, and braille dots
  (`2 × 4` per cell) for everything else. A cell whose dots all
  fill is promoted to `█`, a grid line is drawn in the dot layer so it cannot
  mask a mark, and a double-width (CJK) label reserves its second column.
  Colour is 24-bit ANSI foreground, re-emitted only when it changes.
  It needs no protocol, font or image codec: only UTF-8 and colour.
- **JSON tables**, an array of row objects, next to NDJSON: `.json` files and
  stdin accept `[{"name":"a","size":1}, …]`, and `.json`/`.jsonl`/`.ndjson`
  all read either shape from the first character. Numbers stay numbers and
  `null` stays a missing cell, so another program can hand `charton` its own
  table without a CSV round-trip that would turn a `filesize` into `118.2 kB`.
  This is how a Nushell pipeline feeds `plot`.
- **`charton::spec::InlineTable`**, the columnar table a `Dataset` is built
  from. Rows are pushed one cell at a time, so a reader never materializes a
  map per row; the spec's inline rows are converted into one. It also
  deserializes a JSON array of objects — and one object at a time, which is how
  NDJSON is read — so both shapes share one typing rule: all numbers →
  continuous, all booleans → categorical, anything else → text.
- **`charton::delivery`**, the delivery policy the CLI runs: three
  destinations, one flag each — `-o` saves a file, `--inline` draws the chart,
  `--raw`/`--png` emit it on stdout — with the contradictions rejected in one
  place with one message.
- `charton-cli` gains `--raw` and `--png`.
- **`charton plot` and `charton render` accept `--theme auto|light|dark`**:
  the flag wins, a document's own `theme` is kept when the flag is absent, and
  `auto` follows the destination (the terminal inline, `COLORFGBG` for a saved
  file). The shared `Presentation` applies it, so the default point size, palette
  and 800x600 canvas stay identical across the CLI and the library.
- **The CLI declares axis flags.** `--x-label`, `--y-label`,
  `--color-label`, `--size-label`, `--shape-label`, `--x-min`/`--x-max`,
  `--y-min`/`--y-max`, `--x-scale` and `--y-scale` fill the document's
  `encoding.<channel>.title` and `encoding.<channel>.scale`.
- **`--bins` means the same thing on every mark that takes it.** It is the bin
  count for `hist`/`rect`, the grid size for `density_2d` and the iso-level
  count for `contour`; `--grid-size` and `--levels` are the explicit spellings.
  The two document fields live in `charton` as `gridSize` and `levels`, so an
  emitted document replays through `render`.
- `LayeredChart::to_terminal(cols, rows)` and `charton::terminal::frame_for_text`.
- **One vocabulary, one table, checked in CI.** `charton_cli::vocabulary` holds
  the table: every flag `charton plot` declares, what kind of value it takes, and
  the document field it fills. `plot`'s clap surface is compared against it, the
  published table in *One Vocabulary Across Surfaces* is generated from it, and
  an integration test drives every row to its document pointer, so a flag added
  without a row fails the build.
- **`charton plot` covers the flags that change the chart type, not its
  styling**: `--stack`, `--aggregate`, `--bins` and `--facet-wrap` /
  `--facet-columns`. Each writes its document field (`encoding.y.stack`,
  `encoding.y.aggregate`, `encoding.x.bin.maxbins`, `facet.field`/
  `facet.columns`), and each replays through `charton render`.
- **One parser for the shared values.** `StackKind::from_wire` and
  `AggregateSpec::from_wire` accept every spelling a command line has taken —
  `stacked`/`zero`, `avg`/`average`/`mean` — and return the document's own
  value. `StackKind::stack_mode` is the single place the document's `zero`
  becomes the encoder's `Stacked`, so the flag path and the document path cannot
  disagree.
- **`render` and `validate` read a document from stdin** (`charton render -`),
  so `-` means stdin in all three commands that take input. A document from a
  pipe resolves its `data.url` against the working directory.
- **The document dialect can draw maps and polar charts.** A GeoJSON
  FeatureCollection loaded through `data.url` becomes geometry for the existing
  `polygon` mark under `charton.coord: "geo"`; `charton.coord: "polar"` and
  `charton.innerRadius` turn the same rows into a rose chart, pie or donut. A
  polar `bar` without `x` is the pie/donut form, so its required channels relax
  to `y` (plus `color` for the slices). No new mark type is added.
- **The CLI reads GeoJSON and exposes polar charts.** `charton plot` accepts a
  `.geojson` input and `--coord cartesian|polar|geo`, plus `--inner-radius` for
  pie/donut/rose charts. A map is spelled the same way as the document:
  `--mark polygon --coord geo`. `charton render` loads a GeoJSON `data.url`;
  MCP `render_spec` does the same through the shared build path.

### Changed

- **CI is one job that only compiles.** `cargo check --all-features --lib` and
  `cargo check -p charton-cli --all-targets`, on Linux, on a push to `main`.
  Tests, examples, formatting and clippy are run by hand; what cannot be is
  exactly this: every feature, on a platform the maintainer is not sitting in
  front of. The `wgpu` backend had rotted for months without it.

- **The penguins dataset is data again.** 2,445 lines of `Some("MALE"),` became
  `src/datasets/penguins.tsv` — 344 tab-separated rows, 13 KB — and a twenty-line
  reader. The table it builds is byte-identical to the one the literals built.

- **Charts serial by default.** A chart now uses one worker unless it asks for
  more with `with_threads`, so a library user never gets threads they did not
  request. On `wasm32` the budget is always one; the chunked path never spawns.

- **`SingleColor` can no longer be built from a string that is not a colour.**
  `SingleColor::new` returns `Result<Self, ColorParseError>` instead of silently
  becoming black, and `From<&str>`/`From<String>` are gone: a string that comes
  from data has to say what to do when it is not a colour. A colour *literal* is
  code, so it keeps the short spelling — `with_color("steelblue")` still
  compiles, through `From<&'static str>`, and panics on a typo the way
  `Uri::from_static` does, because the nearest test run should be the one to
  find it. `"#4c78a8".parse::<SingleColor>()`, `SingleColor::try_from(String)`
  and `SingleColor::from([76, 120, 168])` cover the rest. A pre-1.0 break, made
  now because the alternative is a class of bug that never reports itself.
- **`csscolorparser` is gone; the colour grammar is Charton's own.** The crate
  was one call that turned a string into four `f32`s, and it accepted syntax
  nothing documented (`hsv()`, a bare `ff0000`). `src/visual/css_color.rs` is that
  call, written out: about four hundred lines for the forms the docs publish,
  with the Oklab matrices, the hwb/hsl conversions and a tokenizer that refuses
  mixing the comma and slash spellings. Default dependencies are 8 crates
  instead of 12 — `csscolorparser`, `num-traits`, `libm` and a build dependency
  leave the tree — and a CLI binary carries about 26 KB less. The three browser
  conformance suites the crate inherited are replaced by a golden table: 32 forms
  whose expected bytes are the ones a browser computes, and 24 strings that must
  be refused. The two parsers were compared on 96 generated colours before the
  swap and agreed to the byte.
- **The CLI is one command per mark, and the document is the only IR.** `charton
  plot --mark bar …` is now `charton bar …`; the 17 mark subcommands are the
  dialect's own mark list (ten Vega-Lite, seven Charton), generated from one flag
  table, so `charton bar --help` lists exactly the flags a bar reads. Every flag
  writes a document field and `--emit-spec` prints the document that was drawn —
  the same bytes `render` replays.
- **Layering and transforms are flags now**, not document-only: `--layer` takes a
  mark name or a record (repeatable), `--transform` takes a record, an array, or
  `@file` (repeatable, applied in order). The flag table, the clap surface, the
  published reference and the tests read one source.
- **The document dialect gained Charton's statistics**: `density`, `density-2d`,
  `contour`, `band` and `quantile-box` are `transform` entries with an `op` tag,
  in the same ordered array as the Vega-Lite five. A layer may carry its own
  `transform` chain, so a violin's outline and its inner box read different
  tables from one document.
- **Mark styling is a document field**, not a CLI-only concern: `mark` gained
  `stroke`, `strokeWidth`, `strokeDash`, `shape` and `interpolate`, and
  `charton.mark` accepts the same object form as `mark`. Charton-only knobs
  (layout, bandwidth, kernel, mark width, cap length, cell padding, outlier
  styling, …) live in `charton.params` and are refused on marks that do not read
  them. `cellPadding` is shared by the two heatmaps, `rect` and `density_2d`.
- **Chart-wide appearance is a document field**: `config` holds the background,
  palette, colour map, legend, grid, tick count, label angle and margins; a
  channel's `axis` holds its title, format and explicit ticks; `scale.padding`
  holds the expansion. `charton` gained `flip`, `startAngle`, `endAngle` and
  `facetStrategy`. Margins are fractions of the canvas, and `--margins` now says
  so instead of calling them pixels.
- **`--x-expand` and `--y-expand` take both forms a padding has.** A single
  number is a fraction of the range; `LOW,HIGH` is explicit room in data units,
  which is what `scale.padding` already stored.
- **`--normalize` is a mark parameter.** `charton.params.normalize` lowers to
  the bar/histogram statistic's normalisation, so counts become proportions; it
  is refused on a mark that does not count, and it is not the same request as
  `stack: normalize`.
- **`--bins` is the alias, not a third meaning.** It stays the bin count on
  `hist` and `rect`, and on `density_2d`/`contour` it is a hidden alias of the
  canonical `--grid-size`/`--levels`, so a command line and its document name the
  same field.
- **A layer inherits only what its mark can draw**: the primary's `y2` no longer
  leaks into a point layer, which is what makes a rule-plus-points dumbbell one
  document.
- **MCP gained `list_transforms`** and lost nothing: every capability the CLI
  gains lands in the spec first, so the agent tools, `validate`, `schema` and
  `render` speak it in the same release.
- `beeswarm` is no longer a mark (`point` with `charton.params.layout`) and
  `quantile_box` is no longer a mark (the `quantile-box` transform on a
  `polygon` layer). `calculate` is not in the vocabulary: a document is data,
  not a program.
- **The internal hash maps are `std`'s own.** `ahash` seeded itself from the OS
  (`runtime-rng`) and needed a second, `compile-time-rng` declaration for
  `wasm32`, where there is no entropy source — so `Cargo.toml` carried a
  per-target block just for a hasher, and every key these maps hold is already
  chosen by the caller, so the hash-flooding defence bought nothing. The crate
  now uses `std::collections::HashMap` / `HashSet` throughout, which need no
  entropy: one declaration compiles for native and for `wasm32`. Default
  dependencies drop from 24 crates to 19 (`ahash`, `getrandom`, `zerocopy`,
  `once_cell`, `cfg-if` out, nothing in).
- **No field name is hashed per row.** Three loops resolved a column by name
  inside the row loop, paying a string hash per row for an answer that cannot
  change: `transform::bar_transform` (category and colour), `lane_layout`
  (category and lane) and `render::text_renderer` (the label column). Each now
  resolves its columns once before the loop. On a 200k-row bar chart that alone
  is worth more than the hasher change cost.
- **`thiserror` is gone.** `ChartonError` has eleven variants and `CliError`
  four, so both now write `Display`, `std::error::Error` and the two `From`
  conversions the `?` operator needs by hand, some fifty lines in all. That
  removes the last proc macro from the default build: `thiserror`,
  `thiserror-impl`, `proc-macro2`, `quote`, `syn` and `unicode-ident` out of the
  tree, sixteen crates down to ten, and the default build expands no macros. The
  printed messages and the `source()` chain are unchanged, and the two impls are
  covered by unit tests so the strings stay a contract. `thiserror` still appears
  in `Cargo.lock` — `wgpu` uses it — but only when that optional feature is on.
- **The terminal renderers carry no third-party codec.** Sixel is
  `src/terminal/sixel.rs`: six-row bands, a median-cut palette of at most 256
  colours, run-length encoded, with transparency left to the terminal. Base64 is
  `charton::base64::encode` — a table and a loop — shared by the Kitty and iTerm2
  payloads and by the MCP image blocks, and a character's cell width now comes
  from the East Asian width table the text layout already used
  (`core::utils::cell_width`), so the character grid and the width estimate
  cannot disagree. `icy_sixel`, `base64` and `unicode-width` leave the manifest:
  the `terminal` feature costs nine crates instead of thirty-eight, and the CLI's
  tree drops from 122 to 96. On a chart-like image the palette's mean channel
  error is 0.34 out of 255, and the encoder is deterministic — the same pixels
  always produce the same bytes.
- **The CLI's diagnostics are plain text.** clap's default features bring its
  colour stack along (`anstream`, `anstyle-parse`, `anstyle-query`,
  `anstyle-wincon`, `colorchoice`, `is_terminal_polyfill`, `utf8parse`,
  `once_cell_polyfill`), eight crates that exist to choose escape codes for
  stderr. Help, `--version` and the `did you mean` suggestions are unchanged;
  the messages are just plain, which is what a pipe, a log and a snapshot test
  want.
- **GeoJSON is read here, not by a crate.** `geojson` and `geo-types` are gone.
  The seven geometry kinds differ only in how deeply `coordinates` nests, so the
  walker reads one table of nesting levels (`core::geojson::Layout`) instead of
  matching each kind and repeating the same three loops — it is shorter than the
  code it replaced. On the Natural Earth fixture (10 654 vertices, 175 columns)
  the old and the new reader produce bit-identical datasets, and the five kinds
  that had no test at all — `Point`, `MultiPoint`, `LineString`,
  `MultiLineString`, `GeometryCollection` — now have one each, including that a
  collection's members keep their own kind and part numbering. `geo` is now
  `dep:serde_json` alone.
- **The delimited reader is RFC 4180 in ninety lines.** `csv` and `csv-core` are
  gone: quoted fields may hold the delimiter, a doubled quote and a line break;
  CRLF and LF both end a record; a blank line is not a row; a row whose length
  disagrees with the header is refused by the row number a person would count to.
  A quote is special only at the start of a field, so `4'7"` stays one field. A
  file using all of it — quoted header, `a, b`, `say ""hi""`, an empty cell, a
  line break inside a cell, CRLF — renders to the same SVG bytes as before.
- The CLI's dependency tree is down from 122 crates to 90, and `thiserror` no
  longer appears in it at all: `geojson` was the last thing that pulled it in.

- **`--inline` can name its renderer for one command.**
  `--inline kitty`, `--inline halfblock`, `--inline iterm2`, `--inline sixel`
  and `--inline text` choose the protocol without setting an environment
  variable. The style follows a space; `--inline=style` is not accepted. Bare
  `--inline` still uses `CHARTON_INLINE_STYLE`, then `text`. The environment
  value is only the default for commands that name no style.
- **The default terminal renderer is `text`, not `halfblock`.** Half-block art
  was the default because it always worked, but it downsamples a whole chart
  into one sample per cell: at 75×28 cells a 19.5px tick label ends up 0.65 of a
  character tall, i.e. unreadable. The text renderer always works too, and keeps
  labels as characters.
- `halfblock` is documented as what it is good for: a dense colour field (a
  heatmap, a colour bar), where one cell carrying two colours beats one
  character.
- **Three flags instead of five.** `--inline-style`, `--no-inline` and
  `--force-inline` are gone: `-o` saves a file and draws nothing, `--inline`
  draws the chart (and composes with `-o`), and the renderer is a per-machine
  setting, `CHARTON_INLINE_STYLE`, because which protocol a terminal implements
  is a property of the terminal, not of a command.
- `charton-cli` drops `-o -`: stdout belongs to `--raw`.
- **`--stack stacked` is the document's `zero`.** The Rust API's spelling and the
  document's were two names for one mode; the document's wins, and `stacked`
  is accepted as before. An unknown mode now lists the whole vocabulary instead
  of naming one word.
- **`contour`'s iso-levels and `density-2d`'s grid size have their own flag
  names** (`--levels`, `--grid-size`). `--bins` used to mean all three things,
  which made it the one flag whose meaning depended on the mark; it still works
  on both marks as an alias.
- **The mark vocabulary is exactly Charton's public mark list.** A map is the
  ordinary `polygon` mark: `charton plot world.geojson --mark polygon --coord
  geo -c POP_EST`, which matches the document (`charton.mark: "polygon"` +
  `charton.coord: "geo"`), so the two cannot drift on a name the core does not
  have.
- **The CLI has one terminal presentation policy.** `charton plot` and
  `charton render` use an 800x600 canvas, font scale 1.5 and a 9x20 terminal cell,
  take `--width`, `--height`, `--scale` and `--font-scale`, and draw inline by
  default when stdout is a terminal (a pipe still writes `chart.svg`). The
  constants, the light/dark `COLORFGBG` detection, the cell budget and the
  bitmap-density fit live in `charton::terminal` as `Presentation`, and the MCP
  renderer uses the same policy. `charton render` also applies the terminal's
  light/dark preset when the document names no theme.
- **MCP `render_spec` uses the same build path and presentation defaults.**
  It now accepts `width`, `height`, `scale` and `font_scale`, takes the CLI's
  light/dark default when the document names no theme, and calls the shared
  `commands::build_chart` instead of lowering the document itself.
- **`charton plot --mark bar` / `--mark area` now sum repeated `(x, colour)`
  cells.** The document dialect stays strict about implicit aggregation (a
  Vega-Lite reader would draw one mark per row), so `plot` records
  `"aggregate": "sum"` explicitly in the emitted document. Ranged bars/areas (`--y2`) are per-row in
  both dialects and are no longer rejected by the document validator.
- **`charton-cli` carries `charton`'s version number.** The crate was `0.1.0`
  while the library it drew with was `0.9.x`, so `charton --version` disagreed
  with the crate it depended on and the two could be released apart; a change to
  the CLI alone had no version to publish under. Both are `0.9.3` now, the CLI
  pins the library exactly, and one `vX.Y.Z` tag releases both.

### Fixed

- **Layer and transform records accept the flow form a shell delivers.** A
  command-line record can arrive without its double quotes on Windows
  PowerShell. `--layer` and `--transform` read both strict JSON and that
  quote-free form, with strict JSON tried first. `@file` records ignore a UTF-8
  BOM, and a malformed record file is reported as a record error.
- **Geo polygons use the loader's path columns.** A polygon under
  `charton.coord: geo` groups by `_path_id` and splits rings by `_ring_id`, so
  each feature part is a shape and holes remain holes. `GeometryCollection`
  members number their paths consecutively, and `.json` FeatureCollections are
  classified by content.
- **The terminal text renderer draws the y-axis title horizontally.** A
  character cell cannot rotate a glyph, so the text renderer used to stack the
  title one character per row, which was both unrotated and loosely spaced. It
  is now the one deliberate exception to the vertical title: the axis renderer
  places it above the plot, left-aligned with the panel, and the text canvas
  reserves that line. Every image backend keeps its rotated title.
- **The text renderer keeps the chart's aspect ratio.** It used to size its
  canvas from every terminal column and row, which stretched a 4:3 chart into
  the terminal's shape and changed its margins, tick density and relative type
  compared with the same chart drawn by Kitty, iTerm2 or Sixel. The grid is now
  the largest one that fits the terminal at the chart's aspect, so the text and
  image renderers agree on the layout.
- **A bar can no longer hide the horizontal axis in a terminal.** Axis spines
  and tick marks own their cells, as they do in every vector backend; previously
  a bar that rounded into the spine's row overwrote the `─` with `█`.
- **A terminal chart is readable on a light and a dark background.** The text
  renderer now draws the theme's ink — labels, axes and a mark left at its
  default colour — with the terminal's own foreground instead of the preset's
  fixed RGB. The terminal guarantees that this foreground contrasts with its
  background, so the previous failure mode (light text and black points on a
  white screen, or the reverse) cannot occur. Series colours, grids and fills
  keep their theme colours; `COLORFGBG` still chooses the light or dark palette.
- **The channel requirements are the builder's, not a later surprise.** A
  `bar` needs a categorical `x` and an `errorbar` without `y2` summarises each
  `x` group (so its `x` must be categorical too); both are reported as
  `E_DATA_TYPE /encoding/x` with the fix, instead of failing inside the builder
  as `E_INTERNAL`. With `y2` the interval is per row, so a continuous `x` stays
  valid there.
- **`--mark` accepts the hyphenated spelling:** `--mark density-2d` is
  `density_2d`. A GeoJSON input drawn without
  `--coord geo` is refused with the spelling it needs, not "polygon needs an
  x channel".
- **`violin` is the core mark, not a recipe.** `-x` stays optional, so a
  single distribution and a grouped one are the same mark. `path` and `polygon`
  ask for `--path-group`, as the document dialect does.

### Removed

- **Nine `*_wgpu` examples.** Each was its CPU twin with the `save` path
  swapped (2 to 9 lines of difference) and wrote to `target/`, so no book image
  depended on them. The three without a CPU twin — `rule_wgpu`, `scatter_wgpu`,
  `text_wgpu` — stay.

- **`assets/notebook.ipynb`**, 37 KB that nothing referenced.

- **The `spec` and `geo` cargo features, and the `terminal_size` dependency.**
  A chart document and a GeoJSON file are input formats, not render backends, so
  they are compiled in: `charton = "0.9"` now reads any `.json` chart and any
  `.geojson` map with no switch to remember, and `spec`/`geo` no longer appear in
  the feature matrix. The default build carries four more crates
  (`serde_json`, `serde_core`, `memchr`, `zmij`) for that, which is the whole
  cost; the backends (`png`, `pdf`, `wgpu`, `terminal`, `arrow`) stay opt-in.
  What used to be a separate CI run is now part of `cargo test`: the spec corpus,
  the parse tests and the document-equals-typed-API test were invisible to a
  default `cargo test` before, and `tests/test_geo_holes.rs` was invisible to
  every run.

- **The `terminal_size` dependency.** It was four crates (`rustix`, `bitflags`,
  `linux-raw-sys`, `windows-sys`) for one call. `charton-cli/src/tty.rs` is that
  call: `ioctl(TIOCGWINSZ)` on unix, `GetConsoleScreenBufferInfo` on Windows, and
  the library's fallback grid when stdout is not a terminal. `COLUMNS`/`LINES`
  are deliberately still not read, so an inline chart piped into a file keeps
  one size.

- **The `parallel` cargo feature and the `rayon` dependency.** The few parallel
  shapes charton used (`map`, `filter_map`, `fold`/`reduce`) now live behind one
  internal `par` seam that is always compiled. Threading is a runtime choice
  (`with_threads`) instead of a build-time one, so there is no second feature
  combination to build, test or document, and the renderers no longer name a
  rayon iterator type.

- **The public-API baseline is gone.** `docs/api-baseline.txt` and
  `tests/api_baseline.rs` recorded every `pub` line under `src/` and failed the
  build when the file and the source disagreed. It was a line-level text scan,
  so it could not see the changes that actually break a caller — a struct field
  or an enum variant typed differently did not appear in the diff — while an
  intended addition had to be re-committed by hand. One file and one test that
  watched the wrong thing. What is left watching the surface is the compiler,
  the code review, and `cargo public-api` when 1.0 makes stability a promise.
- **The committed JSON Schema and its drift test are gone.** `schema/charton-v0.schema.json`
  was 2733 generated lines kept in step with the types by `tests/spec_schema.rs`,
  for a file nothing in the repository ever published. The generator stays —
  `charton schema` prints the same document from the same types — so the schema
  is now exactly as current as the binary you are running, and there is no
  second copy to drift. `$schema` in a document is still a version gate, and
  documents this crate emits no longer stamp a URL that resolved nowhere.
- **The CI job that checked the release workflow.** `release_config` downloaded
  the `cargo-dist` installer from the network on every push to run
  `cargo dist generate --check`, guarding a drift that only matters at release
  time. `cargo dist generate` is run by hand when `dist-workspace.toml` changes;
  the config and the workflow it generates stay.

- **`nu_plugin_charton`.** The CLI is the only shell front end: a Nushell
  table reaches it through `to json` (`ls | to json | charton plot -x name -y
  size --mark bar`), which keeps the number a filesize holds and the ISO string
  a date holds. Two front ends meant two flag tables, two chart-building paths
  and a hard pin on `nu-protocol` for every Nushell minor; the plugin is gone,
  and *Nushell* in the docs is now a recipe for the CLI.

### Documentation

- **The terminal backend is documented with the other backends.** *Rendering
  Backends* now has a `The Terminal Backend` section: the grid-derived canvas
  and why `with_size` is overridden, the three layers and their precedence and
  exceptions, what each primitive becomes on a character grid, what a cell
  cannot follow (rotation, weight, wide characters, alpha) and what is
  substituted, and the `text`-versus-`halfblock` trade with the note that
  halfblock is a transport for the raster backend rather than a backend of its
  own. The Nushell section of *The Command Line* is the pipeline recipe
  (`to json`, documents) and links to the flag reference instead of restating
  it.
- `RenderBackend`'s "identical output on every backend" principle is scoped to
  mean semantics, with the terminal's re-layout at cell resolution named as the
  one deliberate exception.

## [0.9.2] - 2026-11-29

The release that makes the front ends downloadable: `charton` and
`nu_plugin_charton` now ship as prebuilt binaries for Linux x64, Windows x64 and
Apple Silicon, next to the library on crates.io.

### Added

- **`charton-cli` can draw a chart in the terminal.** `charton plot` and
  `charton render` accept `--inline` (draw instead of writing the default
  `chart.svg`), `--inline-style halfblock|iterm2|kitty|sixel` (implies
  `--inline`), and `--force-inline` for a pipe or redirect; `-o` still writes a
  file alongside the terminal chart. The protocol encoders now live in the
  library as `charton::terminal` behind the `terminal` feature, so the CLI and
  the Nushell plugin draw the same frame, and `CHARTON_INLINE_STYLE` selects the
  protocol in both front-ends.
- **View composition: several charts on one page.** `Composition` places
  independent views on a grid of tracks — `Composition::grid(rows, columns)`, or
  the `hconcat` / `vconcat` shorthands — sized with `with_column_width` /
  `with_row_height` and filled with `with_cell(row, col, view)` /
  `with_spanning_cell(..)`.
  A track is either `TrackSize::fixed(px)` (exactly that many pixels) or
  `TrackSize::fill(weight)` (a share of what is left), so a thin strip keeps its
  size while the main view takes the rest. The gap between tracks is set with
  `with_spacing` for both axes, or `with_column_spacing` / `with_row_spacing` for
  one. A view can also ask for its own room
  (`with_width` / `with_height`) and hide its axis furniture
  (`with_show_x_axis` / `with_show_y_axis`).
- **`Composition::marginal(main, Marginals::…)` — the marginal recipe, as one
  call.** A grid whose strip tracks are `TrackSize::fixed`, whose cells align by
  data rectangle (`Align::Each`), with the corners left empty — for any combination
  of the four
  edges (`with_top` / `with_bottom` / `with_left` / `with_right`, plus
  `with_strip_size`). It decides the *layout* only: what each strip draws stays the
  caller's decision, so a strip still hides its own shared axis and legend.
  `examples/concat_marginal_scatter.rs` is now nine lines of layout instead of
  fifteen, and `Marginals::new()` with no strips is a plain one-cell page.
- **A nested composition aligns like a chart.** `View` is no longer an enum with a
  "compositions cannot do this" arm in six places; it is one handle over a closed
  two-impl trait — a finished chart or another page — so every cell is asked the
  same questions: *where does your data land, what legend could you hand over, what
  scale did you resolve, draw yourself*. A nested page answers from its **master
  cell** (the largest), so `Align::Each` now crosses a nesting boundary: the
  parent intersects and pins the inner page's master panel, the inner page re-solves
  around it, and a scale resolved inside can be handed back out.
  `examples/concat_marginal_nested.rs` is Vega-Lite's own shape for the marginal
  figure — `vconcat[bar, hconcat[rect, bar]]` — which could not be aligned before.
- **`hconcat` / `vconcat` take a tuple as well as a list**, so a row may mix charts
  and pages: `Composition::vconcat((strip, inner_page))` (the `IntoViews` trait).
- **`Align` lines views up by their data rectangle, not their canvas.**
  `Align::None` (the default) places every cell by its canvas; `Align::Each` gives
  each track one common data rectangle and `Align::All` gives the whole page one.
  The three values are Vega-Lite's `bounds` + `align` collapsed into the pairs they
  always come in — "flush bounds with no alignment" *is* `None`, so there is no
  fourth state that silently does nothing. The cells that share a rectangle share
  the scale in it (`with_resolve(Resolve::Shared)`, the default; `Independent` opts
  out). That is what turns three ordinary charts into a scatter with marginal
  histograms — no new mark, no new statistic.
  `docs/src/layout/composition.md` documents the model, the track arithmetic and
  the boundaries against faceting; `examples/concat_marginal_scatter.rs` and
  `examples/concat_marginal_histograms.rs` draw the two reference figures (R's
  `ggExtra::ggMarginal`, Vega-Lite's marginal histograms) on iris.
- **Five runnable examples, one per usage**, each included and explained in the
  book chapter: the marginal recipe as one call (`concat_marginal_scatter`), the same
  layout as a plain grid (`concat_marginal_histograms`), the same figure nested
  (`concat_marginal_nested`), the general dashboard with a spanning header
  (`composition_dashboard`), two panels sharing one axis
  (`composition_linked_panels`), and `Align::All` giving four different charts one
  panel size (`composition_same_panels`).
- **`with_legend_position(edge)` draws a cell's legend on a page edge.** A legend
  belongs to the view that declares it, so by default it is drawn inside that
  view's band — between two data rectangles when the view sits in the middle.
  Hoisting reserves a page band instead, lines the legend up with the panel it
  explains, and lets the cell grow into the room the legend gave up.
  `with_legend_from(row, col)` names the cell it comes from, instead of leaving the
  choice to the "largest cell that has a legend" rule; a nested page can hand its
  legend up the same way.
- `with_scale_factor(f)` on a composition, so a page exports raster output at the
  same pixel density as a single chart instead of always at 1×.
- **`with_show_legend(bool)` on a view**, next to `with_show_x_axis` /
  `with_show_y_axis`: the third "view chrome" switch, and the one a marginal strip
  needs. Same setting as `configure_theme(|t| t.with_show_legend(false))`, spelled
  as the switch it is.
- **A page's legend position is the page theme's legend position.** A page used to
  carry its own copy, so `configure_theme(|t| t.with_legend_position(Left))` was a
  silent no-op while `with_legend_position(Left)` worked. They are now one field:
  either spelling hoists the legend, and `LegendPosition::None` (the page default)
  means every cell keeps its own.
- **A single-layer chart can be a cell directly.** `View` is `From<Chart<T>>` as well
  as `From<LayeredChart>`, so `with_cell(0, 0, chart!(..)?.mark_point()?.encode(..)?)`
  needs no `.into()`.
- `Role::View`, the semantic scope around one composition cell.
- `Theme` margins now also apply to a composition's page, so a page of charts and
  a single chart share the same outer spacing.
- **A JSON chart document — a Vega-Lite v5 subset (`spec` feature).** A chart can
  now be written as data instead of Rust: `data` (inline values or a local path),
  `mark`, `encoding` (`x`, `y`, `y2`, `color`, `size`, `shape`, `text`,
  `pathGroup`), `transform` (`filter`, `fold`, `aggregate`, `bin`, `window`),
  `layer`, `facet`, plus `title` / `description` / `theme`. Validation runs
  entirely before lowering and reports stable codes with a JSON Pointer to the
  original document, a message and a hint; the dialect is a *subset*, so an
  unsupported field is an error, never a silent no-op. `charton::spec::schema()`
  emits the JSON Schema, and `tests/spec/{accept,reject}` keep the boundary
  (20 documents that must render, 59 that must be refused at an exact pointer).
  The field-by-field lossless / lossy / rejected table is
  `docs/src/spec/lowering-map.md`.
- **Four pure data transforms and one binning implementation.** `Filter`, `Fold`,
  `Aggregate`, `Bin` and `WindowTransform` are `Dataset -> Dataset` functions the
  typed `Chart` API and the spec layer share. `BinEdges` is now the only place
  that computes histogram edges, so `hist`, `rect` and the `bin` transform can no
  longer drift apart.
- **`charton-cli`, a command line and an MCP server.** The `charton` binary turns
  a CSV/TSV/NDJSON/stdin table into a chart (`plot`), renders a document
  (`render`), checks one without drawing (`validate`, with `--json` diagnostics
  and exit code 4), and prints the dialect's JSON Schema (`schema`). `plot` is
  sugar over `render`: its flags build the same `Spec` and take the same
  validation + lowering path, so `--emit-spec` exports *the* chart, and
  `render(emit-spec(plot(...)))` is byte-identical to `plot(...)`. `charton mcp`
  exposes `get_schema`, `profile_data`, `list_marks`, `list_themes`,
  `validate_spec`, `render_spec` and `export_spec` over JSON-RPC, confined to
  `--data-dir` (paths are canonicalised first), read-only unless `--allow-write`, with
  size limits, no network and no expressions.
- **Contract guards for the new surface.** `tests/api_baseline.rs` records the
  public items in `docs/api-baseline.txt`; `tests/spec_schema.rs` fails when the
  committed `schema/charton-v0.schema.json` drifts from the Rust types; the
  negative corpus asserts that every diagnostic code is reachable and carries a
  pointer.

### Fixed

- **`load_polars_df!` works with Polars 0.54 and 0.55 again.** Polars removed the
  `IntoIterator for &ChunkedArray` implementations in 0.54, so the macro now uses
  `ChunkedArray::iter()`. Categorical/Enum columns are also dispatched on their
  physical width (U8/U16/U32) instead of assuming `cat32()`, which Polars 0.53+
  no longer guarantees. The conversion now builds a proper dictionary, so
  `n_unique()` and `unique_values()` no longer report one entry per row.
- **The Polars macros no longer turn most `Time` values into nulls.** Polars
  stores `Time` as nanoseconds since midnight, but the macros passed that total
  into `Time::from_hms_nano`'s sub-second slot, so every value at or after
  `00:00:01` failed to convert. The total is now split into hours/minutes/seconds
  and nanoseconds. `Duration` scaling also saturates instead of overflowing.
- **`load_polars_df!` accepts `UInt8`, `UInt16`, and `Float16` columns.**
  `UInt8`/`UInt16` are widened losslessly to Charton's `UInt32` vector and
  `Float16` to `Float32` (the legacy macro also accepts `UInt8`/`UInt16`).
- **A chart with no legend no longer reserves a legend strip.** The layout built
  the strip from `theme.legend_margin` whenever `show_legend` was on, even when
  there was no guide to draw in it, leaving a dead band the width of that margin
  on the edge the legend would have used (15px by default). Legend-less charts get
  that space back — most visible on a 60px marginal strip, which uses 25% more of
  its cell.

### Changed

- **The CLI and the Nushell plugin spell a channel the same way: as a column.**
  `--size` and `--shape` name a column in both front-ends, which is what
  `encoding.size.field` and `encoding.shape.field` mean in a document; a fixed
  value takes the `--mark-` prefix (`--mark-size 8`, `--mark-shape square`), the
  family `--mark-color` and `--mark-width` already used. The plugin's
  `--size-by` / `--shape-by` are gone: the channel flag is `--size` / `--shape`,
  and a layer record says `size: <column>` instead of `size_by`. The old names
  meant the opposite of the CLI's, so a habit carried across front-ends produced
  a confusing "expected a number" error rather than a chart.
- **`charton mcp --data-dir` is now `charton mcp --root`.** The directory is not
  where the data lives and not where the images go: it is the one region of the
  file system the server may touch, and every path a tool is handed resolves
  against it. Naming it after the input hid the output half and collided with
  `validate --data`, which really does mean a table.
- **Five short flags mean the same thing in the CLI and the plugin.** `-x`, `-y`,
  `-c` (`--color`), `-o` (`--output`) and `-t` (`--title`) are the five a person
  types most; everything else is long-only in both, so `-o` is no longer the one
  arbitrary short flag in `charton` and a letter can be learned once.
- **`--mark` accepts the hyphenated mark names as a hidden alias**, so
  `density-2d` works next to the document's `density_2d`. The canonical spelling
  stays the document's, and the help lists only that.
- The raster export plan and the pixel-buffer pipeline moved into the raster
  backend (`RasterPlan`, `render_document`), so a composition and a single chart
  cannot disagree about supersampling or background fill.
- **The CLI is a downloadable binary, not only a `cargo install`.** A GitHub
  Release is now built by [cargo-dist](https://axodotdev.github.io/cargo-dist):
  pushing a `vX.Y.Z` tag produces `charton` and `nu_plugin_charton` archives for
  `x86_64-unknown-linux-musl` (static, so the download does not depend on the
  host's glibc), `x86_64-pc-windows-msvc` and `aarch64-apple-darwin`, each with a
  `.sha256`, plus one-line `install.sh` / `install.ps1` installers. Tags are
  `vX.Y.Z` with no crate prefix, because one tag now announces all three crates.
  The version lives once in `[workspace.package]`, and the `charton` requirement
  in the CLI and the plugin is the `0.9` line instead of an exact patch, so a
  library patch no longer invalidates a released front end. The pipeline is
  `dist-workspace.toml` plus the generated
  `.github/workflows/release.yml`.
- **The release build is tuned for the download.** `[profile.release]` enables
  thin LTO, a single codegen unit and symbol stripping; cargo-dist builds through
  `[profile.dist]`, which inherits it. The library crate is unchanged — only the
  two shipped binaries get smaller and faster at the cost of a longer link.

### Documentation

- **The book leads with the entry points.** Installation, the command line, MCP,
  the JSON dialect and the Nushell plugin now come before the engine internals;
  the installation page lists the real feature set (`spec`, `png`, `pdf`,
  `wgpu`, `geo`, `arrow`, `parallel`), and the error, theme, performance and
  production pages describe the current API instead of the pre-spec one. The CLI,
  MCP and plugin guides share one description of the dialect and its exit codes.

## [0.9.1] - 2026-11-13

### Changed

- **Automatic tick density is capped at ten instead of twelve.** Ten is the
  upper end of mainstream defaults (D3's `ticks` asks for ten; Matplotlib's
  auto locator tops out around nine), while twelve could still fill a wide
  panel with labels.
- **Neighbouring tick labels keep one tick-font size of white space** (about
  two lowercase letters), up from half a font size. Long years, dates or
  category names no longer read as one continuous string when they run along
  the same line.
- **Rotated labels are measured as parallel text lines, not axis-aligned
  boxes.** A 45-degree date label used to need room for its full width along
  the axis, so the candlestick example was thinned to every third day. Only the
  perpendicular ink height decides whether rotated neighbours touch; the
  candlestick now labels every day again while genuinely crowded rotations
  still thin.
- **Crowded categorical axes now thin their labels.** A discrete scale still
  returns one tick per category, but when the measured labels do not fit, every
  `n`th label is kept instead of drawing all of them on top of each other.

### Fixed

- **WGPU polygon batches use 32-bit indices.** Geometry with more than 65,535
  vertices silently wrapped its 16-bit indices, so dense polygon layers
  referenced the wrong vertices. The Mandelbrot example showed the effect as
  white gaps and coloured fragments across what should be a solid black set;
  it now fills continuously, matching the other backends and plotters.

## [0.9.0] - 2026-10-24

### Breaking

- **`RenderBackend` has semantic scopes instead of clip scopes.**
  `begin_clip_scope`/`end_clip_scope` are gone; `begin_group`/`end_group` take a
  `core::semantic::Group` that carries the role, the identity and (optionally)
  the clip rectangle. `begin_element`/`end_element` annotate a single
  observation. Custom backend implementations must be updated.
- **`GradientRectConfig::id_suffix` is now `field`.** The value never chose the
  gradient id (the document namespaces ids); it names the data field the ramp
  visualises.
- **`IntoLayered` gained required methods**: `to_svg_with`, and (with the `pdf`
  feature) `to_pdf` / `to_pdf_with`. Implementations outside this crate need
  bodies for them.
- **The default SVG document changed.** The picture is identical, the markup is
  not: groups carry semantic classes and `data-*` attributes, ids are namespaced
  (`charton-<hash>-clip-0` instead of `plot-clip-area-0`), and `<defs>` is
  emitted once before the body. Code that parses the SVG text must address the
  classes instead of fixed ids; code that only renders it is unaffected.
- **PDF output is tagged by default.** The picture is identical; the file now
  carries a structure tree. `PdfOptions::with_a11y(A11y::Off)` writes the plain
  document.
- **Path and polygon are separate marks; the geo aliases are gone.**
  `MarkGeoPath`, `mark_geoshape` and `configure_geoshape` were removed.
  `mark_path` / `configure_path` draw open, stroked paths, while `mark_polygon`
  / `configure_polygon` draw closed, filled polygons. They are distinct types,
  so each mark has exactly one configure method. `mark_type()` now returns
  `path` or `polygon` instead of `geo_path`, which also changes the SVG class
  and `data-mark` attribute of those layers. Geographic maps use
  `mark_polygon` with `CoordSystem::Geo`: projection belongs to the coordinate
  system, not to the mark.
- **`RenderBackend` has one vector-path primitive.**
  `draw_polygon` and `PolygonConfig` were removed. `draw_path` now takes
  `subpaths: Vec<Vec<(Precision, Precision)>>` and a
  `PathTopology::{Simple, Convex, Complex}` hint. `Simple` paths are open and
  stroked; `Convex` is a single closed convex ring; `Complex` is one or more
  closed rings filled with the even-odd rule. Multiple rings therefore express
  holes without a winding-order convention. Custom backends must implement the
  new `draw_path` shape and drop `draw_polygon`.

### Added

- **Semantic output: classes, identity attributes and accessibility metadata.**
  Every rendered group now carries its role as a CSS class (`charton-tick-label`,
  `charton-grid`, `charton-mark-<layer>`, `charton-legend`, …) plus `data-*`
  identity (`data-layer`, `data-mark`, `data-series`, `data-axis`), so a page
  stylesheet can restyle a chart by role instead of by element type. The root
  element gains `role="img"` (or `graphics-document`), `<title>`/`<desc>`, and
  `aria-labelledby`/`aria-describedby` — the name is the title, the description
  is announced separately, as SVG defines the two; decorative groups are hidden
  in document mode.
  `LayeredChart::to_svg_with(&SvgOptions)` selects the accessibility mode, adds
  custom `<defs>` fragments and fixes the id namespace. `with_description()`
  supplies the `<desc>` text. See `docs/src/export/semantic_output.md`.
- **`SvgOptions` / `A11y`** (also in the prelude), and
  `IntoLayered::to_svg_with`. The default *picture* is unchanged: classes and
  attributes are inert markup until a stylesheet matches them.
- **Multi-ring paths and real holes.** `PathConfig` carries independent
  subpaths, and closed paths use the even-odd fill rule on SVG, raster, PDF and
  WGPU. An outer ring plus its inner rings becomes one filled region with real
  holes. `PathGroup::with_subpath()` selects the column that separates rings.
- **GeoJSON keeps every ring.** `geojson_to_dataset` now emits `_ring_id` in
  addition to `_path_id`, and no longer drops interior rings. Geographic maps
  use `path_group("_path_id").with_subpath("_ring_id")`.
- **Per-series and per-value identity.** Marks are grouped per series
  (`class="charton-series"` + `data-series="Ford"`) inside their layer, and the
  elements that stand for a single observation — each bar, each tick label —
  carry that value as `data-value="2020"` on the drawn element itself. One
  selector can therefore restyle a series, or the bar *and* the tick label of one
  category. Element values go on the element (not on a wrapper group) because a
  rule matching a parent cannot override the presentation attributes the element
  already carries. `RenderBackend::begin_element`/`end_element` is the new,
  backend-neutral way to annotate them; the series scope is emitted uniformly and
  only carries a `data-series` attribute when the mark is really grouped by
  color/shape/path group.
- **Tagged PDF.** `Role::structure()` maps the same semantic roles onto PDF
  structure elements, so `to_pdf()` now writes a tagged document: the background,
  grid and frame become `/Artifact`s, the chart body becomes a `/Figure` whose
  `/Alt` is the chart's title and description, the title becomes a `/Caption`,
  and the axes and legend become `/P` blocks. `PdfOptions` selects tagging
  (`A11y::Off` writes a plain PDF) and `pretty()` writes an inspectable,
  uncompressed document. `IntoLayered::to_pdf`/`to_pdf_with` and
  `LayeredChart::to_pdf_with` expose it.
- **`--description` in the Nushell plugin**, next to `--title`: the text is
  exported as the SVG `<desc>` and as the PDF figure's alternative text, and is
  never drawn. Exported SVG files from the plugin now carry the semantic classes
  and accessibility metadata described above.
- **Deterministic, collision-free SVG ids.** Ids are namespaced by a hash of the
  finished drawing instead of the fixed `plot-clip-area-0` / `grad_<field>`
  names, so several charts can be inlined into one page without stealing each
  other's clip paths and gradients. The same chart still renders to the same
  bytes.
- **`Theme::with_tick_count(n)`** pins how many ticks every axis aims for, for
  charts that must match a reference figure; `with_auto_tick_count()` returns to
  the default. The Nushell plugin exposes the same as the per-chart
  `--tick-count` flag (deliberately not a config key: a persistent count would
  disable the adaptive fit for every chart).

### Changed

- **`<defs>` is emitted once, before the body.** Clip paths and gradients used to
  be written inline where they were needed.
- **Attribute values are escaped.** A theme font stack containing `&` or `"`
  used to produce a document that no XML parser accepts.
- **Axes share one pipeline.** `core::axis::AxisView` resolves which data scale
  sits on which physical side (including `coord_flip`), its title, label
  rotation, explicit ticks and its band geometry. The layout engine and the
  renderers read the same object, so the reserved band and the drawn axis cannot
  disagree. `render::axis_renderer` draws Cartesian *and* Geo panels, replacing
  the duplicated Geo renderer; Geo therefore gains label-aware tick density,
  theme tick/axis colours, label rotation and consistent explicit-tick handling.
  Axis titles are owned by the coordinate system instead of being passed
  alongside it.
- **Tick counts follow the rendered labels instead of a fixed pixel budget.**
  The panel length sets a budget (one label per four tick-font sizes, clamped to
  3..12 ticks); the scale snaps it to its own nice values; the labels that were
  really produced are measured, rotation included, and the count is lowered —
  moving to the scale's next coarser step — until neighbours no longer touch.
  Short labels pack an axis, long dates or category names thin it out, and a
  larger canvas no longer adds labels whose text keeps the same physical size.
  If even the coarsest step does not fit (a label nearly as wide as the axis),
  only the two ends are labelled; values always stay on the scale's own ladder.
- **A wide logarithmic axis subdivides its decades.** Powers of the base were
  the only labels, so a 900px log axis over `1..1000` showed four. With room, it
  now labels the 2x then the 5x multiples as well (`1, 2, 5, 10, 20, 50, ...`).
- **`Theme::tick_length` is applied.** Tick marks were hard-coded to 6px in the
  axis renderers; layout and drawing now both read the theme value, and axis
  titles are placed from the ticks that are actually drawn (explicit values
  included).

### Fixed

- **Axis titles sit exactly in the strip measured for them.** The x title
  ignored the tick-label padding, and the left title and tick labels carried
  their own magic offsets; both now come from the shared `AxisBand` geometry.
- **GeoJSON interior rings are no longer discarded.** A polygon with holes used
  to render as its solid outer ring. The dataset keeps every ring, and the
  renderer sends them as subpaths of one even-odd path.
- **The star point glyph no longer uses the convex fast path.** Its inner
  vertices make it concave, so a direct triangle fan is not correct. It now uses
  `PathTopology::Complex` (stencil/even-odd on WGPU, even-odd fill elsewhere);
  regular polygons keep the convex fast path.
- **Explicit tick labels are measured into the axis band.** `with_x_ticks` /
  `with_y_ticks` values were drawn but not measured, so a long explicit label
  could be clipped at the canvas edge.
- **An axis whose labels are too long no longer stacks them**: it moves to the
  scale's next coarser step, and labels only the two ends as a last resort (see
  the tick entry above).

### Removed

- **`Theme::with_tick_min_spacing`**, its `tick_min_spacing` field, and
  **`Theme::suggest_tick_count`**. A fixed pixel budget cannot know how wide a
  label is; leave the default for the adaptive fit, or use `with_tick_count` to
  pin a density.

## [0.8.5] - 2026-10-17

### Added

- **`MarkText::with_font_family(...)`, `with_italic(bool)` and `with_font_style(...)`**
  for text marks, plus a `font_style` field on `TextConfig` that backends read.
  `with_font_family` completes the text mark, whose family field previously had
  no setter.
- **`ScaleDomain::DiscretePositions`** records both the category labels and the
  numeric position extent of an axis built with `with_category_labels`.
  `ScaleDomain::discrete_labels()` and `ScaleDomain::is_discrete()` make the
  two discrete variants easy to handle; downstream exhaustive matches must
  handle the new variant.

### Fixed

- **A discrete category axis now covers the numeric positions its marks use.**
  `with_category_labels` builds a discrete axis from the category list, but a
  ridgeline with overlap, a dodged lane, or any composed mark can sit outside
  the integer category indices. The scale now trains on the real position
  extent as well and expands to include it, so those charts no longer need a
  hand-written `with_expansion` to avoid being clipped by the panel boundary.
  On these category axes, manual expansion still works and now only controls
  the amount of breathing room.
- **Font weight and slant are now resolved to the matching face.** The raster
  and PDF backends previously ignored `font_weight`; they now query `fontdb`
  with the requested weight, stretch and slant, so bold text selects a bold face
  when the selected family provides one. (The bundled Inter is Regular only, so
  the default theme's bold titles keep using the regular face.) SVG already
  forwarded the values as attributes.
- **CSS-style font family stacks are resolved in the raster and PDF backends.**
  A `font_family` may be a stack such as `"Inter, 'Segoe UI', sans-serif"`.
  Both backends now try the names left to right and map the generic names
  (`sans-serif`, `serif`, `monospace`, `cursive`, `fantasy`) onto the system
  families. Previously the raster backend passed the whole stack to `fontdb` as
  a single family name, so every requested system font was ignored and text
  fell back to the bundled Inter.
- **Missing glyphs fall back per character.** A stack now resolves to an ordered
  candidate chain (the requested faces, a curated system fallback, then the
  bundled Inter). The raster backend draws each character with the first face
  that contains it and the PDF backend splits the string into runs, so Latin,
  CJK and symbols such as `²` render correctly even when the primary font does
  not cover them.
- **Raster text is drawn at the requested em size, and its outlines match the
  advances that position it.** The raster backend scaled outlines by
  `units_per_em` while positioning them with advances based on the font's line
  box, so a glyph could be wider than its own advance: a label such as `2.0`
  read as `20` because the oversized `2` covered the decimal point. Aligning the
  outline with the advance was not enough on its own, because `ab_glyph`'s
  `PxScale` is a line-box height, not an em: the same mismatch made PNG text
  17-30% smaller than SVG and PDF at the same `font_size` (Inter's line box is
  1.21x its em, Microsoft YaHei's 1.32x, PingFang SC's about 1.4x). Text is now
  shaped through one em-based layout in `core::font` — `em_scale` per face,
  `shape`, `line_metrics`, `run_width` — so one em is `font_size` pixels in
  every backend and a fallback glyph is the same size as the primary face's
  glyphs (`m` and `²` in `m²` used to differ by 17%).
- **CJK labels are measured at their real width when laying out.** The text
  width estimate treated every non-ASCII character as 0.55em, so a four
  character Chinese legend entry was allotted about 2.2em while it draws at 4em
  and was clipped at the figure edge (in SVG as well as PNG). East Asian
  Wide/Fullwidth characters now count as one em.
- **Linux and CJK-system fallbacks are actually reachable.** The fallback chain
  reused the theme's default family stack, which is Latin-first and lists no
  Linux CJK family, so a container with only `Noto Sans CJK` installed still
  drew `.notdef` boxes. Coverage now has its own list
  (`FALLBACK_FONT_STACK`) with the CJK families of every supported platform,
  kept separate from the theme's default so adding coverage cannot change how a
  default chart looks.
- **Unknown font families are no longer swallowed.** A stack in which no name
  resolves now returns `ChartonError::Font` from `to_png()` / `to_pdf()` instead
  of silently drawing with Inter. Mixed stacks (some names missing) still work,
  and generic names such as `sans-serif` resolve through the bundled face.

### Changed

- **`with_font_scale` now scales the text layout, not just the glyphs.** Axis
  title/tick padding, the main title padding, legend spacing, and facet strip
  padding scale with the font. Enlarging text without its surrounding gaps made
  axis titles crowd their tick labels; the Nushell plugin's default `1.5` was
  visibly tighter than the library at `1.0`. The default layout is unchanged
  because the scale defaults to `1.0`.
- **`Theme::label_padding` is now the whole tick-label ↔ axis-title gap.** The
  renderer previously added a hidden 5px constant to it; that constant is gone
  and the default `label_padding` is `10px`, so the default gap is unchanged.
  A custom `with_label_padding` value now describes the whole gap rather than
  half of it.
- **Reversing a numeric category axis is now rejected.** `with_reverse` on an
  axis built with `with_category_labels` would flip the labels without flipping
  the numeric positions, so every mark would sit under the wrong label. The
  engine now reports the unsupported combination instead of drawing a wrong
  axis; reorder the categories instead.
- **Raster text is slightly larger, and uses no hidden letter spacing.** With
  the em fix above, PNG text grows by the font's line-box ratio (about 17% for
  Inter, 24% for Microsoft YaHei). The raster backend also added a hard-coded
  0.3px of tracking after every character that SVG and PDF never applied, and
  that pushed centre- and right-anchored text past its own measured width; it is
  gone. PNG images will look different. SVG and PDF output is unchanged apart
  from the CJK label-width fix above.
- **Raster output is now WYSIWYG: `with_size(w, h)` produces a `w × h`
  image.** `scale_factor` now defaults to `1.0` instead of `2.0`, so the size
  you configure is the size you get. Sharpness is no longer the caller's
  problem: `to_png()` renders internally at 2x and box-downsamples, skipping
  the extra pass for very large images or when the requested density is already
  >= 2x.
- **`with_scale_factor` is now purely a pixel-density knob** for explicitly
  requesting a higher-density asset (Retina, print, terminal image fitting). It
  no longer affects the default output size or anti-aliasing. Its purpose and
  interaction with `with_size` are now documented on the method.
- **Raster size arithmetic no longer truncates fractional scale factors**
  with `as u32`; internal and output sizes are rounded consistently.
- **`RenderBackend::draw_text` now returns `Result<(), ChartonError>`** so that
  backends which resolve fonts themselves (PNG, PDF) can report a bad family.
  SVG and WGPU, which defer font selection to the viewer or host, return
  `Ok(())`.

### Documentation

- **New "Fonts & Text Rendering" chapter** in the mdbook documents the stack
  syntax, the fallback chain, the strict unknown-family error, the per-backend
  behaviour, and why CJK is served from system fonts rather than bundled.

## [0.8.4] - 2026-10-11

### Added

- **`Theme::with_font_scale(factor)`** multiplies every font size (title, axis
  labels, tick labels, legend, facet labels) in one call. Handy for rendering
  the same chart at a larger text ratio, e.g. when fitting it into a terminal.
- **`MarkRect::with_cell_padding(padding)`** grows (or shrinks) each heatmap
  tile on every side, in device pixels. The default is `0.5`.
- **`RowAccessor::entries()`** returns the current row as `(column name, value)`
  pairs, so a `transform_calculate` callback can serialise the whole row (for
  example to hand it to an external expression evaluator).

### Fixed

- **Heatmap tiles no longer show white seams.** The raster backend drew a
  hairline for a zero-width stroke; it now skips zero-width strokes, matching
  the SVG backend. `rect` / `density_2d` also overlap their tiles by the default
  `cell_padding` so anti-aliasing cannot leave a gap between neighbours.

## [0.8.3] - 2026-10-06

Lockstep version bump so the library and its Nushell plugin keep one version
number. The library itself is unchanged from 0.8.2; the fixes in this release
are in `nu_plugin_charton` (see its changelog).

## [0.8.2] - 2026-10-05

Packaging and discoverability release. There are no API changes; charts render
identically to 0.8.1.

### Changed

- **Crate metadata.** `Cargo.toml` now declares `keywords` (`plotting`,
  `charts`, `visualization`, `polars`, `grammar-of-graphics`), `categories`
  (`visualization`, `science`, `graphics`, `wasm`), `homepage`, `documentation`
  and `readme`. The `description` now names the distinguishing features
  (Altair-style declarative plotting, Polars, SVG/PNG/PDF, Wasm) instead of
  internal architecture. This affects placement and ranking on crates.io and
  lib.rs only.

### Documentation

- **docs.rs builds with optional features enabled.** A new
  `[package.metadata.docs.rs]` section selects `png`, `pdf`, `geo`, `arrow` and
  `parallel`, so the APIs behind those features are visible on docs.rs — they
  were previously hidden because docs.rs built with no features. `wgpu` is
  intentionally excluded to keep the docs.rs build within its time budget, and
  will be added once a local `cargo doc --all-features` proves it fits.

## [0.8.1] - 2026-10-05

### Added

- **Dashed paths and polygons.** `mark_path` / `mark_polygon` (`MarkGeoPath`)
  gained `with_dash([dash, gap])`. The pattern follows the SVG
  `stroke-dasharray` rules and is measured along the path's arc length. The
  geometry renderer previously hard-coded an empty dash, so a dashed contour
  (or a dashed polygon outline) was impossible on any backend. It now works on
  SVG, raster, PDF and WGPU.
- **Convenience composite marks: `mark_violin`, `mark_density`, `mark_contour`
  and `mark_density_2d`.** Each is a *thin recipe* over the existing public
  transforms and renderers — there is no new statistic and no new drawing path:

  | Mark | Expands into |
  |---|---|
  | `mark_violin` | `transform_density` + `transform_band` → polygon renderer |
  | `mark_density` | `transform_density` + area prep → area renderer |
  | `mark_contour` | `transform_contour` → open-path renderer |
  | `mark_density_2d` | `transform_density_2d` + rect prep → rect renderer |

  Inputs come from the encodings, so e.g. `mark_violin` reads the value from
  `y`, the category from `x` and the lanes from `color`. A faceted chart re-runs
  the statistic per panel. Each mark is covered by a test proving it renders
  byte-for-byte identically to the hand-written composition, and can be tuned
  with `configure_violin` / `configure_density` / `configure_contour` /
  `configure_density_2d`.
- **Per-channel display labels.** The `X`, `Y`, `Color`, `Shape` and `Size`
  encodings gained `with_label(…)`. Axis and legend titles now resolve in the
  order: explicit chart label (`with_x_label` / `with_color_label` / …), then the
  channel label, then the field name. The composite marks use this to keep the
  original column names on the axes and legends after they rewrite the encoding
  to generated columns (`x`, `y`, `density`, `level`, …).
- **Floating bars, cumulative sums and reversed axes.** Three general
  capabilities, one per grammar layer, used by the new comparison and time
  recipes:
  - **geometry** — `mark_bar` accepts a `y2` bound, so a bar can *float* between
    two values (a waterfall step, a candlestick body) instead of growing from
    zero. With `y2` present, `color` is an attribute rather than a dodging lane
    (no Cartesian product, no phantom bars), and the y axis is **not** forced to
    include zero — the interval keeps the axis to itself.
  - **statistic** — `transform_window` gains `WindowOnlyOp::CumulativeSum`, a
    running total accumulated in row order (a waterfall's total).
  - **scale** — `alt::y("rank").with_reverse(true)` flips an axis (`alt::x(…)
    .with_reverse(true)` for x). A reversed domain still expands and ticks
    correctly, so a rank axis can put rank 1 at the top. Passing a continuous
    domain backwards (`with_y_domain(max, min)`) does the same.
- **`mark_point` dodges only on a categorical axis.** Colour-grouped points sit
  side by side only when the x axis is discrete: dodging is a category concept,
  and on a continuous axis the offset was scaled by an arbitrary data unit (so a
  narrow numeric range distorted the chart). On a continuous axis the points now
  stay on their own x, lining up with a rule, line or area through them.
  `configure_point(…).with_dodge(false)` still turns the lane off on a
  categorical axis — a dumbbell uses it to keep both ends on its segment.
- **One named default gap for the outline/point family.**
  `Position::DEFAULT_DODGE_SPACING` (`0.2`) is now the single default used by
  `mark_boxplot`, `mark_point` and the band/quantile boxes; fill/interval marks
  (`mark_bar`, `mark_errorbar`) keep `0.0` so they tile. The dodge arithmetic was
  already shared via `Position::offset`; `tests/test_lane_alignment.rs` now also
  locks the layered bar↔error-bar pair.
- **One-sided and overlapping bands: `BandTransform::with_side` and
  `with_overlap`.** `with_side(BandSide::{Both, Left, Right})` chooses which bank
  of the river a band occupies (`Both` is the symmetric violin; `Right` / `Left`
  keep one side, whose flat edge is the centre line). `with_overlap(f)`
  multiplies the width so a band can grow past its lane and overlap its
  neighbour. Both are general geometry/scale options on `transform_band`, and are
  reached from `mark_violin` too via `configure_violin(…).with_side(…)` /
  `.with_overlap(…)`. `with_split` is now explicitly a *two-group* option: a lone
  group stays symmetric instead of silently becoming one-sided. A **ridgeline**
  is `transform_density` + `transform_band(…).with_side(BandSide::Right)` +
  `with_overlap(f)` + `coord_flip`; it deliberately stays a recipe rather than a
  mark — see
  [Composing Your Own](docs/src/gallery/primitives.md#a-ridgeline-from-a-half-band)
  and
  [the mark firewall](docs/src/concepts/design_rules.md#the-firewall-a-mark-must-change-a-cell).

### Fixed

- **WGPU closed-polygon outlines no longer drop their closing edge.** A `Complex`
  path is a closed region, which the SVG/raster/PDF backends close with `Z`; the
  WGPU path shader extrups one quad per consecutive pair and never wrapped, so a
  violin, box or custom polygon outline was left open on the GPU backend.
- **WGPU path strokes now honour the dash pattern.** Dashed contours and area
  outlines render dashed on the GPU backend instead of solid.

### Changed

- **Missing values follow the ggplot2 / Vega-Lite rule, consistently across
  every mark.** What happens to a null (or `NaN`) now depends only on the
  channel it appears in:
  - `x` / `y` — the row is dropped, since there is no position to draw it at.
    On `mark_line` / `mark_area` this breaks the path, so an outage in a time
    series shows as a visible gap.
  - `color` — the row is kept and drawn as a reserved grey `NA` level, listed
    last in the legend. Works for discrete and continuous colour scales.
  - a transform's non-positional grouping (a violin's `group`, a window's
    `groupby`) — kept as an `NA` group.
  - `shape` / `size` — the row is kept and falls back to the default.

  `ColumnVector::unique_values` remains the positional category list (no missing
  values). The new `ColumnVector::labels_with_missing`, `label_with_missing` and
  `has_null` provide the non-positional list and its per-row labels. See
  [Missing Values & Gaps](docs/src/concepts/missing_values.md).

## [0.8.0] - 2026-10-03

### Breaking changes

- `FacetMetrics` gained `per_column_left` and `per_row_bottom` (both `Vec<f64>`)
  so free facets can size axis tracks per column/row. It still derives `Default`,
  so `FacetMetrics { axis_left, axis_bottom, ..Default::default() }` keeps
  working.
- The `Layer` trait gained a required `without_source_data` method. `Chart<T>`
  implements it; external `Layer` implementations must provide it.

### Added

- **Contour plots from general parts.** Two orthogonal primitives, not a
  contour-specific mark or transform:
  - `mark_path` — the general *open* polyline geometry. It connects the rows
    that share a `path_group` in row order (no sorting, no closing) and strokes
    them with the colour channel. `mark_polygon`/`mark_geoshape` are the closed,
    filled form of the same geometry.
  - `transform_contour` — marches squares over a regular `x`/`y`/`z` grid and
    emits `(x, y, path_group, level)` iso-lines.
  - `transform_density_2d` — estimates a bivariate kernel density onto a grid,
    so scattered points become a density field. It feeds the same contour
    transform: `scatter → density_2d → contour → mark_path` is the classic
    density contour (`kdeplot` / `geom_density_2d`).

  A contour plot is `transform_contour` + `mark_path`; the same pieces draw
  custom curves and parallel coordinates.
- **Violin plots, composed from basic parts.** There is deliberately no violin
  mark and no violin-specific transform. Two recipes cover every layout:

  - *Reuse* (Vega-Lite / Altair style): `transform_density` + `mark_area` with
    `StackMode::Mirror` (`with_stack("mirror")`) draws single and faceted
    violins with no violin-specific code.
  - *Geometry* (ggplot2 `stat_ydensity` style): `DensityTransform::with_groupbys`
    groups by `[category, group]` at once; `transform_band` is the general band
    geometry that draws the symmetric outline and applies a `Position`;
    `transform_quantile_box` adds the inner inter-quartile box and median as a
    second polygon layer. All reuse the shared KDE core.

  `mark_polygon` (an alias of the shared polygon renderer) is the geometry.
- **General band and box geometry.** `transform_band` turns a value axis and a
  half-width column into a symmetric `centre ± width` polygon, with a `Position`
  for dodging and a `split` mode for two-sided bands. `transform_quantile_box`
  computes per-group quartiles and emits the inter-quartile box and median as
  polygons. Neither is violin-specific: they are the reusable geometry behind
  violins, rainclouds and any placed ribbon.
- `Position`, a data-space position adjustment (`Identity` / `Dodge`). Offsets
  are measured in category steps, so every geometry can share one layout.
- `BandTransform::with_split` draws two groups as the left and right halves of
  one band.
- `DensityTransform::with_groupbys` groups a density estimate by several fields
  at once (for example `["Sex", "Species"]`), which is what dodged and split
  violins need.
- `StackMode::Mirror` / `with_stack("mirror")`: draws each series symmetrically
  around zero (`-value/2 .. +value/2`), independently of the others. This is the
  Vega-Lite `stack: "center"` behaviour applied per series.
- `alt::x(...).with_category_labels("field")`: a discrete position scale that
  reads numeric positions while drawing integer ticks labelled from `field`.
- `ExplicitTick::Labeled` and `IntoExplicitTicks` for `Vec<(f64, &str)>` /
  `Vec<(f64, String)>`, for hand-labelled numeric ticks.
- `Dataset::column_arc`: a shared (`Arc`) handle to a column.
- **`DensityTransform::with_trim`.** Optional per-group trimming: with
  `with_trim(true)` each group is evaluated over its own observed `[min, max]`
  (matching ggplot2 `geom_violin`, `trim = TRUE`, and Altair's violin), so
  violins of different spread get different heights and no near-zero tails.
  The default stays `false`, so a density plot keeps its shared, 30 % extended
  tails (`geom_density`). The violin examples opt in.

### Changed

- **Violin width now matches the box plot and point marks.** A violin has a
  separate *span* (total width of one category's group, default `0.7`) and
  *width* (maximum width of a single violin, default `0.5`), dodged violins use
  the same 20 % gap (`Position::dodge()`), and the violin takes the same
  discrete-axis padding as the box plot. A grouped violin group is now exactly
  as wide as a grouped box plot or scatter, and its leftmost violin no longer
  touches the axis.
- **Dodge has one implementation.** `Position::item_width` / `Position::offset`
  own the side-by-side arithmetic; the bar, box plot, error bar and point
  renderers call them instead of each re-deriving the same formula. Output is
  byte-for-byte unchanged.
- **Statistics run per facet panel.** A layer keeps its pre-statistic rows and a
  panel re-runs the statistic on its own subset, so stacking, normalisation and
  density never leak across panels.
- **Facets honour `Free` / `FreeX` / `FreeY`.** Each panel trains its own x
  and/or y scale from that panel's layers; aesthetic scales stay shared. Axis
  tracks are sized per panel column and row, so a panel with short labels does
  not reserve space only another panel needs. `FacetMetrics` now carries
  per-column/per-row extents.
- **Zero-copy columns.** The bar, area and density transforms capture a
  lightweight *type prototype* instead of copying a whole column to restore its
  output type; `take_rows` shares columns for a full in-order slice. A
  non-faceted chart releases each layer's pre-statistic snapshot before drawing,
  so a long-lived chart does not keep the raw rows a per-panel statistic would
  need.

### Fixed

- **A transform never silently overwrites its own output.** When a generated
  column name would clash with a copied-back category/group column (for example
  a category column already called `x`), the transform now returns a clear error
  instead of overwriting the computed column.
- **A mirrored or centered area no longer sits flush against the axis.** A
  violin built as `mark_area` with `stack: "mirror"` / `"center"` is symmetric
  about zero, but it was given the asymmetric "grows from a baseline" padding,
  so its lower half touched the axis (a lone violin had no gap at all, unlike a
  box plot). It now gets the same 5 % padding on both ends.
- The polygon renderer no longer applies the shared colour scale to layers that
  did not map a colour (a violin's inner box used to inherit the outline's
  colours).

### Documentation

- New *The Layer Pipeline: Data → Stat → Position → Geom* concept chapter, and
  the *Statistical Distributions* and *Box & Violin Combinations* gallery pages
  rewritten around it. See `examples/violin.rs`, `grouped_violin.rs`,
  `split_violin.rs` and `raincloud.rs`.
- **New Cookbook section.** A [recipe index](docs/src/gallery/index.md) plus one
  page per chart family — Violin, Distributions, Bars & Error Bars, Line, Area,
  Strip/Rug, Circular, Heatmaps, Scatter, Contours, Faceting, Geospatial. Every
  code block is a real, compiled `examples/*.rs` pulled in with `{{#include}}`,
  so the book cannot drift from the API.
- **Curated gallery images.** Smoke-test examples moved into `tests/`, and tests
  and dev demos now write to `target/` instead of the repository. CI now fails
  if a committed image under `docs/src/images/` is not referenced by a Markdown
  page.
- **New *Transforms & Columns* reference.** Every transform's input and output
  columns are now documented in one place
  (`docs/src/grammar/transforms.md`), so a composed pipeline never relies on a
  hidden column name (`density`, `path_group`, `level`).

## [0.7.1]

No API changes. This release bumps the version to stay in lockstep with
`nu_plugin_charton` 0.7.1.

## [0.7.0]

### Added

- `ThemeMode` (`Light` / `Dark`), with `Theme::light()`, `Theme::dark()`,
  `Theme::with_mode()`, and `Theme::is_dark()`. A mode only changes colors, so
  switching between light and dark leaves layout and typography untouched.

### Changed

- Tightened the default canvas margins — `top` 0.05 → 0.025, `right` 0.03 →
  0.02, `bottom` 0.08 → 0.03, `left` 0.06 → 0.025 — so charts use their space
  better. The plot area is now larger; set margins explicitly to restore the
  previous look.
- Reduced the per-axis edge buffer from 10px to 4px. The canvas margins already
  provide the outer breathing room, so the buffer is now only a small safety
  gap.

### Fixed

- Legend symbols for size-only and shape-only legends now use the theme's
  legend ink instead of a hard-coded `#333333`, which was nearly invisible on
  dark backgrounds.

[0.10.1]: https://github.com/wangjiawen2013/charton/releases/tag/v0.10.1
[0.10.0]: https://github.com/wangjiawen2013/charton/releases/tag/v0.10.0
[0.9.3]: https://github.com/wangjiawen2013/charton/releases/tag/v0.9.3
[0.9.2]: https://github.com/wangjiawen2013/charton/releases/tag/v0.9.2
[0.9.1]: https://github.com/wangjiawen2013/charton/releases/tag/charton-v0.9.1
[0.9.0]: https://github.com/wangjiawen2013/charton/releases/tag/v0.9.0
[0.8.5]: https://github.com/wangjiawen2013/charton/releases/tag/v0.8.5
[0.8.4]: https://github.com/wangjiawen2013/charton/releases/tag/v0.8.4
[0.8.3]: https://github.com/wangjiawen2013/charton/releases/tag/v0.8.3
[0.8.2]: https://github.com/wangjiawen2013/charton/releases/tag/v0.8.2
[0.8.1]: https://github.com/wangjiawen2013/charton/releases/tag/v0.8.1
[0.8.0]: https://github.com/wangjiawen2013/charton/releases/tag/v0.8.0
[0.7.1]: https://github.com/wangjiawen2013/charton/releases/tag/v0.7.1
[0.7.0]: https://github.com/wangjiawen2013/charton/releases/tag/v0.7.0
