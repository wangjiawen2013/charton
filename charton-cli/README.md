# charton-cli

A table in, a chart out — no Rust toolchain, no Node, no Python.

`charton` is the command-line front end of the [charton](https://github.com/wangjiawen2013/charton)
engine. It reads CSV, TSV, NDJSON, GeoJSON or stdin, and it draws — or writes —
the same JSON chart document (a Vega-Lite v5 subset) that the library and the
MCP server use. One static binary, five commands:

```text
charton plot      a table and a few flags
charton render    a chart document
charton validate  check a document before you draw
charton schema    the document format, for editors and agents
charton mcp       the same operations over the Model Context Protocol
```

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
that directory into your shell's `PATH` — open a new shell, or `source` the env
file the installer prints, before calling `charton`. Each
[release](https://github.com/wangjiawen2013/charton/releases) also attaches the
plain archives with a `.sha256` each, if you would rather unpack one by hand:

| Target | Archive |
|---|---|
| `x86_64-unknown-linux-musl` | `charton-cli-x86_64-unknown-linux-musl.tar.xz` |
| `x86_64-pc-windows-msvc` | `charton-cli-x86_64-pc-windows-msvc.zip` |
| `aarch64-apple-darwin` | `charton-cli-aarch64-apple-darwin.tar.xz` |

Or build it from source; this installs the same `charton` binary:

```sh
cargo install charton-cli
```

Check what you got:

```sh
charton --version
charton plot --help      # every flag, with its value range
```

## Sixty seconds

```sh
charton plot assets/data.csv --mark point -x a -y b -o scatter.svg   # save a file
charton plot assets/data.csv --mark point -x a -y b                  # draw in this terminal
charton plot assets/data.csv --mark point -x a -y b --raw | head -n 3
```

Four rules explain everything else:

1. `-x` / `-y` / `-c` name columns, never values — exactly like
   `encoding.x.field` in a document.
2. The output format comes from the file extension: `.svg`, `.png`, `.pdf`.
3. No `-o`: a terminal draws the chart inline, a pipe writes `chart.svg`.
4. `-` means stdin as the input; `--raw` hands the chart to another process.

Every command uses the same canvas, typography and inline renderers, so a chart
looks the same whether it is drawn now or saved for later. `--raw` is the input
side of a pipeline: it writes the image to stdout so another program can
convert, compress, upload or capture it without a temporary file.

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

---

## `plot` — a table and a few flags

### The essentials

```sh
charton plot assets/data.csv --mark point -x a -y b
charton plot assets/data.csv --mark line  -x date -y value
charton plot assets/data.csv --mark bar   -x group -y score
```

`INPUT` is a CSV, TSV, NDJSON or GeoJSON file; omit it or pass `-` to read
stdin. A GeoJSON FeatureCollection is the data source for a `polygon` mark under
`--coord geo`; the CLI loads it into the longitude/latitude polygon columns the
mark reads. Any other GeoJSON input is refused with a hint, not a confusing
"missing x channel".

### Data used in the examples

Every example below reads a table from `assets/` — the files in this repository
— so each command can be copy-pasted. Run them from that directory, or prefix
`assets/` with its path. Any table with the same column names works.

| File | Columns |
|---|---|
| `data.csv` | `date,value,group,score,a,b,t,v,category,amount` |
| `sales.csv` | `region,quarter,revenue` |
| `grid.csv` | `x,y,z` |
| `range.csv` | `month,low,high` |
| `world.geojson` | GeoJSON FeatureCollection with a `POP_EST` property |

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
operator (`mean`, `median`, `min`, `max`, `count`), and `--stack` says how the
colour dimension is combined (`none`, `zero`, `normalize`, `center`).

#### Distribution

```sh
charton plot assets/data.csv --mark hist    -x score --bins 10
charton plot assets/data.csv --mark density -x score -c group   # KDE curve per group
charton plot assets/data.csv --mark boxplot -x group -y score
charton plot assets/data.csv --mark violin  -x category -y score
```

`hist`, `density` and `boxplot` compute their own statistic: `hist` needs only
`-x` (the y axis is the count), `density` only `-x`, `boxplot` and `violin` take
a category on x and the value on y. Omit `-x` on a `violin` for a single
distribution.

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
spell for a choropleth — a map is not a separate mark.

#### Labels and paths

```sh
# write a column next to each point
charton plot assets/data.csv --mark text -x a -y b --text category

# connect rows in file order, one path per group
charton plot assets/data.csv --mark path -x t -y v --path-group group

# the same rows, closed and filled
charton plot assets/data.csv --mark polygon -x a -y b --path-group category
```

### Flags

Channels — each takes a *column name*:

| Flag | Meaning |
|---|---|
| `-x, --x <COLUMN>` | Horizontal position. |
| `-y, --y <COLUMN>` | Vertical position. |
| `--y2 <COLUMN>` | Far end of a vertical span: a `rule`, an `errorbar`'s second bound, a floating `bar`/`area` body. |
| `-c, --color <COLUMN>` | Colour / grouping channel. |
| `--size <COLUMN>` | Column that drives mark size (`point`). |
| `--shape <COLUMN>` | Column that drives mark shape (`point`). |
| `--text <COLUMN>` | Label content (`text`). |
| `--path-group <COLUMN>` | Groups rows into one `path` or `polygon`. |
| `--z <COLUMN>` | Surface height, for `--mark contour`. |

Axes and labels — the same names the Nushell plugin uses, written to the
document's `encoding.<channel>` definitions:

| Flag | Meaning |
|---|---|
| `--x-label <TEXT>` | X axis title. |
| `--y-label <TEXT>` | Y axis title. |
| `--color-label <TEXT>` | Colour legend title. |
| `--size-label <TEXT>` | Size legend title (`--size`). |
| `--shape-label <TEXT>` | Shape legend title (`--shape`). |
| `--x-min <VALUE>`, `--x-max <VALUE>` | X domain bounds; give both. |
| `--y-min <VALUE>`, `--y-max <VALUE>` | Y domain bounds; give both. |
| `--x-scale <SCALE>` | `linear`, `log`, `band`, `point`, `ordinal`, `time` or `utc`. |
| `--y-scale <SCALE>` | The same scale names for y. |

The chart itself — the choices that change the chart *type* or the number it
shows, rather than its styling:

| Flag | Meaning |
|---|---|
| `--mark <MARK>` | What to draw. Defaults to `point`. |
| `--coord <COORD>` | `cartesian` (default), `polar`, or `geo`. |
| `--inner-radius <RATIO>` | Polar inner radius `0.0`–`1.0`; turns a pie into a donut. |
| `--stack <MODE>` | `none`, `zero` (older name `stacked`), `normalize`, `center`. Stacks `bar`/`area` across `--color`. |
| `--aggregate <OP>` | `sum` (the `bar`/`area` default), `mean`, `median`, `min`, `max`, `count`. `avg` and `average` mean `mean`. |
| `--bins <N>` | Bin count for `hist`/`rect`; an alias for `--grid-size` on `density_2d` and `--levels` on `contour`. |
| `--grid-size <N>` | Grid cells per axis for `--mark density_2d`. |
| `--levels <N>` | Number of iso-levels for `--mark contour`. |
| `--facet-wrap <COLUMN>` | Wrap the chart into panels by this column. |
| `--facet-columns <N>` | Columns in the `--facet-wrap` grid; without `--facet-wrap` it is an error, not a silent no-op. |

#### Text

| Flag | Meaning |
|---|---|
| `-t, --title <TEXT>` | Chart title. |
| `--description <TEXT>` | Accessible description: written to the SVG `<desc>` and the PDF alternative text, never drawn. |

#### The document and the destination

| Flag | Meaning |
|---|---|
| `--emit-spec <FILE>` | Also write the equivalent document (`-` for stdout). |
| `-o, --output <FILE>` | Output file; the extension picks `.svg`, `.png` or `.pdf`. |
| `--force` | Overwrite existing files (the image and the emitted document). |
| `--raw` | Write the chart to stdout for a pipe (SVG; PNG with `--png`). |
| `--png` | With `--raw`, PNG bytes instead of SVG text. |
| `--inline [STYLE]` | Also draw the chart in the terminal (and into a redirect). A style names the renderer for this command; bare `--inline` uses `CHARTON_INLINE_STYLE`. |
| `--width <PIXELS>` | Canvas width. Default `800`. |
| `--height <PIXELS>` | Canvas height. Default `600`. |
| `--scale <FACTOR>` | Raster pixel density; `>1` gives a higher-density asset. |
| `--font-scale <FACTOR>` | Scale chart text and its surrounding spacing. Default `1.5`. |
| `--theme <THEME>` | `auto` (default), `light` or `dark`. `auto` follows the destination: inline uses the terminal, a file uses `COLORFGBG`. An explicit value overrides a document's own `theme`. See [Theme](#theme). |

Five flags take a short form — `-x`, `-y`, `-c` (`--color`), `-o` (`--output`)
and `-t` (`--title`). Everything else is long-only, so a short letter always
means the same thing.

An unknown value is refused with the whole vocabulary, not a guess:

```text
$ charton plot assets/sales.csv -x region -y revenue --stack wobble
charton: unknown stack mode `wobble`; expected one of none, zero, normalize, center
```

### Marks

A mark is what draws. Two kinds:

- Primitives draw the rows as they are: one row in, one shape out.
- Atoms run one canonical statistic first, which replaces the table, then
  draw its output — `hist` counts, `density` estimates, `boxplot` summarises.

| `--mark` | Needs | Notes |
|---|---|---|
| `point` | `x`, `y` | `--size`/`--shape` add channels. |
| `beeswarm` | `x`, `y` | The point mark with a swarm layout; the mark name says it. |
| `line` | `x`, `y` | One line per `--color`, or per `--path-group`. |
| `area` | `x`, `y` | `--y2` fills the band between `y` and `y2`. |
| `bar` | `x`, `y` | `x` must be categorical: a bar is drawn over a band. `--stack`, `--aggregate`; `--y2` for a floating bar. |
| `rect` | `x`, `y`, `color` | A heatmap cell: two axes and a value in colour. |
| `rule` | `x`, `y` | `--y2` for a span. |
| `tick` | `x`, `y` | A short mark per row, for dense strips. |
| `text` | `x`, `y`, `text` | `--text` is the label column. |
| `boxplot` | `x`, `y` | Five-number summary with Tukey outliers. |
| `errorbar` | `x`, `y` | `--y2` gives the two bounds per row (a continuous x is fine). Without it the mark summarises each `x` group into mean ± std, so `x` must be categorical. |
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
`bar` are all answered with the marks that do support it.

`--mark` accepts the document's spelling and the hyphenated one: `density_2d`
and `density-2d` are the same mark. Values stay lower-case; the list is in
`charton plot --help`.

A bar needs a categorical x — the bar is drawn over a band. A continuous x is
reported as such, with the hint that a histogram (or a document's `bin`) is the
shape for it.

### What `plot` deliberately does not do

`plot` is small on purpose. It has no `--transform`, no `--layer`, no facet grid
(`--facet-row`/`--facet-col`), no legend or tick placement, and no per-mark
styling (bandwidth, kernel, layout, mark width, interpolation, …). A chart that
needs one of those is written as a document, or built with the `charton` library
API, which exposes those settings per mark. When it needs more than a handful of
flags, it wants to be a document.

What `plot` *does* keep is the choices a reader cannot guess from a document:
polar coordinates, a GeoJSON map, stacking, aggregation, bin counts, small
multiples, axis bounds and scale types, axis titles, and the light/dark theme —
all under the names the Nushell plugin uses.

An unknown flag is refused rather than guessed at, and the help for the command
names the flag it does declare. A chart that needs a setting `plot` does not
offer is written as a document and drawn with `charton render`.

---

## `render` — a chart document

```sh
charton render chart.json -o report.pdf
charton render chart.json                     # inline in a terminal
charton render - -o report.svg < chart.json   # a document from stdin
```

`render` validates the document and writes the image. The format is described in
[Writing a chart document](../docs/src/spec/index.md)
and the exact fields in [the field reference](../docs/src/spec/lowering-map.md).
It accepts the same output, inline and presentation flags as `plot`, and has no
`--data`: the document is the single source of truth.

### Where the data comes from

A document names its rows one of three ways:

| `data` | How it is read |
|---|---|
| inline `values` | The rows are in the document. |
| `url` — a local path | Resolved against the document's directory first, then the working directory. A URL with a scheme (`https://…`) is refused. |
| `url: "-"` | stdin — this is how a document emitted from a pipe replays through a pipe. |

A `.geojson` path (or a `.json` FeatureCollection) is loaded as geometry for a
`polygon` mark under `charton.coord: geo`. When a document itself comes from
stdin, relative paths resolve against the working directory, because the pipe
has no directory of its own.

### From a command line to a document

`plot --emit-spec` writes the chart you just drew as a document:

```sh
charton plot assets/sales.csv --mark bar -x region -y revenue --emit-spec chart.json -o a.svg
charton render chart.json -o b.svg
cmp a.svg b.svg        # identical
```

Both commands build the chart the same way, so the document *is* the chart.
Edit `chart.json` to reach everything the flags do not cover — transforms,
layers, facets, scales, styling. With stdin input the document records
`"url": "-"`, so it replays through a pipe:

```sh
cat assets/sales.csv | charton plot - --x region --y revenue --emit-spec chart.json -o a.svg
cat assets/sales.csv | charton render chart.json -o b.svg
```

`--force` applies to both the emitted document and the image.

Typical reasons to move from flags to a document:

| You want | Flags | Document |
|---|---|---|
| Two marks on one chart (a line with its points) | — | `layer` |
| A computed column (a running total, a rank) | — | `transform` |
| A facet *grid* rather than a wrap | — | `facet.row` + `facet.column` |
| Axis bounds and scale types | `--x-min`/`--x-max`, `--y-min`/`--y-max`, `--x-scale`, `--y-scale` | `encoding.x.scale` |
| Axis titles | `--x-label`, `--y-label` | `encoding.x.title` |
| Tick labels and legend placement | — | `encoding.x.title`, `theme` |
| A fixed colour, an opacity, KDE bandwidth, a point layout | — | `mark`, `charton` |
| A light/dark theme chosen by the document itself | — | `theme` |

---

## Documents — a chart you can save and review

A document is a small JSON file. This is the whole of one:

```json
{
  "$schema": "https://charton.dev/schema/charton-v0.schema.json",
  "data": { "url": "assets/sales.csv" },
  "mark": "bar",
  "encoding": {
    "x": { "field": "region" },
    "y": { "field": "revenue", "aggregate": "sum" }
  },
  "title": "Revenue by region"
}
```

The keys, in the order a reader asks about them:

| Key | Meaning |
|---|---|
| `data` | `values` (inline rows) or `url` (a local path, or `-` for stdin). |
| `mark` | A Vega-Lite mark (`"bar"`, `{"type": "line", "color": "red"}`), or `charton.mark` for a Charton mark (`"violin"`, `"density_2d"`, …). Exactly one of the two. |
| `encoding` | One object per channel — `x`, `y`, `y2`, `color`, `size`, `shape`, `text`, `pathGroup` — each with `field` plus optional `aggregate`, `bin`, `stack`, `scale`, `title`, `type`. |
| `charton` | Charton's own namespace: `mark`, `z` (contour), `gridSize` (`density_2d`), `levels` (contour), `coord` (`polar`/`geo`), `innerRadius`. |
| `transform` | `filter`, `fold`, `aggregate`, `bin`, `window`, applied in order before the mark. |
| `layer` | More marks on the same axes and data; each layer inherits and overrides. |
| `facet` | `field` (wrap, with `columns`) or `row` + `column` (grid). |
| `title`, `description`, `theme` | Text and a built-in colour scheme. |

Two rules make a document reproducible, and both are enforced:

- Reading data is the entry point's job. `render` loads `data.url`; the
  engine only ever sees a normalised table. So a document is portable between
  the CLI, MCP and the library API.
- A spec is data, not a program. No expressions, no closures, no file or
  network access from inside the document.

Start from what you drew, then edit:

```sh
charton plot assets/data.csv --mark line -x date -y value --emit-spec chart.json
$EDITOR chart.json         # add a theme, a log scale, a layer…
charton render chart.json -o chart.svg
```

An editor that reads JSON Schema gets completion and inline errors from
`charton schema`.

---

## `validate` — check before you draw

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
sentence, and usually a `hint`. Exit code 4 means "the document has
problems", which is a normal linter outcome, not a crash.

`--data` adds the second tier: field names, value types and row-shape checks.
Without it, validation is structural only (a document may name columns it has
not seen).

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

---

## `schema` — the document format, for tools

```sh
charton schema > charton.schema.json
charton schema -o charton.schema.json --force
charton schema -o - | jq '.properties.mark'
```

Prints the JSON Schema of this build. It is the same schema the `$schema` URL
names, generated from the same types the validator uses, so an editor's
completion, an agent's tool call and `charton render` cannot disagree.

---

## `mcp` — agents

```sh
charton mcp --root ./data
charton mcp --root ./data --allow-write
```

A stdio [MCP](https://modelcontextprotocol.io) server. `--root` is the one
directory the tools are confined to: every path a tool is given resolves against
it, and `--allow-write` lets `export_spec` write inside it too.

### Configuring a client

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

Or add it from the shell:

```sh
pi mcp add -l charton -- charton mcp --root ./data
```

Claude Code and other MCP clients use the same `mcpServers` entry; only the file
differs (Claude Code reads `.mcp.json` in the project or its user config). Point
`--root` at the directory the agent may read, and keep `--allow-write` off until
the agent needs `export_spec`.

### Tools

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
directory. `data` is a path inside the root directory. In the server, every path
— including a spec's own `data.url` — is resolved against `--root`, not against
the document file.

### The agent loop

The tools are ordered for how a model actually works: learn the dialect, learn
the columns, write, check, draw.

1. `get_schema` — what a document may contain.
2. `profile_data` — the column names and types (and five sample rows).
3. write the document.
4. `validate_spec` — with `data`, so the field names are checked too.
5. `render_spec` — SVG text or a PNG image; problems come back instead of a
   chart.
6. `export_spec` — save the document next to the data, when `--allow-write`.

`profile_data` defaults to 5 sample rows (max 50). `render_spec` accepts `svg`
(default) or `png`; a PNG comes back as a base64 `image` content block. The
optional presentation arguments use the same defaults as `charton render` —
800x600, font scale 1.5 — so a document is not reinterpreted by the server.
`export_spec` validates first, will not create directories, and will not
overwrite without `overwrite: true`.

### Protocol

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"example","version":"0.1"}}}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"validate_spec","arguments":{"spec":{"data":{"values":[{"region":"north","sales":12}]},"mark":"bar","encoding":{"x":{"field":"region"},"y":{"field":"sales"}}}}}}
```

Supported revisions: `2024-11-05`, `2025-03-26`, `2025-06-18`. The server
advertises only the `tools` capability. `ping` and `shutdown` return `{}`;
notifications get no answer.

Tool failures are in band: the result has `isError: true` and a readable
text block. JSON-RPC errors are reserved for protocol mistakes (`-32700` parse,
`-32600` invalid request, `-32601` unknown method/tool, `-32602` bad params).

### Safety

- One root. Every path is resolved against `--root` before the check;
  `../` and symlinks cannot climb out.
- Read-only by default. `export_spec` refuses unless the server was started
  with `--allow-write`, and never creates directories.
- Limits. 64 MiB per input file, 32 MiB per output.
- No code, no network. A document is data: no expressions, no closures, no
  file access from the document, no sockets.

---

## Input

| Source | How |
|---|---|
| CSV (`.csv`) | First row is the header. Comma-separated. |
| TSV (`.tsv`) | Same, tab-separated. |
| NDJSON (`.ndjson`, `.jsonl`) | One JSON object per line; scalars only. Blank lines are skipped. |
| GeoJSON (`.geojson`, or a `.json` FeatureCollection) | Loaded into `_lon`, `_lat`, `_path_id` and `_ring_id`; drawn by a `polygon` mark under `--coord geo`. |
| stdin | Omit the file, or pass `-`. |

A file with any other extension is read by sniffing its first character: a `{`
means GeoJSON (if the head mentions `FeatureCollection`) or NDJSON, anything
else is treated as comma-separated. That is also exactly how stdin is read, so
piping a tab-separated table into `-` does not work — save it as a `.tsv`
and pass the path.

Empty cells become missing values, not zeros or empty strings: the column's type
is decided from its non-empty cells, and a mark skips or bridges the hole
according to its own rule (see [Missing Values](../docs/src/concepts/missing_values.md)).

Column typing is per column, not per cell: one word makes the whole column text,
so an `id` column is never split into numbers and nulls. Numeric-looking date
strings are not sniffed; they stay categorical. Declare a `type` in a document
when a column must be read as quantitative, nominal, ordinal or temporal.

A document's `data.url` is a path, not a URL, and it resolves against the
document's directory. Remote URLs are refused; download the file first.

## Output

| Extension | Output |
|---|---|
| `.svg` | Vector, always available. |
| `.png` | CPU-rendered raster image. |
| `.pdf` | Vector PDF with selectable text. |

Three destinations, one flag each, and two rules that hold either way:

- No flag: a terminal draws the chart; a pipe writes `chart.svg`.
- `-o FILE` saves that file and draws nothing.
- `--inline [STYLE]` draws the chart in the terminal. It composes with `-o`,
  so `-o chart.svg --inline` keeps a copy *and* shows it, and it works in a pipe
  — `--inline > chart.ans` is how the escape codes go into a file. A style after
  the flag picks the renderer for this command (`--inline kitty`).
- `--raw` writes the chart to stdout instead: SVG, or PNG bytes with
  `--png`. Use it to feed another program, not merely to redirect to a file;
  `-o` is the direct way to save. Diagnostics never land on stdout.
- An existing file is kept unless `--force` is given (exit 2, with the path
  named). The same rule covers `--emit-spec`.
- The default canvas is 800×600 with font scale 1.5, and terminal cells are
  assumed to be 9×20 device pixels — the same values the inline renderers use.
  `--width`, `--height`, `--scale` and `--font-scale` override them per command.

`--raw --inline` and `--inline --emit-spec -` are contradictions and are refused
with the reason.

```sh
# a report-sized chart
charton plot assets/data.csv --mark point -x a -y b --width 1200 --height 800 -o wide.svg

# a high-density PNG for a slide
charton plot assets/data.csv --mark point -x a -y b --scale 2 -o slide.png

# smaller text when the labels collide
charton plot assets/data.csv --mark bar -x group -y score --font-scale 1 -o tight.svg
```

### Inline rendering

A terminal is shown the chart by default; `--inline` asks for it as well while a
file is being saved:

```sh
charton plot assets/data.csv --mark line -x date -y value -o trend.png --inline
```

A style after `--inline` chooses the renderer for that one command:

```sh
charton plot assets/data.csv --mark point -x a -y b --inline kitty
charton plot assets/data.csv --mark rect -x x -y y -c z --inline halfblock
```

There are two things here, with different jobs:

- `--inline` decides whether to draw in the terminal, and may name the renderer
  for this command. The style follows a space; `--inline=kitty` is not accepted.
- `CHARTON_INLINE_STYLE` only sets the default renderer used when `--inline`
  names no style. It is not a second flag.

So bare `--inline` draws with `CHARTON_INLINE_STYLE` when it is set, and with
`text` otherwise. `--inline kitty` always draws with Kitty, whatever the
environment says.

| Style | Draws with | Notes |
|---|---|---|
| `text` | Blocks, rules, braille and real characters | Default. Labels are the terminal's own characters; marks get a `2 × 4` dot grid per cell. No protocol, no font, no image decoder. |
| `kitty` | Kitty graphics protocol (`ESC_G…`) | Sharp bitmap where the terminal implements it. |
| `iterm2` | iTerm2 inline images (`OSC 1337`) | Sharp bitmap where the terminal implements it. |
| `sixel` | DEC Sixel (`ESC P…q`) | Sharp bitmap where the terminal implements it. |
| `halfblock` | Truecolor `▀` cells | Two colours per cell, no text; for a dense colour field such as a heatmap or a colour bar. |

`kitty`, `iTerm2` and `sixel` hand the terminal a rendered PNG; none of them can
be detected portably, so they are chosen by name. `text` needs nothing beyond
UTF-8 and colour, which is why it is the default, and `halfblock` is the only one
that holds two colours in a cell.

The text renderer keeps the chart's aspect ratio, so its margins and tick density
match the image renderers. One deliberate difference: a character cell cannot
rotate a glyph, so the y-axis title is written horizontally above the plot
instead of vertically beside it.

Colour is 24-bit. Labels, axes and a mark left at its default colour are painted
with the terminal's own foreground, so they stay readable on both a light and a
dark screen without asking which one it is. Series keep the theme's palette.

## Theme

A theme is one preset: the colours of the canvas, axes, grid, text and the
series palette. Layout, fonts and sizes are untouched, so switching a theme
never changes the structure of a chart. The flag is the same one the Nushell
plugin takes, and it has three values:

| `--theme` | Draws with | When to reach for it |
|---|---|---|
| `auto` (default) | The destination decides: inline follows the terminal, a saved file follows `COLORFGBG` | Almost always — the chart matches where it is read |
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

The precedence is `--theme` > the document's own `theme` > `auto`. `--theme` is
a choice for that command: `--emit-spec` writes the chart, not the presentation
flavour, so the flag is not stored in the document. When the chart itself should
carry the choice, name the theme in the document:

```json
{ "data": { "url": "assets/data.csv" }, "mark": "line", "theme": "dark",
  "encoding": { "x": { "field": "date" }, "y": { "field": "value" } } }
```

```sh
charton render dark.json -o dark.svg                  # dark, no flag needed
charton render dark.json --theme light -o print.svg   # the flag still wins
```

`auto` is not a third colour scheme; it reads the destination. Drawing inline,
it reads `COLORFGBG` and assumes dark when the terminal says nothing (most
terminals are dark, and the variable is missing on plenty of them). Saving a
file, it reads `COLORFGBG` and assumes light, because an image is usually read
on its own, on a white page. Both guesses are one flag away from being
corrected: `--theme dark` for one command, or the variable below for a whole
session.

## Environment variables

Two variables; everything else is a flag. There is no config file for the CLI to
read, so a shell alias (below) is how a default persists.

| Variable | Effect |
|---|---|
| `CHARTON_INLINE_STYLE` | Default terminal renderer when the command names none: `text` (default), `kitty`, `iterm2`, `sixel` or `halfblock`. It applies to bare `--inline` and to a chart drawn in the terminal without the flag. Set it once per machine, or per SSH session. |
| `COLORFGBG` | Read, never set by `charton`, to choose the light or dark palette when neither the command nor the document names a theme. Set by the terminals that know their background. |

Neither variable is tied to an operating system or a terminal: a variable is set
by the shell, and the shell decides the syntax. Use the form that matches your
shell — each line sets it for the current session, the comment says how to keep
it.

### `CHARTON_INLINE_STYLE`

This names a renderer, not a terminal. Only set it to a protocol your terminal
implements (`kitty`, `iterm2` or `sixel`): an unknown name is refused, and a
protocol the terminal lacks draws nothing or noise, so try it once with
`--inline STYLE` before you persist it. `text` needs nothing and works
everywhere, which is why it is the default. Nushell's plugin has the same
setting as `inline_style` in `$env.config.plugins.charton`; the CLI has no
config file, so the environment — or an alias, further down — is where a CLI
default lives.

```sh
# POSIX shells: bash, zsh, dash, …
export CHARTON_INLINE_STYLE=kitty                        # this session
echo 'export CHARTON_INLINE_STYLE=kitty' >> ~/.bashrc    # or ~/.zshrc
```

```fish
# fish
set -gx CHARTON_INLINE_STYLE kitty                       # this session
echo 'set -gx CHARTON_INLINE_STYLE kitty' >> ~/.config/fish/config.fish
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

```bat
:: cmd.exe
set CHARTON_INLINE_STYLE=kitty
setx CHARTON_INLINE_STYLE kitty
```

`setx` and the profile lines only affect **new** processes; open a new shell, or
re-`source` the profile, before expecting `charton` to see the value. An unknown
name is refused with the whole vocabulary, not guessed at, and a value that came
from the environment says so:

```sh
$ charton plot assets/data.csv -x a -y b --inline wobble
charton: unknown inline style 'wobble'; expected text, halfblock, iterm2, kitty, or sixel (from --inline)
```

With `CHARTON_INLINE_STYLE` set to `wobble` and bare `--inline`, the last
parentheses read `(from CHARTON_INLINE_STYLE)` instead.

### `COLORFGBG`

`charton` reads this one and never sets it. It takes the field after the last
`;` as the background colour index: `7` and `9`–`15` are light, everything else
is dark — so `15;0` is light text on a dark background, and `0;15` the reverse.
The variable is set by the terminals that know their background, and absent on
plenty of them (Windows Terminal, VS Code, most GUI emulators). That absence is
harmless: `auto` has a fallback for each destination — dark inline, light in a
file.

If your terminal stays silent and a saved chart comes out light when it should
be dark, set the variable yourself, the same way as the one above and with the
same lines per shell:

```sh
# POSIX shell: a dark terminal (dark palette), for this session
export COLORFGBG='15;0'
```

```powershell
# PowerShell: the same value, the same meaning
$env:COLORFGBG = '15;0'
```

```nu
# Nushell
$env.COLORFGBG = "15;0"
```

```bat
:: cmd.exe
set COLORFGBG=15;0
setx COLORFGBG "15;0"
```

Prefer `--theme` when you only care about one chart: a `COLORFGBG` that
contradicts your terminal makes every `auto` chart wrong at once. Set it only
when the terminal cannot tell `charton` the truth itself.

### Defaults without a config file

An alias or function is the equivalent of the plugin's
`$env.config.plugins.charton`: it keeps the setting next to the command. Each
shell spells it its own way; use the form that matches yours.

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

A per-command flag still wins: `chart ... --width 800` uses 800. The Nushell
plugin turns the same names into `width`, `height`, `font_scale`, `theme` and
the rest of `$env.config.plugins.charton`; the CLI stops at the environment and
the shell, because a command line should be reproducible from the README alone.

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
to pipe or redirect. A failure prints to stderr and leaves the exit code.
On Windows, prefer `-o file.svg` over `> file.svg` in PowerShell: redirection
rewrites the bytes into UTF-16.

## Troubleshooting

| Symptom | Try |
|---|---|
| A `chart.svg` appeared instead of a chart in the terminal | stdout is not a TTY (a pipe), or `-o` was given. Run it directly, or add `--inline`. |
| The chart is missing | `-o` saves the file and draws nothing. Add `--inline` to see it as well. |
| The chart looks like coloured noise | `--inline halfblock` samples the bitmap per cell. Use `--inline text`, or unset `CHARTON_INLINE_STYLE`. |
| The chart is garbled or invisible inline | `kitty`, `iterm2` and `sixel` are not supported by every terminal or version. Use `--inline text`. |
| The PNG is soft | `--scale 2` (or more) raises the raster density. |
| Labels overlap | A wider canvas (`--width 1200`), smaller text (`--font-scale 1`), or fewer ticks in a document. |
| `cannot tell the format of …; use .svg, .png or .pdf` | The extension is how the format is chosen. Use `--raw` for SVG on stdout. |
| `… already exists; pass --force to overwrite it` | Add `--force`, or pick another name. |
| `no input: pass a CSV, NDJSON or GeoJSON file, or pipe data on stdin` | No file was given and stdin is a terminal. |
| `unexpected argument '--layout'` | `plot` does not offer that styling flag. Write it in a chart document and draw it with `charton render`, or check `charton plot --help` for the flags it does have. |
| ``point needs a `y` channel`` (exit 4) | The marks table above lists what each mark requires. |
| ``bar` needs a categorical `x`; `x` is continuous`` (exit 4) | A bar is drawn over a band. Use a category column, `hist`, or `bin` in a document. |
| `bin is not supported on x` (exit 4) | `--bins` applies to `hist`/`rect`; `density_2d` and `contour` take it as `--grid-size`/`--levels`. |
| `found record with 4 fields, but the previous record has 3 fields` | The CSV is ragged; fix the file (exit 3). |
| Empty charts or missing points | A column may have been read as text because one cell was a word, or an empty cell became a missing value. `charton mcp` + `profile_data` shows what was read. |
| The map is missing or the GeoJSON input is refused | A map is `--mark polygon --coord geo`; a GeoJSON input is geometry, not a table. |
| `quantile_box … not drawable by this build` | Use `boxplot`, or a `quantile-box` layer in a document. |

## Compatibility

`charton-cli` and `charton` (the engine) share one version and ship as one
`vX.Y.Z` release. `charton-cli` requires the `0.9` line of the library, so a
`charton` patch reaches the CLI through the caret requirement.

| `charton-cli` | `charton` requirement |
|---|---|
| 0.9.x | `0.9` (any `0.9.x`) |

A document written by an older release keeps working: the dialect is versioned
by the `$schema` URL, and an unknown version is refused rather than
reinterpreted.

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
or delete `~/.cargo/bin/charton` (`.exe` on Windows) if the installer script put
it there. Nothing else is written: no config file, no cache, no data directory.

If an MCP client still points at `charton mcp`, remove that entry from its
configuration too.

## Learn more

- [The command line](../docs/src/getting_started/cli.md) — why the CLI is five commands and how a chart is built.
- [One Vocabulary Across Surfaces](../docs/src/concepts/vocabulary.md) — the rule
  behind every flag name, and the generated table of what each front-end has.
- [Agents (MCP)](../docs/src/getting_started/mcp.md) — the agent loop, error handling, and the sandbox.
- [Writing a chart document](../docs/src/spec/index.md) — the document format.
- [Field reference](../docs/src/spec/lowering-map.md) — every field.
- [charton library docs](https://docs.rs/charton) — the plotting engine.

## License

Apache-2.0. See [LICENSE](https://github.com/wangjiawen2013/charton/blob/main/LICENSE).
