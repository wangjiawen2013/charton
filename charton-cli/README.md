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

<p align="center">
  <img src="assets/shell-demo.gif" alt="charton drawing a bubble chart inline in the terminal" />
</p>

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

Or, with Rust installed:

```sh
cargo install charton-cli
```

Install, then check: `charton --version`, and `charton point --help` for the
flags of one mark.

---

## The four levels

Chart types are endless; the pieces are not. One command per mark, plus two
ways to combine them — `--layer` and `--transform`. Rarer charts (ridgeline,
candlestick, waterfall) are built from those pieces, so the command list never
grows. Most charts are Level 1.

| Level | You use | When you reach for it |
|---|---|---|
| 1. Marks | `charton point`, `charton hist`, … | almost always — start here |
| 2. Compose | `--layer` | one mark is not enough |
| 3. Transform | `--transform` | no mark computes the numbers you need |
| 4. Compose + transform | `--layer` + `--transform` | a complete recipe |

---

## Level 1 — Marks

A mark is one way of drawing your rows, and each mark is a subcommand. There are
two kinds:

- Plain marks draw each row as it is: one row in, one shape out. `-x` and
  `-y` name columns you already have.
- Computing marks do the maths first — a count, a density curve, a
  five-number summary — and draw the result. `-y` is often a column they make
  for you.

| Kind | Marks |
|---|---|
| Plain | `point` `line` `path` `polygon` `bar` `area` `rect` `rule` `text` `tick` |
| Computing | `hist` `boxplot` `violin` `errorbar` `density` `density_2d` `contour` |

### Quick start

The mark is the subcommand and `-x` / `-y` name the columns. The essentials:

```sh
# Draw inline
charton line assets/data.csv -x date -y value

# Or pipe the rows in — the data path is `-`
cat assets/data.csv | charton line - -x date -y value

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

# Points and lines: a beeswarm, one line per group
charton point assets/data.csv -x group -y score --layout beeswarm
charton line assets/data.csv -x t -y v -c group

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
charton contour assets/grid.csv -x x -y y --z z
charton density_2d assets/data.csv -x a -y b

# Polar: pie / donut (omit -x so y is the slice size), rose (x is the angle)
charton bar assets/data.csv -y amount -c category --coord polar --inner-radius 0.5
charton bar assets/data.csv -x category -y amount --coord polar

# Facets, a map, and labels next to points
charton point assets/data.csv -x a -y b --facet-wrap group
charton polygon assets/world.geojson --coord geo -c POP_EST
charton text assets/data.csv -x a -y b --text category
```

Run the examples from `charton-cli/`; `assets/` holds the tables they read.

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

Each layer is a small chart of its own: in the saved JSON it sits in a `layer`
list, the first entry being the main mark, with its columns under `encoding`.
A layer only takes what its mark can draw, so the dumbbell's points do not
inherit the rule's `y2`.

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
names are rejected. An unknown transform, a missing key or a mistyped column is
an error pointing at the exact spot, never silently ignored. The saved chart
keeps the whole chain:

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
polygon, with `--flip`. `charton recipe ridgeline` expands to exactly that.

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
needs; behind it is the Level 4 assembly — layers plus a transform — saved as a
template (`charton-cli/src/recipes.rs`):

```sh
charton recipe list                       # every recipe, and the columns it takes
charton recipe candlestick assets/ohlc.csv --date date --low low --high high --open open --close close --color direction
charton recipe ridgeline assets/data.csv --value score --category category
charton recipe violin-box assets/data.csv --value score --category category
```

`--emit-spec` prints the template it expands to, so it is a starting point you
can change:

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

Every chart is settings — which table, which columns, which colours — not a
picture and not a program. Add `--emit-spec chart.json` to any drawing command,
from a single mark to a recipe, and that chart becomes a JSON document: a small
subset of Vega-Lite v5 that `render` draws. It is what you commit and review,
and what the library and an agent can draw again:

```sh
charton bar assets/sales.csv -x region -y revenue --emit-spec chart.json -o a.svg
charton render chart.json -o b.svg
cmp a.svg b.svg        # identical
```

Both commands build the chart the same way, so the document *is* the chart.
`render` draws it wherever a chart can go:

```sh
charton render chart.json -o report.pdf
charton render chart.json                     # inline in a terminal
charton render - -o report.svg < chart.json   # a document from stdin
```

With stdin input the document records `"url": "-"`, so it replays through a pipe:

```sh
cat assets/sales.csv | charton point - --x region --y revenue --emit-spec chart.json -o a.svg
cat assets/sales.csv | charton render chart.json -o b.svg
```

Check the file, and get its format, before anything is drawn:

```sh
charton validate chart.json --data assets/sales.csv   # the document and its table
charton schema > charton.schema.json                  # the format, for editors and agents
```

`validate` names the problem, the exact spot and a hint; `schema` is the JSON
Schema an editor or an assistant reads for completion and inline errors; and
`charton mcp` hands the same document to an agent. Every key — `data`, `mark`,
`encoding`, `charton`, `transform`, `layer`, `facet`, `config` — is in
[Writing a chart document](../docs/src/spec/index.md).

---

## Flags

A flag that names a column means a column of your table — `-x`, `-y`, `-c`,
`--size`, `--shape`, `--text`, `--path-group`, `--z`, `--y2`,
`--category-field`. A fixed value lives one level up, at the mark:
`--mark-color red`, not `-c red`. Only five flags carry a short form —
`-x`, `-y`, `-c`, `-o`, `-t` — so a short letter always means the same thing.

Each mark lists only the flags it reads, with a line of help each:
`charton bar --help`. Every flag, the marks that read it and the document field
it fills are in the generated table at [One Vocabulary Across
Surfaces](../docs/src/concepts/vocabulary.md).

---

## Commands

A mark command and `render` both go through a document: flags in, checked, drawn.

### `validate` — check before you draw

```sh
charton validate chart.json
charton validate chart.json --data assets/sales.csv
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

`--inline` draws the chart in the terminal and may name the renderer after a
space (`--inline=kitty` is not accepted); bare `--inline` uses
`CHARTON_INLINE_STYLE`, and `text` when that is unset.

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

`--theme` picks the colours: `auto` (default), `light` or `dark`; colours only,
never layout. `auto` follows where the chart is going — the terminal's own
background, or a white page for a saved file.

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
command reads from `-`, so the same binary and flags apply:

```nu
ls | select name size | to json | charton bar - -x name -y size
open assets/sales.csv | to json | charton line - -x quarter -y revenue -o revenue.svg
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

# hand the chart to another program instead of writing it first
charton bar assets/sales.csv -x region -y revenue --raw | rsvg-convert -o bars.png
```

A mark command never writes a log line to stdout, so `--raw` and `--emit-spec -`
are safe to pipe or redirect. On Windows, prefer `-o file.svg` over `> file.svg`
in PowerShell: redirection rewrites the bytes into UTF-16.

## Learn more

- [The command line](../docs/src/getting_started/cli.md) — how a chart is built, step by step.
- [One Vocabulary Across Surfaces](../docs/src/concepts/vocabulary.md) — the rule behind every flag name, and the generated table.
- [Writing a chart document](../docs/src/spec/index.md) — every key in the JSON file.
- [Agents (MCP)](../docs/src/getting_started/mcp.md) — the agent loop, error handling, and the sandbox.

## License

Apache-2.0. See [LICENSE](https://github.com/wangjiawen2013/charton/blob/main/LICENSE).
