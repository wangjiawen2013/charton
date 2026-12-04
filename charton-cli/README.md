# charton-cli

A table in, a chart out — no Rust toolchain, no Node, no Python.

`charton` is the command-line front end of the [charton](https://github.com/wangjiawen2013/charton)
engine. It reads CSV, TSV, NDJSON, GeoJSON or stdin, and it renders the same JSON
chart document (a Vega-Lite v5 subset) that the MCP server and the Nushell
plugin use.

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

## Sixty seconds

```sh
charton plot sales.csv --mark line --x month --y revenue                      # draw in the terminal
charton plot sales.csv --mark line --x month --y revenue -o revenue.svg       # save instead
charton plot sales.csv --mark line --x month --y revenue --inline-style iterm2 # sharp bitmap (kitty/sixel too)
```

The first command draws the chart inline when stdout is a terminal; a pipe
writes the default `chart.svg` instead. The Nushell plugin makes the same
decision and uses the same canvas, typography and inline encoders, so a chart
looks the same in either front-end. `charton plot --help` prints the exact flags
for the installed build. The rest of this README is the complete usage.

## Commands

```text
charton plot [INPUT] [OPTIONS]     # a table and a few flags
charton render <SPEC> [OPTIONS]    # a chart document
charton validate <SPEC> [OPTIONS]  # check before you draw
charton schema [OPTIONS]           # the JSON Schema
charton mcp [OPTIONS]              # the MCP server for agents
```

### `plot` — a table and a few flags

`INPUT` is a CSV, TSV, NDJSON or GeoJSON file. Omit it, or pass `-`, to read
stdin. A GeoJSON FeatureCollection is the data source for a `polygon` mark
under `--coord geo`; the CLI loads it into the longitude/latitude polygon columns
the mark reads.

| Flag | Meaning |
|---|---|
| `--mark <MARK>` | What to draw. Defaults to `point`. |
| `-x, --x <COLUMN>` | Horizontal position. |
| `-y, --y <COLUMN>` | Vertical position. |
| `--y2 <COLUMN>` | Far end of a vertical span (`rule`, floating `bar` bodies). |
| `-c, --color <COLUMN>` | Colour / grouping channel. |
| `--size <COLUMN>` | Column that drives mark size. |
| `--shape <COLUMN>` | Column that drives mark shape. |
| `--text <COLUMN>` | Label text (`text`). |
| `--path-group <COLUMN>` | Groups rows into one path or polygon. |
| `--z <COLUMN>` | Surface height, for `--mark contour`. |
| `--coord <COORD>` | `cartesian` (default), `polar`, or `geo`. A polar `bar` with no `--x` is a pie/donut; with `--x` it is a rose chart. `geo` draws the `polygon` mark from a GeoJSON input. |
| `--inner-radius <RATIO>` | Polar inner radius `0.0`–`1.0`; turns a pie into a donut. |
| `-t, --title <TEXT>` | Chart title. |
| `--description <TEXT>` | Accessible description. |
| `--emit-spec <FILE>` | Write the equivalent document (`-` for stdout). |
| `-o, --output <FILE>` | Output file; without `-o`, a terminal draws inline and a pipe writes `chart.svg`. |
| `--force` | Overwrite existing files. |
| `--inline` | Draw the chart in the terminal. |
| `--no-inline` | Never draw inline, even when stdout is a terminal. |
| `--inline-style <STYLE>` | `halfblock` (default), `iterm2`, `kitty` or `sixel`; implies `--inline`. |
| `--force-inline` | Draw inline even when stdout is not a terminal; implies `--inline`. |
| `--width <PIXELS>` | Canvas width. Default `800`, the same as the Nushell plugin. |
| `--height <PIXELS>` | Canvas height. Default `600`, the same as the Nushell plugin. |
| `--scale <FACTOR>` | Raster density; `>1` gives a higher-density asset. |
| `--font-scale <FACTOR>` | Scale chart text and its surrounding spacing. Default `1.5`. |

Every encoding flag names a **column**, exactly as `encoding.<channel>.field`
does in a document; there is no flag that makes an encoding a fixed value. That
is the whole rule, and the Nushell plugin follows it too (`charton point --size
price` means the same thing as `charton plot --size price`).

Five flags take a short form — `-x`, `-y`, `-c` (`--color`), `-o` (`--output`)
and `-t` (`--title`) — and they are the same five letters in the plugin.
Everything else is long-only, so a short letter can be looked up once and
remembered.

`--mark` accepts both namespaces:

| Namespace | Marks |
|---|---|
| Vega-Lite | `point` `line` `bar` `area` `rect` `rule` `text` `tick` `boxplot` `errorbar` |
| Charton | `polygon` `path` `violin` `density` `density_2d` `contour` `hist` `beeswarm` `quantile_box` |

`quantile_box` is recognised but not implemented in this build; `contour` also
needs `--z`. A map is not a separate mark: it is the ordinary `polygon` mark with
`--coord geo`, fed by GeoJSON. It uses `--color` only; the geometry comes from
the loader, so `--x`/`--y` are not set.

`bar` and `area` follow Charton's mark semantics: rows that share an x value
(and colour, when given) are summed. The document dialect never infers that on
its own — a Vega-Lite reader would draw one mark per row — so `plot` records
`"aggregate": "sum"` in the document it emits, and `render` accepts it. A
ranged bar (`--y2`) already names both ends of one rectangle, so it is per-row
and stays unaggregated in both dialects.

```sh
charton plot sales.csv --mark bar --x region --y revenue --color segment -o bars.svg
cat sales.csv | charton plot - --mark point --x revenue --y margin -o - > dots.svg
charton plot sales.csv --mark line --x month --y revenue --title Revenue -o trend.svg
charton plot sales.csv --mark bar --y revenue --color region --coord polar --inner-radius 0.5 -o donut.svg
charton plot world.geojson --mark polygon --coord geo --color POP_EST -o world.svg
```

`plot` is deliberately small. It has no `--transform`, `--layer` or `--facet`,
and mark-specific tuning (`--bins`, KDE bandwidth/kernel, line interpolation,
point layout, mark width, …) stays in the document. When a chart needs more than
a handful of flags, write a document. The one exception is a choice that changes
the chart *type* rather than its styling: `--coord polar` and `--inner-radius`
for pie/donut/rose charts, and `--coord geo` plus the `polygon` mark for a
GeoJSON map.

### `render` — a chart document

```sh
charton render chart.json -o report.pdf
```

`render` validates the document and writes the image. The document format is
described in [Writing a chart document](../docs/src/spec/index.md)
and the exact fields in [the field reference](../docs/src/spec/lowering-map.md).

The document names its data:

- inline `data.values`, or
- `data.url`, a **local path** resolved against the document's directory (with
  a fallback to the current directory). A URL with a scheme is refused. A
  `.geojson` path (or a `.json` FeatureCollection) is loaded as geometry for a
  `polygon` mark under `charton.coord: geo`.
