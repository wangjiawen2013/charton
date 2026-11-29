[English](./README.md) | [简体中文](./README_zh.md)

# Charton

**一个面向 Rust、Shell 与 AI Agent 的声明式绘图引擎。**

> *“非常棒的项目。... 作为一个生态系统运行得非常完美。”*
> — [**Ritchie Vink**](https://github.com/pola-rs/polars/issues/25941), Polars 创始人

[![Crates.io](https://img.shields.io/crates/v/charton.svg)](https://crates.io/crates/charton)
[![Documentation](https://docs.rs/charton/badge.svg)](https://docs.rs/charton)
[![Build Status](https://github.com/wangjiawen2013/charton/actions/workflows/ci.yml/badge.svg)](https://github.com/wangjiawen2013/charton/actions)
[![License](https://img.shields.io/badge/license-Apache2.0-blue.svg)](LICENSE)

<p align="center">
  <b>意到图成</b><br>
  <i>标准组件 — 无限图表</i>
</p>

Charton 是一个高性能绘图引擎，把图形语法（Grammar of Graphics）带到了
Rust、Shell 与 AI Agent 中。你可以用 Rust 代码、JSON 文档、CLI 命令、Nushell
管道或 MCP 工具调用来描述一张图，并输出为 SVG、PNG 或 PDF，或直接在终端中
显示。每个入口共享同一套图表模型、比例尺和样式，因此同一张图无论用哪种方式
构建，结果都一致。

它的 API 灵感来自 [Altair](https://altair-viz.github.io/)，并用 [Polars](https://github.com/pola-rs/polars) 做快速数据处理。它也能通过 evcxr_jupyter 在 Notebook 中运行，通过 WebAssembly 在浏览器中运行，并通过 wgpu 在 GPU 上渲染。

<table>
    <tr>
        <td><img src="docs/src/images/grid_line.svg" alt="Grid Lines" /><p align="center">Grid Lines</p></td>
        <td><img src="docs/src/images/stacked_bar.svg" alt="Stacked Bar Chart" /><p align="center">Stacked Bar Chart</p></td>
        <td><img src="docs/src/images/grouped_bar_with_errorbar_2.svg" alt="Grouped Bar Chart with Errorbar" /><p align="center">Grouped Bar With Errorbar</p></td>
        <td><img src="docs/src/images/density.svg" alt="Density" /><p align="center">Density</p></td>
        <td><img src="docs/src/images/histogram.svg" alt="Histogram" /><p align="center">Histogram</p></td>
    </tr>
    <tr>
        <td><img src="docs/src/images/heatmap_rect.svg" alt="Heatmap (continuous)" /><p align="center">连续热力图</p></td>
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

## 快速上手

选择你的使用方式：

| 使用方式 | 适合场景 | 安装 |
| --- | --- | --- |
| Rust 库 | Rust 开发者 | `cargo add charton` |
| 命令行 | Shell 与自动化 | 下载预编译二进制，或 `cargo install charton-cli` |
| Nushell 插件 | Nushell 管道绘图 | 下载预编译二进制，或 `cargo install nu_plugin_charton` |
| MCP 服务 | AI Agent | 与命令行是同一个二进制 |

下面用一张简单的散点图演示每种方式怎么用。

### Rust 库

```rust
use charton::prelude::*;

let x = vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
let y = vec![2.1, 3.2, 3.8, 5.1, 5.9, 7.2];

chart!(x, y)?
    .mark_point()?
    .encode((alt::x("x"), alt::y("y")))?
    .save("scatter.svg")?;
```

这是适合快速脚本的一行式宏。生产环境用 `Chart::build` 配合 `Dataset` 或 Polars `DataFrame`。

### 命令行

```sh
# Linux x64（静态 musl）与 Apple Silicon，不需要 Rust 工具链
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

单个静态二进制，提供 `plot`、`render`、`validate`、`schema` 和 `mcp`，可读取
CSV、TSV、NDJSON 或 stdin，不需要 Rust 工具链、Node 或 Python。加上 `--inline`
即可直接在终端里显示图表，不再写文件；`--inline-style` 可选 `halfblock`、
`iterm2`、`kitty` 或 `sixel`。

每个 [Release](https://github.com/wangjiawen2013/charton/releases) 也直接附上压缩包：
`charton-cli-x86_64-unknown-linux-musl.tar.xz`、
`charton-cli-x86_64-pc-windows-msvc.zip`、
`charton-cli-aarch64-apple-darwin.tar.xz`，各带 `.sha256`，
可以手动解压安装；已有工具链的话 `cargo install charton-cli` 也能编出同样的二进制。
→ [CLI README](charton-cli/README.md)

### Nushell 插件

```sh
# Linux x64（静态 musl）与 Apple Silicon，不需要 Rust 工具链
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/wangjiawen2013/charton/releases/latest/download/nu_plugin_charton-installer.sh | sh
```

```powershell
# Windows x64
irm https://github.com/wangjiawen2013/charton/releases/latest/download/nu_plugin_charton-installer.ps1 | iex
```

安装脚本会把二进制放到 `cargo install` 使用的同一个 `~/.cargo/bin` 里，所以两种
装法共用一条 `plugin add`：

```nu
plugin add ~/.cargo/bin/nu_plugin_charton                      # Linux/macOS
plugin add 'C:/Users/you/.cargo/bin/nu_plugin_charton.exe'     # Windows
plugin use charton
```

二进制针对 **Nushell 0.117** 编译，Nushell 升一个小版本就需要换成对应版本的插件。
下载前先查[兼容表](nu_plugin_charton/README.md#compatibility)。

```nu
open points.csv | charton point -x x -y y -o scatter.svg
open points.csv | charton point -x x -y y
```

第一条命令保存图片，第二条直接在终端中显示。
→ [插件 README](nu_plugin_charton/README.md)

### MCP 服务

在 MCP 客户端里指向服务端允许工作的目录：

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

Pi 会从项目的 `.pi/mcp.json`（或全局的 `~/.pi/agent/mcp.json`）读取这个条目；
Claude Code 等客户端使用相同的 `mcpServers` 结构。连接后，Agent 可以用七个工具
分析数据、写图表文档、校验并渲染——全程不运行生成的代码。如果要让它保存文档，
加上 `--allow-write`。→ [CLI README](charton-cli/README.md)

## Rust 库详解

快速上手展示的是最小示例。下面介绍 Rust API 的更多细节。

### 功能开关

按需开启：

```toml
[dependencies]
charton = "0.9"                                            # 标准版 (单线程 + SVG 导出)
charton = { version = "0.9", features = ["png"] }          # 仅 CPU 的 PNG 导出（无需 GPU）
charton = { version = "0.9", features = ["pdf"] }          # PDF 格式图表导出
charton = { version = "0.9", features = ["wgpu", "png"] }  # 本地桌面端（GPU 加速 + PNG 导出）
charton = { version = "0.9", features = ["wgpu"] }         # 网页浏览器（WebAssembly/Wasm 目标平台）
charton = { version = "0.9", features = ["parallel"] }     # 多线程数据处理（基于 Rayon）
charton = { version = "0.9", features = ["geo"] }          # 地理坐标支持
charton = { version = "0.9", features = ["spec"] }         # JSON 图表文档（CLI/MCP 使用的格式）
charton = { version = "0.9", features = ["arrow"] }        # Apache Arrow RecordBatch 数据接入
charton = { version = "0.9", features = ["terminal"] }     # 终端协议（与 "png" 一起用于图表栅格化）
```

### 从宏到生产级 API

虽然 `chart!` 宏在快速原型设计和书写简单脚本时非常方便，但在需要显式处理数据的生产环境中，建议使用底层的 `Chart::build` API。

#### 1. 专业构建 API
对于复杂的应用程序，使用 `Chart::build` 可以完全控制 `Dataset` 的生命周期。

```rust
let ds = Dataset::new()
    .with_column("x", x)?
    .with_column("y", y)?;

Chart::build(ds)? // 等价于 chart!(ds)?
    .mark_point()?
    .encode((alt::x("x"), alt::y("y")))?
    .save("scatter.svg")?;
```

> **提示**：如果需要在循环或条件逻辑中动态添加列，请使用 `add_column`。

#### 2. Polars 集成
针对 Polars 用户，Charton 提供了 `load_polars_df!` 宏，可将 `DataFrame` 转换为 Charton 内部专用的 `Dataset`。

```rust
use polars::prelude::*;

let df = df![
    "x" => vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
    "y" => vec![2.1, 3.2, 3.8, 5.1, 5.9, 7.2]
]?;

// 将 Polars DataFrame 转换为 Charton Dataset
let ds = load_polars_df!(df)?;

Chart::build(ds)? // 等价于 chart!(ds)?
    .mark_point()?
    .encode((alt::x("x"), alt::y("y")))?
    .save("scatter.svg")?;
```

**兼容性说明**: 由于 Polars API 变化频繁，Charton 使用带版本标记的宏来处理兼容性。不再支持 0.44 以下的版本。标准宏已针对 Polars 0.53、0.54 和 0.55 进行测试。

| Polars 版本             | 使用的宏                    | 状态          |
|:------------------------|:----------------------------|:--------------|
| 0.53+（含 0.54/0.55）   | `load_polars_df!(df)?`      | 最新（标准）  |
| 0.44 - 0.52             | `load_polars_v44_52!(df)?`  | 旧版支持      |
| < 0.44                  | N/A                         | 不支持        |

## 分层语法

受图形语法（如 `ggplot2` 和 `Altair`）影响，Charton 用模块化的图层系统取代了固定模板。通过组合原子标记（Marks）能构建出丰富的图表类型，极大地提高了作图灵活性。

```rust
// 创建独立图层
let line = chart!(x, y)?
    .mark_line()?
    .encode((alt::x("x"), alt::y("y")))?;

let point = chart!(x, y)?
    .mark_point()?
    .encode((alt::x("x"), alt::y("y")))?;

// 组合成复合图表
line.and(point).save("layered.svg")?;
```

## 分面作图

现已支持多面板分面（包含 `wrap` 和 `grid` 布局），可将复杂数据集拆分到多个联动的子图中，进行直观的对比分析。

<p align="center"> <img src="docs/src/images/facet_grid.svg" alt="Facet Grid"> </p>

## 桌面 GUI 集成

Charton 可以借助 GPU 加速，直接渲染到原生桌面应用中。下图是一个使用 Charton 和 egui 构建的实时系统遥测仪表板，展示了实时 CPU、内存、Swap 和网络监控，以及每个核心的负载分布：

<p align="center"> <img src="assets/monitor.png" alt="Charton gui 仪表板"> </p>

Charton 为 GUI 应用提供了两种集成路径：`render_to_surface` 用于 60 FPS 循环中的零拷贝 GPU 渲染，或者独立的 `WgpuRenderer`，用于规避 crate 之间 wgpu 版本冲突。

## WebAssembly 与前端

Charton 支持 WebAssembly 及现代 Web 前端开发。下面这个示例模拟了一个 50,000 点的 Lorenz 吸引子，以 60 FPS 展示 WebAssembly 如何在浏览器中实现高性能、实时数据可视化。

<p align="center"> <img src="assets/lorenz.gif" alt="Charton Wasm demo"> </p>

其返回的 SVG 是一份语义化文档：元素带有角色 class（`charton-axis`、`charton-mark`、`charton-legend` 等）与身份属性，因此页面样式表可以在不重新渲染的前提下重绘图表——深色模式、品牌色、打印样式；屏幕阅读器读到的则是图表标题与描述，而不是一串刻度数字。导出的 PDF 也带有等价的标签结构。详见[语义化输出](https://wangjiawen2013.github.io/charton/export/semantic_output.html)。

## 交互式 Notebook（Jupyter）

Charton 与 evcxr_jupyter 集成，支持交互式数据探索。将 `.save()` 替换为 `.show()` 即可直接在 Jupyter Notebook 单元格中显示 SVG：

![evcxr jupyter](assets/evcxr_jupyter.png)

## 真正的图层同步

无需再和脆弱、硬编码的补丁较劲。Charton 将标度映射视为**单一事实来源**，因此可以把来源不同的数据组合到一张图中，同时保持每个标记和坐标轴在数学上完全一致。

![Comparison](assets/comparison.png)

*该图展示了 Charton 中的语义同步。来自不同数据源的点集与条形图被锚定在统一的标度体系下，确保了数据与色彩、空间位置映射关系的精准对齐。*

## 出版级质量

Charton 作图精准，提供对复杂标记的像素级控制。无论是用于生物医学研究的多层误差线（ErrorBar），还是用于金融领域的高密度散点图，Charton 都能提供顶尖期刊所需的审美严谨性。

<table>
    <tr>
        <td><img src="docs/src/images/weight_loss_curve_NEJM.png" alt="NEJM" /><p align="center">NEJM</p></td>
        <td><img src="docs/src/images/weight_loss_curve.svg" alt="Charton" /><p align="center">Charton</p></td>
    </tr>
</table>

*使用 Charton 复现了 2021 年新英格兰医学杂志上发表的使用减肥药司美格鲁肽进行体重管理的研究论文中的图 1A。*

## 文档

请访问 [Charton Docs](https://wangjiawen2013.github.io/charton) 查看完整文档。

## 其他 Rust 绘图库

[kuva](https://github.com/Psy-Fer/kuva)：一个 Rust 科学绘图库。支持多种图表类型，SVG 输出，可选的 PNG/PDF 后端，以及一个可直接在终端中渲染绘图的 CLI 工具。

[charts-rs](https://github.com/vicanso/charts-rs)： ECharts 风格的 Rust 图表库，支持多种图表类型、内置主题、SVG 动画和多格式导出——更适合仪表盘和 Web 风格可视化，而非科学绘图。

## License

Charton 基于 Apache License 2.0 许可证开源。

## AI 使用声明

- 是否使用 AI：是
- 用途：加速实现、生成测试、撰写文档
- 人工职责：图形语法架构设计、代码审查、项目维护及所有决策