# System Architecture

Charton’s architecture is designed around the principle of Separation of Concerns. The library is the engine; the command line and the MCP server are adapters around it.

## Entry points, one engine

| Entry point | What you write | Where the rows come from |
|---|---|---|
| Rust API | `Chart::build` or `chart!` | your `Dataset` |
| `charton` CLI | flags, or a JSON document | CSV/TSV/JSON (array or NDJSON)/stdin, or the document's `data.url` |
| `charton mcp` | flags or a JSON document over JSON-RPC | a file path, inline rows or the document's `data.url` (resolved against `--cwd`, or the spec file's directory) |

The document is a Vega-Lite v5 **subset**. Charton reads it, validates it against
the rows, and lowers it to the same `LayeredChart` the Rust API builds. It does
not emit Vega-Lite. The dialect is described in
[Writing a chart document](../spec/index.md) and the per-field contract in
[the lowering map](../spec/lowering-map.md).

The rest of this page describes the engine those entry points share.

## The Four-Layer Architecture

### I. The Input Layer (Data Ingestion)

The Input layer acts as the entry point for all data. Charton stores columns in a compact columnar form and speaks Apache Arrow for interoperability with high-performance data libraries.
* Data Sources: Accepts structured dataframes, plain Rust vectors, or Apache Arrow `RecordBatch`es (e.g. from Parquet, databases, or Arrow Flight).
* Arrow Interop: The `arrow` feature provides `from_arrow` / `from_record_batches`, while the versioned `load_polars_df!` / `load_polars_v44_52!` macros convert a Polars `DataFrame` without tying the core engine to a specific Polars release.

### II. The Core Layer (The Specification Engine)

This is the "Brain" of Charton. It is responsible for the logical interpretation of the user’s intent. It consists of three primary sub-systems:
* Specification (Spec): Stores the "Blueprints" of the chart—which columns go to which axes, which colors are used, and which geometric marks are applied.
* Statistics & Position: A statistic summarises data per group and per panel (density, binning, quartiles); Position decides where marks that share a category sit (on top of each other or side by side). Both work in data space, before any pixel is involved. See [The Layer Pipeline](grammar_pipeline.md).
* Scale Arbitration: A critical phase where the engine scans all layers to find shared data boundaries (min/max or unique categories) so all layers are visually synchronized. Facets may instead train a scale per panel.
* Aesthetic Mapping: Resolves abstract data values into normalized [0, 1] ratios, which are later mapped to physical properties like hex codes or point shapes.

### III. The Render Layer (The Geometric Factory)

Once the Core layer has resolved the mathematical logic, the Render layer converts these abstractions into geometry.

* Coordinate Transformation: Translates normalized data into physical canvas coordinates based on the selected system (e.g., Cartesian, Polar, or Geographic).
* Layout Engine: A "Flex-box" style system that greedily calculates space for marginalia—axes, titles, and legends—ensuring the plot panel occupies the remaining space correctly.
* Mark Generation: Generates specific instructions for paths, circles, and rectangles.

### IV. The Output Layer (The Backend)
The final layer translates geometric instructions into a specific file format or display buffer.

* Vector Output: Generates SVG or PDF files for infinite scalability and web integration.
* Raster Output: Renders high-performance PNG images (via `tiny-skia`) for reports and dashboards.
* GPU Output: The `wgpu` backend draws geometry directly on the GPU for interactive and large-dataset workloads.

## The Visualization Lifecycle

Understanding the architecture requires looking at the Lifecycle of a single chart:
1. Definition Phase: The user defines the `Mark` and `Encoding`.
2. Training Phase: The system "trains" its scales by looking at the data limits of every layer.
3. Resolution Phase: Scales are "frozen," and layout constraints (like the width of the Y-axis labels) are calculated.
4. Assembly Phase: The layout engine allocates space, and the coordinate system maps the data to the final "Rect" of the plot.
5. Drawing Phase: The backend executes the final draw calls.

**Key Takeaway**

By decoupling the Core Logic (what the data means) from the Render Logic (where the pixels go), Charton allows users to swap coordinate systems or output formats without ever changing their data analysis code.