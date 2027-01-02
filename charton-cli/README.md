# charton-cli

`charton` is the command-line interface for the Charton plotting engine. It turns
a table (CSV, TSV, JSON or GeoJSON) into a chart in the terminal or saves it as
SVG, PNG or PDF.

<p align="center">
  <img src="assets/nushell-demo.gif" alt="charton drawing a bubble chart inline in the terminal" />
</p>

## Install

Prebuilt binaries are published for Linux x64, Windows x64 and Apple Silicon:

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/wangjiawen2013/charton/releases/latest/download/charton-cli-installer.sh | sh
```

```powershell
irm https://github.com/wangjiawen2013/charton/releases/latest/download/charton-cli-installer.ps1 | iex
```

With Rust installed:

```sh
cargo install charton-cli
```

Check the installation with `charton --version` and `charton point --help`.

## Quick start

```sh
# Draw in the terminal
charton line assets/data.csv -x date -y value

# Read from a pipe
cat assets/data.csv | charton line - -x date -y value

# Save to a file (format comes from the extension)
charton point assets/data.csv -x a -y b -o chart.svg
charton bar assets/data.csv -x category -y amount -o chart.png

# Write image bytes to stdout
charton point assets/data.csv -x a -y b --raw | head -n 3
charton point assets/data.csv -x a -y b --raw --png | gzip > chart.png.gz
```

The examples use files from `assets/`. Run them from `charton-cli/`.

## Nushell

A Nushell pipeline is a table, and `charton` reads one table shape from stdin,
so the only step is `to json`:

```nu
ls | select name size | to json | charton bar - -x name -y size
open assets/data.csv | to json | charton line - -x date -y value -o revenue.svg
```

## Marks

Each mark is a subcommand. `-x` and `-y` name columns in the input table.

| Kind | Marks |
|---|---|
| Plain | `point` `line` `bar` `area` `rect` `rule` `text` `tick` `path` `polygon` |
| Computing | `hist` `boxplot` `violin` `errorbar` `density` `density_2d` `contour` |

Common options:

```sh
# Colour / grouping, stacking, aggregation
charton bar assets/sales.csv -x region -y revenue -c quarter --stack zero
charton bar assets/sales.csv -x region -y revenue --aggregate mean

# Point layouts and grouped lines
charton point assets/data.csv -x group -y score --layout beeswarm
charton line assets/data.csv -x t -y v -c group

# Computing marks
charton density assets/data.csv -x score -c group --opacity 0.5
charton violin assets/data.csv -x category -y score -c group
charton hist assets/grid.csv -x x --bins 20
charton boxplot assets/data.csv -x group -y score

# Ranges and error bars
charton bar assets/range.csv -x month -y low --y2 high
charton errorbar assets/data.csv -x category -y score

# Heatmap, contour and 2-D density
charton rect assets/grid.csv -x x -y y -c z
charton contour assets/grid.csv -x x -y y --z z
charton density_2d assets/data.csv -x a -y b

# Polar charts: pie/donut (omit -x) and rose (x is the angle)
charton bar assets/data.csv -y amount -c category --coord polar --inner-radius 0.5
charton bar assets/data.csv -x category -y amount --coord polar

# Facets, maps and text labels
charton point assets/data.csv -x a -y b --facet-wrap group
charton polygon assets/world.geojson --coord geo -c POP_EST
charton text assets/data.csv -x a -y b --text category
```

Every flag is documented in `charton <mark> --help`. A fixed style value uses the
mark namespace (`--mark-color red`), while a channel flag names a column
(`-c group`). Only five flags have short forms: `-x`, `-y`, `-c` (`--color`),
`-o` (`--output`) and `-t` (`--title`).

## Layers (`--layer`)

`--layer` adds another mark on the same axes. It accepts a mark name or a JSON
record, inline or from `@file`, and can be repeated.

```sh
# Line with points
charton line assets/data.csv -x t -y v --layer point

