# charton-cli

Turn a table into a chart — inline in the terminal, or saved as SVG, PNG or PDF.
No Rust toolchain, no Node, no Python.

`charton` is the command-line front end of the
[charton](https://github.com/wangjiawen2013/charton) engine, and the same binary
the Nushell pipeline uses. It reads CSV, TSV, JSON, GeoJSON or stdin, and it
draws — or writes — the same JSON chart document (a Vega-Lite v5 subset) that the
library and the MCP server use. One static binary, five commands:

```text
charton plot      a table and a few flags
charton render    a chart document
charton validate  check a document before you draw
charton schema    the document format, for editors and agents
charton mcp       the same operations over the Model Context Protocol
```

```sh
charton plot assets/data.csv --mark point -x a -y b -c group      # drawn where you are looking
charton plot assets/data.csv --mark line  -x date -y value -o trend.svg
```

---

## Install

Prebuilt binaries — Linux x64 (static musl), Windows x64, Apple Silicon — need no
Rust toolchain:

```sh
# Linux / macOS
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/wangjiawen2013/charton/releases/latest/download/charton-cli-installer.sh | sh
```

```powershell
# Windows
irm https://github.com/wangjiawen2013/charton/releases/latest/download/charton-cli-installer.ps1 | iex
```

Both drop `charton` into `$CARGO_HOME/bin` (`~/.cargo/bin` by default) and wire
that directory into your shell's `PATH`. Each
[release](https://github.com/wangjiawen2013/charton/releases) also attaches the
plain archives with a `.sha256` each:

| Target | Archive |
|---|---|
| `x86_64-unknown-linux-musl` | `charton-cli-x86_64-unknown-linux-musl.tar.xz` |
| `x86_64-pc-windows-msvc` | `charton-cli-x86_64-pc-windows-msvc.zip` |
| `aarch64-apple-darwin` | `charton-cli-aarch64-apple-darwin.tar.xz` |

Or build it from source; this installs the same binary:

```sh
cargo install charton-cli
```

Verify:

```sh
charton --version
charton plot --help      # every flag, with its value range
```

---

## The four levels

`charton` has a small vocabulary that recombines into every chart. There are four
levels, from "just draw my rows" to "a recipe nobody named":

```text
 1. MARKS                2. COMPOSE              3. TRANSFORM              4. COMPOSE + TRANSFORM
 point, hist, …          "layer"                 "transform"               all three

 draw the rows    →    stack marks      →      rewrite the table     →     full recipes
 ───────────────flags ──────────────          ───────────────── document ────────────────────

 plot --mark bar …       "layer": [ … ]          "transform": [ … ]     "layer" + "transform"
```

| Level | You use | When you reach for it |
|---|---|---|
| 1. Marks | `charton plot --mark …` and its flags | almost always — start here |
| 2. Compose | a document's `layer` | one mark is not enough |
| 3. Transform | a document's `transform` | no mark computes the numbers you need |
| 4. Compose + transform | both, in one document | a complete recipe |

**Why it is built this way.** Chart *types* are infinite; *marks* and
*statistics* are finite. So the command exposes exactly Charton's public marks
and public statistics — no more — and the two ways to combine them, layering and
transforms, live in the chart document, which `render` draws and `plot` can emit
for you. A chart nobody named (ridgeline, candlestick, waterfall, raincloud, …)
is a composition across Levels 2–4, not a missing command. The trade-off is
explicit: the first level is a one-liner, the last levels ask you to know the
pieces — but the vocabulary never grows, and a brand-new chart type needs no
release.

Level 1 is the flag surface, on purpose: a flag for every capability would turn
`plot` into a second, worse document. `--emit-spec` is the bridge — it writes the
document the flags describe, which is then edited to taste and drawn by
`render`:

```sh
charton plot assets/data.csv --mark line -x t -y v --emit-spec chart.json
$EDITOR chart.json          # add a layer, a transform, a theme…
charton render chart.json -o chart.svg
```

Most charts are Level 1. Levels 2–4 exist so that "not a built-in chart type"
never means "not possible".

---

## Level 1 — Marks

A *mark* is the thing that draws. `--mark` picks one. There are two kinds:

- Primitives draw the rows as they are: one row in, one shape out. `-x` / `-y`
  name existing columns.
- Atoms run one canonical statistic first, which replaces the table, then draw
  its output. `-y` is often a generated column (`count`, a five-number summary,
  …).

| Kind | Marks |
|---|---|
| Primitives | `point` `line` `path` `polygon` `bar` `area` `rect` `rule` `text` `tick` |
| Atoms | `hist` `boxplot` `violin` `errorbar` `density` `density_2d` `contour` |

A geographic choropleth is not a separate mark: it is the ordinary `polygon`
mark under `--coord geo`, with the GeoJSON as the input file. `-c` maps a
property column to fill colour. `beeswarm` is a mark name too: it is the point
mark with a placement strategy, and the name says so.

### Quick start

The mark is a flag and `-x` / `-y` name the columns. That is the whole essentials:

```sh
# Draw inline
charton plot assets/data.csv --mark line -x date -y value

# Save instead — the format follows the extension
charton plot assets/data.csv --mark point -x a -y b -o chart.svg
charton plot assets/data.csv --mark bar -x group -y score -o chart.png

# Or return the image to the pipeline
charton plot assets/data.csv --mark point -x a -y b --raw | head -n 3
charton plot assets/data.csv --mark point -x a -y b --raw --png | gzip > chart.png.gz
```

Everything else is optional:

`--mark` picks the geometry; the rest is optional:

```sh
# Colour / group, stack, aggregate
charton plot assets/sales.csv --mark bar -x region -y revenue -c quarter --stack stacked
charton plot assets/sales.csv --mark bar -x region -y revenue --aggregate mean
```

Every chart type has its one-liner in [Recipes by chart type](#recipes-by-chart-type)
below — atoms, contour, polar, facets, maps.

`INPUT` is a CSV, TSV, JSON or GeoJSON file; omit it or pass `-` to read stdin.
A GeoJSON FeatureCollection is the data source for a `polygon` mark under
`--coord geo`; any other use of it is refused with a hint, not a confusing
"missing x channel".

### The data used in the examples

Every example reads a small table from `assets/` — the fixture files next to this
README — so each command can be copy-pasted. Run them from the `charton-cli/`
directory, or prefix `assets/` with its path; any table with the same column
names works.

| File | Columns | Used by |
|---|---|---|
| `data.csv` | `date,value,group,score,a,b,t,v,category,amount` | most marks |
| `sales.csv` | `region,quarter,revenue` | grouped and stacked bars, aggregates |
| `grid.csv` | `x,y,z` | `contour`, `hist`, `rect` |
| `range.csv` | `month,low,high` | ranges: floating bars, rules, error bars |
| `world.geojson` | GeoJSON FeatureCollection with country properties | `polygon --coord geo` |
| `dumbbell.csv` | `country,y2011,y2021` | the dumbbell recipe (Level 2), `fold` (Level 3) |
| `slope.csv` | `country,period,rate` | the slope recipe |
| `lollipop.csv` | `language,share` | the lollipop recipe |
| `waterfall.csv` | `step,delta,kind` | the waterfall recipe |
| `ohlc.csv` | `date,open,high,low,close,direction` | the candlestick recipe |
| `bump.csv` | `year,country,value` | the bump recipe (Level 4) |
| `points.csv` | `x,y` | the smallest possible table |

### Recipes by chart type

One line each; `-o` is optional (see [Output](#output)).

#### Relationship

```sh
# scatter
charton plot assets/data.csv --mark point -x a -y b

# bubble: size is a column, like x and y
charton plot assets/data.csv --mark point -x a -y b --size score

# one colour per group, with a legend
charton plot assets/data.csv --mark point -x a -y b -c group

# beeswarm: the same points, pushed apart so they do not overlap
charton plot assets/data.csv --mark beeswarm -x group -y score
```

#### Trend over an ordered axis

```sh
charton plot assets/data.csv --mark line -x date -y value
charton plot assets/data.csv --mark line -x t -y v -c group   # one line per group
charton plot assets/data.csv --mark area -x t -y v -c group
charton plot assets/data.csv --mark tick -x t -y v            # a strip of ticks
```

#### Magnitude and composition

```sh
charton plot assets/sales.csv --mark bar -x region -y revenue
charton plot assets/sales.csv --mark bar -x region -y revenue -c quarter --stack stacked
charton plot assets/sales.csv --mark bar -x region -y revenue -c quarter --stack normalize
charton plot assets/sales.csv --mark bar -x region -y revenue --aggregate mean
```

`bar` and `area` sum the rows of each `(x, colour)` cell — Charton's mark
semantics. The document never infers that on its own, so `plot` writes
`"aggregate": "sum"` into the document it emits. `--aggregate` asks for another
operator, and `--stack` says how the colour dimension is combined.

#### Distribution

```sh
charton plot assets/data.csv --mark hist    -x score --bins 10
charton plot assets/data.csv --mark density -x score -c group   # KDE curve per group
charton plot assets/data.csv --mark boxplot -x group -y score
charton plot assets/data.csv --mark violin  -x category -y score
```

`hist`, `density`, `boxplot` and `violin` compute their own statistic: `hist`
and `density` need only `-x`, `boxplot` and `violin` take a category on x and
the value on y. Omit `-x` on a `violin` for a single distribution.

#### Ranges

```sh
# a floating bar from low to high for each month
charton plot assets/range.csv --mark bar -x month -y low --y2 high

# the same span as a rule
charton plot assets/range.csv --mark rule -x month -y low --y2 high

# error bars: two bounds given per row
charton plot assets/range.csv --mark errorbar -x month -y low --y2 high

# error bars: the bounds computed from the raw rows (mean and spread per category)
charton plot assets/data.csv --mark errorbar -x category -y score
```

#### Grids and surfaces

```sh
# heatmap: the cell's value is its colour
charton plot assets/grid.csv --mark rect -x x -y y -c z

# iso-lines of a scalar grid
charton plot assets/grid.csv --mark contour -x x -y y --z z

# 2-D density of x/y points, drawn as a grid of cells
charton plot assets/data.csv --mark density_2d -x a -y b
```

`contour` requires `--z`: the CLI contours a scalar grid. A 2-D density is its
own mark (`density_2d`), so it stays a one-liner rather than a second meaning
for the same flag.

#### Part to whole, and polar coordinates

```sh
# pie: omit -x, so -y is the slice size and -c names the slices
charton plot assets/data.csv --mark bar -y amount -c category --coord polar

# donut: the same chart with the centre open
charton plot assets/data.csv --mark bar -y amount -c category --coord polar --inner-radius 0.5

# rose: -x is the angle, -y the radius
charton plot assets/data.csv --mark bar -x category -y amount --coord polar
```

#### Small multiples

```sh
charton plot assets/data.csv --mark point -x a -y b --facet-wrap group
charton plot assets/data.csv --mark point -x a -y b --facet-wrap group --facet-columns 2
```

#### Maps

```sh
charton plot assets/world.geojson --mark polygon --coord geo -c POP_EST
```

The geometry comes from the GeoJSON, so there is no `-x`/`-y`; `-c` chooses the
fill colour from a property column. `--mark polygon --coord geo` is the whole
spell for a choropleth.

#### Labels and paths

```sh
# write a column next to each point
charton plot assets/data.csv --mark text -x a -y b --text category

# connect rows in file order, one path per group
charton plot assets/data.csv --mark path -x t -y v --path-group group

# the same rows, closed and filled
charton plot assets/data.csv --mark polygon -x a -y b --path-group category
```

### Marks

| `--mark` | Needs | Notes |
|---|---|---|
| `point` | `x`, `y` | `--size`/`--shape` add channels. |
| `beeswarm` | `x`, `y` | The point mark with a swarm layout. |
| `line` | `x`, `y` | One line per `--color`, or per `--path-group`. |
| `area` | `x`, `y` | `--y2` fills the band between `y` and `y2`. |
| `bar` | `x`, `y` | `x` must be categorical. `--stack`, `--aggregate`; `--y2` for a floating bar. |
| `rect` | `x`, `y`, `color` | A heatmap cell. |
| `rule` | `x`, `y` | `--y2` for a span. |
| `tick` | `x`, `y` | A short mark per row, for dense strips. |
| `text` | `x`, `y`, `text` | `--text` is the label column. |
| `boxplot` | `x`, `y` | Five-number summary with Tukey outliers. |
| `errorbar` | `x`, `y` | `--y2` gives the two bounds per row. Without it the mark summarises each `x` group into mean ± std. |
| `hist` | `x` | `--bins` sets the bin count; y is the count. |
| `density` | `x` | A KDE curve; `-c` draws one per group. |
| `density_2d` | `x`, `y` | A joint density on a grid of cells; `--grid-size` sets the grid. |
| `contour` | `x`, `y`, `z` | Iso-lines of a scalar grid (`--z`); `--levels` sets how many. |
| `violin` | `y` | `x` adds the category axis; `-c` groups. |
| `path` | `x`, `y`, `path-group` | Rows in file order, one open path per group. |
| `polygon` | `x`, `y`, `path-group` | The same rows, closed and filled. |
| `polygon` + `--coord geo` | the GeoJSON input | The geometry comes from the file; only `-c` is set. |

`quantile_box` is part of the dialect but not drawable in this build, and it is
refused as such. Anything the mark cannot render is an error rather than a
silently dropped channel: `--bins` on `point`, `--y2` on `line`, `--text` on
`bar` are all answered with the marks that do support it. `--mark` accepts the
document's spelling and the hyphenated one: `density_2d` and `density-2d` are
the same mark.

### Why the flags stop here

`plot` is small on purpose. It has no `--layer`, no `--transform`, no facet grid
(`--facet-row`/`--facet-col`), no legend or tick placement, and no per-mark
styling (bandwidth, kernel, layout, mark width, interpolation, …). A chart that
needs one of those is a document — Levels 2–4 below, or the `charton` library
API. What `plot` keeps is the choices a reader cannot guess from a document:
polar coordinates, a GeoJSON map, stacking, aggregation, bin counts, small
multiples, axis bounds and scale types, axis titles, and the light/dark theme.

---

## Level 2 — Compose marks (`layer`)

When one mark is not enough, stack another on top. A document's `layer` is a
list of marks that share the data and the axes; each layer writes only the
fields it changes.

```json
{
  "data": { "url": "assets/data.csv" },
  "layer": [
    { "mark": "line",  "encoding": { "x": { "field": "t" }, "y": { "field": "v" } } },
    { "mark": "point", "encoding": { "x": { "field": "t" }, "y": { "field": "v" } } }
  ]
}
```

```sh
charton render chart.json -o line_with_points.svg
```

A dumbbell is a rule with a dot at each end — three layers on one band axis:

```json
{
  "data": { "url": "assets/dumbbell.csv" },
  "layer": [
    { "mark": "rule", "encoding": { "x": { "field": "country" },
                                    "y": { "field": "y2011" },
                                    "y2": { "field": "y2021" } } },
    { "mark": "point", "encoding": { "x": { "field": "country" }, "y": { "field": "y2011" } } },
    { "mark": "point", "encoding": { "x": { "field": "country" }, "y": { "field": "y2021" } } }
  ]
}
```

The same pieces spell a slope chart (`line` over `period`, coloured by country,
with a `point` layer), a lollipop (`rule` + `point`), or a candlestick (a
low–high `rule` under a floating `bar` body). A layer inherits the root's
encoding channel by channel, so only what differs has to be written.

This is the direct translation of Charton's `.and(other_chart)`. It is enough
for anything that is "the same rows, several shapes".

---

## Level 3 — Transform the table (`transform`)

Some numbers are not in your table yet: a running total, a rank, a long form of
a wide table, a summary. A document's `transform` computes them first, then the
mark draws the result. The array is applied in order, and each step replaces the
table, so the mark's fields name the columns the last step wrote.

```json
{
  "data": { "url": "assets/sales.csv" },
  "transform": [
    { "aggregate": [{ "op": "mean", "field": "revenue", "as": "avg" }],
      "groupby": ["region"] }
  ],
  "mark": "bar",
  "encoding": { "x": { "field": "region" }, "y": { "field": "avg" } }
}
```

The vocabulary is closed — these are all the transforms:

| Transform | What it computes | Example |
|---|---|---|
| `filter` | Keep only the rows a predicate accepts | `{"filter": {"field": "v", "range": [0, 10]}}` |
| `fold` | Turn columns into a `key`/`value` pair (wide → long) | `{"fold": ["y2011", "y2021"], "as": ["year", "value"]}` |
| `aggregate` | Collapse rows into one per group | `{"aggregate": [{"op": "mean", "field": "revenue", "as": "avg"}], "groupby": ["region"]}` |
| `bin` | Write the edges of each row's bin as two columns | `{"bin": true, "field": "x", "as": ["low", "high"]}` |
| `window` | A running or ranked statistic: one row in, one row out | `{"window": [{"op": "cumulative_sum", "field": "amount", "as": "running"}], "groupby": ["region"]}` |

The window operations this build implements are `rank`, `row_number`,
`cume_dist` and `cumulative_sum`; the others are recognised and refused by name.
Anything else in a document is an error, never a silent no-op — see
[the field reference](../docs/src/spec/lowering-map.md) for every entry.

Folding is how a wide table becomes a chart with a legend:

```json
{
  "data": { "url": "assets/dumbbell.csv" },
  "transform": [{ "fold": ["y2011", "y2021"], "as": ["year", "value"] }],
  "mark": "point",
  "encoding": {
    "x": { "field": "country" },
    "y": { "field": "value" },
    "color": { "field": "year" }
  }
}
```

A `window` writes a column the mark then draws — a running total:

```json
{
  "data": { "url": "assets/sales.csv" },
  "transform": [
    { "window": [{ "op": "cumulative_sum", "field": "revenue", "as": "running" }],
      "groupby": ["region"] }
  ],
  "mark": "line",
  "encoding": {
    "x": { "field": "quarter" },
    "y": { "field": "running" },
    "color": { "field": "region" }
  }
}
```

---

## Level 4 — Compose and transform (recipes)

Some charts need both: several layers, and numbers computed first. This is the
top of the ladder — and it is still one document.

A bump chart is a rank per year, drawn as a line with its points:

```json
{
  "data": { "url": "assets/bump.csv" },
  "transform": [
    { "window": [{ "op": "rank", "field": "value", "as": "rank" }], "groupby": ["year"] }
  ],
  "layer": [
    { "mark": "line",  "encoding": { "x": { "field": "year" }, "y": { "field": "rank" },
                                     "color": { "field": "country" } } },
    { "mark": "point", "encoding": { "x": { "field": "year" }, "y": { "field": "rank" },
                                     "color": { "field": "country" } } }
  ]
}
```

`charton render bump.json -o bump.svg` draws it. The root transform runs once,
before the layers are assembled, so every layer sees the `rank` column — which
is what "compose and transform" means: the two levels are independent, and a
recipe is just both at once.

Because a transform is a record and a layer is a list, the same pieces recombine
into new charts. The recipes the library's own examples draw — violin with an
inner box, raincloud, ridgeline, candlestick, waterfall — are written this way;
[Writing a chart document](../docs/src/spec/index.md) has the grammar, and the
`examples/` directory has the matching Rust code.

---

## Documents — a chart you can save, review and replay

Everything at Levels 2–4 is a JSON document: a Vega-Lite v5 subset that
`render` draws. A document is the unit the CLI, the library and the MCP server
all speak, so it is what you commit, review in a diff, and let an agent edit.

```sh
charton render chart.json -o report.pdf
charton render chart.json                     # inline in a terminal
charton render - -o report.svg < chart.json   # a document from stdin
```

| Key | Meaning |
|---|---|
| `data` | `values` (inline rows) or `url` (a local path, or `-` for stdin). |
| `mark` | A Vega-Lite mark (`"bar"`, `{"type": "line", "color": "red"}`), or `charton.mark` for a Charton mark (`"violin"`, `"density_2d"`, …). Exactly one of the two. |
| `encoding` | One object per channel — `x`, `y`, `y2`, `color`, `size`, `shape`, `text`, `pathGroup` — each with `field` plus optional `aggregate`, `bin`, `stack`, `scale`, `title`, `type`. |
| `charton` | Charton's own namespace: `mark`, `z`, `gridSize`, `levels`, `coord`, `innerRadius`. |
| `transform` | Row operations, applied in order before the mark: `filter`, `fold`, `aggregate`, `bin`, `window`. |
| `layer` | Several marks on one set of axes. Each layer inherits and overrides. |
| `facet` | `field` (wrap, with `columns`) or `row` + `column` (grid). |
| `title`, `description`, `theme` | Text and a built-in colour scheme. |

A document names its rows one of three ways: inline `values`; a local `url`
path, resolved against the document's directory first and the working directory
second (a URL with a scheme is refused); or `url: "-"`, which is stdin — the
same spelling `plot` uses. A `.geojson` path (or a `.json` FeatureCollection) is
geometry for a `polygon` mark under `charton.coord: geo`.

A document is data, not a program: no expressions, no closures, no file or
network access from inside it. Reading data is the entry point's job, so the
engine only ever sees a normalised table.

`plot --emit-spec` writes the chart you just drew as a document:

```sh
charton plot assets/sales.csv --mark bar -x region -y revenue --emit-spec chart.json -o a.svg
charton render chart.json -o b.svg
cmp a.svg b.svg        # identical
```

Both commands build the chart the same way, so the document *is* the chart. With
stdin input the document records `"url": "-"`, so it replays through a pipe:

```sh
cat assets/sales.csv | charton plot - --x region --y revenue --emit-spec chart.json -o a.svg
cat assets/sales.csv | charton render chart.json -o b.svg
```

`--force` applies to both the emitted document and the image. An editor that
reads JSON Schema gets completion and inline errors from `charton schema`.

---

## Flag reference

One rule covers every flag in this table: **a channel flag names a column**.
`--size` is a column, `--shape` is a column, `-c` is a column — exactly as
`encoding.size.field` is a column in a chart document. A *fixed* value for the
same channel is written in the document's `mark` object, one level above the
channels. Only five flags carry a short form — `-x`, `-y`, `-c`, `-o`, `-t` — so
a short letter always means the same thing. The full rule set is
[One Vocabulary Across Surfaces](../docs/src/concepts/vocabulary.md).

### Encodings

| Flag | Meaning |
|---|---|
| `-x, --x <COLUMN>` | Column for the x axis. |
| `-y, --y <COLUMN>` | Column for the y axis (`hist` uses a generated count, `density` a generated density, `violin` needs only this one). |
| `-c, --color <COLUMN>` | Column mapped to colour / grouping (required for `rect`). |
| `--path-group <COLUMN>` | Column grouping rows into one `path` / `polygon`. |
| `--y2 <COLUMN>` | Second y value: the upper bound for `errorbar`/`rule`, or a floating `bar`. |
| `--text <COLUMN>` | Label column for `text`. |
| `--size <COLUMN>`, `--shape <COLUMN>` | Point size / shape channels (`point`). |
| `--z <COLUMN>` | Value column for `contour`. |

### Statistics

| Flag | Meaning |
|---|---|
| `--stack <MODE>` | Bar/area stacking: `none` \| `zero` \| `normalize` \| `center`. `stacked` is another name for `zero`, which is what the document says. |
| `--aggregate <OP>` | Aggregate y per x group: `sum` \| `mean` \| `median` \| `min` \| `max` \| `count` (`avg` and `average` mean `mean`). |
| `--bins <N>` | Bin count for `hist` and `rect`; an alias for `--grid-size` on `density_2d` and `--levels` on `contour`. |
| `--grid-size <N>` | Cells per axis for `density_2d`. |
| `--levels <N>` | Iso-lines for `contour`. |

Levels 2–4 — `layer`, `transform` — are document fields, not flags; see
[Level 2](#level-2--compose-marks-layer), [Level 3](#level-3--transform-the-table-transform)
and [Level 4](#level-4--compose-and-transform-recipes).

### Scales, axes, and layout

| Flag | Meaning |
|---|---|
| `--x-scale`, `--y-scale` | Axis scale: `linear` \| `log` \| `band` \| `point` \| `ordinal` \| `time` \| `utc`. |
| `--x-min`, `--x-max`, `--y-min`, `--y-max` | Fix an axis bound (min and max go together). |
| `--x-label`, `--y-label` | Axis titles. |
| `--color-label`, `--size-label`, `--shape-label` | Legend titles. |
| `--facet-wrap <COLUMN>`, `--facet-columns <N>` | Wrap panels by a column, in N columns. |
| `--coord <COORD>` | `cartesian` (default) \| `polar` \| `geo`. |
| `--inner-radius <RATIO>` | Polar radius `0.0`–`1.0`; turns a pie into a donut. |

### Appearance

| Flag | Meaning |
|---|---|
| `-t, --title <TEXT>` | Chart title. |
| `--description <TEXT>` | Describes the chart for assistive technology; exported as the SVG `<desc>` and the PDF figure's alternative text, never drawn. |
| `--theme <THEME>` | `auto` (default) \| `light` \| `dark`. |
| `--width`, `--height` | Pixel canvas size (default 800×600). |
| `--font-scale <FACTOR>` | Multiply every chart font and its spacing; default 1.5. |

### The document and the destination

| Flag | Meaning |
|---|---|
| `--emit-spec <FILE>` | Also write the equivalent document (`-` for stdout). |
| `-o, --output <FILE>` | Save a copy to `.svg`, `.png` or `.pdf`, and draw nothing. |
| `--force` | Overwrite existing files (the image and the emitted document). |
| `--raw` | Write the chart to stdout for a pipe (SVG; PNG with `--png`). |
| `--png` | With `--raw`, PNG bytes instead of SVG text. |
| `--inline [STYLE]` | Also draw the chart in the terminal. A style after a space chooses the renderer for this command; bare `--inline` uses `CHARTON_INLINE_STYLE`. |
| `--scale <FACTOR>` | Raster pixel density; `>1` gives a higher-density asset. |

An unknown value is refused with the whole vocabulary, not a guess:

```text
$ charton plot assets/sales.csv -x region -y revenue --stack wobble
charton: unknown stack mode `wobble`; expected one of none, zero, normalize, center
```

---

## Commands

| Command | What it takes | What it does |
|---|---|---|
| `plot` | a table (`INPUT`, or stdin) | builds a document from flags, renders it |
| `render` | a document (`SPEC`, or `-` for stdin) | validates it, renders it |
| `validate` | a document (+ optional `--data`) | reports every problem, draws nothing |
| `schema` | — | prints the JSON Schema of this build |
| `mcp` | — | serves the same operations to an agent over stdio |

`plot` and `render` share one build path — flags become a document, and a
document is validated and lowered the same way — so `--emit-spec` is not a
description of a parallel code path, it is the chart.

### `validate` — check before you draw

```sh
charton validate chart.json
charton validate chart.json --data assets/data.csv
charton validate - --json < chart.json
```

Without `--json`, the human summary goes to stderr and success is a single
`ok:` line, so a script can run it on every document it reads. With `--json`,
the report is the product and goes to stdout:

```json
{
  "ok": false,
  "errors": [
    {
      "code": "E_UNKNOWN_MARK",
      "at": "/mark",
      "message": "Unknown mark `linee`",
      "hint": "Did you mean `line`?",
      "expected": ["point", "line", "bar", "area"]
    }
  ]
}
```

Every problem carries a stable `code`, a JSON Pointer `at` into the document, a
sentence, and usually a `hint`. Exit code 4 means "the document has problems",
which is a normal linter outcome, not a crash. `--data` adds the second tier:
field names, value types and row-shape checks.

| Code | Meaning |
|---|---|
| `E_JSON_SYNTAX`, `E_SPEC_VERSION` | Not JSON, or a `$schema` this build does not read. |
| `E_UNKNOWN_FIELD`, `E_UNKNOWN_MARK`, `E_UNKNOWN_CHANNEL`, `E_UNKNOWN_AGGREGATE`, `E_UNKNOWN_SCALE`, `E_UNKNOWN_OPERATOR` | A name that does not exist; `expected` lists the candidates. |
| `E_MISSING_FIELD`, `E_MARK_SOURCE`, `E_TYPE_MISMATCH` | A required key is absent, two marks compete, or a value has the wrong JSON type. |
| `E_MARK_CHANNEL` | A mark is paired with a channel it cannot draw. |
| `E_UNSUPPORTED_FIELD`, `E_UNSUPPORTED_EXPRESSION` | Valid Vega-Lite (or a request for code) that Charton deliberately does not do. |
| `E_DATA_SOURCE`, `E_DATA_FIELD`, `E_DATA_TYPE`, `E_DATA_SHAPE` | `--data` found a missing file, unknown column, unusable type, or rows the mark would misrepresent. |
| `E_NAME_CLASH` | A transform output would overwrite an existing column. |
| `E_INTERNAL` | A bug in Charton. Every occurrence gets a new check and a test. |

### `schema` — the document format, for tools

```sh
charton schema > charton.schema.json
charton schema -o charton.schema.json --force
charton schema -o - | jq '.properties.mark'
```

Prints the JSON Schema of this build. It is the same schema the `$schema` URL
names, generated from the same types the validator uses, so an editor's
completion, an agent's tool call and `charton render` cannot disagree.

### `mcp` — agents

```sh
charton mcp --root ./data
charton mcp --root ./data --allow-write
```

A stdio [MCP](https://modelcontextprotocol.io) server. `--root` is the one
directory the tools are confined to: every path a tool is given resolves against
it, and `--allow-write` lets `export_spec` write inside it too.

For Pi, put the server in `.pi/mcp.json` in the project (or in
`~/.pi/agent/mcp.json` to use it everywhere). A project file is read after the
project is trusted.

```json
{
  "mcpServers": {
    "charton": {
      "command": "charton",
      "args": ["mcp", "--root", "/home/you/data"]
    }
  }
}
```

```sh
pi mcp add -l charton -- charton mcp --root ./data
```

Claude Code and other MCP clients use the same `mcpServers` entry; only the file
differs (Claude Code reads `.mcp.json` in the project or its user config).

| Tool | Arguments | Returns |
|---|---|---|
| `get_schema` | — | The document format's JSON Schema, as text. |
| `profile_data` | `path`, `sample_rows?` | Columns, types, missing counts, ranges or distinct values, a sample. |
| `list_marks` | — | Every mark, its namespace, support, and required/refused channels. |
| `list_themes` | — | The themes `theme` accepts. |
| `validate_spec` | `spec`, `data?` | The same `{ "ok", "errors" }` result as `validate --json`. |
| `render_spec` | `spec`, `format?`, `width?`, `height?`, `scale?`, `font_scale?`, `theme?` | SVG as text, or PNG as an image block. Problems replace the chart. |
| `export_spec` | `spec`, `path`, `overwrite?` | Writes the validated document. Needs `--allow-write`. |

`spec` is either the document itself (a JSON object) or a path inside the root
directory. In the server, every path — including a spec's own `data.url` — is
resolved against `--root`, not against the document file.

The tools are ordered for how a model actually works: `get_schema`, then
`profile_data`, then write the document, then `validate_spec` with `data`, then
`render_spec`, then `export_spec`. `profile_data` defaults to 5 sample rows (max
50); a PNG comes back as a base64 `image` content block.

Supported revisions: `2024-11-05`, `2025-03-26`, `2025-06-18`. The server
advertises only the `tools` capability; `ping` and `shutdown` return `{}`;
notifications get no answer. Tool failures are in band (`isError: true` with a
text block). JSON-RPC errors are reserved for protocol mistakes (`-32700` parse,
`-32600` invalid request, `-32601` unknown method/tool, `-32602` bad params).

Safety: one root, resolved before every check, so `../` and symlinks cannot
climb out; read-only by default; 64 MiB per input file, 32 MiB per output; no
code and no network, because a document is data.

---

## Input

| Source | How |
|---|---|
| CSV (`.csv`) | First row is the header. Comma-separated. |
| TSV (`.tsv`) | Same, tab-separated. |
| JSON (`.json`, `.ndjson`, `.jsonl`, or any JSON on stdin) | An **array of row objects** — `[{"name":"a","size":1}, …]` — or one object per line. Numbers stay numbers, strings stay strings, `null` is a missing cell. |
| GeoJSON (`.geojson`, or a `.json` FeatureCollection) | Loaded into `_lon`, `_lat`, `_path_id` and `_ring_id`; drawn by a `polygon` mark under `--coord geo`. |
| stdin | Omit the file, or pass `-`. |

A file with any other extension is read by sniffing its first character: `[` is
a JSON array, `{` is GeoJSON (if the head mentions `FeatureCollection`) or one
object per line, anything else is comma-separated. That is also exactly how
stdin is read, so piping a tab-separated table into `-` does not work — save it
as a `.tsv` and pass the path.

JSON is the format to pipe another program's table through, because it keeps
types: Nushell's `to json` writes a filesize as bytes and a date as ISO-8601,
where `to csv` writes their display strings (`4.0 kB`) and turns a number into
text. See [Nushell](#nushell).

Empty cells become missing values, not zeros or empty strings: the column's type
is decided from its non-empty cells, and a mark skips or bridges the hole
according to its own rule (see
[Missing Values](../docs/src/concepts/missing_values.md)). Column typing is per
column, not per cell: one word makes the whole column text, so an `id` column is
never split into numbers and nulls. Declare a `type` in a document when a column
must be read as quantitative, nominal, ordinal or temporal.

A document's `data.url` is a path, not a URL, and it resolves against the
document's directory. Remote URLs are refused; download the file first.

## Output

| Extension | Output |
|---|---|
| `.svg` | Vector, always available. |
| `.png` | CPU-rendered raster image. |
| `.pdf` | Vector PDF with selectable text. |

Three destinations, one flag each:

- No flag: a terminal draws the chart; a pipe writes `chart.svg`.
- `-o FILE` saves that file and draws nothing.
- `--inline [STYLE]` draws the chart in the terminal. It composes with `-o`, so
  `-o chart.svg --inline` keeps a copy *and* shows it, and it works in a pipe —
  `--inline > chart.ans` is how the escape codes go into a file.
- `--raw` writes the chart to stdout instead: SVG, or PNG bytes with `--png`.
  Use it to feed another program, not merely to redirect to a file; `-o` is the
  direct way to save. Diagnostics never land on stdout.

An existing file is kept unless `--force` is given (exit 2, with the path
named). The same rule covers `--emit-spec`. `--raw --inline` and
`--inline --emit-spec -` are contradictions and are refused with the reason.

```sh
# a report-sized chart
charton plot assets/data.csv --mark point -x a -y b --width 1200 --height 800 -o wide.svg

# a high-density PNG for a slide
charton plot assets/data.csv --mark point -x a -y b --scale 2 -o slide.png

# smaller text when the labels collide
charton plot assets/data.csv --mark bar -x group -y score --font-scale 1 -o tight.svg
```

### Inline rendering

```sh
charton plot assets/data.csv --mark line -x date -y value -o trend.png --inline
charton plot assets/data.csv --mark point -x a -y b --inline kitty
charton plot assets/grid.csv --mark rect -x x -y y -c z --inline halfblock
```

`--inline` decides whether to draw in the terminal, and may name the renderer
for this command; the style follows a space (`--inline=kitty` is not accepted).
`CHARTON_INLINE_STYLE` only sets the default renderer used when `--inline` names
no style, and bare `--inline` draws with `text` when it is unset.

| Style | Draws with | Notes |
|---|---|---|
| `text` | Blocks, rules, braille and real characters | Default. Labels are the terminal's own characters; marks get a `2 × 4` dot grid per cell. No protocol, no font, no image decoder. |
| `kitty` | Kitty graphics protocol (`ESC_G…`) | Sharp bitmap where the terminal implements it. |
| `iterm2` | iTerm2 inline images (`OSC 1337`) | Sharp bitmap where the terminal implements it. |
| `sixel` | DEC Sixel (`ESC P…q`) | Sharp bitmap where the terminal implements it. |
| `halfblock` | Truecolor `▀` cells | Two colours per cell, no text; for a dense colour field such as a heatmap. |

`kitty`, `iTerm2` and `sixel` hand the terminal a rendered PNG; none of them can
be detected portably, so they are chosen by name. Colour is 24-bit: labels, axes
and a mark left at its default colour use the terminal's own foreground, so they
stay readable on both a light and a dark screen.

The text renderer keeps the chart's aspect ratio, so its margins and tick
density match the image renderers. One deliberate difference: a character cell
cannot rotate a glyph, so the y-axis title is written horizontally above the
plot instead of vertically beside it.

## Theme

A theme is one preset: the colours of the canvas, axes, grid, text and the
series palette. Layout, fonts and sizes are untouched, so switching a theme
never changes the structure of a chart.

| `--theme` | Draws with | When to reach for it |
|---|---|---|
| `auto` (default) | The destination decides: inline follows the terminal, a saved file follows `COLORFGBG` | Almost always |
| `light` | Light background, dark text, the light series palette | A chart for a white page, a slide, or a light terminal |
| `dark` | Dark background, light text, the dark series palette | A chart for a dark page, a dark slide, or a dark terminal |

```sh
# explicitly: a dark chart for a dark slide
charton plot assets/data.csv --mark line -x date -y value --theme dark -o dark.svg

# the same rows, the light preset, saved for a white report
charton plot assets/data.csv --mark line -x date -y value --theme light -o light.svg

# auto: the terminal's own background when drawn, COLORFGBG when saved
charton plot assets/data.csv --mark line -x date -y value --inline
charton plot assets/data.csv --mark line -x date -y value -o auto.svg
```

The precedence is `--theme` > the document's own `theme` > `auto`. The flag is a
choice for that command, so `--emit-spec` does not store it; when the chart
itself should carry the choice, name the theme in the document.

```json
{ "data": { "url": "assets/data.csv" }, "mark": "line", "theme": "dark",
  "encoding": { "x": { "field": "date" }, "y": { "field": "value" } } }
```

```sh
charton render dark.json -o dark.svg                  # dark, no flag needed
charton render dark.json --theme light -o print.svg   # the flag still wins
```

`auto` is not a third colour scheme; it reads the destination. Saving a file it
assumes light, because an image is usually read on its own on a white page;
drawing inline it assumes dark when the terminal says nothing.

## Environment variables

Two variables; everything else is a flag. There is no config file to read, so a
shell alias is how a default persists.

| Variable | Effect |
|---|---|
| `CHARTON_INLINE_STYLE` | Default terminal renderer when the command names none: `text` (default), `kitty`, `iterm2`, `sixel` or `halfblock`. |
| `COLORFGBG` | Read, never set by `charton`, to choose the light or dark palette when neither the command nor the document names a theme. |

```sh
# POSIX shells: bash, zsh, dash, …
export CHARTON_INLINE_STYLE=kitty                        # this session
echo 'export CHARTON_INLINE_STYLE=kitty' >> ~/.bashrc    # or ~/.zshrc
```

```powershell
# PowerShell, on any OS
$env:CHARTON_INLINE_STYLE = 'kitty'                      # this session
Add-Content $PROFILE '$env:CHARTON_INLINE_STYLE = ''kitty'''
```

```nu
# Nushell
$env.CHARTON_INLINE_STYLE = "kitty"                      # this session
'$env.CHARTON_INLINE_STYLE = "kitty"' | save --append $nu.config-path
```

Only set a protocol your terminal implements: an unknown name is refused, and a
protocol the terminal lacks draws nothing or noise, so try it once with
`--inline STYLE` before persisting it. Profile lines only affect **new**
processes. Prefer `--theme` when you only care about one chart: a `COLORFGBG`
that contradicts your terminal makes every `auto` chart wrong at once.

A shell alias is how a default persists, without a config file:

```sh
# POSIX shells: a report-sized canvas by default
chart() { charton plot "$@" --width 1200 --height 800; }
chart assets/sales.csv --mark bar -x region -y revenue -o report.svg
```

```nu
# Nushell: the same default
alias chart = charton plot --width 1200 --height 800
chart assets/sales.csv --mark bar -x region -y revenue -o report.svg
```

A per-command flag still wins: `chart … --width 800` uses 800.

## Nushell

A Nushell pipeline is a table, and `to json` turns it into the JSON array `plot -`
reads — one step, then the same binary and the same flags as any other shell. Use
`to json` rather than `to csv`, which writes display strings (`118.2 kB`) that
read as text and plot as categories.

```nu
ls | select name size | to json | charton plot - --mark bar -x name -y size
open sales.csv | to json | charton plot - --mark line -x month -y revenue -o revenue.svg
```

The [command line](../docs/src/getting_started/cli.md#nushell) chapter has the
rest: `--raw | save`, and replaying a document against another table.

## Scripting and CI

Exit codes are fixed, because scripts branch on them.

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | A bug in Charton (the message says so, and asks for a report) |
| 2 | The command line was wrong (unknown flag, bad extension, file exists) |
| 3 | The data could not be read or parsed |
| 4 | The document is invalid, or disagrees with the data |
| 5 | Building, rendering or writing failed |

```sh
# fail a CI job on a bad document, without drawing anything
for spec in charts/*.json; do
  charton validate "$spec" --data assets/data.csv --json > /dev/null || exit 1
done

# draw every table in a directory
for csv in data/*.csv; do
  charton plot "$csv" --mark line -x date -y value \
    -o "out/$(basename "${csv%.csv}").svg" --force
done

# hand the chart to another program instead of writing it first
charton plot assets/sales.csv --mark bar -x region -y revenue --raw \
  | rsvg-convert -o bars.png

# PNG bytes are the same idea: stdout is an image stream
charton plot assets/sales.csv --mark bar -x region -y revenue --raw --png \
  | gzip > bars.png.gz
```

`plot` never writes a log line to stdout, so `--raw` and `--emit-spec -` are safe
to pipe or redirect. On Windows, prefer `-o file.svg` over `> file.svg` in
PowerShell: redirection rewrites the bytes into UTF-16.

## Troubleshooting

| Symptom | Try |
|---|---|
| A `chart.svg` appeared instead of a chart in the terminal | stdout is not a TTY (a pipe), or `-o` was given. Run it directly, or add `--inline`. |
| The chart is missing | `-o` saves the file and draws nothing. Add `--inline` to see it as well. |
| The chart looks like coloured noise | `--inline halfblock` samples the bitmap per cell. Use `--inline text`, or unset `CHARTON_INLINE_STYLE`. |
| The chart is garbled or invisible inline | `kitty`, `iterm2` and `sixel` are not supported by every terminal. Use `--inline text`. |
| The PNG is soft | `--scale 2` (or more) raises the raster density. |
| Labels overlap | A wider canvas (`--width 1200`), smaller text (`--font-scale 1`), or fewer ticks in a document. |
| `… already exists; pass --force to overwrite it` | Add `--force`, or pick another name. |
| `no input: pass a CSV, JSON or GeoJSON file, or pipe data on stdin` | No file was given and stdin is a terminal. |
| `unexpected argument '--layer'` | Composition is a document field, not a flag. See [Level 2](#level-2--compose-marks-layer). |
| ``bar` needs a categorical `x`; `x` is continuous`` (exit 4) | A bar is drawn over a band. Use a category column, `hist`, or `bin` in a document. |
| `found record with 4 fields, but the previous record has 3 fields` | The CSV is ragged; fix the file (exit 3). |
| Empty charts or missing points | A column may have been read as text because one cell was a word. `charton mcp` + `profile_data` shows what was read. |
| `quantile_box … not drawable by this build` | Use `boxplot`, or a `quantile-box` layer in a document. |

## Compatibility

`charton-cli` and `charton` (the engine) share one version and ship as one
`vX.Y.Z` release. `charton-cli` requires the `0.9` line of the library, so a
`charton` patch reaches the CLI through the caret requirement. A document
written by an older release keeps working: the dialect is versioned by the
`$schema` URL, and an unknown version is refused rather than reinterpreted.

## Development

`charton-cli` is a member of the `charton` workspace. `default-members = ["."]`,
so a plain `cargo build` at the repo root builds only the core library.

```sh
cargo build -p charton-cli --release
cargo test  -p charton-cli          # drives the real binary
cargo clippy -p charton-cli --all-targets -- -D warnings
```

The tests run `charton` as a user does: exit codes, stdout/stderr, the files on
disk, and the invariant that `render(emit-spec(plot))` is byte-identical to
`plot`. `src/vocabulary.rs` holds the flag table that the CLI and the published
reference page both read; see
[One Vocabulary Across Surfaces](../docs/src/concepts/vocabulary.md).

## Uninstall

Remove the binary — `cargo uninstall charton-cli` if it came from `cargo install`,
or delete `~/.cargo/bin/charton` (`.exe` on Windows). Nothing else is written:
no config file, no cache, no data directory. If an MCP client still points at
`charton mcp`, remove that entry from its configuration too.

## Learn more

- [The command line](../docs/src/getting_started/cli.md) — why the CLI is five commands and how a chart is built.
- [One Vocabulary Across Surfaces](../docs/src/concepts/vocabulary.md) — the rule behind every flag name, and the generated table.
- [Writing a chart document](../docs/src/spec/index.md) — the grammar behind Levels 2–4.
- [Field reference](../docs/src/spec/lowering-map.md) — every field and transform.
- [Agents (MCP)](../docs/src/getting_started/mcp.md) — the agent loop, error handling, and the sandbox.
- [charton library docs](https://docs.rs/charton) — the plotting engine.

## License

Apache-2.0. See [LICENSE](https://github.com/wangjiawen2013/charton/blob/main/LICENSE).
