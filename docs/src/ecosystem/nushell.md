# Nushell

Nushell treats every pipeline as a table, which makes it a natural place to draw
from: the last step of a query can be the chart. There is no separate command for
it — `charton` is the same binary from any shell. One step turns a Nushell table
into the table `charton` reads:

```nu
ls assets | select name size | to json | charton plot - --mark bar -x name -y size
```

`to json` writes the rows as an array of objects on stdout, and `plot -` reads
them from stdin — the same path as `cat data.json | charton plot -` in bash. The
chart is drawn in the terminal when the command's stdout is the terminal, so this
one line is a chart; `-o chart.svg` saves it instead.

## `to json`, not `to csv`

`to csv` writes each cell's *display* form, so Nushell's own types do not survive
it:

| Value | `to csv` writes | `to json` writes |
|---|---|---|
| `118.2 kB` (filesize) | `118.2 kB` | `118273` |
| `2ms` (duration) | `2ms` | `2000000` |
| `2026-11-24T22:24:51+08:00` (date) | `Tue, 24 Nov 2026 22:24:51 +0800 (2 weeks ago)` | `"2026-11-24T22:24:51+08:00"` |
| `3` (int) | `3` | `3` |
| `true` (bool) | `true` | `true` |
| `null` | *(empty cell)* | `null` |

`118.2 kB` is text, and a text column is categorical, so
`--mark bar -y size` would refuse to sum it. `to json` keeps the number, so sizes
plot as sizes and durations as durations. Nothing is rounded or reformatted on
the way.

A date stays text, because JSON has no date type: it becomes a categorical axis
with ISO labels, which sort correctly even though they are not a continuous time
axis. That is the same thing a CSV with a date column does in any shell. Format
the column in Nushell if the labels are too long:

```nu
ls | update modified { format date '%Y-%m-%d' } | to json | charton plot - ...
```

## Recipes

```nu
# A directory listing, largest file first: `sort-by` before the chart, not after.
ls | select name size | sort-by size --reverse | to json
   | charton plot - --mark bar -x name -y size

# A CSV is already a table in Nushell, and `to json` re-types it.
open sales.csv | to json | charton plot - --mark line -x month -y revenue -o revenue.svg

# Colour and facets are flags, exactly as in the CLI.
open sales.csv | to json
   | charton plot - --mark bar -x region -y revenue -c product --facet-wrap year

# Save the document the flags describe, and replay it against another table.
# The emitted document records `"url": "-"`, so `render` reads the table from
# stdin: the pipeline supplies the rows, the file supplies the document.
open sales.csv | to json | charton plot - --mark bar -x region -y revenue --emit-spec chart.json
open next-quarter.csv | to json | charton render chart.json -o next.svg
```

`--mark` names the geometry; the rest of the flag vocabulary is
[the CLI's](../getting_started/cli.md), and
[the flag table](../concepts/vocabulary.md#the-flags-one-by-one) lists every flag
with the document field it fills.

## Drawing and saving

`charton` decides from its stdout, so a Nushell pipeline needs no extra flag:

- **stdout is the terminal** — the chart is drawn inline, on the character grid
  by default. `--inline kitty`, `--inline iterm2`, `--inline sixel` or
  `--inline halfblock` ask for a bitmap renderer; `CHARTON_INLINE_STYLE` sets the
  machine's default.
- **stdout is a pipe or a file** — the SVG is written to stdout, ready for
  `save`. `--png` writes PNG bytes instead.
- **`-o FILE`** writes a file by extension (`.svg`, `.png`, `.pdf`) and draws
  nothing else.

```nu
ls | select name size | to json | charton plot - -x name -y size --raw | save chart.svg
```

## Chart documents

A chart that outgrows the flags is a JSON document — the Vega-Lite v5 subset
described in [Writing a chart document](../spec/index.md). `open` parses it, and
`render` draws it:

```nu
# The document carries its own data.
open chart.json | charton render -

# Or the document is a path and the pipeline supplies the rows. A document
# emitted with `--emit-spec` from a pipeline records `"url": "-"`, so `render`
# reads its table from stdin.
open sales.csv | to json | charton render chart.json -o report.pdf
```

`charton schema` prints the document's JSON Schema, which is what to hand to an
editor or an agent. Because the dialect is the same one the CLI and the MCP
server speak, a document is what you commit and review, while the pipeline stays
a one-liner.

## Install

The CLI is the same prebuilt binary in every shell; [Installation](../getting_started/installation.md)
has the one-liner, and `cargo install charton-cli` builds it from source.
