# Performance & Scaling

Charton is built to keep the hot path cache-friendly: columnar storage, cheap
grouping, one binning implementation, and statistics that do not rescale with the
number of raw rows.

## Columnar storage

A `Dataset` is a set of named `ColumnVector`s. Each vector is a contiguous,
`Arc`-backed array of one physical type (`Float64`, `Int32`, `String`, …), so a
column can be shared by several charts or facet panels without copying.

There is no per-row object and no JSON round-trip between ingestion and drawing.
`take_rows` and facet snapshots share the underlying buffers.

## Grouping and binning

Categorical work — box plots, KDE groups, faceted panels, discrete scales — uses
`std::collections::HashMap` / `HashSet`. A third-party hasher buys nothing here:
the keys are column names and group labels the caller chose, so the
hash-flooding defence a seeded hasher exists for has no attacker to defend
against, and it would need an entropy source `wasm32` does not have — a second,
`compile-time-rng` declaration in `Cargo.toml` and two dependency lists that can
drift. Plain `std` maps need no entropy, so native and `wasm32` build from one
list.

That is affordable because the hasher never runs per row. A column is resolved
once by name and then indexed, so grouping hashes the group key — which allocates
anyway, and `String` and `Vec<String>` keys sit within a few percent of a faster
hasher. Every loop that reads a field by name resolves it outside the loop
(`transform::bar_transform`, `transform::lane_layout`, `render::text_renderer`).
The one hash left per row is `lane_layout`'s label-to-index lookup, which costs
about 3 ms per 400k rows — all of it on a 200k-row box plot.

Histogram edges have one implementation, `BinEdges`, shared by `hist`, `rect` and
the `bin` transform. A pre-binned chart and a mark that bins internally therefore
land on the same edges instead of drifting by half a bin.

## Statistics on a grid

Kernel density (1-D and 2-D) and contouring evaluate on a grid rather than on
every pair of points. That changes the cost from quadratic in the row count to
linear in the rows and the grid, which is what makes a violin of a large table
practical. The grid is generated from the data's own bounds.

## Facets

Faceting re-executes a layer on a row subset per panel, using the same pure
transform functions as the root. Panels share the underlying column buffers, so
adding a facet multiplies the drawn geometry but not the stored data.

## Animation

`Dataset::update_column_f64(name, &[f64])` overwrites a column in place when the
length is unchanged. A live chart can reuse its dataset across frames instead of
rebuilding it — the zero-allocation loop the GPU backends are designed around.

## What an export costs

Both formats carry a fixed cost that is most of a small chart: on the PNG side
that fixed cost is dominated by encoding, on the SVG side by writing numbers.
Beyond it, the raster backend pays one analytic-antialiased fill per marker and
the vector backend one element's worth of text per marker, so a scatter costs
about one primitive per row while a polyline costs one for the whole series.

## Where to look when it is slow

1. Is the table being rebuilt every frame? Reuse the `Dataset` and update columns.
2. Is a per-row object or a JSON round-trip in the ingestion path? Feed a
   `Dataset`, Polars or Arrow directly.
3. Is the backend the cost? SVG writes every element; the raster and GPU
   backends batch instead.
4. Is a statistical mark rescaling every panel? Facet panels re-run the statistic
   on their own rows, so the cost scales with the number of panels.
