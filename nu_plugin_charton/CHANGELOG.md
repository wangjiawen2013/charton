# Changelog

All notable changes to `nu_plugin_charton` are documented here. Releases are
tagged `vX.Y.Z`: the three crates share one version, and the same tag announces
`charton` and `charton-cli`. Each release names the Nushell release the plugin is
built against; that is not implied by the version number.

## [Unreleased]

### Added

- **`inline_style: text` — the new default.** The plugin now draws the chart on
  the terminal's character grid instead of downsampling a bitmap into it:
  labels are real characters, axis lines and ticks are `─`/`│`, points and
  curves use braille, and a filled area's interior becomes `█`. It needs nothing
  from the terminal beyond UTF-8 and colour, so it works over SSH, inside tmux
  and in an editor's terminal pane, and a chart's labels stay readable.
- Delivery is resolved by `charton::delivery`, the same policy `charton-cli`
  runs, so the two front-ends cannot disagree about `-o`, `--raw` or `--inline`.
- **`--levels` (`contour`) and `--grid-size` (`density-2d`).** These name what
  `--bins` meant on each mark, so a flag no longer changes meaning with the
  mark. `--bins` is still accepted on both as the older spelling, and draws the
  identical chart.
- **`--stack zero` and `--aggregate avg`/`average`.** The stacking and
  aggregation vocabularies are now parsed by `StackKind::from_wire` and
  `AggregateSpec::from_wire`, which is also what `charton plot` calls, so both
  shells accept the same words and produce the same value (`Zero`, `Mean`).
- **A contract test against the CLI's flag table.** Every flag a mark signature
  declares must have a row in `charton_cli::vocabulary`, with the same short
  letter and the same mark scope; the plugin cannot gain a flag that the
  published reference table does not list.

### Changed

- **The `geo` command is gone; maps are the `polygon` mark.** `--geojson` now
  belongs to `charton polygon` and requires `--coord geo`:
  `charton polygon --geojson world.geojson --coord geo -c POP_EST`. The command
  list now matches Charton's public mark list exactly, and the same name is used
  by the document and the CLI. `charton geo` is no longer registered.
- **The default renderer is `text`, not `halfblock`.** The chart is drawn on the
  terminal's character grid, so its labels stay readable; `halfblock` stays for
  one purpose, a cell that carries two colours.
- **Three delivery flags instead of five.** `--inline-style`, `--no-inline` and
  `--force-inline` are gone: `-o` saves a file and draws nothing, `--inline`
  draws the chart (and composes with `-o`), and `--inline STYLE` chooses the
  renderer for one command. Without a style, `inline_style` in config or
  `CHARTON_INLINE_STYLE` supplies the default.

## [0.9.2] - 2026-11-29

Targets **Nushell 0.117** and draws with **`charton` 0.9.2**.

### Changed

- **The plugin is a downloadable binary, not only a `cargo install`.** Each
  `vX.Y.Z` release attaches `nu_plugin_charton-<target>` archives for
  `x86_64-unknown-linux-musl`, `x86_64-pc-windows-msvc` and
  `aarch64-apple-darwin` with a `.sha256` each, plus `install.sh` /
  `install.ps1` one-liners, all built by cargo-dist. Registering the plugin still
  needs `plugin add`; `cargo install nu_plugin_charton` keeps working and drops
  the binary in the same `~/.cargo/bin`.
- **The version is the workspace version.** This crate no longer carries its own
  number: it inherits `[workspace.package] version` like `charton` and
  `charton-cli`, and its `charton` requirement is the `0.9` line rather than an
  exact patch, so a library patch does not invalidate a released plugin.
- **The inline encoders moved to the library.** Half-block, iTerm2, Kitty and
  Sixel framing now live in `charton::terminal` (the `terminal` feature), which
  the CLI also uses. The plugin's flags, defaults and on-screen behaviour are
  unchanged; the two front-ends can no longer drift apart.
- **A channel flag names a column, as it does in the CLI.** `--size` and
  `--shape` are fields (bubble size, shape by category); a fixed value is
  `--mark-size` / `--mark-shape`, beside the existing `--mark-color` and
  `--mark-width`. `--size-by` and `--shape-by` are gone, and a `--layer` record
  writes `size: <column>` / `shape: <column>` instead of `size_by` / `shape_by`.
  A fixed size in a layer still lives in its `style` record (`style: {size: 8}`),
  so the rule holds at both levels: bare name = channel, `style` = constant.
- **The same five short flags as the CLI**: `-x`, `-y`, `-c`, `-o`, `-t`. Nothing
  else takes a short form, in either front-end, so a letter means one thing.