# Dumbbell: a rule with a dot at each end
charton rule assets/dumbbell.csv -x country -y y2011 --y2 y2021 --flip --layer '{"mark":"point","y":"y2011"}' --layer '{"mark":"point","y":"y2021"}'

# Candlestick: a low-high rule under an open-close bar
charton rule assets/ohlc.csv -x date -y low --y2 high -c direction --layer '{"mark":"bar","y":"open","y2":"close"}'
```

A layer record uses document field names: `mark`, `encoding` (or channel
shorthands such as `x`, `y`, `y2`, `color`, `path-group`) and `transform`.
It can be written inline or in a UTF-8 file:

```json
{ "mark": "point", "y": "y2011" }
```

```sh
charton rule assets/dumbbell.csv -x country -y y2011 --y2 y2021 --flip --layer "@layer.json"
```

Inline records may be strict JSON or the quote-free form accepted on shells that
strip quotes (`{mark:point,y:y2011}`). Use `@file` for values containing commas,
quotes or numeric-looking text.

## Transforms (`--transform`)

`--transform` changes the table before the mark is drawn. Pass a JSON record, a
list of records or `@file`; repeat the flag to chain transforms in order.

```sh
charton area assets/data.csv -x value -y density --transform '{"op":"density","field":"score","as":["value","density"]}'
```

Available transforms:

| Transform | Effect | Default `as` |
|---|---|---|
| `filter` | Keep rows matching a predicate | same columns |
| `fold` | Turn columns into `key`/`value` pairs | `key`, `value` |
| `aggregate` | Collapse rows into one per group | `as` names |
| `bin` | Add bin start/end columns | `bin_<field>`, `bin_<field>_end` |
| `window` | Add a running total or rank column | `as` name |
| `density` | Estimate a 1-D density curve | `<field>`, `density` |
| `density-2d` | Estimate a 2-D density grid | `x`, `y`, `density` |
| `contour` | Trace contour lines on a grid | `x`, `y`, `path_group` |
| `band` | Turn a curve and width into a ribbon | `x`, `y`, `path_group` |
| `quantile-box` | Draw the inter-quartile box outline | `x`, `y`, `path_group` |

Vega-Lite transforms use their own key (`{"window": [...]}`). Charton transforms
use an `op` field (`{"op": "density", ...}`).

```sh
# ECDF using a cume_dist window
charton line assets/data.csv -x score -y ecdf -c group --interpolation step --transform '{"window":[{"op":"cume_dist","field":"score","as":"ecdf"}],"groupby":["group"]}'

