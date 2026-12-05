# nu_plugin_charton

Turn any Nushell pipeline table into a chart — inline in the terminal, or saved
as SVG/PNG. Built on the [charton](https://github.com/wangjiawen2013/charton)
plotting library.

![charton drawing a bubble chart inline in the terminal](assets/nushell-demo.gif)

```nu
open assets/demo.csv | charton point -x x -y y -c group --size size --theme dark
```

That one line reads the table, infers column types, builds the chart, and draws
it in the terminal. The command is `charton`; the plugin is registered without
the `nu_plugin_` prefix.

> Compatibility: targets Nushell 0.117. The plugin is versioned together with
> `charton` — one `vX.Y.Z` release carries both binaries — but the Nushell
> release it is built against is stated per release. See
> [Compatibility](#compatibility).

## Install

```sh
# Linux / macOS (x64 musl, Apple Silicon) — no Rust toolchain needed
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/wangjiawen2013/charton/releases/latest/download/nu_plugin_charton-installer.sh | sh
```

```powershell
# Windows x64
irm https://github.com/wangjiawen2013/charton/releases/latest/download/nu_plugin_charton-installer.ps1 | iex
```

```sh
# or build it from source
cargo install nu_plugin_charton
```

Both routes leave the binary in `$CARGO_HOME/bin` (`~/.cargo/bin` by default);
the installer also wires that directory into `PATH`. The archives —
`nu_plugin_charton-x86_64-unknown-linux-musl.tar.xz`,
`nu_plugin_charton-x86_64-pc-windows-msvc.zip`,
`nu_plugin_charton-aarch64-apple-darwin.tar.xz` — are attached to the same
[release](https://github.com/wangjiawen2013/charton/releases) with a `.sha256`
each.

`plugin add` needs the path to the executable:

```nu
plugin add ~/.cargo/bin/nu_plugin_charton                        # Linux/macOS
plugin add 'C:/Users/you/.cargo/bin/nu_plugin_charton.exe'       # Windows
```

`plugin add` registers the plugin. To load its commands in the current session,
run `plugin use` (a parser keyword, so it must be on its own line and cannot
share a script with `plugin add`):

```nu
plugin use charton
```

Verify:

```nu
plugin list | where name == charton
[[g, v]; [a, 1] [b, 2]] | charton bar -x g -y v
```

The last command draws inline in an interactive terminal; in a non-interactive
context (`nu -c`, redirected output) it returns the SVG text instead.

> **Want a sharper chart?** The default renderer draws on the character grid —
> labels are real characters, marks are blocks and braille — so it needs nothing
> from the terminal. If yours implements Kitty, iTerm2 or Sixel, add the protocol
> to one command (`--inline kitty`) or set `inline_style` once in `config.nu` —
> see [Inline rendering](#inline-rendering).

---

## The four levels

This plugin has a small vocabulary that recombines into every chart. There are
four levels, from "just draw my rows" to "write a recipe nobody named":

```text
 1. MARKS                2. COMPOSE              3. TRANSFORM              4. COMPOSE + TRANSFORM
 point, hist, …          --layer                 --transform               all three

 draw the rows    →    stack marks      →      rewrite the table     →     full recipes
 ───────────────basic ─────────────           ────────────────── advanced ────────────────────

 charton bar -x c -y v   charton line …           charton polygon …       charton polygon …
                         --layer point            --transform […]         --transform […]
                                                                          --layer […]
```

| Level | You use | When you reach for it |
|---|---|---|
| 1. Marks | `charton point`, `charton hist`, … | almost always — start here |
| 2. Compose | `--layer` | one mark is not enough |
| 3. Transform | `--transform` | no mark computes the numbers you need |
| 4. Compose + transform | `--layer` + `--transform` | a complete recipe |

**Why it is built this way.** Chart *types* are infinite; *marks* and
*statistics* are finite. So the plugin exposes exactly Charton's public marks
and public transforms — no more — and gives you the two ways to combine them:
layering and transforms. A chart nobody named (ridgeline, candlestick,
waterfall, raincloud, …) is a composition across Levels 2–4, not a missing
command. The trade-off is explicit: the first level is a one-liner, the last
levels ask you to know the pieces — but the vocabulary never grows, and a
brand-new chart type needs no plugin change.

Most charts are Level 1. Levels 2–4 exist so that "not a built-in chart
type" never means "not possible".

---

## Level 1 — Marks

A *mark* is the thing that draws. `charton <mark>` picks one; each command
declares only the flags it understands, so `help charton bar` and
`charton bar --<TAB>` stay focused. There are two kinds:

- Primitives draw the rows as they are: one row in, one shape out. `-x` /
  `-y` name existing columns.
- Atoms run one canonical statistic first, which replaces the table,
  then draw its output. `-y` is often a generated column (`count`, `density`, a
  five-number summary, …).

| Kind | Marks |
|---|---|
| Primitives | `point` `line` `path` `polygon` `bar` `area` `rect` `rule` `text` `tick` |
| Atoms | `hist` `boxplot` `violin` `errorbar` `density` `density-2d` `contour` |

A geographic choropleth is not a separate mark: it is the ordinary `polygon`
mark under `--coord geo`, with `--geojson` naming the file. `-c` maps a property
column to fill colour.

The verbs are Charton's marks. Two names differ in shape, not meaning:
`beeswarm` is `point --layout beeswarm` (a point mark with a placement
strategy), and `quantile-box` is a transform rather than a mark, so its box is a
`--layer` record. A `--layer` record accepts short geom aliases (`scatter`,
`box`, `label`, `heatmap`, `histogram`, `kde`, `density2d`, `isoline`), and a
`--transform` record accepts `kde`, `density2d`, `box` (`quantile-box`), and
`calc` (`calculate`).

### Quick start

The mark is the subcommand and `-x` / `-y` name the columns. That is the whole
essentials:

```nu
# Draw inline
ls | charton bar -x name -y size

# Save instead — the format follows the extension
open assets/data.csv | charton line -x date -y value -o chart.svg
open assets/data.csv | charton point -x group -y score --layout beeswarm -o chart.png

# Or return the image to the pipeline
open assets/data.csv | charton point -x a -y b --raw | save chart.svg
open assets/data.csv | charton point -x a -y b --raw --png | save chart.png
```

Everything else is optional:

```nu
# Colour / group, stack, aggregate
open assets/sales.csv | charton bar -x region -y revenue -c quarter --stack stacked
open assets/sales.csv | charton bar -x region -y revenue --aggregate mean

# Atoms: a density curve, a violin (density outline), a histogram
open assets/data.csv | charton density -x score -c group --opacity 0.5
open assets/data.csv | charton violin -x category -y score -c group
open assets/grid.csv  | charton hist -x x --bins 20

# Contour (iso-lines) and a 2-D density heatmap
open assets/grid.csv | charton contour -x x -y y --z z -o contour.svg
open assets/data.csv | charton contour -x a -y b -o density_contour.svg   # no --z: density first
open assets/data.csv | charton density-2d -x a -y b -o density_2d.svg

# Polar: pie / donut (omit -x so y becomes the slices), rose (x is the angle)
open assets/data.csv | charton bar -y amount -c category --coord polar --inner-radius 0.5
open assets/data.csv | charton bar -x category -y amount -c category --coord polar

# Facets, and a geographic choropleth from GeoJSON
open assets/data.csv | charton point -x a -y b --facet-wrap group
charton polygon --geojson assets/world.geojson --coord geo -c POP_EST -o world.png
```

Every example reads a small CSV from `assets/`:

| File | Columns | Used by |
|---|---|---|
| `data.csv` | `date,value,group,score,a,b,t,v,category,amount` | the distribution marks and the recipes |
| `sales.csv` | `region,quarter,revenue` | grouped and stacked bars |
| `grid.csv` | `x,y,z` | `contour` / `hist` |
| `world.geojson` | — | `polygon --geojson --coord geo` |
| `dumbbell.csv` | `country,y2011,y2021` | the dumbbell recipe |
| `range.csv` | `month,low,high` | the range recipe |
| `slope.csv` | `country,period,rate` | the slope recipe |
| `lollipop.csv` | `language,share` | the lollipop recipe |
| `waterfall.csv` | `step,delta,kind` | the waterfall recipe |
| `ohlc.csv` | `date,open,high,low,close,direction` | the candlestick recipe |

Run the commands from the `nu_plugin_charton/` directory (or prefix `assets/`
with its full path) and swap in your own file and column names.

---

## Level 2 — Compose marks (`--layer`)

When one mark is not enough, stack another on top. `--layer` takes a mark name
(inheriting the primary encodings), a record, or a list. A layer writes only the
fields it changes.

```nu
# a line with its points on top
open assets/data.csv | charton line -x t -y v --layer point

# a rule with a dot at each end — a dumbbell (--flip makes it horizontal)
let ends = [{geom: point, y: y2011}, {geom: point, y: y2021}]
open assets/dumbbell.csv | charton rule -x country -y y2011 --y2 y2021 --flip --layer $ends

# a low--high rule (wick) under a floating bar (body) — a candlestick
let body = {geom: bar, y: open, y2: close}
open assets/ohlc.csv | charton rule -x date -y low --y2 high -c direction --layer $body --x-angle -45
```

More one-liners at this level:

```nu
# range: a single rule; slope: a line with its points; lollipop: a stem + dot
open assets/range.csv    | charton rule -x month -y low --y2 high --flip
open assets/slope.csv    | charton line -x period -y rate -c country --layer point
open assets/lollipop.csv | charton rule -x language -y share --flip --layer {geom: point, y: share}
```

This is the direct translation of Charton's `.and(other_chart)`. It is enough
for anything that is "the same rows, several shapes".

---

## Level 3 — Transform the table (`--transform`)

Some numbers are not in your table yet: a smooth density curve, a running
total, an inter-quartile box. `--transform` computes them first, then the mark
draws the result.

A transform is a record. It has three kinds of keys:

| Key | Meaning |
|---|---|
| `op` | Which operation to run. Required; one of the names in the catalogue below. |
| input keys | The inputs the operation expects. The key name is fixed by the transform; its value is one of your column names. A `density` expects a key called `field`, so `{op: density, field: score}` reads your `score` column. A `density-2d` expects `x` and `y`, so `{op: density-2d, x: a, y: b}` reads columns `a` and `b`. |
| `as` | The names to give the columns the transform writes. Usually a list, e.g. `as: [value, density]`. Omit it to keep the defaults. |

The catalogue below lists each operation's input keys under Reads; the value
you give each key is one of your column names. The density example, stage by
stage:

```nu
#   score (raw values)  ---density-->  value + density (curve points)
#   `field: score`          reads the `score` column
#   `as: [value, density]`  names the two new columns
let curve = {op: density, field: score, as: [value, density]}
# The mark then draws the new columns: x = value, y = density.
open assets/data.csv | charton area -x value -y density --transform $curve
```

| Stage | Columns |
|---|---|
| piped in | `score` — one row per observation |
| the transform reads | `score` |
| the transform writes | `value`, `density` — one row per point on the curve |
| the mark then draws | `-x value` (the position) and `-y density` (the height there) |

`--transform` takes one record, or a list run in order. Each step
replaces the table, so the mark's `-x` / `-y` / `--path-group` name the
columns the last step wrote (its `as` names), not the original columns.

The vocabulary is closed — these are all the transforms:

| `op` | What it computes | Reads | Writes (`as` default) | Example record |
|---|---|---|---|---|
| `density` | 1-D kernel density: a smooth curve | `field` | `<field>`, `density` | `{op: density, field: score}` |
| `density-2d` | 2-D kernel density on a grid | `x`, `y` | `x`, `y`, `density` | `{op: density-2d, x: a, y: b}` |
| `contour` | Iso-lines of an `x`/`y`/`z` grid | `x`, `y`, `z` | `x`, `y`, `path_group`, `level` | `{op: contour, x: x, y: y, z: z}` |
| `band` | A ribbon of a given width around a value (half a violin, a ridge) | `value`, `width` | `x`, `y`, `path_group` | `{op: band, value: value, width: density, center: species}` |
| `quantile-box` | The inter-quartile box outline | `value` | `x`, `y`, `path_group` | `{op: quantile-box, value: score, category: species}` |
| `window` | A running or ranked statistic: one row in, one row out | `field` | the `kind` name | `{op: window, field: value, kind: rank, group-by: [year]}` |
| `calculate` | Any Nushell expression, one row at a time | any columns | the `as` name (required) | `{op: calculate, as: ratio, expr: {\|row\| $row.a / $row.b}}` |

The `op` accepts aliases too: `kde` (`density`), `density2d` (`density-2d`),
`box` (`quantile-box`), and `calc` (`calculate`).

> Full guide: [Writing Transforms in the Nushell Plugin](https://wangjiawen2013.github.io/charton/ecosystem/nushell_transforms.html)
> covers every tuning key (`bandwidth`, `kind`, `side`, ...), the `window`
> kinds, multi-step pipelines, and worked recipes (density, ECDF, ridgeline,
> violin-with-box, waterfall, raincloud).

> `calculate` runs a Nushell closure for every row, and the row is a record, so
> the closure can read any column an earlier transform produced. When a value
> only depends on the original columns, a plain `insert` before `charton` is
> faster — reach for `calculate` when you need a transform's output.
>
> ```nu
> open data.csv | insert ratio {|r| $r.revenue / $r.cost} | charton point -x ratio -y score
> ```

### Well-known recipes

The same pieces spell out the charts people know by name:

```nu
# Ridgeline = density + a one-sided band + polygon (violin's own pieces).
# The category axis expands to cover the band's overlap, so no --x-expand is
# needed.
open assets/data.csv |
charton polygon -x x -y y --path-group pg -c category --flip --opacity 0.85 --stroke '#2c3e50' --stroke-width 1.0 --transform [
    {op: density, field: score, as: [value, density], group-by: [category]}
    {op: band, value: value, width: density, center: category,
     side: right, scale: per-group, overlap: 2.5, band-width: 1.0, as: [x, y, pg]}
  ]

# ECDF = the CumeDist window transform + a step line
let ecdf = {op: window, field: score, kind: cume-dist, as: ecdf, group-by: [group]}
open assets/data.csv | charton line -x score -y ecdf -c group --interpolation step --transform $ecdf
```

A waterfall is floating bars from the running total *before* a step to the total
*after* it, with the opening and closing totals anchored at zero. A `window`
makes the running total, then a `calculate` finds each bar's lower edge:

```nu
open assets/waterfall.csv |
charton bar -x step -y base --y2 total -c kind --mark-width 0.6 --transform [
  {op: window, field: delta, kind: cumulative-sum, as: total}
  {op: calculate, as: base, expr: {|row| if $row.kind == 'Total' { 0 } else { $row.total - $row.delta }}}
]
```

---

## Level 4 — Compose and transform (recipes)

Some charts need both: several layers, each rewriting the table its own way.
This is the top of the ladder — and it is still just records.

```nu
# Violin, matching examples/violin.rs: the density outline alone.
open assets/data.csv | charton violin -x category -y score -c group

# Violin with an inner box, matching examples/violin_box.rs: the same outline
# plus a `quantile-box` layer. The box is a transform, not a mark, so it stays
# a recipe — the plugin needs no `violin-box` command.
open assets/data.csv | charton violin -x category -y score --layer {
    geom: polygon, x: qx, y: qy, path_group: qpg,
    transforms: [{op: quantile-box, value: score, category: category, as: [qx, qy, qpg]}]
}

# Raincloud = the violin atom, an inner box, and the raw points. The box is a
# transform on its own layer, placed on the same (discrete) category axis.
let box = {geom: polygon, x: qx, y: qy, path_group: qpg, color: category,
           transforms: [{op: quantile-box, value: score, category: category, as: [qx, qy, qpg]}]}
open assets/data.csv | charton violin -x category -y score --layer $box --layer {geom: point, x: category, y: score}

# Bump = a rank window on every layer, drawn as a line with its points.
# The point layer omits `transforms`, so it inherits `$rank` from the primary.
let rank = {op: window, field: value, kind: rank, as: rank, group-by: [year]}
open assets/bump.csv | charton line -x year -y rank -c country --transform $rank --layer point
```

A layer that states its own `transforms` rewrites the table for that layer; a
layer that omits them inherits the primary layer's chain (so the bump's point
layer sees the same `rank` column). Give a layer `transforms: []` when it should
read the original rows instead — that is how a recipe mixes a transformed layer
with a raw one.

Because a transform is just a record, the same pieces recombine into new charts
— and nothing has to be added to the plugin when the next one comes along.

---

## Documents — a chart you can save, review and replay

Everything above is a flag recipe. The same chart can be written as a JSON
document — a Vega-Lite v5 subset — and `charton render` draws it:

```nu
# The document carries its rows inline (`open` parses the JSON for you).
open chart.json | charton render

# A path names the document; the pipeline is then the data.
open sales.csv | charton render chart.json -o report.svg
```

A document is the unit the CLI and the MCP server also speak, so it is what you
save in a repository, review in a diff, and let an agent edit. The grammar
(marks, encodings, transforms, layers, facets) lives in the document; the entry
point decides the canvas (`--width`, `--height`, `--scale`, `--font-scale`) and
how the result leaves the process (`-o`, `--raw`, inline), exactly like a mark
command. The same document can also draw a map (the existing `polygon` mark
with `"charton": {"coord": "geo"}` and a GeoJSON `data.url`) or a pie/donut
(`"charton": {"coord": "polar", "innerRadius": 0.5}`).

Two boundaries keep this one dialect rather than two:

- **A piped table replaces the document's `data`.** That is how a document stays
  free of data and is replayed against any table.
- **A document read from the pipeline cannot reference files.** Its `data.url`
  is not resolved, because the plugin has no document directory to anchor it to,
  and reading files is the shell's job. Inline the rows, or pipe the table. The
  one exception is a geo-coordinate document read from a path: a GeoJSON
  FeatureCollection is geometry rather than a pipeline table, so `data.url` is
  loaded relative to the document.

`charton render --help` lists the output flags, and the CLI's `charton schema`
prints the JSON Schema an editor or an agent can use.

---

## Flag reference

One rule covers every flag in this table and in the CLI: **a channel flag names a
column**. `--size` is a column, `--shape` is a column, `-c` is a column — exactly
as `encoding.size.field` is a column in a chart document, so the same command
translates between the two front-ends without a lookup table. A *fixed* value for
the same channel takes the `--mark-` prefix (`--mark-size 8`, `--mark-shape
square`), the same family as `--mark-color` and `--mark-width`. Only five flags
carry a short form — `-x`, `-y`, `-c`, `-o`, `-t` — and they are the same five
letters the CLI uses. The full rule set, including what each surface deliberately
leaves out, is
[One Vocabulary Across Surfaces](https://wangjiawen2013.github.io/charton/concepts/vocabulary.html).

### Encodings

| Flag | Meaning |
|---|---|
| `-x, --x` | Column for the x axis |
| `-y, --y` | Column for the y axis (`hist` uses a generated `count`; `density` a generated `density`; `violin` needs only this one) |
| `-c, --color` | Column mapped to colour / grouping (required for `rect`) |
| `--path-group` | Column grouping rows into one `path` / `polygon` |
| `--y2` | Second y value: upper bound for `errorbar` / `rule`, or a floating `bar`. Omit it on `errorbar` to summarise each `x` group into mean ± std (which then needs a categorical `-x`) |
| `--text` | Label column for `text` |
| `--size`, `--shape`, `--size-label`, `--shape-label` | Point size / shape channels and their legend labels (`point`) |
| `--geojson` | GeoJSON file for a `polygon` mark; pair with `--coord geo` |

### Statistics and transforms

| Flag | Meaning |
|---|---|
| `--transform` | One transform record, or a list applied in order (Level 3) |
| `--stack` | Bar/area stacking: `none` \| `zero` \| `normalize` \| `center`. `stacked` is another name for `zero`, which is what the document says |
| `--normalize` | Normalize y values to proportions |
| `--aggregate` | Aggregate y per x group: `sum` \| `mean` \| `median` \| `min` \| `max` \| `count` (`avg` and `average` mean `mean`) |
| `--bins` | Bin count for `hist` and `rect` |
| `--levels` | Iso-lines for `contour`; `--bins` is accepted as the older spelling |
| `--grid-size` | Cells per axis for `density-2d`; `--bins` is accepted as the older spelling |
| `--z` | Value column for `contour`; omit it to contour a 2-D density of `x`/`y` |
| `--density-bandwidth`, `--density-kernel` | KDE options for `density` (bandwidth in data units; `normal` \| `epanechnikov` \| `uniform`) |
| `--cumulative`, `--counts` | `density`: cumulative density, or smoothed counts |
| `--loess`, `--loess-bandwidth` | Smooth a `line` with LOESS |

### Scales, axes, and layout

| Flag | Meaning |
|---|---|
| `--x-scale`, `--y-scale` | Axis scale: `linear` \| `log` \| `discrete` \| `temporal` |
| `--x-min`, `--x-max`, `--y-min`, `--y-max` | Fix an axis bound (min and max go together) |
| `--x-expand`, `--y-expand` | Optional padding on an axis: a number (fraction of the range) or `[low, high]` (data units) |
| `--x-ticks`, `--y-ticks` | Explicit tick values, e.g. `[0 2 4 6]` |
| `--tick-count` | Aim for about this many ticks per axis; omit to fit as many labels as the panel holds |
| `--x-format`, `--y-format`, `--legend-format` | Label format: `compact`, or a record `{prefix, suffix, precision, compact, thousands, multiplier}` |
| `--x-label`, `--y-label`, `--color-label` | Axis and legend titles |
| `--x-angle` | X tick label angle in degrees |
| `--flip` | Swap the x and y axes |
| `--layer` | Overlay layer(s): a mark name, a record, or a list (Level 2) |
| `--facet-wrap`, `--facet-columns` | Wrap panels by a column, in N columns |
| `--facet-row`, `--facet-col`, `--facet-strategy` | Facet grid; scales `fixed` (default) \| `free` |
| `--coord` | `cartesian` (default) \| `polar` |
| `--inner-radius`, `--start-angle`, `--end-angle` | Polar radius and arc |
| `--margins` | Canvas margins as `top,right,bottom,left` (fractions) |

### Appearance

| Flag | Meaning |
|---|---|
| `-t, --title` | Chart title |
| `--description` | Describes the chart for assistive technology; exported as the SVG `<desc>` and the PDF figure's alternative text, never drawn |
| `--theme` | `auto` (default) \| `light` \| `dark` |
| `--background` | Background color (overrides `--theme`) |
| `--color-map` | Continuous colour map (`viridis`, `magma`, `ylgnbu`, ...) |
| `--legend` | `left` \| `right` \| `top` \| `bottom` \| `none` |
| `--grid`, `--no-grid` | Force grid lines on / off |
| `--width`, `--height` | Pixel canvas size (default 800×600) |
| `--font-scale` | Multiply every chart font and its spacing (title, labels, ticks, legend); default 1.5 |

### Mark styling

These are declared only on the marks that use them.

| Flag | Meaning |
|---|---|
| `--mark-color`, `--opacity`, `--mark-size`, `--stroke`, `--stroke-width` | Colour, opacity, size, stroke |
| `--mark-width` | Band width 0.0–1.0 (`bar` / `boxplot` / `point` / `errorbar`) |
| `--cell-padding` | Heatmap cell size in device pixels (`rect` / `density-2d`); the default 0.5 closes tile seams, negative opens a gap |
| `--mark-shape` | Point shape: `circle` \| `square` \| `triangle` \| `star` \| `diamond` \| `pentagon` \| `hexagon` \| `octagon` |
| `--layout`, `--quasirandom-method` | Point layout (`standard` / `jitter` / `beeswarm` / `quasirandom`) and pairing (`tukey` / `pseudorandom`) |
| `--dash`, `--interpolation` | Line dash pattern (`6,4`) and interpolation (`linear` / `step` / `step-before`) |
| `--outlier-color`, `--outlier-size`, `--no-outliers` | Boxplot outliers |
| `--cap-length`, `--no-center` | Errorbar cap and centre dot |
| `--anchor`, `--weight`, `--italic` | Text anchor (`start` / `middle` / `end`), weight (`normal` / `bold` / `100..900`) and italic slant |

A `--layer` record may also carry a `style` record; it overrides the primary
layer's styling for that layer only. Keys are the flags above (kebab- or
snake-case), with the two negative switches written as booleans (`center: false`
for `--no-center`, `outliers: false` for `--no-outliers`):

```nu
# the points are red and larger on this layer only
open assets/data.csv | charton line -x t -y v --layer {geom: point, style: {color: red, size: 4}}
```

An unknown key or a wrong value type is an error, so a typo does not silently
fall back to the default.

### Output and inline rendering

These flags are shared by every mark command and by `charton render`.

| Flag | Meaning |
|---|---|
| `-o, --output` | Save a copy to `.svg` or `.png` (relative paths resolve against the shell's directory), and draw nothing |
| `--inline [STYLE]` | Also draw the chart in the terminal (the default when stdout is a TTY). A style after a space chooses the renderer: `--inline kitty` |
| `--raw` | Return the image instead of drawing it |
| `--png` | With `--raw`, return PNG bytes instead of an SVG string |
| `--scale` | Raster pixel scale (default 1.0; also disables inline auto-fit) |

## Configuration

Set defaults in `$env.config.plugins.charton`. Flags win over config, and config
wins over built-in defaults. For the inline renderer the order is:

```text
--inline STYLE > CHARTON_INLINE_STYLE > inline_style in config > text
```

`--inline STYLE` is the one-off choice; the environment and config only supply
the default used when `--inline` names no style. Unknown keys warn on stderr, so
typos surface. Keys accept snake_case or kebab-case, so `inline_style` and
`inline-style` are the same setting. The built-in defaults — 800x600, font scale
1.5, 9x20 terminal cells — are the same ones `charton-cli` uses (and exposes as
`--width`, `--height`, `--font-scale`, `--scale`); these config keys are how
Nushell persists overrides.

```nu
$env.config.plugins.charton = {
    width: 1000
    height: 700
    scale: 1.0                     # output pixels = width × scale
    cell_width: 9                  # terminal cell size in device px
    cell_height: 20                # (tune if bitmap inline charts look soft)
    inline_style: kitty            # text (default) | kitty | iterm2 | sixel | halfblock
    grid: true
    palette: tab10                 # or ["#333" "#6fc481" "red"]
    legend: bottom                 # left | right | top | bottom | none
    x_angle: -45
    background: "#ffffff"
    theme: dark                    # auto | light | dark
    color_map: viridis
    font_scale: 1.5                # chart text size and spacing (try 1.5–2.0 in a terminal)
}
```

| Config key | Type | Purpose |
|---|---|---|
| `width`, `height` | int | Default pixel canvas |
| `scale` | float | Raster pixel scale; default 1.0 (output = `width × height`), >1 gives a higher-density asset. Disables inline auto-fit |
| `cell_width`, `cell_height` | int | Assumed terminal cell size in device px; used to fit the bitmap renderers |
| `inline_style` | string | Default inline renderer when `--inline` names no style: `text` (default) / `kitty` / `iterm2` / `sixel` / `halfblock` (see [Inline rendering](#inline-rendering)) |
| `grid` | bool | Show grid lines |
| `palette` | string \| list | Named palette (`tab10`…`accent`) or explicit colours |
| `legend` | string | `left` / `right` / `top` / `bottom` / `none` |
| `x_angle` | float | X tick label angle |
| `background` | string | Chart background colour |
| `theme` | string | `auto` / `light` / `dark`; `auto` follows the screen when drawing inline, and assumes light for a saved file |
| `color_map` | string | Continuous colour map |
| `font_scale` | float | Multiplies every chart font and its spacing; default 1.5 |

Tick density is intentionally not a config key. Each axis fits as many labels as
its panel can hold without overlap, which is what you want across different
chart sizes. A persistent count would disable that adaptivity for every chart,
so the override is per command: `--tick-count 6`, or an alias such as
`alias chart-panel = charton bar --tick-count 6`. Explicit `--x-ticks` /
`--y-ticks` values still win.

## Inline rendering

A terminal can only show the bitmap protocols it implements, and there is no
portable way to ask it which ones those are. So the default renderer needs
nothing from it at all.

| Style | Draws with | Notes |
|---|---|---|
| `text` | Blocks, rules, braille, real characters | Default. Works on any UTF-8 terminal: no protocol, no font, no image decoder. |
| `kitty` | Kitty graphics protocol (`ESC_G…`) | A real bitmap where supported |
| `iterm2` | iTerm2 inline images (`OSC 1337`) | A real bitmap where supported |
| `sixel` | DEC Sixel (`ESC P…q`) | A real bitmap where supported |
| `halfblock` | Truecolor `▀` cells | Two colours per cell, no text; for dense colour fields |

`text` draws the chart on the character grid: tick labels are written as their
own characters, axis lines and ticks become `─`/`│`, points and curves use the
braille `2 × 4` dot grid inside each cell, and a filled area's interior becomes
`█`. Nothing is rasterised.

`kitty`, `iTerm2` and `sixel` hand the terminal a rendered PNG, and are sharper
where they work; support varies by version, so check your terminal's
documentation. `halfblock` is the one renderer that holds two colours in a cell,
which is what a heatmap or a colour bar needs.

The renderer has two sources, with different jobs:

- `--inline STYLE` chooses it for one command:

  ```nu
  open assets/data.csv | charton point -x a -y b --inline kitty
  ```

- `CHARTON_INLINE_STYLE` (environment) or `inline_style` (config) supplies the
  default when `--inline` names no style:

  ```nu
  $env.config.plugins.charton = { inline_style: iterm2 }
  ```

The style follows a space, in this plugin as in `charton-cli`; `--inline=kitty`
is not accepted. Precedence is `--inline STYLE` > `CHARTON_INLINE_STYLE` >
`inline_style` > `text`.

Inline drawing happens when the plugin is **not** in stdio mode and its `stdout`
is a TTY, or whenever `--inline` says so. Otherwise it falls back to `-o`,
`--raw`, or an SVG string. `-o` saves the file and draws nothing, so
`... | charton bar -o p.svg --inline` is how you keep a copy *and* see it. The
chart is built before delivery, so inline and saved output use the same layout
and tick count. The default `font_scale` (1.5) applies to both; pass
`--font-scale 1` to match the CLI's default text size.

The rationale (process model, resolution fitting, protocol versioning) is in
[Nushell Plugin Internals](https://wangjiawen2013.github.io/charton/ecosystem/nushell_internals.html).

### Over SSH

The plugin never inspects terminal environment variables, so nothing about your
local terminal reaches a remote session: name the protocol explicitly. Use
`--inline iterm2` for one command, or set the default for the session/machine:

```nu
$env.CHARTON_INLINE_STYLE = "iterm2"
# or persist it for this machine instead:
$env.config.plugins.charton = { inline_style: iterm2 }
```

## Troubleshooting

| Symptom | Try |
|---|---|
| The chart looks like coloured noise | You chose `halfblock`, which samples the bitmap per cell. Use `--inline text`, or remove `inline_style: halfblock` from config. |
| Inline chart is garbled or does not appear | The chosen bitmap protocol is not supported by this terminal/version. Try another, or `--inline text`. |
| Nothing inline, just an SVG string | stdout is not a TTY (piping / `nu -c`), or the plugin is in stdio mode. Add `--inline`, or use `-o` / `--raw`. |
| Charts look soft or stretched | Tune `cell_width` / `cell_height`, or pass an explicit `--scale`. |
| `plugin add` fails with `Broken pipe` | The binary was built for a different Nushell minor. Compare `(version).version` with the plugin release you installed, then rebuild or reinstall it. |
| Command not found after a rebuild | Re-register (`plugin add <path>`) and restart, or `plugin rm charton` then add it again. |
| `--interpolation` rejected by `charton bar` | Flags are per-mark. Use `charton line` (or check `help charton bar`). |

`charton-probe` reports the transport, terminal capability signals, and the
environment variables it saw. It is a development tool, built only with
`--features probe`:

```sh
cargo build -p nu_plugin_charton --release --features probe
```

```nu
charton-probe | to md
```

## Compatibility

`nu-plugin` / `nu-protocol` **must match the installed Nushell version**; this
crate stays on the `0.117` line, so it targets **Nushell 0.117.x**. After
upgrading Nushell across a minor (or rebuilding), install the plugin release
that targets it and re-run `plugin add`.

| `nu_plugin_charton` | Nushell | `charton` requirement |
|---|---|---|
| 0.9.2 | 0.117.x | `0.9` (any `0.9.x`) |
| 0.9.1 | 0.117.x | `0.9.1` (any `0.9.x` from 0.9.1) |
| 0.9.0 | 0.116.x | `0.9.0` |

The three crates share one version and ship as one `vX.Y.Z` release: `charton`,
`charton-cli` and `nu_plugin_charton` are published to crates.io from the same
commit, and the GitHub Release for that tag carries the `charton` and
`nu_plugin_charton` binaries for each target. A `charton` patch therefore reaches
plugin users through the caret requirement (`charton = "0.9"`), while a new
`charton` minor (`0.10`) or a new Nushell line needs a new release of all three.
The library is published first because the other two are built on it. How the
crates are versioned and released is spelled out in [Nushell Plugin
Internals](https://wangjiawen2013.github.io/charton/ecosystem/nushell_internals.html#what-the-plugins-own-version-number-means).

## Uninstall

```nu
plugin rm charton
```

Delete any `plugin use charton` line from `config.nu`, and remove the binary —
`cargo uninstall nu_plugin_charton` if it came from `cargo install`, or delete
`~/.cargo/bin/nu_plugin_charton` (`.exe` on Windows) if the installer script put
it there.
Commands already loaded stay in scope until the session ends, so restart
Nushell. `plugin rm` does not touch `$env.config.plugins.charton`; delete that
yourself if you no longer want it.

## Learn more

- [The Nushell Plugin](https://wangjiawen2013.github.io/charton/ecosystem/nushell.html)
  — the conceptual overview.
- [Writing Transforms in the Nushell Plugin](https://wangjiawen2013.github.io/charton/ecosystem/nushell_transforms.html)
  — the full `--transform` guide: keys, options, and recipes.
- [Nushell Plugin Internals](https://wangjiawen2013.github.io/charton/ecosystem/nushell_internals.html)
  — process model, inline protocols, resolution fitting.
- [Composing Your Own](https://wangjiawen2013.github.io/charton/gallery/primitives.html)
  — the grammar-of-graphics recipes the Level 4 examples follow.
- [charton library docs](https://docs.rs/charton) — the plotting engine.

## Development

This crate is a member of the `charton` workspace. `default-members = ["."]`, so
a plain `cargo build` at the repo root builds only the core library and skips
the heavy `nu-plugin` / `nu-protocol` tree. CI has a dedicated `Nushell plugin`
job that lints (`--all-targets --features probe`) and tests this crate with `-p`,
so the pinned Nushell line is exercised on every push instead of only at
release time.

```sh
cargo build -p nu_plugin_charton --release
cargo test  -p nu_plugin_charton
cargo build -p nu_plugin_charton --release --features probe
```

## License

Apache-2.0. See [LICENSE](https://github.com/wangjiawen2013/charton/blob/main/LICENSE).