### Added

- **`charton render` draws a JSON chart document.** The document is the same
  Vega-Lite v5 subset the CLI writes and the MCP server validates, so a chart
  can be committed, reviewed in a diff, and replayed instead of retyped as
  flags. Pass it as a path (`open sales.csv | charton render chart.json`) or
  pipe it (`open chart.json | charton render`). A piped table replaces the
  document's `data`; a document read from the pipeline keeps its rows inline.
  The command shares the mark commands' delivery flags (`-o`, `--raw`, `--png`,
  `--width`, `--height`, `--scale`, `--font-scale`, `--inline-style`), so both
  descriptions of a chart end in one delivery path.

## [0.9.1] - 2026-11-13

Targets **Nushell 0.117** and draws with **`charton` 0.9.1**.

### Changed

- **The `nu-plugin`/`nu-protocol` pins move to `0.117`**, which is the release
  line this version is built against. Nothing in the command surface changes.
- **An iTerm2 frame carries only the parameters that change how the image is
  shown**: `inline`, `width`/`height` in cells, and `preserveAspectRatio`. The
  payload type is omitted (the protocol infers it from the magic number) and so
  is the byte count, which the terminal reads from the payload itself. Optional
  parameters that we do not need are optional parameters a terminal's parser
  can get wrong.
- **An inline chart is written as a frame: `CR + payload [+ rows] + CR`.** The
  leading CR starts the chart at the left margin the cell budget sized it for and
  keeps a long escape string away from the right edge, where a terminal could
  wrap it mid-sequence. iTerm2 and Sixel already move the cursor below the image,
  so they only need the closing CR. Kitty is sent with `C=1` and the frame
  reserves the image's rows itself, because the protocol only promises the
  cursor ends up *after* the image — ambiguous for an image narrower than the
  terminal. A chart therefore takes exactly the rows it draws, with no blank line
  before the prompt, and the frame goes out as a single write.

### Fixed

- **A failed write to the terminal is reported.** The escape sequence used to be
  written with the result discarded, so a closed pipe or a rejected sequence
  showed up as a silently blank chart; it now fails with the renderer's name and
  the I/O error.

## [0.9.0] - 2026-10-24

### Added

