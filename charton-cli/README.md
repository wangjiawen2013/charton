# charton-cli

`charton` turns a table into a chart — in the terminal, or saved as SVG, PNG or
PDF — with no Rust toolchain, no Node and no Python. It is the command-line front
end of the [charton](https://github.com/wangjiawen2013/charton) engine: one
static binary that runs in many shells, or under an AI agent.

On the command line, a chart takes three steps:

1. Give it a table — CSV, TSV, JSON or GeoJSON, as a file or through a pipe.
2. Use a drawing command on that table, for example
   `charton point data.csv -x a -y b`.
3. You get a chart: drawn in the terminal, or saved with `-o chart.svg`
   (`.png` and `.pdf` work too).

Some charts need several layers and a transform to build. For the common ones,
`charton recipe` ships a ready-made version — for example
`charton recipe candlestick data.csv …` draws a candlestick in one command.

The same chart can also be saved as a JSON file: add `--emit-spec chart.json`
to any drawing command. It holds settings — which table, which columns, which
colours — not a picture and not a program. Any tool can use it: `charton render`
draws it again, and so can an AI assistant through `charton mcp`.
`charton validate` checks that JSON file before you draw it, and `charton schema`
prints its format — what an editor or an assistant needs to write one.

<p align="center">
  <img src="assets/nushell-demo.gif" alt="charton drawing a bubble chart inline in the terminal" />
</p>

```sh
charton point assets/demo.csv -x x -y y -c group --size size --theme dark --title 'charton - bubble scatter in your terminal'
```

---

## Install

Prebuilt binaries — Linux x64 (static musl), Windows x64, Apple Silicon:

```sh
# Linux / macOS
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/wangjiawen2013/charton/releases/latest/download/charton-cli-installer.sh | sh
```

```powershell
# Windows
irm https://github.com/wangjiawen2013/charton/releases/latest/download/charton-cli-installer.ps1 | iex
```

Both drop `charton` into `$CARGO_HOME/bin` (`~/.cargo/bin` by default) and wire
that directory into your shell's `PATH`. Or build it from source; this installs the same binary:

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

Four ways to use `charton`, from one line to a full recipe:

```text
 1. MARKS                2. COMPOSE              3. TRANSFORM              4. COMPOSE + TRANSFORM
 point, hist, …          --layer                 --transform               all three

 draw the rows    →    stack marks      →      rewrite the table     →     full recipes
 ───────────────flags ──────────────          ───────────────── document ────────────────────

 charton bar …          --layer point           --transform '[ … ]'    --layer + --transform
```

| Level | You use | When you reach for it |
|---|---|---|
| 1. Marks | `charton point`, `charton hist`, … | almost always — start here |
| 2. Compose | `--layer` | one mark is not enough |
| 3. Transform | `--transform` | no mark computes the numbers you need |
| 4. Compose + transform | `--layer` + `--transform` | a complete recipe |

Chart types are endless; the pieces are not. So there is a command for each kind
of mark, plus two ways to combine them — layering and transforms. A chart without
its own command (ridgeline, candlestick, waterfall) is built from those pieces,
not skipped. Level 1 is one line; the higher levels ask you to know the pieces,
but the list never grows and a new chart type needs no release.

Most charts are Level 1.

---

## Level 1 — Marks

A mark is one way of drawing your rows, and each mark is a subcommand. There are
two kinds:

- **Plain marks** draw each row as it is: one row in, one shape out. `-x` and
  `-y` name columns you already have.
- **Computing marks** do the maths first — a count, a density curve, a
  five-number summary — and draw the result. `-y` is often a column they make
  for you.

| Kind | Marks |
|---|---|
| Plain | `point` `line` `path` `polygon` `bar` `area` `rect` `rule` `text` `tick` |
| Computing | `hist` `boxplot` `violin` `errorbar` `density` `density_2d` `contour` |

A map is not a separate mark: it is `polygon` with `--coord geo` and `--geojson`
naming the file; `-c` picks the colour column. A beeswarm is `point --layout
beeswarm`. A quantile box is a transform, not a mark.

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

# Points and lines: a beeswarm, one line per group, an area
charton point assets/data.csv -x group -y score --layout beeswarm
charton line assets/data.csv -x t -y v -c group
charton area assets/data.csv -x t -y v -c group

# Computing marks: a density curve, a violin, a histogram, a boxplot
charton density assets/data.csv -x score -c group --opacity 0.5
charton violin assets/data.csv -x category -y score -c group
charton hist assets/grid.csv -x x --bins 20
charton boxplot assets/data.csv -x group -y score

# Ranges: a floating bar, and error bars from the raw rows
charton bar assets/range.csv -x month -y low --y2 high
charton errorbar assets/data.csv -x category -y score

# A heatmap (the cell's value is its colour), contour, and a 2-D density
charton rect assets/grid.csv -x x -y y -c z
charton contour assets/grid.csv -x x -y y --z z -o contour.svg
charton density_2d assets/data.csv -x a -y b -o density_2d.svg

# Polar: pie / donut (omit -x so y is the slice size), rose (x is the angle)
charton bar assets/data.csv -y amount -c category --coord polar --inner-radius 0.5
charton bar assets/data.csv -x category -y amount --coord polar

# Facets, a map, and labels next to points
charton point assets/data.csv -x a -y b --facet-wrap group
charton polygon assets/world.geojson --coord geo -c POP_EST -o world.png
charton text assets/data.csv -x a -y b --text category
```

Run the examples from the `charton-cli/` directory; `assets/` holds the fixture
tables they read.

`INPUT` is a CSV, TSV, JSON or GeoJSON file; omit it or pass `-` to read stdin.
A GeoJSON FeatureCollection is the data source for a `polygon` mark under
`--coord geo`; any other use of it is refused rather than reported as a
confusing "missing x column".

---

## Level 2 — Compose marks (`--layer`)

When one mark is not enough, stack another on top. `--layer` takes a mark name —
which keeps every setting — or a JSON object that changes only what it names,
and it can be repeated.

```sh
# a line with its points on top
charton line assets/data.csv -x t -y v --layer point

# a rule with a dot at each end: a dumbbell (--flip makes it horizontal)
charton rule assets/dumbbell.csv -x country -y y2011 --y2 y2021 --flip --layer '{"mark":"point","y":"y2011"}' --layer '{"mark":"point","y":"y2021"}'

# a low-high wick under a floating body: a candlestick
charton rule assets/ohlc.csv -x date -y low --y2 high -c direction --layer '{"mark":"bar","y":"open","y2":"close"}'
```

Each layer is a small chart of its own. In the saved JSON it sits in a `layer`
list, the first one being the main mark, and its columns go under `encoding`: the
short form above (`"y": "y2011"`) is stored as
`{"encoding": {"y": {"field": "y2011"}}}`. A layer only takes what its mark can
draw, which is why the points in the dumbbell do not inherit the rule's `y2`.

Other one-liners at this level:

```sh
# range: a single rule; slope: a line with its points; lollipop: a stem + dot
charton rule assets/range.csv -x month -y low --y2 high --flip
charton line assets/slope.csv -x period -y rate -c country --layer point
charton rule assets/lollipop.csv -x language -y share --flip --layer '{"mark":"point","y":"share"}'
```

That covers anything that is "the same rows, several shapes".

---

## Level 3 — Transform the table (`--transform`)

Some numbers are not in your table yet: a smooth density curve, a running total,
a percentile box. `--transform` computes them first, then the mark draws the
result. Give it a JSON object, a list of them, or `@file.json` for a long recipe;
repeat the flag and the steps run in the order given. The JSON can wrap across
lines inside its quotes, so a long one stays one command.

```sh
# score (raw values) --density--> value + density (curve points)
charton area assets/data.csv -x value -y density --transform '{"op":"density","field":"score","as":["value","density"]}'
```

There are ten transforms, and these are all of them:

| Transform | What it does | Uses | Adds (default `as`) |
|---|---|---|---|
| `filter` | Keep only the rows a predicate accepts | `field` + `equal`/`range`/`oneOf` | the same table, fewer rows |
| `fold` | Turn columns into a `key`/`value` pair | `fold`, `as` | `key`, `value` |
| `aggregate` | Collapse rows into one per group | `aggregate`, `groupby` | the `as` names |
| `bin` | Write the edges of each row's bin as two columns | `bin`, `field`, `as` | `bin_<field>`, `bin_<field>_end` |
| `window` | A running total or a rank; one row in, one row out | `window`, `groupby` | the `as` name |
| `density` | A smooth curve of where the values cluster | `field`, `group-by`, `bandwidth`, `kernel`, `cumulative`, `counts`, `trim` | `<field>`, `density` |
| `density-2d` | The same, for two columns at once | `x`, `y`, `grid-size`, `bandwidth`, `padding` | `x`, `y`, `density` |
| `contour` | Lines of equal value on a grid | `x`, `y`, `z`, `levels`, `level-as` | `x`, `y`, `path_group` |
| `band` | A ribbon as wide as another column (half a violin, a ridge) | `value`, `width`, `center`, `group`, `side`, `scale`, `band-width`, `overlap`, `span`, `split`, `position` | `x`, `y`, `path_group` |
| `quantile-box` | A box around the middle half of the values | `value`, `category`, `group`, `width`, `box-width`, `span`, `position` | `x`, `y`, `path_group` |

Five of them are written Vega-Lite's way, such as `{"window": [...]}`; the other
five say `op`, such as `{"op": "density", ...}`. You can mix them in one list.

`window` supports `rank`, `row_number`, `cume_dist` and `cumulative_sum`; other
names are rejected.
An unknown transform, a missing key or a mistyped column is an error that points
at the exact spot, never silently ignored. The saved chart file keeps the whole
chain, so `--emit-spec` turns it into a file you can edit:

```sh
charton line assets/data.csv -x score -y ecdf -c group --interpolation step --transform '{"window":[{"op":"cume_dist","field":"score","as":"ecdf"}],"groupby":["group"]}'
```

An ECDF is a step line over a `cume_dist` window; a running total is a
`cumulative_sum`. Folding is how a wide table becomes a chart with a legend:

```sh
charton point assets/dumbbell.csv -x country -y value -c year --transform '{"fold":["y2011","y2021"],"as":["year","value"]}'
```

There is no `calculate`: a chart file holds data, not code. If you need a new
column, compute it before `charton` runs (`jq`, `awk`, `python -c`). A waterfall,
for example, needs a running total and a base column; `charton` then draws it as
a floating bar with `--y base --y2 total`.

---

## Level 4 — Compose and transform (recipes)

Some charts need both: more than one layer, each reshaping the table its own way.
It is still just flags and JSON.

A violin with a box inside: the outline is `violin`, the box is a `quantile-box`
transform on a `polygon` layer.

```sh
charton violin assets/data.csv -x category -y score --layer '{
  "charton": {"mark": "polygon"},
  "x": "qx", "y": "qy", "path_group": "qpg",
  "category-field": "category",
  "transforms": [{"op": "quantile-box", "value": "score",
                  "category": "category", "as": ["qx", "qy", "qpg"]}]
}'
```

A ridgeline is the same pieces on their side: a density, a one-sided band and a
polygon, with `--flip`.

```sh
charton polygon assets/data.csv -x x -y y --path-group path_group --category-field category -c category --flip --opacity 0.85 --stroke '#2c3e50' --transform '[
  {"op": "density", "field": "score", "as": ["value", "density"], "group-by": ["category"]},
  {"op": "band", "value": "value", "width": "density", "center": "category",
   "side": "right", "scale": "per-group", "overlap": 2.5, "band-width": 1.0,
   "as": ["x", "y", "path_group"]}
]'
```

A bump chart ranks the rows, then draws a line with its points:

```sh
charton line assets/bump.csv -x year -y rank -c country --transform '{"window":[{"op":"rank","field":"value","as":"rank"}],"groupby":["year"]}' --layer point
```

Transforms on the main layer run once, before the layers are combined, so
`--layer point` sees the same `rank` column. A layer with its own `transforms`
gets a different table — that is how a violin's outline and its box read
different data.

---

## Recipes — the same pieces, named

Some charts have a name. `charton recipe <name>` draws one from the columns it
needs, so a reader who does not want to assemble pieces can still get the chart:

```sh
charton recipe list                       # every recipe, and the columns it takes
charton recipe candlestick assets/ohlc.csv --date date --low low --high high --open open --close close --color direction
charton recipe ridgeline assets/data.csv --value score --category category
charton recipe violin-box assets/data.csv --value score --category category
```

A recipe is a saved template plus the columns it needs (see
`charton-cli/src/recipes.rs`). `--emit-spec` prints the file it expands to, so it
is a starting point you can change:

```sh
charton recipe bump assets/bump.csv --x year --y value --series country --emit-spec bump.json
$EDITOR bump.json          # add a layer, change a scale, drop a column
charton render bump.json -o bump.svg
```

The list is short and fixed: `dumbbell`, `candlestick`,
`range`, `lollipop`, `slope`, `ecdf`, `bump`, `ridgeline`, `violin-box`,
`raincloud`.

---

## Documents — a chart you can save, review and replay

Everything at Levels 2–4 is a JSON chart file — a small subset of Vega-Lite v5
that `render` draws. That file is what you commit and review, and what the
library and an agent can draw again.

```sh
charton render chart.json -o report.pdf
charton render chart.json                     # inline in a terminal
charton render - -o report.svg < chart.json   # a document from stdin
```

Every key — `data`, `mark`, `encoding`, `charton`, `transform`, `layer`, `facet`,
`config` — is in [Writing a chart document](../docs/src/spec/index.md).

A mark command's `--emit-spec` writes the chart you just drew as a JSON file:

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

An editor that reads JSON Schema gets completion and inline errors from
`charton schema`.

---

## Flag reference

Every flag that names a column means a column of your table: `--size`, `--shape`
and `-c` are all columns. To pin one fixed value instead, write it in the chart
file's `mark` object. Only five flags carry a short form — `-x`, `-y`,
`-c`, `-o`, `-t` — so a short letter always means the same thing. Each mark lists
only the flags it reads, so `charton bar --help` stays about bars. The full rule
set is [One Vocabulary Across Surfaces](../docs/src/concepts/vocabulary.md).

### Encodings

| Flag | Meaning |
|---|---|
| `-x, --x <COLUMN>` | Column for the x axis. |
| `-y, --y <COLUMN>` | Column for the y axis (`hist` uses a generated count, `density` a generated density, `violin` needs only this one). |
| `-c, --color <COLUMN>` | Column that sets the colour, and so the groups (required for `rect`). |
| `--path-group <COLUMN>` | Column grouping rows into one `path` / `polygon`. |
| `--y2 <COLUMN>` | Second y value: the upper bound for `errorbar`/`rule`, or a floating `bar`. |
| `--text <COLUMN>` | Label column for `text`. |
| `--size <COLUMN>`, `--shape <COLUMN>` | Point size and shape, as columns (`point`). |
| `--z <COLUMN>` | Value column for `contour`. |
| `--category-field <COLUMN>` | Which category each band belongs to (violin outline, quantile box, ridge). |

### Compose and transform

| Flag | Meaning |
|---|---|
| `--layer <MARK\|JSON\|@FILE>` | Another mark on the same axes. A bare mark name keeps every setting; a JSON object changes only what it names. Repeatable. |
| `--transform <JSON\|@FILE>` | One transform, a list of them, or a file. Repeatable; the steps run in the order given. |

The full transform catalogue is in
[Level 3](#level-3--transform-the-table---transform).

### Statistics

| Flag | Meaning |
|---|---|
| `--stack <MODE>` | Bar/area stacking: `none` \| `zero` \| `normalize` \| `center`. `stacked` is another name for `zero`. |
| `--aggregate <OP>` | Aggregate y per x group: `sum` \| `mean` \| `median` \| `min` \| `max` \| `count` (`avg` and `average` mean `mean`). |
| `--normalize` | Turn counts into proportions (`hist`, `bar`); not the same as `--stack normalize`. |
| `--bins <N>` | Bin count for the horizontal axis (`hist`, `rect`); `--y-bins` for a heatmap's vertical axis. On `density_2d` and `contour` it is another spelling of `--grid-size` and `--levels`. |
| `--grid-size <N>` | Cells per axis for `density_2d` (alias `--bins`). |
| `--levels <N>` | How many lines to draw for `contour` (alias `--bins`). |

### Mark parameters

| Flag | Meaning |
|---|---|
| `--mark-color`, `--mark-size`, `--opacity` | Fixed colour, size and opacity. |
| `--stroke`, `--stroke-width`, `--dash` | Outline colour, width and dash pattern (`6,4`). |
| `--mark-shape` | Fixed symbol shape (`point`). |
| `--interpolation` | `linear` \| `step` \| `step-before` (`line`). |
| `--mark-width` | How wide each mark is within its slot (`bar`, `point`, `boxplot`, `errorbar`, `violin`). |
| `--layout`, `--quasirandom-method` | Symbol placement (`point`): `standard` \| `jitter` \| `beeswarm` \| `quasirandom`. |
| `--density-bandwidth`, `--density-kernel`, `--cumulative`, `--counts` | Settings for the density curve (`density`, `violin`). |
| `--loess`, `--loess-bandwidth` | Smooth a line (`line`). |
| `--cell-padding` | Heatmap cell padding (`rect`, `density_2d`). |
| `--cap-length`, `--no-center` | Error bar caps and centre mark (`errorbar`). |
| `--outlier-color`, `--outlier-size`, `--no-outliers` | Boxplot outliers (`boxplot`). |
| `--anchor`, `--weight`, `--italic` | Where the text sits, its weight and italic (`text`). |

### Scales, axes, and layout

| Flag | Meaning |
|---|---|
| `--x-scale`, `--y-scale` | Axis scale: `linear` \| `log` \| `band` \| `point` \| `ordinal` \| `time` \| `utc`. |
| `--x-min`, `--x-max`, `--y-min`, `--y-max` | Fix an axis bound (min and max go together). |
| `--x-expand`, `--y-expand` | Padding beyond the data range: a fraction of it, or `LOW,HIGH` in data units. |
| `--x-ticks`, `--y-ticks` | Explicit tick values, comma separated (`0,2,4`). |
| `--x-format`, `--y-format`, `--legend-format` | Label format: `compact` \| `percent` \| `thousands`, or a JSON object (`{"prefix":"$","precision":2}`). |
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
| `--description <TEXT>` | A sentence for screen readers; saved in the file and in the PDF, never drawn. |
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
| `--scale <FACTOR>` | Make a PNG sharper: `2` doubles the pixels. |

---

## Commands

A mark command and `render` build a chart the same way: the flags become a
document, and that document is checked and drawn. So `--emit-spec` gives you the
chart itself, not a description of it.

### `validate` — check before you draw

```sh
charton validate chart.json
charton validate chart.json --data assets/data.csv
charton validate - --json < chart.json
```

Without `--json` you get a one-line `ok:` or the problems on stderr; with
`--json` the report goes to stdout, and every problem has a `code`, the exact
spot (`at`) and usually a `hint`. `--data` also checks the table: column names,
value types, row shape. Exit code 4 means "the file has problems". The codes are
in [Writing a chart document](../docs/src/spec/index.md#when-it-is-wrong).

### `schema` — the document format, for tools

```sh
charton schema > charton.schema.json
charton schema -o charton.schema.json --force
charton schema -o - | jq '.properties.mark'
```

Prints the JSON Schema for this build — the same rules the validator checks, so
your editor and `charton` agree. It is not published anywhere; run this when you
want the file.

### The MCP server

```sh
charton mcp --root ./data
charton mcp --root ./data --allow-write
```

A stdio [MCP](https://modelcontextprotocol.io) server. `--root` is the folder the
tools may touch: every path is relative to it, and `--allow-write` lets
`export_spec` save files there too.

For Pi, put the entry in `.pi/mcp.json` in the project (or in
`~/.pi/agent/mcp.json` to use it everywhere); Claude Code and other clients use
the same `mcpServers` shape, only the file differs.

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

The eight tools, the sandbox and the protocol are in
[Agents (MCP)](../docs/src/getting_started/mcp.md).

---

## Input

| Source | How |
|---|---|
| CSV (`.csv`) | First row is the header. Comma-separated. |
| TSV (`.tsv`) | Same, tab-separated. |
| JSON (`.json`, `.ndjson`, `.jsonl`, or any JSON on stdin) | An **array of row objects** — `[{"name":"a","size":1}, …]` — or one object per line. Numbers stay numbers, strings stay strings, `null` is a missing cell. |
| GeoJSON (`.geojson`, or a `.json` FeatureCollection) | Map geometry, drawn by `polygon` with `--coord geo`. |
| stdin | Omit the file, or pass `-`. |

Any other extension is read by looking at the first character: `[` is a JSON
array, `{` is GeoJSON or one object per line, anything else is comma-separated.
A tab-separated table piped into `-` is not detected, so save it as a `.tsv`.
JSON keeps types, which is why it is the format to pipe another program's table
through; see [Missing
Values](../docs/src/concepts/missing_values.md) for empty cells and column typing.

## Output

| Extension | Output |
|---|---|
| `.svg` | Vector, always available. |
| `.png` | A bitmap image. |
| `.pdf` | Vector PDF with selectable text. |

In a terminal it draws the chart; in a pipe it writes `chart.svg`. `-o` saves
the file and draws nothing; `--inline` draws in the terminal even in a pipe, and
combines with `-o`; `--raw` writes to stdout for another program. Errors and
warnings never land on stdout.
An existing file is kept unless `--force` is given (the same rule covers
`--emit-spec`); `--raw --inline` and `--inline --emit-spec -` are refused as
contradictions.

### Inline rendering

```sh
charton line assets/data.csv -x date -y value -o trend.png --inline
charton point assets/data.csv -x a -y b --inline kitty
charton rect assets/grid.csv -x x -y y -c z --inline halfblock
```

`--inline` draws the chart in the terminal, and may name the renderer for this
command; the style follows a space (`--inline=kitty` is not accepted). Bare
`--inline` uses `CHARTON_INLINE_STYLE`, and `text` when that is unset.

| Style | What you get |
|---|---|
| `text` (default) | Characters, blocks and braille; works in any terminal |
| `kitty` | A sharp bitmap, where the terminal implements Kitty graphics |
| `iterm2` | A sharp bitmap, where the terminal implements iTerm2 inline images |
| `sixel` | A sharp bitmap, where the terminal implements DEC Sixel |
| `halfblock` | Truecolor `▀` cells — a dense colour field such as a heatmap |

The bitmap protocols depend on your terminal and its version, so you pick one by
name; `text` always works. Colour is 24-bit: labels, axes and marks left at their
default colour borrow the terminal's own text colour, so they stay readable on a
light or a dark screen. Which characters `text` uses is in
[Rendering Backends](../docs/src/concepts/rendering.md#the-terminal-backend-drawing-on-the-character-grid).

## Theme

`--theme` picks the colours: `auto` (default), `light` or `dark`. It changes
colours only, never the layout. `auto` follows where the chart is going — the
terminal's own background, or a white page for a saved file.

## Environment variables

Two optional settings. A command that names its own value ignores them.

| Variable | What it sets | Values |
|---|---|---|
| `CHARTON_INLINE_STYLE` | How the chart is drawn in the terminal | `text` (default), `kitty`, `iterm2`, `sixel`, `halfblock` |
| `COLORFGBG` | Light or dark, when no theme is chosen | the value your terminal already sets |

How to set one depends on your shell; `charton` only reads them. If a chart
looks wrong in the terminal, `text` always works.

## Nushell

A Nushell pipeline is a table, and `to json` turns it into the JSON array a mark
command reads from `-` — one step, then the same binary and the same flags as
any other shell.

```nu
ls | select name size | to json | charton bar - -x name -y size
open sales.csv | to json | charton line - -x month -y revenue -o revenue.svg
```

The [command line](../docs/src/getting_started/cli.md#nushell) chapter has the
rest: `--raw | save`, and replaying a document against another table.

## Scripting and CI

Scripts can rely on these exit codes: 0 success, 1 bug, 2 command line, 3 data,
4 invalid document, 5 render or write. The full table is in [The command
line](../docs/src/getting_started/cli.md#exit-codes).

```sh
# fail a CI job on a bad document, without drawing anything
for spec in charts/*.json; do
  charton validate "$spec" --data assets/data.csv --json > /dev/null || exit 1
done

# draw every table in a directory
for csv in data/*.csv; do
  charton line "$csv" -x date -y value -o "out/$(basename "${csv%.csv}").svg" --force
done

# hand the chart to another program instead of writing it first
charton bar assets/sales.csv -x region -y revenue --raw | rsvg-convert -o bars.png
```

A mark command never writes a log line to stdout, so `--raw` and `--emit-spec -` are safe
to pipe or redirect. On Windows, prefer `-o file.svg` over `> file.svg` in
PowerShell: redirection rewrites the bytes into UTF-16.

## Learn more

- [The command line](../docs/src/getting_started/cli.md) — how a chart is built, step by step.
- [One Vocabulary Across Surfaces](../docs/src/concepts/vocabulary.md) — the rule behind every flag name, and the generated table.
- [Writing a chart document](../docs/src/spec/index.md) — every key in the JSON file.
- [Agents (MCP)](../docs/src/getting_started/mcp.md) — the agent loop, error handling, and the sandbox.

## License

Apache-2.0. See [LICENSE](https://github.com/wangjiawen2013/charton/blob/main/LICENSE).