# Fold two columns into key/value pairs
charton point assets/dumbbell.csv -x country -y value -c year --transform '{"fold":["y2011","y2021"],"as":["year","value"]}'
```

## Describe a table

`charton describe` profiles a table before you chart it: row count, every
column's type, missing count, distinct count, range or sample values, the first
rows and recommended columns for x / y / color / facet. `--json` prints the same
object the MCP `describe_data` tool returns.

```sh
charton describe assets/sales.csv
charton describe assets/sales.csv --json
```

## Recipes

Recipes are named chart templates. `charton recipe list` prints all recipes and
the columns each one needs; `--json` includes a complete renderable example for
each recipe.

```sh
charton recipe list
charton recipe list --json
charton recipe candlestick assets/ohlc.csv --date date --low low --high high --open open --close close --color direction
charton recipe ridgeline assets/data.csv --value score --category category
charton recipe violin-box assets/data.csv --value score --category category
```

Built-in recipes: `dumbbell`, `candlestick`, `range`, `lollipop`, `slope`,
`ecdf`, `bump`, `ridgeline`, `violin-box`, `raincloud`.

## Chart documents

Every chart is represented by a JSON document (a subset of Vega-Lite v5).
`--emit-spec` writes this document:

```sh
charton bar assets/sales.csv -x region -y revenue --emit-spec chart.json
charton render chart.json -o chart.svg
```

`render` reads a document and draws it. `validate` checks a document, optionally
against a data file. `schema` prints the JSON Schema envelope
`{ "tier", "schema", "mark"?, "examples" }`:

```sh
charton render chart.json -o report.pdf
charton render chart.json                     # inline in a terminal
charton validate chart.json --data assets/sales.csv
charton validate chart.json --json
charton schema > charton.schema.json          # full, every field
charton schema --tier core --mark line        # compact view focused on one mark
charton schema --tier core --mark line -o line.schema.json
```

`--tier core` is a trimmed view of the same schema: the spine a chart needs
(`data`, `mark`, `encoding`, `transform`, `charton`, `theme`, `title`) without
prose below the top level, sized for an agent's context (under 20 KiB compact).
`--tier full` carries every field and description.

A document emitted from stdin records `"url": "-"` so it can be replayed through
a pipe:

```sh
cat assets/sales.csv | charton point - -x region -y revenue --emit-spec chart.json
cat assets/sales.csv | charton render chart.json -o chart.svg
```

Relative `data.url` paths in a document are resolved against the document's
directory.

## Input

| Source | Format |
|---|---|
| `.csv` | Comma-separated table with a header row |
| `.tsv` | Tab-separated table with a header row |
| `.json`, `.ndjson`, `.jsonl` | Array of row objects or one object per line |
| `.geojson` or GeoJSON `.json` | Geometry loaded for `polygon --coord geo` |
| stdin | Omit the input path or pass `-` |

For unknown extensions the first non-space character decides: `[` is a JSON
array, `{` is GeoJSON or NDJSON, anything else is comma-separated CSV. A leading
UTF-8 BOM is stripped.

## Output

| Destination | Behavior |
|---|---|
| `-o file.svg/.png/.pdf` | Save a file; format comes from the extension |
| `--inline [STYLE]` | Draw in the terminal (also saves if `-o` is given) |
| `--raw` | Write SVG to stdout; add `--png` for PNG bytes |
| No output flag | Draw in a terminal, or write `chart.svg` in a pipe |
| `--force` | Overwrite an existing output file |

Diagnostics go to stderr. `--raw` and `--emit-spec -` write only their payload to
stdout. Inline renderers:

| Style | Description |
|---|---|
| `text` | Default; characters, blocks and braille |
| `kitty` | PNG via the Kitty graphics protocol |
| `iterm2` | PNG via the iTerm2 inline image protocol |
| `sixel` | PNG via DEC Sixel |
| `halfblock` | Truecolor `▀` cells |

`CHARTON_INLINE_STYLE` sets the default inline renderer. `--theme auto|light|dark`
sets the colour theme; `auto` follows the destination and `COLORFGBG`. The
command-line theme wins over a document's `theme`.

## MCP server

`charton mcp` is a stdio MCP server for AI agents. Add it in your MCP client as
a stdio server with command `charton` and arguments `mcp`, or let charton write
the entry for you:

- `charton mcp init` (default `--client pi`): writes the entry into Pi's`.pi/mcp.json`.
- `charton mcp init --client claude`: writes Claude Code's `.mcp.json`.

Other clients may have their own config format; an entry such as the one below
can be adapted to what that client expects:

```json
{ "mcpServers": { "charton": { "command": "charton", "args": ["mcp"] } } }
```

Then just ask in plain language, for example:

> Draw a line chart of monthly revenue from `D:/data/sales.csv`, colour by region, and save it to `D:/reports/revenue.png`.

The agent describes the table, picks the columns, renders the chart and saves
the file — no code written.

Full reference: [Agents (MCP)](https://github.com/wangjiawen2013/charton/blob/main/docs/src/getting_started/mcp.md).

## License

Apache-2.0. See [LICENSE](https://github.com/wangjiawen2013/charton/blob/main/LICENSE).