- **`--description <string>`**, next to `-t/--title`: describes the chart for
  assistive technology. It is exported as the SVG `<desc>` (and, through the
  library, as the PDF figure's alternative text) and is never drawn.
- **`--tick-count <int>`** asks every axis for about that many ticks, for
  figures that must match a reference or a row of panels. It is a per-command
  flag, not a config key: omitting it keeps charton's automatic, label-aware
  fit, which adapts to each panel. Explicit `--x-ticks` / `--y-ticks` values
  still win.
- **GeoJSON polygons keep their holes.** `geojson_to_dataset` now emits
  `_ring_id`, and `charton geo` feeds each ring to the renderer as a subpath of
  one even-odd path, so interior rings render as real holes.

### Changed

- **Exported SVG files are semantic documents.** They now carry role classes,
  identity attributes and an accessible name (title + description), so a page
  stylesheet can restyle an exported chart without re-rendering it. Nothing else
  about the output changes; a chart without a description is unaffected.
- **Ticks follow the rendered labels.** The count now adapts to the label text
  (long dates or category names get fewer ticks) instead of assuming a fixed
  pixel budget, so labels no longer collide on wide-format charts and a larger
  `--width`/`--height` no longer makes the axis denser. `--font-scale` also
  changes the count naturally: bigger text gets fewer labels.
- **Explicit tick values size the axis band.** Long `--x-ticks`/`--y-ticks`
  labels are measured into the margin, so they are no longer clipped.
- **`charton geo` draws through the same axis pipeline as the other marks**, so
  its grid, labels, tick density, theme colours and label rotation now match
  cartesian charts (previously it used a separate renderer with eight fixed
  ticks and a hard-coded axis colour).

### Fixed

- **`charton path` now applies `--color` to the stroke and honours `--dash`.**
  Previously the single-colour style was written to the mark's fill, which an
  open path never paints, so `--color` had no visible effect.

## [0.8.5] - 2026-10-17

### Added

- **`--italic` on `charton text`** (and `italic: true` in a `--layer` style
  record) requests a slanted face. It pairs with the existing `--weight`; both
  now reach the renderer, which selects the matching face when the font family
  provides one.

### Changed

- **Chart text drawn to PNG is slightly larger.** Charton's raster backend now
  interprets `font_size` as an em size, the same as SVG and PDF, so the labels,
  ticks and legend in `-o chart.png` and in inline output grow by the font's
  line-box ratio (about 17% for the default Latin stack, more for CJK fallback
  faces). The rest of that sizing fix left the layout alone: titles and legends
  were always measured in ems, so they now fill the space that was reserved for
  them. `--font-scale` still defaults to 1.5; lower it if you prefer the
  previous size.
- **`charton violin` no longer draws the inner box.** It was composing a
  `quantile-box` into the atom, so it did not match Charton's `mark_violin`
  (`examples/violin.rs`). `charton violin` is now the plain density outline.
  The inner-box form (`examples/violin_box.rs`) stays a recipe — the same
  outline plus a `quantile-box` layer — exactly as the raincloud recipe already
  spells out; no new mark was added for it.
- **The default raster scale now follows `charton` (1.0).** `--scale` and the
  `scale` config key are optional; when unset the plugin no longer forces 2.0,
  so `-o chart.png` writes an image whose size equals `--width × --height`
  (the library supersamples internally, so it stays sharp). Pass `--scale 2.0`
  to request a higher-density asset. Inline bitmap protocols still auto-fit the
  raster to the terminal, and an explicit `--scale` still disables that.
- **Inline rendering uses an explicit transport; the default is `halfblock`.**
  The plugin does not inspect terminal-brand variables (`TERM_PROGRAM`,
  `KITTY_*`, `WEZTERM_*`, ...), which are brittle across terminals, versions, and
  SSH. Choose the renderer with `--inline-style`, `CHARTON_INLINE_STYLE`, or
  `inline_style` in config (flag > env > config > `halfblock`) — set it once per
  terminal and no terminal names are needed in the code. `charton-probe` also
  no longer reports brand-specific variables.

### Fixed

- **Y-axis titles no longer crowd their tick labels at the default
  `--font-scale 1.5`.** Charton now scales the text-adjacent spacing with the
  font, so the gap between the axis title and tick labels keeps the same
  proportion as at scale `1.0`.
- **Ridgeline recipes no longer need `--x-expand`.** Charton now trains a
  category axis from the numeric positions the band emits, so an overlapping
  ridge expands the axis automatically. `--x-expand` remains available for
  fine-tuning the breathing room.
- **`assets/waterfall.csv` now matches `examples/waterfall.rs`.** It was missing
  the opening and closing `Total` rows, so the recipe's `calculate` — which
  anchors `Total` steps at zero — never took that branch and drew a truncated
  chart.
- **`--y2` is no longer dropped on the `--transform` route.** That path encoded
  only `x`/`y`/`color`, so a floating bar — the waterfall recipe — grew from
  the baseline and dodged colour into lanes instead of spanning `y` to `y2`.
  The `bar` case now encodes `y2` like the non-transform branch, so the recipe
  reproduces the library example.

## [0.8.4] - 2026-10-11

### Changed

- **Marks are now subcommands.** `charton -g bar ...` becomes `charton bar ...`.
  Every mark is registered as `charton <mark>` (`charton point`, `charton line`,
  `charton density`, …), and each one declares only the flags it understands, so
  `help charton bar` and `charton bar --<TAB>` no longer list density or line
  options. This is a breaking change; there is no `-g`/`--geom` flag anymore.
- **The mark list now matches Charton's.** Only the real marks remain
  (`point`, `line`, `path`, `polygon`, `bar`, `area`, `rect`, `rule`, `text`,
  `tick`, `hist`, `boxplot`, `violin`, `errorbar`, `density`, `density-2d`,
  `contour`, `geo`). The Tier-3 recipes are gone as commands.
- **Recipes are written from the grammar primitives.** The `ridge`, `ecdf`,
  `candlestick`, `dumbbell`, `lollipop`, `range`, `slope`, `bump`, and
  `waterfall` subcommands are removed. Use the new `--transform` flag (Charton's
  public transforms: `density`, `density-2d`, `contour`, `band`,
  `quantile-box`, `window`) together with `--layer`, `--path-group`, and a
  floating `bar` (`--y2`). The README and the book show each recipe written out.
- **`beeswarm` is `charton point --layout beeswarm`**, matching Charton, where
  the swarm is a point layout rather than a mark.
- **`path` and `polygon` are available**, with the `--path-group` encoding
  channel; `bar` supports floating bars via `--y2`.
- **Flag values autocomplete.** `get_dynamic_completion` now suggests enum
  values for `--stack`, `--aggregate`, `--coord`, `--density-kernel`, `--shape`,
  `--interpolation`, `--layout`, `--x-scale`/`--y-scale`, `--legend`, `--theme`,
  `--inline-style`, `--facet-strategy`, `--color-map`, and others.
- **`--layer` accepts a bare mark name.** `--layer {geom: point}` can now be
  written `--layer point`; the layer inherits the primary encoding, and a list
  may mix names and records.

### Added

- **`--transform {op: calculate, as: <col>, expr: {|row| ...}}`** runs a Nushell
  closure for every row, matching Charton's `transform_calculate`. The row is a
  record, so the closure can read columns produced by earlier transforms — this
  is how the waterfall recipe computes its `base` column, with no `reduce`.
- **`--font-scale` (and the `font_scale` config key)** multiply every chart
  font. Charts are fitted into the terminal, where Charton's base sizes look
  small, so the default is now **1.5**; pass `1.0` for Charton's original sizes
  or up to `2.0` for even larger text. Built on the new
  `charton::Theme::with_font_scale`.
- **`--x-expand` / `--y-expand` accept `[low, high]`** for an asymmetric,
  additive padding in axis units, and now also apply to the `--transform` /
  `path` / `polygon` route. This is what gives a ridgeline's top ridge headroom
  so it is not clipped.

### Fixed

- **A typo in a column name now reports the available columns** instead of
  surfacing a low-level `Column 'x' not found` from the renderer.
- **Heatmaps no longer show white seams between cells.** A zero-width stroke is
  no longer rasterized, and tiles overlap by `--cell-padding` (default 0.5
  device pixels). Pass a negative `--cell-padding` to open a deliberate gap.
- **Hand-written violins and ridges share the category axis** with points and
  boxes. A `band` or `quantile-box` transform now labels the x axis with its
  `center` / `category` column, so the layers line up instead of conflicting on
  a linear-vs-discrete scale.
- **A `--layer` `style` record accepts every styling field.** `mark-width`,
  `cell-padding`, `cap-length`, `outlier-size`, `loess`, `loess-bandwidth`,
  and the boolean `center` / `outliers` switches were previously ignored; keys
  now take kebab- or snake-case, and an unknown key or wrong value type is an
  error instead of a silent no-op.

## [0.8.3] - 2026-10-06

### Fixed

- **The cookbook recipes now use the right data shape.** Each example in the
  README and the book reads a purpose-built table from `assets/` instead of the
  single `data.csv`, which only suits the distribution marks. With the old
  shared table the series charts degenerated: `bump` ranked one row per period
  (every series stuck at rank 1), `waterfall` summed all 150 rows,
  `dumbbell`/`lollipop`/`range` drew dozens of overlapping marks per category,
  and `slope` became an ordinary line chart.
- **`-g slope` and `-g bump` keep their dots on the line.** With a discrete x
  the dots were dodged into colour lanes while the line was not, so the points
  and the trajectories did not meet. Colour is now an attribute, not a lane.
- **`-g candlestick` distinguishes up days from down days.** `assets/ohlc.csv`
  gained a `direction` (`Up`/`Down`) column, and the recipe passes
  `-c direction --x-angle -45`, so up and down days get different colours and
  the date labels no longer overlap.

### Changed

- **`dumbbell`, `lollipop` and `range` recipes add `--flip`**, matching the
  horizontal layout of the library's cookbook examples.
- **The README documents the sample data.** A table lists every file in
  `assets/`, its columns, and the chart that uses it.

## [0.8.2] - 2026-10-05

### Changed

- Version bumped in lockstep with `charton` 0.8.2 so the pair keeps a single
  version number (see the library changelog for the metadata/docs.rs changes).
  No functional changes; the plugin still targets Nushell 0.116.

## [0.8.1] - 2026-10-05

### Added

- **Cookbook recipe geoms.** Eight new `-g` names, each a composition of the
  existing marks (no new mark): `ridge` (a one-sided, overlapping violin),
  `dumbbell` (`-x`/`-y`/`--y2`, a rule with two dots), `lollipop` (a rule from
  zero capped with a dot), `range` (a rule between `--y` and `--y2`), `slope`
  (two periods joined per `-c` series), `bump` (a `Rank` window over time with a
  reversed axis), `waterfall` (a cumulative sum drawn as floating bars), and
  `candlestick` (a `--low`/`--high` wick plus an open/close floating bar; the
  two new flags are `--low` and `--high`). These mirror the cookbook recipes
  exactly, and inherit the shared lane/gap conventions, so a `candlestick` body
  lines up with a `-g bar`, and a `ridge` with a `-g violin`.
- `-g density_2d`: a 2D kernel density drawn as a heatmap. `-x` and `-y` are
  the two columns whose joint density is estimated, and `--bins` sets the grid
  size per axis (the heatmap cells are matched to the grid). It is the filled
  counterpart of the `-g contour` density form.

## [0.8.0] - 2026-10-03

### Fixed

- `-g violin` now works when the user's columns are named `x`, `y` or
  `path_group`: the composition builds its intermediate density/band/box columns
  under private names, so they can no longer collide with — or silently
  overwrite — the source columns.
- The `--help` text for `-g/--geom` now lists every chart type the command
  accepts (it was missing `density`/`kde` and `ecdf`), and `--interpolation` no
  longer advertises a `monotone` option that does not exist.

### Added

- `-g violin`: a violin plot, composed from a density outline and an inner
  quartile box. Use `-x` for the category and `-y` for the value; add `-c` to
  dodge one violin per group. The group width matches `-g boxplot` and
  `-g point`, and the outline is trimmed to each group's data range (ggplot2
  `trim = TRUE`) rather than fading into a thin tail.
