# Installation

Charton is one engine with opt-in backends. The default build draws SVG and
reads and writes chart documents; a backend feature adds its dependency only
when you ask for it.

```toml
[dependencies]
charton = "0.9"
```

`use charton::prelude::*;` brings the `chart!` macro, `Chart::build`, the marks,
encodings and the export traits into scope.

## Cargo features

| Feature | Adds | Reach for it when |
|:--|:--|:--|
| `png` | The `tiny-skia` CPU raster backend and `.save("out.png")` | You need a bitmap for a report, a dashboard or a terminal. |
| `pdf` | The `krilla` PDF backend, `.save("out.pdf")`, tagged PDF | The figure has to survive print or a journal's accessibility check. |
| `wgpu` | The GPU renderer: `WgpuRenderer`, `render_to_surface` | You are integrating with winit, Bevy or egui, animating a live chart, or rendering in a browser through Wasm. |
| `arrow` | Apache Arrow `RecordBatch` ingestion (`from_arrow`, `from_record_batches`) | Your data already arrives as Arrow: Parquet, a database, Arrow Flight. |
| `terminal` | The terminal renderers: character grid, Kitty, iTerm2, Sixel, half-blocks | You want the chart drawn inline in a terminal; the bitmap protocols also need `png`. |

Two things are *not* features, because they are input formats rather than
backends: the JSON chart document (`charton::spec`, the format the CLI and the
MCP server speak) and GeoJSON ingestion (`geojson_to_dataset`) are always
compiled. `charton = "0.9"` therefore reads any `.json` chart and any
`.geojson` map without a switch.

Features compose:

```toml
charton = { version = "0.9", features = ["png", "pdf"] }
```

Threading is not a feature: every chart uses one worker by default and opts in at
runtime with `.with_threads(n)` (`0` uses every available core, `n` uses at most
`n`). See [Parallelism](../industrial/performance.md#parallelism).

## Binaries

The command line and the MCP server are entry points, not features of the
library. One `charton` binary covers both. It ships prebuilt for Linux x64
(static musl), Windows x64 and Apple Silicon, so it needs no Rust toolchain:

```sh
# Linux / macOS
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/wangjiawen2013/charton/releases/latest/download/charton-cli-installer.sh | sh
```

```powershell
# Windows
irm https://github.com/wangjiawen2013/charton/releases/latest/download/charton-cli-installer.ps1 | iex
```

The same [release](https://github.com/wangjiawen2013/charton/releases) carries
the raw archives with a `.sha256` for each, and `cargo install charton-cli`
builds the same binary from source.

What the binary does is [The Command Line](cli.md), including the one step that
feeds it a Nushell pipeline.