- `url: "-"` means stdin, so a document emitted from a pipe replays through a
  pipe.

```sh
charton render chart.json -o report.svg
charton render chart.json                      # inline in a terminal
charton render chart.json --inline-style kitty
cat data.csv | charton render chart.json -o report.svg   # if data.url is "-"
```

`render` has no `--data`: the document is the single source of truth. It accepts
the same output, inline and presentation flags as `plot`.

### `validate` — check before you draw

```sh
charton validate chart.json
charton validate chart.json --data sales.csv --json
```

Without `--json`, the human summary goes to stderr. With `--json`, the report is
the product and goes to **stdout**:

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

Every problem has a stable code, a JSON Pointer into the document, a sentence,
and usually a hint. Exit code **4** means "the document has problems", which is a
normal linter outcome. `--data` adds the second tier: field names, value types,
and row-shape checks.

### `schema` — the document format, for tools

```sh
charton schema > charton.schema.json
charton schema -o charton.schema.json --force
```

Prints the JSON Schema of this build. Give it to an editor or an agent; it is the
same schema the `$schema` URL names.

### `mcp` — agents

```sh
charton mcp --root ./data
```

A stdio [MCP](https://modelcontextprotocol.io) server. `--root` is the one
directory the tools are confined to: every path a tool is given resolves against
it, reading is allowed inside it, and `--allow-write` lets `export_spec` write
inside it too. The complete tool and protocol reference is below.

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

Claude Code and other MCP clients use the same `mcpServers` entry; only the
file differs (Claude Code reads `.mcp.json` in the project or its user config).
Copy the entry above, point `--root` at the directory the agent may read, and
keep `--allow-write` off until the agent needs `export_spec`.

## From a command line to a document

`plot --emit-spec` writes the chart you just drew as a document:

```sh
charton plot sales.csv --mark bar --x month --y revenue --emit-spec chart.json -o a.svg
charton render chart.json -o b.svg
cmp a.svg b.svg        # identical
```

Both commands build the chart the same way, so the document *is* the chart. Edit
`chart.json` to reach everything the flags do not cover — transforms, layers,
facets, scales.

With stdin input the document records `"url": "-"`, so it replays through a pipe:

```sh
cat sales.csv | charton plot - --x month --y revenue --emit-spec chart.json -o a.svg
cat sales.csv | charton render chart.json -o b.svg
```

`--force` applies to both the emitted document and the image.

## Input

| Source | How |
|---|---|
| CSV (`.csv`) | First row is the header. A column is numeric only when every cell parses as a number. |
| TSV (`.tsv`) | Same, tab-separated. |
| NDJSON (`.ndjson`, `.jsonl`) | One JSON object per line; scalars only. |
| GeoJSON (`.geojson`, or a `.json` FeatureCollection) | Loaded into `_lon`, `_lat`, `_path_id` and `_ring_id`; used by a `polygon` mark under `--coord geo`. |
| stdin | Omit the file, or pass `-`. The format is sniffed: a GeoJSON FeatureCollection, another JSON object (NDJSON), or a delimited table. |

Column typing is per column, not per cell: one word makes the whole column text,
so an `id` column is never split into numbers and nulls. Date strings are not
sniffed; they stay categorical.

A document's `data.url` is a path, not a URL, and it resolves against the
document's directory. Remote URLs are refused.

## Output

| Extension | Output |
|---|---|
| `.svg` | Vector, always available. |
| `.png` | CPU-rendered raster image. |
| `.pdf` | Tagged vector document. |

- No `-o`: a terminal draws the chart inline; a pipe writes `chart.svg`.
  `--no-inline` forces the file in a terminal, and `--inline` forces the terminal
  renderer for one command.
- `-o -` writes an SVG to stdout. Without inline rendering, stdout carries only
  an SVG, a JSON report, or the schema; diagnostics never land there.
- An existing file is kept unless `--force` is given.
- The default canvas is 800x600 with font scale 1.5, and terminal cells are
  assumed to be 9x20 device pixels — the same values the Nushell plugin uses.
  `--width`, `--height`, `--scale` and `--font-scale` override them per command.

### Inline rendering

In a terminal, a chart is drawn where you are looking by default. `-o` still
works alongside it, so this saves a PNG *and* shows the chart:

```sh
charton plot sales.csv --mark line --x month --y revenue --inline-style kitty -o revenue.png
```

`--no-inline` writes the default file in an interactive shell; a pipe already
writes `chart.svg` because stdout is not a terminal. `--inline` (and
`--inline-style`) makes the choice explicit.

A terminal can only show the bitmap protocols it implements, and there is no
portable way to ask. The renderer is therefore explicit; the default
`halfblock` works on any UTF-8 terminal:

| `--inline-style` | Protocol | Notes |
|---|---|---|
| `halfblock` | Truecolor `▀` cells | **Default**; works anywhere. |
| `kitty` | Kitty graphics protocol (`ESC_G…`) | Sharp bitmap where supported. |
| `iterm2` | iTerm2 inline images (`OSC 1337`) | Sharp bitmap where supported. |
| `sixel` | DEC Sixel (`ESC P…q`) | Sharp bitmap where supported. |

The choice is resolved as `--inline-style`, then `CHARTON_INLINE_STYLE`, then
`halfblock`. Explicit inline rendering requires stdout to be a terminal;
`--force-inline` is the override for a pipe or a redirect. Inline rendering
cannot be combined with `-o -` or `--emit-spec -`, because stdout cannot carry
both an SVG/document and terminal escape codes.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | A bug in Charton (the message says so, and asks for a report) |
| 2 | The command line was wrong |
| 3 | The data could not be read or parsed |
| 4 | The document is invalid, or disagrees with the data |
| 5 | Building, rendering or writing failed |

## The MCP server

`charton mcp` serves seven tools over JSON-RPC 2.0, one JSON object per line.
Stdout is the transport: nothing else is ever written there. Logs go to stderr.

| Tool | Arguments | Returns |
|---|---|---|
| `get_schema` | — | The document format's JSON Schema, as text. |
| `profile_data` | `path`, `sample_rows?` | Columns, types, missing counts, ranges or distinct values, a sample. |
| `list_marks` | — | Every mark, its namespace, support, and required/refused channels. |
| `list_themes` | — | The themes `theme` accepts. |
| `validate_spec` | `spec`, `data?` | The same `{ "ok", "errors" }` result as `validate --json`. |
| `render_spec` | `spec`, `format?`, `width?`, `height?`, `scale?`, `font_scale?` | SVG as text, or PNG as an image block. Problems replace the chart. |
| `export_spec` | `spec`, `path`, `overwrite?` | Writes the validated document. Needs `--allow-write`. |

`spec` is either the document itself (a JSON object) or a path inside the root
directory. `data` is a path inside the root directory. In the server, every path
— including a spec's own `data.url` — is resolved against `--root`, not against
the document file.

`profile_data` defaults to 5 sample rows (max 50). `render_spec` accepts `svg`
(default) or `png`; a PNG comes back as a base64 `image` content block. The
optional presentation arguments use the same defaults as `charton render` and
the Nushell plugin — 800x600, font scale 1.5 — so a document is not reinterpreted
by the server. `export_spec` validates first, will not create directories, and
will not overwrite without `overwrite: true`.

### Protocol

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"example","version":"0.1"}}}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"validate_spec","arguments":{"spec":{"data":{"values":[{"region":"north","sales":12}]},"mark":"bar","encoding":{"x":{"field":"region"},"y":{"field":"sales"}}}}}}
```

Supported revisions: `2024-11-05`, `2025-03-26`, `2025-06-18`. The server
advertises only the `tools` capability. `ping` and `shutdown` return `{}`;
notifications get no answer.

Tool failures are **in band**: the result has `isError: true` and a readable
text block. JSON-RPC errors are reserved for protocol mistakes (`-32700` parse,
`-32600` invalid request, `-32601` unknown method/tool, `-32602` bad params).

### Safety

- **One root.** Every path is resolved against `--root` before the check;
  `../` and symlinks cannot climb out.
- **Read-only by default.** `export_spec` refuses unless the server was started
  with `--allow-write`, and never creates directories.
- **Limits.** 64 MiB per input file, 32 MiB per output.
- **No code, no network.** A document is data: no expressions, no closures, no
  file access from the document, no sockets.

## Documentation

The README is the reference. The book goes deeper:

- [The command line](../docs/src/getting_started/cli.md) — why the CLI is five commands and how a chart is built.
- [One Vocabulary Across Surfaces](../docs/src/concepts/vocabulary.md) — the rule
  behind every flag name.
- [Agents (MCP)](../docs/src/getting_started/mcp.md) — how the agent loop works, error handling, and the sandbox.
- [Writing a chart document](../docs/src/spec/index.md) — the document format.
- [Field reference](../docs/src/spec/lowering-map.md) — every field.

## License

Apache-2.0