- `-g contour` with `--z`: iso-lines of a regular `x`/`y`/`z` scalar grid, drawn
  as open paths and coloured by level. `--bins` sets the number of levels,
  `--stroke <color>` draws a single-colour contour instead, and omitting `--z`
  estimates a 2D density first (a density contour).

## [0.7.1]

### Added

- Bundled sample datasets under `assets/`: `data.csv`, `sales.csv`, and
  `world.geojson`.

### Changed

- The Quick start examples now read the bundled `assets/` files, so they run
  out of the box from a clone.
- Simplified the install instructions for end users.

### Fixed

- Inline charts now leave the cursor at the start of the next line, so the
  shell prompt is no longer indented by the image width. All inline frames end
  with CRLF and a cursor resync for terminals whose image protocols park the
  cursor at the image edge.
- Polar bar charts now distinguish the two shapes charton defines: omitting `-x`
  produces a pie, or a donut with `--inner-radius`; keeping `-x` maps it to the
  angle for a rose / Nightingale chart. Previously every polar bar chart was a
  rose.

## [0.7.0]

First public release. Targets Nushell 0.116.

### Added

- `charton` command: build a chart from a pipeline table and draw it inline, save
  it as SVG/PNG, or return the image data to the pipeline.
- Input handling: per-column type inference over all rows (int, float, string,
  bool, datetime; null-aware) from a Nushell `list<record>`.
