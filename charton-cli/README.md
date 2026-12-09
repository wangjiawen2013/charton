# charton-cli

Turn a table into a chart — inline in the terminal, or saved as SVG, PNG or PDF.
No Rust toolchain, no Node, no Python.

`charton` is the command-line front end of the
[charton](https://github.com/wangjiawen2013/charton) engine. It is deliberately
shell-agnostic: one static binary meant to behave the same in any shell —
Bash, PowerShell and Nushell are the ones tested so far — or to be driven by an
AI agent. It reads CSV, TSV, JSON or GeoJSON from a file or stdin, and draws
the table, or writes the same JSON chart document (a Vega-Lite v5 subset) that
the library and the MCP server use. One binary: a subcommand per mark, plus five
for everything else.

```text
charton point     a table and a few flags (line, bar, hist, violin, … are siblings)
charton recipe    a named chart, from the columns it needs
charton render    a chart document
charton validate  check a document before you draw
charton schema    the document format, for editors and agents
charton mcp       the same operations over the Model Context Protocol
```

```sh
charton point assets/data.csv -x a -y b -c group # drawn where you are looking
charton line assets/data.csv -x date -y value -o trend.svg
```

<p align="center">
  <img src="assets/nushell-demo.gif" alt="charton drawing a bubble chart inline in the terminal" />
</p>

```sh
charton point assets/demo.csv -x x -y y -c group --size size --theme dark \
  --title 'charton - bubble scatter in your terminal'
```

One line reads the table, infers the column types, builds the chart, and draws it
in the terminal. The recording shows the sharp bitmap that the Kitty, iTerm2 or
Sixel image protocol carries; name one with `--inline kitty` (or set
`CHARTON_INLINE_STYLE`) in a terminal that implements it — see
[Inline rendering](#inline-rendering).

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
charton point --help # every flag, with its value range
```

---

## The four levels

`charton` has a small vocabulary that recombines into every chart. There are four
levels, from "just draw my rows" to "a recipe nobody named":

```text
 1. MARKS                2. COMPOSE              3. TRANSFORM              4. COMPOSE + TRANSFORM
 point, hist, …          --layer                 --transform               all three

 draw the rows    →    stack marks      →      rewrite the table     →     full recipes
 ───────────────flags ──────────────          ───────────────── document ────────────────────

 charton bar …          --layer point           --transform '[ … ]'    --layer + --transform
```

| Level | You use | When you reach for it |
|---|---|---|
| 1. Marks | `charton <mark>` and its flags | almost always — start here |
| 2. Compose | `--layer` (a mark name, or a record) | one mark is not enough |
| 3. Transform | `--transform` (a record, or `@file`) | no mark computes the numbers you need |
| 4. Compose + transform | both, on one command | a complete recipe |

**Why it is built this way.** Chart *types* are infinite; *marks* and
*statistics* are finite. So the command exposes exactly Charton's public marks
and public statistics — no more — plus the two ways to combine them, layering and
transforms. A chart nobody named (ridgeline, candlestick, waterfall, raincloud, …)
is a composition across Levels 2–4, not a missing command. The trade-off is
explicit: the first level is a one-liner, the last levels ask you to know the
pieces — but the vocabulary never grows, and a brand-new chart type needs no
release.

Every flag writes a field of the chart document. `--emit-spec` prints that
document, and `render` draws it, so the flags, the document and the MCP server
are three spellings of one chart:

```sh
charton line assets/data.csv -x t -y v --emit-spec chart.json
$EDITOR chart.json          # change anything, or keep the flags as they are
charton render chart.json -o chart.svg
```

Most charts are Level 1. Levels 2–4 exist so that "not a built-in chart type"
never means "not possible".

---

## Level 1 — Marks

A *mark* is the thing that draws, and it is the subcommand. There are two kinds:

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
mark under `--coord geo`, with `--geojson` naming the file. `-c` maps a property
column to fill colour. A beeswarm is not a mark either — it is `point --layout
beeswarm`, and a quantile box is a transform on a `polygon` layer, so neither
grows the vocabulary.

### Quick start

The mark is the subcommand and `-x` / `-y` name the columns. That is the whole
essentials:

```sh
# Draw inline
charton line assets/data.csv -x date -y value

# Save instead — the format follows the extension
charton point assets/data.csv -x a -y b -o chart.svg
charton bar assets/data.csv -x group -y score -o chart.png

# Or return the image to the pipeline
charton point assets/data.csv -x a -y b --raw | head -n 3
charton point assets/data.csv -x a -y b --raw --png | gzip > chart.png.gz
```

Everything else is optional:

```sh
# Colour / group, stack, aggregate
charton bar assets/sales.csv -x region -y revenue -c quarter --stack stacked
charton bar assets/sales.csv -x region -y revenue --aggregate mean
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
| `ohlc.csv` | `date,open,high,low,close,direction` | the candlestick recipe |
| `bump.csv` | `year,country,value` | the bump recipe (Level 4) |
| `points.csv` | `x,y` | the smallest possible table |
| `demo.csv` | `x,y,size,group` | the demo GIF at the top |

### Recipes by chart type

One line each; `-o` is optional (see [Output](#output)).

#### Relationship

```sh
# scatter
charton point assets/data.csv -x a -y b

# bubble: size is a column, like x and y
charton point assets/data.csv -x a -y b --size score

# one colour per group, with a legend
charton point assets/data.csv -x a -y b -c group

# beeswarm: the same points, pushed apart so they do not overlap
charton point assets/data.csv -x group -y score --layout beeswarm
```

#### Trend over an ordered axis

```sh
charton line assets/data.csv -x date -y value
charton line assets/data.csv -x t -y v -c group # one line per group
charton area assets/data.csv -x t -y v -c group
charton tick assets/data.csv -x t -y v # a strip of ticks
```

#### Magnitude and composition

```sh
charton bar assets/sales.csv -x region -y revenue
charton bar assets/sales.csv -x region -y revenue -c quarter --stack stacked
charton bar assets/sales.csv -x region -y revenue -c quarter --stack normalize
charton bar assets/sales.csv -x region -y revenue --aggregate mean
```

`bar` and `area` sum the rows of each `(x, colour)` cell — Charton's mark
semantics. The document never infers that on its own, so the command writes
`"aggregate": "sum"` into the document it emits. `--aggregate` asks for another
operator, and `--stack` says how the colour dimension is combined.

#### Distribution

```sh
charton hist assets/data.csv -x score --bins 10
charton density assets/data.csv -x score -c group # KDE curve per group
charton boxplot assets/data.csv -x group -y score
charton violin assets/data.csv -x category -y score
```

`hist`, `density`, `boxplot` and `violin` compute their own statistic: `hist`
and `density` need only `-x`, `boxplot` and `violin` take a category on x and
the value on y. Omit `-x` on a `violin` for a single distribution.

#### Ranges

```sh
# a floating bar from low to high for each month
charton bar assets/range.csv -x month -y low --y2 high

# the same span as a rule
charton rule assets/range.csv -x month -y low --y2 high

# error bars: two bounds given per row
charton errorbar assets/range.csv -x month -y low --y2 high

# error bars: the bounds computed from the raw rows (mean and spread per category)
charton errorbar assets/data.csv -x category -y score
```

#### Grids and surfaces

```sh
# heatmap: the cell's value is its colour
charton rect assets/grid.csv -x x -y y -c z

# iso-lines of a scalar grid
charton contour assets/grid.csv -x x -y y --z z

# 2-D density of x/y points, drawn as a grid of cells
charton density_2d assets/data.csv -x a -y b
```

`contour` requires `--z`: the CLI contours a scalar grid. A 2-D density is its
own mark (`density_2d`), so it stays a one-liner rather than a second meaning
for the same flag.

#### Part to whole, and polar coordinates

```sh
# pie: omit -x, so -y is the slice size and -c names the slices
charton bar assets/data.csv -y amount -c category --coord polar

# donut: the same chart with the centre open
charton bar assets/data.csv -y amount -c category --coord polar --inner-radius 0.5

# rose: -x is the angle, -y the radius
charton bar assets/data.csv -x category -y amount --coord polar
```

#### Small multiples

```sh
charton point assets/data.csv -x a -y b --facet-wrap group
charton point assets/data.csv -x a -y b --facet-wrap group --facet-columns 2
```

#### Maps

```sh
charton polygon assets/world.geojson --coord geo -c POP_EST
```

The geometry comes from the GeoJSON file named by the positional input (or by
`--geojson`), so there is no `-x`/`-y`; `-c` chooses the fill colour from a
property column. `polygon` under `--coord geo` is the whole spell for a
choropleth.

#### Labels and paths

```sh
# write a column next to each point
charton text assets/data.csv -x a -y b --text category

# connect rows in file order, one path per group
charton path assets/data.csv -x t -y v --path-group group

# the same rows, closed and filled
charton polygon assets/data.csv -x a -y b --path-group category
```

### Marks

| Mark | Needs | Notes |
|---|---|---|
| `point` | `x`, `y` | `--size`/`--shape` add channels; `--layout beeswarm` pushes overlapping symbols apart. |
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

Anything the mark cannot render is an error rather than a silently dropped
channel: `--cell-padding` on `point`, `--y2` on `line`, `--interpolation` on
`bar` are all refused, and the error names the marks that do read them. The list
of marks is the document dialect's, so the subcommand and `"mark"`/
`"charton": {"mark": …}` are the same word.

### Why the vocabulary stops here

The subcommands are Marks, and the two ways to combine them are `--layer` and
`--transform` — Levels 2 and 3. There is deliberately no command for a chart
*type*: a candlestick, a ridgeline or a raincloud is a composition of marks and
transforms, and naming it would make the command table grow forever while the
engine stayed the same. What the flags do cover is everything a reader cannot
guess from a document: polar coordinates, a GeoJSON map, stacking, aggregation,
bin counts, small multiples, axis bounds and scale types, axis titles and
formats, legends and grids, per-mark styling, and the light/dark theme.

A chart that needs one of those is still a document — `--emit-spec` prints the
one you drew, and `render` draws the one you edited.

---

## Level 2 — Compose marks (`--layer`)

When one mark is not enough, stack another on top. `--layer` takes a mark name —
which inherits every channel — or a record that writes only what it changes, and
it can be repeated.

```sh
# a line with its points on top
charton line assets/data.csv -x t -y v --layer point

# a rule with a dot at each end: a dumbbell (--flip makes it horizontal)
charton rule assets/dumbbell.csv -x country -y y2011 --y2 y2021 --flip \
  --layer '{"mark":"point","y":"y2011"}' \
  --layer '{"mark":"point","y":"y2021"}'

# a low-high wick under a floating body: a candlestick
charton rule assets/ohlc.csv -x date -y low --y2 high -c direction \
  --layer '{"mark":"bar","y":"open","y2":"close"}'
```

A layer record is a document node, so its channels live under `encoding`; the
short spelling above (`"y": "y2011"`) is expanded to
`"encoding": {"y": {"field": "y2011"}}` when the document is emitted. A layer
inherits only the channels its mark can draw, which is why the points in the
dumbbell do not inherit the rule's `y2`.

The document equivalent is a `layer` list, and the primary mark becomes its
first element:

```json
{
  "data": { "url": "assets/dumbbell.csv" },
  "encoding": { "x": { "field": "country" } },
  "charton": { "flip": true },
  "layer": [
    { "mark": "rule", "encoding": { "y": { "field": "y2011" },
                                    "y2": { "field": "y2021" } } },
    { "mark": "point", "encoding": { "y": { "field": "y2011" } } },
    { "mark": "point", "encoding": { "y": { "field": "y2021" } } }
  ]
}
```

Other one-liners at this level:

```sh
# range: a single rule; slope: a line with its points; lollipop: a stem + dot
charton rule assets/range.csv -x month -y low --y2 high --flip
charton line assets/slope.csv -x period -y rate -c country --layer point
charton rule assets/lollipop.csv -x language -y share --flip --layer '{"mark":"point","y":"share"}'
```

This is the direct translation of Charton's `.and(other_chart)`. It is enough
for anything that is "the same rows, several shapes".

---

## Level 3 — Transform the table (`--transform`)

Some numbers are not in your table yet: a smooth density curve, a running total,
a percentile box. `--transform` computes them first, then the mark draws the
result. Give it a record, an array of records, or `@file.json` for a long recipe;
repeat the flag and the steps run in the order given.

```sh
# score (raw values) --density--> value + density (curve points)
charton area assets/data.csv -x value -y density \
  --transform '{"op":"density","field":"score","as":["value","density"]}'
```

The vocabulary is closed — these are all the transforms:

| Transform | What it computes | Reads | Writes (default `as`) |
|---|---|---|---|
| `filter` | Keep only the rows a predicate accepts | `field` + `equal`/`range`/`oneOf` | the same table, fewer rows |
| `fold` | Turn columns into a `key`/`value` pair | `fold`, `as` | `key`, `value` |
| `aggregate` | Collapse rows into one per group | `aggregate`, `groupby` | the `as` names |
| `bin` | Write the edges of each row's bin as two columns | `bin`, `field`, `as` | `bin_<field>`, `bin_<field>_end` |
| `window` | A running or ranked statistic, one row in, one row out | `window`, `groupby` | the `as` name |
| `density` | A one-dimensional kernel density curve | `field`, `group-by`, `bandwidth`, `kernel`, `cumulative`, `counts`, `trim` | `<field>`, `density` |
| `density-2d` | A kernel density on a two-dimensional grid | `x`, `y`, `grid-size`, `bandwidth`, `padding` | `x`, `y`, `density` |
| `contour` | Iso-lines of an x/y/z surface | `x`, `y`, `z`, `levels`, `level-as` | `x`, `y`, `path_group` |
| `band` | A ribbon of a given width around a curve (half a violin, a ridge) | `value`, `width`, `center`, `group`, `side`, `scale`, `band-width`, `overlap`, `span`, `split`, `position` | `x`, `y`, `path_group` |
| `quantile-box` | The inter-quartile box outline of a distribution | `value`, `category`, `group`, `width`, `box-width`, `span`, `position` | `x`, `y`, `path_group` |

The Vega-Lite five keep Vega-Lite's shape (`{"window": [...]}`); the Charton five
carry an `op` tag (`{"op": "density", ...}`). One array, one order, both
dialects — a charton op can follow a filter and precede an aggregate.

The window operations this build implements are `rank`, `row_number`,
`cume_dist` and `cumulative_sum`; the others are recognised and refused by name.
An unknown transform, a missing key or a mistyped column is an error with a JSON
Pointer, never a silent no-op. The emitted document is the whole recipe, so
`--emit-spec` is how a long chain becomes a file you can edit:

```sh
charton line assets/data.csv -x score -y ecdf -c group --interpolation step \
  --transform '{"window":[{"op":"cume_dist","field":"score","as":"ecdf"}],"groupby":["group"]}'
```

An ECDF is a step line over a `cume_dist` window; a running total is a
`cumulative_sum`. Folding is how a wide table becomes a chart with a legend:

```sh
charton point assets/dumbbell.csv -x country -y value -c year \
  --transform '{"fold":["y2011","y2021"],"as":["year","value"]}'
```

`calculate` is deliberately **not** in the vocabulary: a document is data, not a
program. A derived column that only needs the original columns is a step in the
shell before `charton` runs (`jq`, `awk`, `python -c`). A waterfall, for
example, is a running total plus a base column computed there; `charton` then
draws it as a floating bar with `--y base --y2 total`.

---

## Level 4 — Compose and transform (recipes)

Some charts need both: several layers, each rewriting the table its own way. This
is the top of the ladder — and it is still flags and records.

A violin with an inner box: the outline is the `violin` atom, the box is a
`quantile-box` transform on a `polygon` layer:

```sh
charton violin assets/data.csv -x category -y score \
  --layer '{"charton":{"mark":"polygon"},"x":"qx","y":"qy","path_group":"qpg",
             "category-field":"category",
             "transforms":[{"op":"quantile-box","value":"score",
                            "category":"category","as":["qx","qy","qpg"]}]}'
```

A ridgeline is a density, a one-sided band and a polygon — violin's own pieces
with `--flip` and a negative `overlap`:

```sh
charton polygon assets/data.csv -x x -y y --path-group path_group \
  --category-field category -c category --flip --opacity 0.85 --stroke '#2c3e50' \
  --transform '[{"op":"density","field":"score","as":["value","density"],"group-by":["category"]},
                {"op":"band","value":"value","width":"density","center":"category",
                 "side":"right","scale":"per-group","overlap":2.5,"band-width":1.0,
                 "as":["x","y","path_group"]}]'
```

A bump chart is a rank window on the rows, drawn as a line with its points:

```sh
charton line assets/bump.csv -x year -y rank -c country \
  --transform '{"window":[{"op":"rank","field":"value","as":"rank"}],"groupby":["year"]}' \
  --layer point
```

The primary layer's transform chain runs once, before the layers are assembled,
so a shared `--layer point` sees the same `rank` column. A layer record that
states its own `transforms` rewrites the table for that layer only — which is how
a violin's outline and its box read different tables from one document.

Because a transform is a record and a layer is a record, the same pieces recombine
into new charts, and nothing has to be added to the CLI when the next one comes
along. A chart type the command does not name is a composition, not a release.

---

## Recipes — the same pieces, named

Some charts have a name. `charton recipe <name>` draws one from the columns it
needs, so a reader who does not want to assemble pieces can still get the chart:

```sh
charton recipe list                       # every recipe, and the columns it takes
charton recipe candlestick assets/ohlc.csv --date date --low low --high high \
  --open open --close close --color direction
charton recipe ridgeline assets/data.csv --value score --category category
charton recipe violin-box assets/data.csv --value score --category category
```

A recipe is **data**: a document template plus the columns it reads, in
`charton-cli/src/recipes.rs`. `--emit-spec` prints the document it expanded to, so
a recipe is a starting point rather than a black box:

```sh
charton recipe bump assets/bump.csv --x year --y value --series country \
  --emit-spec bump.json
$EDITOR bump.json          # add a layer, change a scale, drop a channel
charton render bump.json -o bump.svg
```

The catalogue is deliberately short and closed: `dumbbell`, `candlestick`,
`range`, `lollipop`, `slope`, `ecdf`, `bump`, `ridgeline`, `violin-box`,
`raincloud`. A chart that is not there is a composition of Levels 2–4 — writing
the recipe is adding a row to the table, not a new code path, and the document it
expands to is one you could have written yourself.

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
| `charton` | Charton's own namespace: `mark`, `z`, `coord`, `innerRadius`, `startAngle`, `endAngle`, `flip`, `facetStrategy`, and `params` (mark-specific knobs such as `gridSize`, `levels`, `bandwidth`). |
| `transform` | Row operations, applied in order before the mark: Vega-Lite's `filter`, `fold`, `aggregate`, `bin`, `window`, plus Charton's `density`, `density-2d`, `contour`, `band`, `quantile-box`. |
| `layer` | Several marks on one set of axes. Each layer inherits and overrides. |
| `facet` | `field` (wrap, with `columns`) or `row` + `column` (grid). |
| `config` | Chart-wide appearance: background, palette, colour map, legend, grid, tick count, label angle, margins. |
| `title`, `description`, `theme` | Text and a built-in colour scheme. |

A document names its rows one of three ways: inline `values`; a local `url`
path, resolved against the document's directory first and the working directory
second (a URL with a scheme is refused); or `url: "-"`, which is stdin — the
same spelling a mark command uses. A `.geojson` path (or a `.json` FeatureCollection) is
geometry for a `polygon` mark under `charton.coord: geo`.

A document is data, not a program: no expressions, no closures, no file or
network access from inside it. Reading data is the entry point's job, so the
engine only ever sees a normalised table.

A mark command's `--emit-spec` writes the chart you just drew as a document:

```sh
charton bar assets/sales.csv -x region -y revenue --emit-spec chart.json -o a.svg
charton render chart.json -o b.svg
cmp a.svg b.svg        # identical
```

Both commands build the chart the same way, so the document *is* the chart. With
stdin input the document records `"url": "-"`, so it replays through a pipe:

```sh
cat assets/sales.csv | charton point - --x region --y revenue --emit-spec chart.json -o a.svg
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
a short letter always means the same thing. Each mark lists only the flags it
reads, so `charton bar --help` stays about bars. The full rule set is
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
| `--category-field <COLUMN>` | The category column that labels a continuous band position (a violin outline, a quantile box, a ridge). |

### Compose and transform

| Flag | Meaning |
|---|---|
| `--layer <MARK\|JSON\|@FILE>` | Another mark on the same axes. A mark name inherits every channel; a record writes only what it changes. Repeatable. |
| `--transform <JSON\|@FILE>` | A transform record, an array of them, or a file. Repeatable; the steps run in the order given. |

The full transform catalogue is in
[Level 3](#level-3--transform-the-table---transform).

### Statistics

| Flag | Meaning |
|---|---|
| `--stack <MODE>` | Bar/area stacking: `none` \| `zero` \| `normalize` \| `center`. `stacked` is another name for `zero`, which is what the document says. |
| `--aggregate <OP>` | Aggregate y per x group: `sum` \| `mean` \| `median` \| `min` \| `max` \| `count` (`avg` and `average` mean `mean`). |
| `--normalize` | Turn counts into proportions (`hist`, `bar`); not the same knob as `--stack normalize`. |
| `--bins <N>` | Bin count for the horizontal axis (`hist`, `rect`); `--y-bins` for a heatmap's vertical axis. On `density_2d` and `contour` it is another spelling of `--grid-size` and `--levels`. |
| `--grid-size <N>` | Cells per axis for `density_2d` (alias `--bins`). |
| `--levels <N>` | Iso-lines for `contour` (alias `--bins`). |

### Mark parameters

| Flag | Meaning |
|---|---|
| `--mark-color`, `--mark-size`, `--opacity` | Fixed colour, size and opacity. |
| `--stroke`, `--stroke-width`, `--dash` | Outline colour, width and dash pattern (`6,4`). |
| `--mark-shape` | Fixed symbol shape (`point`). |
| `--interpolation` | `linear` \| `step` \| `step-before` (`line`). |
| `--mark-width` | Band width as a fraction of the slot (`bar`, `point`, `boxplot`, `errorbar`, `violin`). |
| `--layout`, `--quasirandom-method` | Symbol placement (`point`): `standard` \| `jitter` \| `beeswarm` \| `quasirandom`. |
| `--density-bandwidth`, `--density-kernel`, `--cumulative`, `--counts` | The kernel density knobs (`density`, `violin`). |
| `--loess`, `--loess-bandwidth` | Smooth a line (`line`). |
| `--cell-padding` | Heatmap cell padding (`rect`, `density_2d`). |
| `--cap-length`, `--no-center` | Error bar caps and centre mark (`errorbar`). |
| `--outlier-color`, `--outlier-size`, `--no-outliers` | Boxplot outliers (`boxplot`). |
| `--anchor`, `--weight`, `--italic` | Text placement and face (`text`). |

### Scales, axes, and layout

| Flag | Meaning |
|---|---|
| `--x-scale`, `--y-scale` | Axis scale: `linear` \| `log` \| `band` \| `point` \| `ordinal` \| `time` \| `utc`. |
| `--x-min`, `--x-max`, `--y-min`, `--y-max` | Fix an axis bound (min and max go together). |
| `--x-expand`, `--y-expand` | Padding beyond the data range: a fraction of it, or `LOW,HIGH` in data units. |
| `--x-ticks`, `--y-ticks` | Explicit tick values, comma separated (`0,2,4`). |
| `--x-format`, `--y-format`, `--legend-format` | Label format: `compact` \| `percent` \| `thousands`, or a record (`{"prefix":"$","precision":2}`). |
| `--x-label`, `--y-label` | Axis titles. |
| `--color-label`, `--size-label`, `--shape-label` | Legend titles. |
| `--x-angle` | Rotate x tick labels by this many degrees. |
| `--tick-count <N>` | Aim for about this many ticks per axis. |
| `--facet-wrap <COLUMN>`, `--facet-columns <N>` | Wrap panels by a column, in N columns. |
| `--facet-row`, `--facet-col` | An explicit facet grid. |
| `--facet-strategy` | How facet panels share scales: `fixed` (default) \| `free` \| `free-x` \| `free-y`. |
| `--flip` | Swap the horizontal and vertical axes. |
| `--coord <COORD>` | `cartesian` (default) \| `polar` \| `geo`. |
| `--inner-radius`, `--start-angle`, `--end-angle` | Polar radius (`0.0`–`1.0`) and arc (`degrees`). |
| `--geojson <FILE>` | The GeoJSON geometry to draw, with `--coord geo`. |

### Appearance

| Flag | Meaning |
|---|---|
| `-t, --title <TEXT>` | Chart title. |
| `--description <TEXT>` | Describes the chart for assistive technology; exported as the SVG `<desc>` and the PDF figure's alternative text, never drawn. |
| `--theme <THEME>` | `auto` (default) \| `light` \| `dark`. |
| `--background <COLOR>` | Canvas background, overriding the theme's. |
| `--legend <POSITION>` | `left` \| `right` \| `top` \| `bottom` \| `none`. |
| `--grid`, `--no-grid` | Force grid lines on or off. |
| `--color-map <MAP>` | Continuous colour map (`viridis`, `magma`, …). |
| `--margins <T,R,B,L>` | Canvas margins as fractions of the canvas. |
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
$ charton bar assets/sales.csv -x region -y revenue --stack wobble
error: invalid value 'wobble' for '--stack <VALUE>'
  [possible values: none, zero, normalize, center, stacked]
```

---

## Commands

| Command | What it takes | What it does |
|---|---|---|
| `<mark>` (17 of them) | a table (`INPUT`, or stdin) | builds a document from flags, renders it |
| `recipe <name>` | a table and the columns named by its flags | expands a named chart's template, renders it |
| `render` | a document (`SPEC`, or `-` for stdin) | validates it, renders it |
| `validate` | a document (+ optional `--data`) | reports every problem, draws nothing |
| `schema` | — | prints the JSON Schema of this build |
| `mcp` | — | serves the same operations to an agent over stdio |

A mark command and `render` share one build path — flags become a document, and a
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

Prints the JSON Schema of this build, generated from the types the validator
uses, so an editor's completion, an agent's tool call and `charton render`
cannot disagree. Nothing commits or publishes it: run this command when you
want the file.

### The MCP server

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
| `list_transforms` | — | Every transform, its namespace, and the keys it requires and accepts. |
| `list_themes` | — | The themes `theme` accepts. |
| `validate_spec` | `spec`, `data?` | The same `{ "ok", "errors" }` result as `validate --json`. |
| `render_spec` | `spec`, `format?`, `width?`, `height?`, `scale?`, `font_scale?`, `theme?` | SVG as text, or PNG as an image block. Problems replace the chart. |
| `export_spec` | `spec`, `path`, `overwrite?` | Writes the validated document. Needs `--allow-write`. |

The catalogue is the dialect, not a copy of the CLI: `list_marks` and
`list_transforms` are generated from the same types the schema and the
validator read, so a capability that lands in the document is reachable by an
agent in the same release — and a flag the CLI gains has a document field an
agent can already write.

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

Three destinations — the terminal, a file, or stdout — chosen by flags or their
absence:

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
charton point assets/data.csv -x a -y b --width 1200 --height 800 -o wide.svg

# a high-density PNG for a slide
charton point assets/data.csv -x a -y b --scale 2 -o slide.png

# smaller text when the labels collide
charton bar assets/data.csv -x group -y score --font-scale 1 -o tight.svg
```

### Inline rendering

```sh
charton line assets/data.csv -x date -y value -o trend.png --inline
charton point assets/data.csv -x a -y b --inline kitty
charton rect assets/grid.csv -x x -y y -c z --inline halfblock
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
charton line assets/data.csv -x date -y value --theme dark -o dark.svg

# the same rows, the light preset, saved for a white report
charton line assets/data.csv -x date -y value --theme light -o light.svg

# auto: the terminal's own background when drawn, COLORFGBG when saved
charton line assets/data.csv -x date -y value --inline
charton line assets/data.csv -x date -y value -o auto.svg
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
chart() { charton "$@" --width 1200 --height 800; }
chart bar assets/sales.csv -x region -y revenue -o report.svg
```

```nu
# Nushell: the same default
alias chart = charton bar --width 1200 --height 800
chart bar assets/sales.csv -x region -y revenue -o report.svg
```

A per-command flag still wins: `chart … --width 800` uses 800.

## Nushell

A Nushell pipeline is a table, and `to json` turns it into the JSON array a mark
command reads from `-` — one step, then the same binary and the same flags as
any other shell. Use
`to json` rather than `to csv`, which writes display strings (`118.2 kB`) that
read as text and plot as categories.

```nu
ls | select name size | to json | charton bar - -x name -y size
open sales.csv | to json | charton line - -x month -y revenue -o revenue.svg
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
  charton line "$csv" -x date -y value \
    -o "out/$(basename "${csv%.csv}").svg" --force
done

# hand the chart to another program instead of writing it first
charton bar assets/sales.csv -x region -y revenue --raw \
  | rsvg-convert -o bars.png

# PNG bytes are the same idea: stdout is an image stream
charton bar assets/sales.csv -x region -y revenue --raw --png \
  | gzip > bars.png.gz
```

A mark command never writes a log line to stdout, so `--raw` and `--emit-spec -` are safe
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
| `unexpected argument '--cell-padding'` | Flags are per-mark: the mark does not read this one. The error names the marks that do. |
| ``bar` needs a categorical `x`; `x` is continuous`` (exit 4) | A bar is drawn over a band. Use a category column, `hist`, or `bin` in a document. |
| `found record with 4 fields, but the previous record has 3 fields` | The CSV is ragged; fix the file (exit 3). |
| Empty charts or missing points | A column may have been read as text because one cell was a word. `charton mcp` + `profile_data` shows what was read. |
| `unknown mark 'quantile_box'` | A quantile box is a transform, not a mark: `charton recipe violin-box`, or a `quantile-box` layer in a document. |
| `unknown transform 'densitiy'` | The five Charton ops are `density`, `density-2d`, `contour`, `band` and `quantile-box`; `window` is written in Vega-Lite's spelling. |

## Compatibility

`charton-cli` has its own version line and is released on its own schedule; the
only thing tying it to the engine is the `charton` requirement in its manifest,
the `0.9` line today. A `charton` patch reaches the CLI through that caret
requirement, so a CLI release is needed only when the CLI itself changes. A
document written by an older release keeps working: the dialect is versioned by
the `$schema` field, and an unknown version is refused rather than reinterpreted.

CLI releases are tagged `charton-cli-vX.Y.Z`. The bare `vX.Y.Z` tags up to
v0.9.2 predate the split.

## Development

`charton-cli` is a member of the `charton` workspace. `default-members = ["."]`,
so a plain `cargo build` at the repo root builds only the core library.

```sh
cargo build -p charton-cli --release
cargo test  -p charton-cli          # drives the real binary
cargo clippy -p charton-cli --all-targets -- -D warnings
```

The tests run `charton` as a user does: exit codes, stdout/stderr, the files on
disk, and the invariant that `render(emit-spec(<mark>))` is byte-identical to the
mark command. `src/vocabulary.rs` holds the flag table that the CLI and the
published reference page both read, and `src/recipes.rs` holds the named charts;
see
[One Vocabulary Across Surfaces](../docs/src/concepts/vocabulary.md).

## Uninstall

Remove the binary — `cargo uninstall charton-cli` if it came from `cargo install`,
or delete `~/.cargo/bin/charton` (`.exe` on Windows). Nothing else is written:
no config file, no cache, no data directory. If an MCP client still points at
`charton mcp`, remove that entry from its configuration too.

## Learn more

- [The command line](../docs/src/getting_started/cli.md) — why the mark is the subcommand and how a chart is built.
- [One Vocabulary Across Surfaces](../docs/src/concepts/vocabulary.md) — the rule behind every flag name, and the generated table.
- [Writing a chart document](../docs/src/spec/index.md) — the grammar behind Levels 2–4.
- [Field reference](../docs/src/spec/lowering-map.md) — every field and transform.
- [Agents (MCP)](../docs/src/getting_started/mcp.md) — the agent loop, error handling, and the sandbox.
- [charton library docs](https://docs.rs/charton) — the plotting engine.

## License

Apache-2.0. See [LICENSE](https://github.com/wangjiawen2013/charton/blob/main/LICENSE).
