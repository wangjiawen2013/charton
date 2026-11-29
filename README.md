[English](./README.md) | [简体中文](./README_zh.md)

# Charton

**A declarative plotting engine for Rust, the shell, and AI agents.**

> *"Really nice project. ... This works perfectly as an ecosystem."*
> — [**Ritchie Vink**](https://github.com/pola-rs/polars/issues/25941), Creator of Polars

[![Crates.io](https://img.shields.io/crates/v/charton.svg)](https://crates.io/crates/charton)
[![Documentation](https://docs.rs/charton/badge.svg)](https://docs.rs/charton)
[![Build Status](https://github.com/wangjiawen2013/charton/actions/workflows/ci.yml/badge.svg)](https://github.com/wangjiawen2013/charton/actions)
[![License](https://img.shields.io/badge/license-Apache2.0-blue.svg)](LICENSE)

<p align="center">
  <b>Chart like You Mean It</b><br>
  <i>standard blocks — limitless charts</i>
</p>

Charton is a high-performance plotting engine that brings a grammar of graphics
to Rust, the shell, and AI agents. Describe a chart in Rust code, as a JSON
document, from the command line, in a Nushell pipeline, or through an MCP tool
call — and render it to SVG, PNG, or PDF, or draw it inline in the terminal.
Every interface shares the same chart model, scales, and styling, so a chart
looks the same no matter where you build it.

Its API is inspired by [Altair](https://altair-viz.github.io/), with [Polars](https://github.com/pola-rs/polars) for fast data processing. It also runs in Jupyter through evcxr_jupyter, in the browser through WebAssembly, and on the GPU through wgpu.

<table>
    <tr>
        <td><img src="docs/src/images/grid_line.svg" alt="Grid Lines" /><p align="center">Grid Lines</p></td>
        <td><img src="docs/src/images/stacked_bar.svg" alt="Stacked Bar Chart" /><p align="center">Stacked Bar Chart</p></td>
        <td><img src="docs/src/images/grouped_bar_with_errorbar_2.svg" alt="Grouped Bar Chart with Errorbar" /><p align="center">Grouped Bar With Errorbar</p></td>
        <td><img src="docs/src/images/density.svg" alt="Density" /><p align="center">Density</p></td>
        <td><img src="docs/src/images/histogram.svg" alt="Histogram" /><p align="center">Histogram</p></td>
    </tr>
    <tr>
        <td><img src="docs/src/images/heatmap_rect.svg" alt="Heatmap (continuous)" /><p align="center">Heatmap (continuous)</p></td>
        <td><img src="docs/src/images/heatmap.svg" alt="Heatmap" /><p align="center">Heatmap</p></td>
        <td><img src="docs/src/images/grouped_boxplot.svg" alt="Grouped Boxplot" /><p align="center">Grouped Boxplot</p></td>
        <td><img src="docs/src/images/cumulative_frequency.svg" alt="Cumulative Frequency" /><p align="center">Cumulative Frequency</p></td>
        <td><img src="docs/src/images/distribution.svg" alt="Distribution" /><p align="center">Distribution</p></td>
    </tr>
    <tr>
        <td><img src="docs/src/images/pie.svg" alt="Pie" /><p align="center">Pie</p></td>
        <td><img src="docs/src/images/donut.svg" alt="Donut" /><p align="center">Donut</p></td>
        <td><img src="docs/src/images/rose.svg" alt="Rose" /><p align="center">Rose</p></td>
        <td><img src="docs/src/images/nightingale.svg" alt="Nightingale" /><p align="center">Nightingale</p></td>
        <td><img src="docs/src/images/simple_stacked_area.svg" alt="Simple Stacked Area" /><p align="center">Simple Stack Area</p></td>
    </tr>
    <tr>
        <td><img src="docs/src/images/normalized_stacked_area.svg" alt="Normalized Stacked Area" /><p align="center">Normalized Stacked Area</p></td>
        <td><img src="docs/src/images/steamgraph.svg" alt="Steamgraph" /><p align="center">Steamgraph</p></td>
        <td><img src="docs/src/images/beeswarm.svg" alt="Beeswarm" /><p align="center">Beeswarm</p></td>
        <td><img src="docs/src/images/strip.svg" alt="Strip" /><p align="center">Strip</p></td>
        <td><img src="docs/src/images/world_map.svg" alt="World map" /><p align="center">Geo Chart</p></td>
    </tr>
    <tr>
        <td><img src="docs/src/images/quasirandom.svg" alt="Quasirandom" /><p align="center">Quasirandom</p></td>
        <td><img src="docs/src/images/grouped_violin.svg" alt="Grouped Violin" /><p align="center">Grouped Violin</p></td>
        <td><img src="docs/src/images/density_contour.svg" alt="Density Contour" /><p align="center">Density Contour</p></td>
        <td><img src="docs/src/images/density_heatmap.svg" alt="Density Heatmap" /><p align="center">Density Heatmap</p></td>
        <td><img src="docs/src/images/bump.svg" alt="Bump" /><p align="center">Bump Chart</p></td>
    </tr>
    <tr>
        <td><img src="docs/src/images/ridge.svg" alt="Ridgeline" /><p align="center">Ridgeline</p></td>
        <td><img src="docs/src/images/dumbbell.svg" alt="Dumbbell" /><p align="center">Dumbbell</p></td>
        <td><img src="docs/src/images/lollipop.svg" alt="Lollipop" /><p align="center">Lollipop</p></td>
        <td><img src="docs/src/images/waterfall.svg" alt="Waterfall" /><p align="center">Waterfall</p></td>
        <td><img src="docs/src/images/candlestick.svg" alt="Candlestick" /><p align="center">Candlestick</p></td>
    </tr>
    <tr>
        <td><img src="docs/src/images/concat_marginal_scatter.svg" alt="Composition" /><p align="center">Composition</p></td>
        <td><img src="docs/src/images/mandelbrot.png" alt="Mandelbrot" /><p align="center">Mandelbrot</p></td>
        <td><img src="docs/src/images/sierpinski.png" alt="Sierpinski" /><p align="center">Sierpinski</p></td>
    </tr>
</table>

## Quick start

Choose how you want to use Charton:

| Interface | Best for | Install |
| --- | --- | --- |
| Rust library | Rust developers | `cargo add charton` |
| Command line | Shell and automation | Prebuilt binary, or `cargo install charton-cli` |
| Nushell plugin | Nushell pipeline charts | Prebuilt binary, or `cargo install nu_plugin_charton` |
| MCP server | AI agents | Same binary as the command line |

The examples below draw a simple scatter plot to show each interface in use.

### Rust library

```rust
use charton::prelude::*;

let x = vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
let y = vec![2.1, 3.2, 3.8, 5.1, 5.9, 7.2];

chart!(x, y)?
    .mark_point()?
    .encode((alt::x("x"), alt::y("y")))?
    .save("scatter.svg")?;
```

The `chart!` macro is the shortest path. For production pipelines, use `Chart::build` with a `Dataset` or a Polars `DataFrame`.

### Command line

```sh
# Linux x64 (static musl) and Apple Silicon — no Rust toolchain needed
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/wangjiawen2013/charton/releases/latest/download/charton-cli-installer.sh | sh
```

```powershell
# Windows x64
irm https://github.com/wangjiawen2013/charton/releases/latest/download/charton-cli-installer.ps1 | iex
```

```sh
charton plot points.csv --mark point --x x --y y -o scatter.svg
charton plot points.csv --mark point --x x --y y --inline
```

A single static binary with `plot`, `render`, `validate`, `schema`, and `mcp`.
It reads CSV, TSV, NDJSON, or stdin — no Rust toolchain, Node, or Python. Add
`--inline` to draw the chart in the terminal instead of writing a file;
`--inline-style` picks `halfblock`, `iterm2`, `kitty`, or `sixel`.

Each [release](https://github.com/wangjiawen2013/charton/releases) also attaches
the archives themselves — `charton-cli-x86_64-unknown-linux-musl.tar.xz`,
`charton-cli-x86_64-pc-windows-msvc.zip`, `charton-cli-aarch64-apple-darwin.tar.xz`,
each with a `.sha256` — for a hand install, and `cargo install charton-cli`
builds the same binary from source.
→ [CLI README](charton-cli/README.md)

### Nushell plugin

```sh
# Linux x64 (static musl) and Apple Silicon — no Rust toolchain needed
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/wangjiawen2013/charton/releases/latest/download/nu_plugin_charton-installer.sh | sh
```

```powershell
# Windows x64
irm https://github.com/wangjiawen2013/charton/releases/latest/download/nu_plugin_charton-installer.ps1 | iex
```

The installer drops the binary in the same `~/.cargo/bin` that `cargo install`
would use, so one `plugin add` covers either install method:

```nu
plugin add ~/.cargo/bin/nu_plugin_charton                      # Linux/macOS
plugin add 'C:/Users/you/.cargo/bin/nu_plugin_charton.exe'     # Windows
plugin use charton
```

The binary is built against **Nushell 0.117**; a Nushell minor upgrade needs the
plugin release built for it. Check the [compatibility
table](nu_plugin_charton/README.md#compatibility) before downloading.

```nu
open points.csv | charton point -x x -y y -o scatter.svg
open points.csv | charton point -x x -y y
```

The first command saves an image; the second draws it in the terminal.
→ [Plugin README](nu_plugin_charton/README.md)

### MCP server

Point your MCP client at the directory the server is allowed to work in:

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

Pi reads this entry from `.pi/mcp.json` in the project (or
`~/.pi/agent/mcp.json` for every project); Claude Code and other clients use the
same `mcpServers` shape. Once connected, the agent has seven tools to profile
the data, write a chart document, validate it, and render it — without running
generated code. Add `--allow-write` if it should also save documents.
→ [CLI README](charton-cli/README.md)

## The Rust library

The quick start above shows the smallest possible chart. The rest of this section covers the Rust API in more depth.

### Feature flags

Enable only what you need:

```toml
[dependencies]
charton = "0.9"                                            # Standard (Single-threaded + SVG export)
charton = { version = "0.9", features = ["png"] }          # PNG export on the CPU (no GPU required)
charton = { version = "0.9", features = ["pdf"] }          # Export charts to PDF format
charton = { version = "0.9", features = ["wgpu", "png"] }  # Local Desktop with GPU acceleration + PNG export
charton = { version = "0.9", features = ["wgpu"] }         # Web Browsers (WebAssembly/Wasm target)
charton = { version = "0.9", features = ["parallel"] }     # Multi-threaded data processing (Rayon)
charton = { version = "0.9", features = ["geo"] }          # Enable geospatial coordinate support
charton = { version = "0.9", features = ["spec"] }         # JSON chart documents (the format used by the CLI/MCP)
charton = { version = "0.9", features = ["arrow"] }        # Apache Arrow RecordBatch ingestion
charton = { version = "0.9", features = ["terminal"] }     # Terminal protocols (pair with "png" to rasterize a chart)
```

### From macros to production API

While the `chart!` macro is a convenient syntactic sugar for rapid prototyping and simple scripts, the underlying `Chart::build` API is recommended for production environments where explicit data handling is required.

#### 1. Professional Build API
For complex applications, use `Chart::build` to gain full control over the `Dataset` lifecycle.

```rust
let ds = Dataset::new()
    .with_column("x", x)?
    .with_column("y", y)?;

Chart::build(ds)? // Equivalent to chart!(ds)?
    .mark_point()?
    .encode((alt::x("x"), alt::y("y")))?
    .save("scatter.svg")?;
```

> **Tip**: Use `add_column` instead if you need to add columns dynamically within loops or conditional logic.

#### 2. Polars Integration
For Polars users, Charton provides the `load_polars_df!` macro to seamlessly convert a `DataFrame` into a Charton-ready `Dataset`.

```rust
use polars::prelude::*;

let df = df![
    "x" => vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
    "y" => vec![2.1, 3.2, 3.8, 5.1, 5.9, 7.2]
]?;

// Efficiently convert Polars DataFrame to Charton Dataset
let ds = load_polars_df!(df)?;

Chart::build(ds)? // Equivalent to chart!(ds)?
    .mark_point()?
    .encode((alt::x("x"), alt::y("y")))?
    .save("scatter.svg")?;
```

**Compatibility Note**: Charton uses versioned macros to handle Polars' rapid API evolutions. Versions below 0.44 are no longer supported. The standard macro is tested against Polars 0.53, 0.54, and 0.55.

| Polars Version           | Macro to Use               | Status            |
|:-------------------------|:---------------------------|:------------------|
| 0.53+ (incl. 0.54/0.55)  | `load_polars_df!(df)?`     | Latest (Standard) |
| 0.44 - 0.52              | `load_polars_v44_52!(df)?` | Legacy Support    |
| < 0.44                   | N/A                        | Unsupported       |

## Layered Grammar

Inspired by the Grammar of Graphics (as seen in `ggplot2` and `Altair`), Charton replaces rigid templates with a modular, layer-based system. Visualizations are constructed by stacking atomic marks, offering infinite flexibility beyond fixed chart types.

```rust
// Create individual layers
let line = chart!(x, y)?
    .mark_line()?
    .encode((alt::x("x"), alt::y("y")))?;

let point = chart!(x, y)?
    .mark_point()?
    .encode((alt::x("x"), alt::y("y")))?;

// Combine into a composite chart
line.and(point).save("layered.svg")?;
```

## Faceting Support

Now supporting multi-panel faceting (`wrap` and `grid` layouts), enabling you to easily split and compare complex datasets across coordinated subplots.

<p align="center"> <img src="docs/src/images/facet_grid.svg" alt="Facet Grid"> </p>

## Desktop GUI Integration

Charton can render directly into native desktop applications with GPU acceleration. Below is a real-time system telemetry dashboard built with Charton and egui, demonstrating live CPU, memory, swap, and network monitoring with per-core load distribution:

<p align="center"> <img src="assets/monitor.png" alt="Charton gui Dashboard"> </p>

Charton offers two integration paths for GUI applications: `render_to_surface` for zero-copy GPU rendering in a 60 FPS loop, or the standalone `WgpuRenderer` when you need to avoid wgpu version conflicts between crates.

## WebAssembly and Frontend

Charton supports WebAssembly and modern web frontends. Below is an interactive demo that simulates a 50,000-point Lorenz Attractor at 60 FPS, demonstrating how WebAssembly enables high-performance, real-time data visualization in the browser.

<p align="center"> <img src="assets/lorenz.gif" alt="Charton Wasm demo"> </p>

The SVG it returns is a semantic document: elements carry role classes (`charton-axis`, `charton-mark`, `charton-legend`, …) and identity attributes, so a page stylesheet can restyle a chart — dark mode, brand colors, print — without re-rendering it, and screen readers get the chart's title and description instead of a stream of tick numbers. Exported PDFs carry the equivalent structure as tags. See [Semantic Output](https://wangjiawen2013.github.io/charton/export/semantic_output.html).

## Interactive Notebooks (Jupyter)

Charton integrates with evcxr_jupyter for interactive data exploration. Replacing `.save()` with `.show()` renders SVGs directly within notebook cells:

![evcxr jupyter](assets/evcxr_jupyter.png)

## True Layer Synchronization

Stop fighting with fragile, hard-coded patches. Charton treats scaling as a **Single Source of Truth**, making it possible to combine heterogeneous data sources into one plot while maintaining total mathematical consistency across every mark and axis.

![Comparison](assets/comparison.png)
*This figure demonstrates semantic synchronization in Charton. Point samples and bar backgrounds from different data sources are anchored to a unified scale, ensuring absolute color and spatial consistency.*

## Publish Quality

Designed for precision, Charton provides pixel-perfect control over complex marks. Whether it is a multi-layered ErrorBar for biomedical research or a high-density scatter plot for finance, Charton delivers the aesthetic rigor required by top-tier journals.

<table>
    <tr>
        <td><img src="docs/src/images/weight_loss_curve_NEJM.png" alt="NEJM" /><p align="center">NEJM</p></td>
        <td><img src="docs/src/images/weight_loss_curve.svg" alt="Charton" /><p align="center">Charton</p></td>
    </tr>
</table>

*A reproduction of Figure 1A from the 2021 NEJM landmark study on once-weekly semaglutide for weight management, implemented using Charton.*

## Documentation

Please go to the [Charton Docs](https://wangjiawen2013.github.io/charton) for full documentation.

## Other Rust plotting libraries

[kuva](https://github.com/Psy-Fer/kuva): A scientific plotting library in Rust. 64 plot types, SVG output, optional PNG/PDF backends, and a CLI binary that renders plots directly from the shell.

[charts-rs](https://github.com/vicanso/charts-rs): An ECharts-inspired Rust charting library with multiple chart types, built-in themes, SVG animations, and multi-format export—tailored for dashboards and web-style visualizations rather than scientific plotting.

## License

Charton is licensed under the Apache License 2.0.

## AI Declaration

- AI used: Yes
- Role: Implementation acceleration, test generation, documentation
- Human responsibility: Grammar of Graphics architecture design, code review, maintenance, and all project decisions
