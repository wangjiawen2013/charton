# The command line

`charton` turns a table into a chart without a Rust toolchain. It is one static
binary: no Node, no Python, no container.

The **complete reference** — every flag, the mark list, input/output rules, the
MCP tools and the raw protocol — is the
[CLI README](https://github.com/wangjiawen2013/charton/blob/main/charton-cli/README.md).
This chapter is the design behind it: why there are five commands, how a chart
is built, and what the exit codes promise.

## Five commands, on purpose

```text
charton plot [INPUT] ...        a table and a few flags
charton render <SPEC> ...       a chart document
charton validate <SPEC> ...     check before you draw
charton schema                  the dialect, for editors and agents
charton mcp                     the agent server
```

`plot` is the short path. It exposes the common encodings (`--x`, `--y`,
`--y2`, `--color`, `--size`, `--shape`, `--text`, `--path-group`, `--z`) and
deliberately has no `--transform`, `--layer` or facet grid: a flag for every core
capability is how a command line turns into a second, worse dialect. Every one of
those flags names a *column* — the flag is the channel, the value is the field,
exactly as in a document — and a chart that outgrows them becomes a document.

Five flags carry a short form — `-x`, `-y`, `-c` (`--color`), `-o` (`--output`),
`-t` (`--title`) — and no other flag has a short letter, so a short flag means
one thing. The rest are long-only. The rules behind the names are in
[One Vocabulary Across Surfaces](../concepts/vocabulary.md).

When a chart outgrows the flags, it becomes a document. `render` takes that
document — a path, or `-` for stdin, the same way `plot` takes a table — and
`validate` checks it without drawing. `schema` is the same dialect
as a JSON Schema, for an editor or an agent. `mcp` serves `schema`, `validate`
and `render` to an agent over stdio, so the same dialect stays reachable when
nobody is at a shell.

`plot` also covers the choices that change the chart *type* rather than its
styling, because those are the ones a document cannot be discovered from:

| Choice | Flags |
|---|---|
| Pie, donut, rose | `--coord polar` with `--inner-radius` |
| A map | `--mark polygon --coord geo`, reading a GeoJSON input |
| Stacked bars and areas | `--stack none\|zero\|normalize\|center` |
| Another summary than `sum` | `--aggregate sum\|mean\|median\|min\|max\|count` |
| Histogram bins | `--bins <N>` |
| Density grid, contour levels | `--grid-size <N>`, `--levels <N>` (both accept `--bins`) |
| Small multiples | `--facet-wrap <COLUMN>` with `--facet-columns <N>` |
| Axis titles | `--x-label <TEXT>`, `--y-label <TEXT>` |
| Axis bounds and scale types | `--x-min`/`--x-max`, `--y-min`/`--y-max`, `--x-scale`, `--y-scale` |

Per-mark tuning — bandwidth, kernel, layout, mark width, interpolation, … — is
deliberately document territory: write it in the document and `render` it.
[The flags, one by one](../concepts/vocabulary.md#the-flags-one-by-one) is the
full, generated table of every flag and the document field it fills.

## One build path

`plot` does not have its own renderer. Its flags build the `Spec` a person would
have written, and that spec goes through the same validation and lowering as
`render`:

```text
plot flags ──► Spec ──┐
                      ├──► validate ──► lower ──► SVG/PNG/PDF
chart.json ──► Spec ──┘
```

That is why `--emit-spec` is meaningful: the document **is** the chart that was
drawn, not a description of a parallel code path.

```bash
charton plot sales.csv --mark bar --x month --y revenue --emit-spec chart.json -o a.svg
charton render chart.json -o b.svg
cmp a.svg b.svg        # identical
```

It is also why a document emitted from stdin records `"url": "-"` and replays
through a pipe:

```bash
cat sales.csv | charton plot - --x month --y revenue --emit-spec chart.json -o a.svg
cat sales.csv | charton render chart.json -o b.svg
```

One semantic consequence is worth spelling out: `plot` is Charton's flag
front-end, so its `bar` and `area` sum repeated x cells. The document dialect is
a Vega-Lite subset and never infers that sum on its own — Vega-Lite would draw one mark per row. `plot --emit-spec` therefore
writes `"aggregate": "sum"` explicitly, which keeps the document honest and
makes `render(emit-spec(plot))` equal to `plot`. A ranged bar (`--y2`) is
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
objects, and `plot -` reads them.

```nu
ls | select name size | to json | charton plot - --mark bar -x name -y size
open sales.csv | to json | charton plot - --mark line -x month -y revenue -o revenue.svg
```

Use `to json`, not `to csv`: `to csv` writes each cell's *display* form, so a
filesize becomes `118.2 kB` and a date `Tue, 24 Nov 2026 22:24:51 +0800 (2 weeks
ago)`. `118.2 kB` is text, so the column is categorical and `-y size` refuses to
sum it; `to json` keeps the number. A date stays text either way, because JSON
has no date type, so it sorts as ISO labels rather than as a continuous time
axis.

Output follows the CLI's rules unchanged: a terminal gets the chart inline,
`-o` saves it, and `--raw` hands the SVG back to the pipeline
(`… | charton plot - … --raw | save chart.svg`). A document emitted from a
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

## What it deliberately does not do

- No flag per core capability. Complex charts are documents.
- No expression evaluation, ever. A document is data, not a program.
- No `profile`, `init` or `examples` subcommands yet; `profile_data` exists as an
  MCP tool.
