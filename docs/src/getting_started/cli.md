# The command line

`charton` is the command-line front end for the Charton plotting engine. It
reads a table, builds a chart document, validates and renders it. The complete
flag list is in the [CLI README](https://github.com/wangjiawen2013/charton/blob/main/charton-cli/README.md).

## Commands

```text
charton <mark> [INPUT] ...      draw a mark from a table
charton recipe <name> ...       draw a named chart recipe
charton render <SPEC> ...       draw a chart document
charton validate <SPEC> ...     validate a chart document
charton describe DATA           profile a table: columns, types, sample, recommendations
charton schema                  print the JSON Schema envelope (--tier core|full, --mark NAME)
charton mcp                     run the MCP stdio server (--cwd DIR)
charton mcp init                write/merge the client's mcpServers entry
charton mcp --print-config      print the mcpServers entry without writing
```

Mark subcommands (`point`, `line`, `bar`, `hist`, `violin`, ...) are generated
from the shared vocabulary table. Each command shows only the flags its mark
supports. Channel flags name columns (`-x month`); fixed style values live under
the mark (`--mark-color red`, `--mark-width 0.6`).

Five flags have short forms: `-x`, `-y`, `-c` (`--color`), `-o` (`--output`),
`-t` (`--title`).

## Composing charts

`--layer` adds another mark on the same axes:

```sh
charton line assets/data.csv -x t -y v --layer point
charton rule assets/dumbbell.csv -x country -y y2011 --y2 y2021 --flip \
  --layer '{"mark":"point","y":"y2011"}'
```

`--transform` changes the table before drawing:

```sh
charton area assets/data.csv -x value -y density \
  --transform '{"op":"density","field":"score","as":["value","density"]}'
```

Both flags accept a JSON record, a list of records or `@file.json`. Records can
also use bare keys and values (`{mark:point,y:y2011}`). Use a UTF-8 file for
records containing commas, quotes or numeric-looking text. In PowerShell, quote
the path (`"@layer.json"`), because a bare `@name` is parsed as splatting. Use
`Set-Content -Encoding utf8` on PowerShell 5.1, which otherwise writes UTF-16.

Recipes expand to ordinary documents:

```sh
charton recipe list
charton recipe candlestick assets/ohlc.csv \
  --date date --low low --high high --open open --close close --color direction
```

## One build path

Every drawing command builds a chart document and passes it through the same
validator and renderer as `charton render`:

```text
charton <mark> flags ──► Spec ──┐
                                ├──► validate ──► lower ──► SVG/PNG/PDF/terminal
chart.json ───────────► Spec ───┘
```

Therefore `--emit-spec` writes exactly the chart that was drawn:

```sh
charton bar assets/sales.csv -x region -y revenue --emit-spec chart.json -o a.svg
charton render chart.json -o b.svg
cmp a.svg b.svg
```

For `bar` and `area`, mark commands sum repeated x values. The document format
does not infer that, so the command writes `"aggregate": "sum"` explicitly. A
ranged bar with `--y2` is not aggregated.

## Input and output

Input formats:

- CSV and TSV tables with a header row;
- JSON arrays of row objects or NDJSON;
- GeoJSON FeatureCollections for `polygon --coord geo`;
- tables or documents from stdin (`-`).

Columns are typed per column: a numeric column is continuous, text is
categorical. A single text value makes the whole column text.

Output rules:

- `-o FILE` saves SVG, PNG or PDF based on the extension.
- `--inline [STYLE]` draws in the terminal and can be combined with `-o`.
- `--raw` writes SVG to stdout; `--raw --png` writes PNG bytes.
- With no output option, a terminal draws the chart and a pipe writes
  `chart.svg`.
- `--force` overwrites an existing file.
- Diagnostics go to stderr; `--raw` and `--emit-spec -` leave stdout clean.

Inline renderer styles: `text` (default), `kitty`, `iterm2`, `sixel`,
`halfblock`. `CHARTON_INLINE_STYLE` sets the default.

Theme precedence is `--theme` > document `theme` > automatic destination theme.
`auto` uses the terminal background or `COLORFGBG` for saved files.

## Scripting

Exit codes:

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | Internal error |
| 2 | Command-line error |
| 3 | Data read or parse error |
| 4 | Invalid chart document |
| 5 | Render or write error |

```sh
for spec in charts/*.json; do
  charton validate "$spec" --data assets/data.csv --json > /dev/null || exit 1
done

charton bar assets/sales.csv -x region -y revenue --raw | rsvg-convert -o bars.png
```

On Windows, prefer `-o file.svg` over PowerShell redirection, which may encode
text as UTF-16.
