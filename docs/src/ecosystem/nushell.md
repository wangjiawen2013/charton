# The Nushell Plugin

Nushell treats every pipeline as a table (`list<record>`), which makes it a
natural front-end for a grammar-of-graphics library: instead of serializing data
to CSV and re-loading it into a plotting tool, you can pipe a table straight
into a chart. `nu_plugin_charton` is the bridge that turns Charton into a
first-class citizen of the shell.

```nu
open sales.csv | charton bar -x region -y revenue
```

That single line reads a file, infers column types, builds a Charton `Dataset`,
renders a bar chart, and draws it inline in the terminal.

![charton drawing a bubble chart inline in the terminal](../images/nushell-demo.gif)

> This chapter is the conceptual overview. The complete flag/config reference
> lives in the plugin's own
> [`README`](https://github.com/wangjiawen2013/charton/blob/main/nu_plugin_charton/README.md).
> The naming rules those flags follow — a channel flag is a column, five short
> flags shared with the CLI — are in
> [One Vocabulary Across Surfaces](../concepts/vocabulary.md).
> The non-obvious engineering — process model, inline protocols, resolution
> fitting, protocol versioning — is covered in
> [Nushell Plugin Internals](nushell_internals.md).

## Why a plugin, not a binary

A Nushell *plugin* is a long-lived child process that speaks Nushell's plugin
protocol (MessagePack over stdio or a local socket). Packaging Charton as a
plugin rather than a standalone CLI buys three things:

- **No serialization round-trip.** Data arrives as Nushell `Value`s and is
  converted directly into a Charton `Dataset`. There is no CSV/JSON detour and
  no second parse.
- **Composability.** The command can hand values *back* to the pipeline
  (`--raw`), so a chart is just another stage:
  `... | charton point -x a -y b --raw | save chart.svg`.
- **Terminal-native output.** The plugin inherits the shell's `stdout`, so it
  can draw the chart *inline* in the terminal — the shell equivalent of
  `plt.show()`.

## The data path

```text
Nushell Value (list<record>)
        │  converter.rs  (per-column type inference over all rows)
        ▼
      Table
        │  command.rs    (mark subcommand → mark, --transform, --layer, facets)
        ▼
   Charton Dataset / LayeredChart
        │  render.rs
        ├─► SVG string      (vector — export / pipe)
        └─► PNG bytes       (raster — inline / export)
                │  render.rs
                ▼
     Terminal escape sequence (Kitty / iTerm2 / Sixel / half-block)
```

Type inference is done over **all rows**, not just the first: a column that
starts with integers but contains a decimal later is promoted to float, and a
column containing nulls/`NaN`s stays null-aware. This mirrors the integrity
rules described in [The Dataset Struct](../engine/dataset_core.md).

## Quick start

```sh
# Linux / macOS (Windows: the -installer.ps1 one-liner, same URL)
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/wangjiawen2013/charton/releases/latest/download/nu_plugin_charton-installer.sh | sh
# or, from a checkout:
# cargo install --path nu_plugin_charton --locked
```

```nu
plugin add ~/.cargo/bin/nu_plugin_charton                     # Linux/macOS
plugin add 'C:/Users/you/.cargo/bin/nu_plugin_charton.exe'    # Windows
```

`plugin add` registers the plugin; the binary is the one the installer or
`cargo install` just placed on `PATH`.

```nu
plugin use charton
```

`plugin use` is a parser keyword, so it must be its own input: it cannot share a
script with `plugin add`, and a loaded command stays in scope for the session.

```nu
# inline
open data.csv | charton bar -x region -y revenue

# save by extension
open data.csv | charton line -x date -y value -o revenue.svg
```

The full command surface — every mark, `--layer`, `--transform`, the flag
reference, config keys, inline protocols, troubleshooting and compatibility — is
the [plugin README](https://github.com/wangjiawen2013/charton/blob/main/nu_plugin_charton/README.md).
This chapter is the design behind it.

> **Renderers.** The default draws on the character grid, so it needs nothing
> from the terminal and works everywhere — labels are real characters, marks are
> blocks and braille. A terminal that implements Kitty, iTerm2 or Sixel gets a
> real bitmap when the command names it (`--inline kitty`) or when
> `inline_style` sets the default in `$env.config.plugins.charton`.

The plugin is built around four levels, from "just draw my rows" to writing a
full recipe: **marks** (geometry primitives and statistical atoms),
**composition** (`--layer`), **transforms** (`--transform`), and both together.
Chart types that Charton builds from primitives — ridgeline, ECDF, candlestick,
raincloud, violin-with-box — are not commands: they are recipes written with
`--transform` and `--layer`. The vocabulary is closed, so a new chart type needs
no plugin change. [Writing Transforms](nushell_transforms.md) is the full
catalogue and the worked recipes.

## Chart documents

Every example above is a flag recipe. The same chart can also be a JSON
document — the Vega-Lite v5 subset described in
[Writing a chart document](../spec/index.md) — which `charton render` draws:

```nu
# The document carries its rows inline; `open` parses the JSON.
open chart.json | charton render

# A path names the document, and the pipeline supplies its rows.
open sales.csv | charton render chart.json -o report.svg
```

The document owns the grammar; the entry point owns the canvas and delivery, so
`--width`, `--height`, `--scale`, `--font-scale`, `-o`, `--raw` and the inline
flags behave exactly as they do on a mark command. Two boundaries keep the
dialect single:

- **A piped table replaces the document's `data`**, so one document can be
  replayed against a different table without editing it.
- **A document read from the pipeline does not resolve `data.url`.** The plugin
  has no document directory to anchor a relative path to, and reading files is
  the shell's job: inline the rows, or pipe the table. The exception is a
  geo-coordinate document read from a path: GeoJSON is geometry rather than a
  pipeline table, so its `data.url` is loaded relative to the document.

Because it is the same dialect as the CLI and the MCP server, a document is what
you commit, review in a diff, and hand to an agent — and the CLI's
`charton schema` prints its JSON Schema.

## Configuration

Defaults live in `$env.config.plugins.charton`; flags win over config, and
config wins over built-in defaults. For the inline renderer the order is
`--inline STYLE` > `CHARTON_INLINE_STYLE` > `inline_style` > `text`. The
[plugin README](https://github.com/wangjiawen2013/charton/blob/main/nu_plugin_charton/README.md#configuration)
lists every key, its default, and the one knob that is deliberately not a key
(tick density). [Nushell Plugin Internals](nushell_internals.md) explains the
cell-size settings.
