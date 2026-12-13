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

`cargo bench` renders four fixed workloads and prints the best of five samples
together with the size of the document each produced — two numbers, because both
are things a caller feels. `cargo bench --features png` adds the raster cases;
SVG needs no feature.

The shapes are chosen to separate the cost centres: a scatter costs one primitive
per row, a polyline one primitive for the whole series, a labelled chart is
typography and layout, and the two-point chart is everything except the data.

```text
case                     marks  fmt          best       bytes
scatter                    500  svg        0.2 ms       39942
scatter                    500  png       13.4 ms       34386
scatter                   5000  svg        1.3 ms      300385
scatter                   5000  png       25.5 ms       34088
scatter                  50000  svg       12.9 ms     2904368
scatter                  50000  png      146.4 ms       26692
polyline                  5000  svg        0.5 ms      100472
polyline                  5000  png       12.7 ms       30287
polyline                 50000  svg        6.0 ms      904455
polyline                 50000  png       18.7 ms       30400
labelled                    12  svg        0.1 ms       21062
labelled                    12  png       14.5 ms       26259
bare                         -  svg        0.0 ms        9450
bare                         -  png        9.3 ms       13216
```

Both formats share a fixed cost that is most of a small chart: a PNG is about
9 ms of which PNG encoding is the largest part, and an SVG of a few thousand
marks is dominated by writing the numbers. Beyond that, the raster side is one
analytic-antialiased fill per marker (~1.8 µs) and the vector side is one
element's worth of text per marker (~0.2 µs).

Compare runs from one session. The same binary measured on an idle machine and
one that has just finished compiling reads about 12% apart on the raster cases,
which is more than most of the changes worth making.

## Where to look when it is slow

1. Is the table being rebuilt every frame? Reuse the `Dataset` and update columns.
2. Is a per-row object or a JSON round-trip in the ingestion path? Feed a
   `Dataset`, Polars or Arrow directly.
3. Is the backend the cost? SVG writes every element; `png`/`wgpu` batch instead.
4. Is a statistical mark rescaling every panel? Facet panels re-run the statistic
   on their own rows, so the cost scales with the number of panels.
