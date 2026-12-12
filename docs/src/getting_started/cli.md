# The command line

`charton` turns a table into a chart without a Rust toolchain. It is one static
binary: no Node, no Python, no container.

The **complete reference** — every flag, the mark list, input/output rules, the
MCP tools and the raw protocol — is the
[CLI README](https://github.com/wangjiawen2013/charton/blob/main/charton-cli/README.md).
This chapter is the design behind it: why the mark is the subcommand, how a
chart is built, and what the exit codes promise.

## One command per mark, plus five others

```text
charton <mark> [INPUT] ...      a table and a few flags
charton recipe <name> ...       a named chart, from the columns it needs
charton render <SPEC> ...       a chart document
charton validate <SPEC> ...     check before you draw
charton schema                  the dialect, for editors and agents
charton mcp                     the agent server
```

The mark is the subcommand — `point`, `line`, `bar`, `hist`, `violin`, … — and
each one declares only the flags it reads, so `charton bar --help` stays about
bars. Every channel flag names a *column*: the flag is the channel, the value is
the field, exactly as in a document. A fixed value moves one level up, to the
mark (`--mark-color`, `--mark-size`, `--opacity`) or to a Charton parameter
(`--mark-width`, `--layout`, `--density-bandwidth`).

The two ways of combining marks are flags too: `--layer` stacks another mark on
the same axes, and `--transform` rewrites the table before the mark draws. A
chart nobody named — a candlestick, a ridgeline, a raincloud — is a composition
of those, never a missing command. Both take JSON, or a quoted `@file` (in
PowerShell a bare `@name` is splatting):

```sh
charton rule assets/dumbbell.csv -x country -y y2011 --y2 y2021 --flip --layer "@layer.json"
charton area assets/data.csv -x value -y density --transform "@transform.json"
```

A composition saved with `--emit-spec` renders from its document:

```sh
charton render spec.json -o chart.svg
```

Windows PowerShell strips embedded double quotes before a native program
starts, so the CLI also reads the resulting quote-free form
(`{mark:point,y:y2011}`). Use `@file` (saved as UTF-8) when a record contains
commas, quotes, or values that look like numbers or booleans — the shell has
removed the quotes that made them strings. In Windows PowerShell 5.1, `>` and
`Out-File` default to UTF-16; use an editor or `Set-Content -Encoding utf8`.

Some of those compositions have a name, and `charton recipe <name>` draws one
from the columns it reads (`charton recipe list` shows them all). A recipe is a
document template — data, not a code path — so `--emit-spec` prints the document
it expanded to, and a new named chart is a row in a table.

Five flags carry a short form — `-x`, `-y`, `-c` (`--color`), `-o` (`--output`),
`-t` (`--title`) — and no other flag has a short letter, so a short flag means
one thing. The rules behind the names are in
[One Vocabulary Across Surfaces](../concepts/vocabulary.md).

When a chart outgrows the flags, it becomes a document. `render` takes that
document — a path, or `-` for stdin, the same way a mark command takes a table —
and `validate` checks it without drawing. `schema` is the same dialect as a JSON
Schema, for an editor or an agent. `mcp` serves `schema`, `validate` and `render`
to an agent over stdio, so the same dialect stays reachable when nobody is at a
shell.

What the flags cover is everything that changes the chart *type* or its readable
furniture:

| Choice | Flags |
|---|---|
| Pie, donut, rose | `--coord polar` with `--inner-radius` |
| A map | `polygon --coord geo`, reading a GeoJSON input |
| Stacked bars and areas | `--stack none\|zero\|normalize\|center` |
| Another summary than `sum` | `--aggregate sum\|mean\|median\|min\|max\|count` |
| Histogram bins | `--bins <N>` |
| Density grid, contour levels | `--grid-size <N>`, `--levels <N>` (both also accept `--bins`) |
| Small multiples | `--facet-wrap <COLUMN>` with `--facet-columns <N>`, and `--facet-strategy fixed\|free\|free-x\|free-y` |
| Axis titles, formats, ticks | `--x-label`, `--x-format`, `--x-ticks`, `--tick-count`, … |
| Axis bounds and scale types | `--x-min`/`--x-max`, `--y-min`/`--y-max`, `--x-scale`, `--y-scale` |
| Legend, grid, background, palette | `--legend`, `--grid`/`--no-grid`, `--background`, `--color-map` |
| Per-mark styling | `--mark-color`, `--opacity`, `--stroke`, `--mark-width`, `--layout`, … |

[The flags, one by one](../concepts/vocabulary.md#the-flags-one-by-one) is the
full, generated table of every flag, the marks that read it, and the document
field it fills.

## One build path

A mark command does not have its own renderer. Its flags build the `Spec` a
person would have written, and that spec goes through the same validation and
lowering as `render`:

```text
charton <mark> flags ──► Spec ──┐
                                ├──► validate ──► lower ──► SVG/PNG/PDF
chart.json ────────────► Spec ──┘
```

That is why `--emit-spec` is meaningful: the document **is** the chart that was
drawn, not a description of a parallel code path.

```bash
charton bar sales.csv -x month -y revenue --emit-spec chart.json -o a.svg
charton render chart.json -o b.svg
cmp a.svg b.svg        # identical
```

It is also why a document emitted from stdin records `"url": "-"` and replays
through a pipe:

```bash
cat sales.csv | charton point - -x month -y revenue --emit-spec chart.json -o a.svg
cat sales.csv | charton render chart.json -o b.svg
```

One semantic consequence is worth spelling out: the mark commands are Charton's
flag front-end, so `bar` and `area` sum repeated x cells. The document dialect is
a Vega-Lite subset and never infers that sum on its own — Vega-Lite would draw one
mark per row. `--emit-spec` therefore writes `"aggregate": "sum"` explicitly,
which keeps the document honest and makes
`render(emit-spec(charton bar))` equal to `charton bar`. A ranged bar (`--y2`) is
per-row in both dialects and is not aggregated.

The rule behind both: **one meaning, one build path**. The CLI is not a second
semantics system beside the library.

## Input and output

The short version:

- Input is CSV, TSV, JSON (an array of rows, or NDJSON), GeoJSON or stdin.
  Column typing is per column, not per cell; date strings stay categorical. A
  GeoJSON FeatureCollection is the geometry source for a `polygon` mark under
  `--coord geo`.
- A document's `data.url` is a local path, resolved against the document's
  directory. Remote URLs are refused. A `.geojson` path (or a `.json`
  FeatureCollection) is loaded for a `polygon` mark under `charton.coord: geo`.
- Output is chosen by extension: `.svg`, `.png`, `.pdf`. `-o` writes that file;
  without `-o`, a terminal draws the chart inline and a pipe writes the default
  `chart.svg`; `--raw` writes the chart to stdout (PNG bytes with `--png`);
  `--force` overwrites.
- Diagnostics go to stderr, artifacts to stdout. `--raw` pipes cleanly.

A chart stays in the terminal by default when stdout is a terminal, drawn by a
renderer that asks nothing of it: `text` writes block fills, box-drawing rules,
braille line art and the labels' own characters. `kitty`, `iterm2` and `sixel`
are sharper where a terminal implements them. A style after `--inline` chooses
the renderer for one command (`--inline kitty`); bare `--inline` uses
`CHARTON_INLINE_STYLE`, and `text` when neither names a style. How `text` maps
each primitive to characters, and what it trades away for that, is in
[Rendering Backends](../concepts/rendering.md#the-terminal-backend-drawing-on-the-character-grid).

The chart is drawn in 24-bit colour on the terminal's own background: labels,
axes and a mark left at its default colour use the terminal's own foreground, so
they read on a light or a dark screen; series keep the theme's palette.
`--theme auto|light|dark` chooses the preset explicitly; `auto` follows the
destination, and `COLORFGBG` chooses the light or dark palette only when neither
the command nor the document names a theme (drawing inline assumes dark when it
is silent, a saved file assumes light). The precedence is `--theme` > the
document's `theme` > `auto`. `-o` saves a file and draws nothing; `--inline`
draws the chart, and composes with `-o`.

The full tables are in the [CLI README](https://github.com/wangjiawen2013/charton/blob/main/charton-cli/README.md#input).

## Nushell

A Nushell pipeline is a table, and `charton` reads one table shape from stdin, so
the only step is to serialize it: `to json` writes the rows as an array of
objects, and `charton <mark> -` reads them.

```nu
ls | select name size | to json | charton bar - -x name -y size
open sales.csv | to json | charton line - -x month -y revenue -o revenue.svg
```

Use `to json`, not `to csv`: `to csv` writes each cell's *display* form, so a
filesize becomes `118.2 kB` and a date `Tue, 24 Nov 2026 22:24:51 +0800 (2 weeks
ago)`. `118.2 kB` is text, so the column is categorical and `-y size` refuses to
sum it; `to json` keeps the number. A date stays text either way, because JSON
has no date type, so it sorts as ISO labels rather than as a continuous time
axis.

Output follows the CLI's rules unchanged: a terminal gets the chart inline,
`-o` saves it, and `--raw` hands the SVG back to the pipeline
(`… | charton point - … --raw | save chart.svg`). A document emitted from a
pipeline records `"url": "-"`, so it replays through one too:
`open next.csv | to json | charton render chart.json -o next.svg`.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | A bug in Charton (the message says so, and asks for a report) |
| 2 | The command line was wrong |
| 3 | The data could not be read or parsed |
| 4 | The document is invalid, or disagrees with the data |
| 5 | Building, rendering or writing failed |

Exit code 4 is a linter outcome, not a crash: `validate --json` prints the
report on stdout and leaves the exit code to the caller.

## Troubleshooting

| Symptom | Try |
|---|---|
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

## What it deliberately does not do

- No flag per core capability. Complex charts are documents.
- No expression evaluation, ever. A document is data, not a program.
- No `profile`, `init` or `examples` subcommands yet; `profile_data` exists as an
  MCP tool.