- All charton marks: `point`, `line`, `area`, `bar`, `boxplot`, `errorbar`,
  `rule`, `tick`, `text`, `rect`/`heatmap`, `hist`, `density`/`kde`, `ecdf`,
  `beeswarm`, and `geo` (GeoJSON choropleth).
- Composition: multi-layer overlays (`--layer`), faceting (wrap and grid),
  cartesian/polar/geographic coordinates, and canvas margins.
- Statistics: kernel density estimation (`-g density`), empirical CDF
  (`-g ecdf`), aggregation (`--aggregate`), binning (`--bins`), and LOESS
  smoothing (`--loess`).
- Encodings: `x`/`y`/`y2`/`color`/`text`, plus `size`/`shape` channels and
  their legend labels.
- Scales and axes: linear/log/discrete/temporal scales, domain overrides, axis
  padding, explicit ticks, and label formatting.
- Appearance: light/dark themes, continuous color maps, palettes, background
  color, legend placement, and grid control, plus mark-level styling.
- Output: inline terminal rendering (Kitty graphics, iTerm2 inline images,
  Sixel, truecolor half-blocks) auto-detected with an override, SVG and PNG
  export, and `--raw` piping.
- Configuration via `$env.config.plugins.charton`.
- `charton-probe` diagnostic command behind an off-by-default `probe` feature.

[0.9.2]: https://github.com/wangjiawen2013/charton/releases/tag/v0.9.2
[0.9.1]: https://github.com/wangjiawen2013/charton/releases/tag/nu-plugin-charton-v0.9.1
[0.9.0]: https://github.com/wangjiawen2013/charton/releases/tag/v0.9.0
[0.8.5]: https://github.com/wangjiawen2013/charton/releases/tag/v0.8.5
[0.8.4]: https://github.com/wangjiawen2013/charton/releases/tag/v0.8.4
[0.8.3]: https://github.com/wangjiawen2013/charton/releases/tag/v0.8.3
[0.8.2]: https://github.com/wangjiawen2013/charton/releases/tag/v0.8.2
[0.8.1]: https://github.com/wangjiawen2013/charton/releases/tag/v0.8.1
[0.8.0]: https://github.com/wangjiawen2013/charton/releases/tag/v0.8.0
[0.7.1]: https://github.com/wangjiawen2013/charton/releases/tag/v0.7.1
[0.7.0]: https://github.com/wangjiawen2013/charton/releases/tag/v0.7.0
