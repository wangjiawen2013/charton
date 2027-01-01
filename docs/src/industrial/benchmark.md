# Plotting Library Benchmark

This section records a comparison benchmark of charton 0.10.1 against plotters 0.3.7, kuva 0.6.0, charts-rs 2.9.0, ggplot-rs 0.78.1 and matplotlib 3.10.8. Where a library provides default styling, the test uses it unchanged; only the canvas size and the histogram bin count are fixed. The complete runnable code is in the appendix at the end of this page for reproduction at any time.

## Environment

| Item | Configuration |
|---|---|
| CPU | 13th Gen Intel Core i5-13420H (8 cores, 12 threads) |
| GPU | Intel UHD Graphics, driver 32.0.101.7076 |
| Memory | 15.7 GB |
| OS | Windows 11 (10.0.26300) |
| Rust | 1.100.1; benchmark builds use release with `opt-level = 3` |
| Python | 3.12.13, matplotlib 3.10.8, numpy 2.4.4 |
| Libraries | charton 0.10.1 (`png,pdf,wgpu`); plotters 0.3.7 (default features; no PDF or wgpu backend); kuva 0.6.0 (`png,pdf,embed_font`); charts-rs 2.9.0 (`png,pdf`); ggplot-rs 0.78.1 (`png,pdf` + default `polars,plotters`); matplotlib 3.10.8 |

## Method

- **Default settings**: apart from the 800x600 canvas size and histogram `bins = 30`, no title, legend, font, font size, point size, color or theme is configured; libraries that provide default styling use it unchanged. Plotters has no chart-level defaults, so its runner uses a minimal standard setup (5 px margin, 40 px label areas, 2 px marker size, 1 px line width, blue for scatter/line/histogram and black for the box plot).
- **Data sizes**: 100, 1,000, 10,000, 100,000, 500,000 and 1,000,000 data points.
- **Chart types**:
  - Scatter (circle) and scatter (triangle): `x,y ~ U(0,100)`;
  - Line: `x` evenly spaced over 0..100, `y = 10*sin(0.1x) + tiny jitter`;
  - Histogram and box plot: approximately normal distribution (mean 50), sharing the same data.
- **Data generation**: produced in memory from a fixed index hash (SplitMix64), with no files written; every library receives exactly the same values. Data generation is not included in the timing.
- **Timing scope**: starts with building the chart from the shared in-memory arrays (including any library-specific data container), and includes chart construction, statistics (histogram binning, box plot statistics), layout, rendering and encoding into in-memory bytes, ending when the result bytes are obtained. It excludes process startup, dependency import, random data generation and disk writes.
- **Repetitions and statistics**: each timed run is a fresh subprocess that performs one warm-up render and then the timed render. `n <= 10,000` uses the median of 5 runs, `n = 100,000` the median of 3 runs, and `n = 500,000` / `1,000,000` are single runs (charton's large wgpu cases use 5 runs and a median). Each case has a timeout; none fired in this run. Absolute times are specific to this machine, and the 500,000/1,000,000 entries for non-wgpu backends are single-run values and should be treated as indicative.
- **Units**: all timing values are in milliseconds (ms), rounded for readability (two decimals below 10 ms, one decimal below 100 ms, integers above). `ERR` means the library itself returned an error.
- **Backend notes**:
  - `wgpu` is available only in charton; the other libraries have no wgpu backend and therefore do not appear in the wgpu section. The wgpu values are the time of a single warmed `render -> RGBA` readback frame (800x600x4 bytes) reusing the device, excluding device and pipeline initialization.
  - charton / kuva / ggplot-rs / matplotlib call their default in-memory output APIs for SVG, PNG and PDF. ggplot-rs uses its default features: the plotters backend drives its SVG and PNG output, while PDF uses the built-in backend.
  - charts-rs PNG and PDF go through `chart.svg() -> svg_to_png / svg_to_pdf`, so their timing includes SVG generation.
  - charts-rs's box plot API only accepts a five-number summary, so its box plot timing includes sorting and quantile computation over the raw n samples; charts-rs's line chart API requires one x-axis label string per point, so its timing includes label generation.
  - charton's box plot requires a categorical grouping column, which is part of the Dataset built inside the timed scope.
  - plotters has no PDF or wgpu backend, so it appears only in the SVG and PNG tables. It is a low-level drawing library without automatic chart-level statistics: the runner computes 30 equal-width histogram bins and passes the counts to plotters' `Histogram` element, while `Quartiles::new` / `Boxplot` compute the box-plot summary from the raw values; all of this is inside the timed scope. Its PNG output is encoded from an 800x600 RGB buffer with the `png` crate at default settings.

## Results

Results are shown as a winner summary followed by detailed timings grouped by output format. Values in the detailed tables are milliseconds (ms); `ERR` means the library itself returned an error. Plotters has no PDF or wgpu backend, so it appears only in the SVG and PNG tables.

### Winner summary

A condition is one output format combined with one chart type (wgpu is collapsed into one row because only charton provides it). A ✅ marks the library that was fastest at the most data sizes within that condition, with ties sharing the mark; a library can therefore win individual data sizes without winning a condition. "Case wins" counts the individual format x chart x size cases won across the 120 cases. Ties are counted for both libraries, so the totals sum to 122: two cases are ties (SVG line at 1,000 points, charton and kuva both 0.14 ms; SVG box plot at 100 points, kuva and charts-rs both 0.02 ms).

| Condition | charton | plotters | kuva | charts-rs | ggplot-rs | matplotlib |
|---|:-:|:-:|:-:|:-:|:-:|:-:|
| SVG scatter (circle) | ✅ |  |  |  |  |  |
| SVG scatter (triangle) | ✅ |  |  |  |  |  |
| SVG line | ✅ |  |  |  |  |  |
| SVG histogram |  | ✅ |  |  |  |  |
| SVG box plot |  | ✅ |  |  |  |  |
| PNG scatter (circle) |  | ✅ |  |  |  |  |
| PNG scatter (triangle) | ✅ |  |  |  |  |  |
| PNG line |  | ✅ |  |  |  |  |
| PNG histogram |  | ✅ |  |  |  |  |
| PNG box plot |  | ✅ |  |  |  |  |
| PDF scatter (circle) | ✅ |  |  |  |  |  |
| PDF scatter (triangle) | ✅ |  |  |  |  |  |
| PDF line | ✅ |  |  |  |  | ✅ |
| PDF histogram | ✅ |  |  |  |  |  |
| PDF box plot |  |  |  | ✅ |  |  |
| wgpu (all) | ✅ |  |  |  |  |  |
| Case wins (ties shared; total 122) | 72 | 31 | 6 | 6 | 4 | 3 |

### SVG

#### Scatter (circle)

| Library | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| charton | 0.07 | 0.16 | 0.84 | 8.44 | 35.9 | 75.5 |
| plotters | 0.22 | 0.62 | 4.96 | 50.4 | 249 | 495 |
| kuva | 0.03 | 0.17 | 1.43 | 14.4 | 78.7 | 160 |
| charts-rs | 0.13 | 0.84 | 9.01 | 84.8 | 427 | 873 |
| ggplot-rs | 0.23 | 1.62 | 14.7 | 148 | 721 | 1441 |
| matplotlib | 23.3 | 34.2 | 131 | 1108 | 5451 | 10984 |

#### Scatter (triangle)

| Library | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| charton | 0.08 | 0.20 | 1.45 | 12.8 | 62.4 | 129 |
| plotters | 0.24 | 0.69 | 5.65 | 56.1 | 284 | 576 |
| kuva | 0.09 | 0.67 | 5.95 | 60.1 | 303 | 609 |
| charts-rs | 0.13 | 0.92 | 9.86 | 94.0 | 483 | 960 |
| ggplot-rs | 0.24 | 1.68 | 15.5 | 151 | 770 | 1527 |
| matplotlib | 22.6 | 32.7 | 131 | 1115 | 5452 | 11018 |

#### Line

| Library | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| charton | 0.05 | 0.14 | 0.74 | 6.22 | 28.4 | 56.5 |
| plotters | 0.15 | 0.20 | 0.79 | 6.51 | 29.5 | 58.8 |
| kuva | 0.03 | 0.14 | 1.02 | 10.1 | 49.9 | 100 |
| charts-rs | 0.05 | 0.34 | 4.46 | 27.2 | 124 | 245 |
| ggplot-rs | 0.15 | 0.82 | 7.23 | 68.0 | 344 | 674 |
| matplotlib | 25.1 | 25.5 | 28.3 | 36.3 | 66.3 | 108 |

#### Histogram

| Library | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| charton | 0.05 | 0.07 | 0.15 | 0.80 | 4.10 | 7.05 |
| plotters | 0.07 | 0.10 | 0.12 | 0.38 | 1.56 | 3.00 |
| kuva | 0.02 | 0.03 | 0.18 | 1.12 | 6.23 | 13.3 |
| charts-rs | 0.06 | 0.08 | 0.21 | 1.21 | 5.89 | 11.0 |
| ggplot-rs | 0.19 | 0.33 | 1.38 | 11.6 | 56.8 | 114 |
| matplotlib | 35.6 | 34.1 | 35.5 | 35.7 | 38.0 | 44.9 |

#### Box plot

| Library | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| charton | 0.06 | 0.20 | 1.52 | 13.1 | 68.5 | 139 |
| plotters | 0.07 | 0.10 | 0.25 | 1.85 | 10.9 | 21.0 |
| kuva | 0.02 | 0.05 | 0.52 | 5.11 | 27.1 | 56.6 |
| charts-rs | 0.02 | 0.04 | 0.27 | 2.90 | 15.9 | 32.7 |
| ggplot-rs | 0.13 | 0.68 | 5.38 | 51.0 | 259 | 523 |
| matplotlib | 20.3 | 16.1 | 16.6 | 19.2 | 30.2 | 42.1 |

### PNG

#### Scatter (circle)

| Library | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| charton | 5.84 | 8.88 | 30.0 | 24.2 | 94.1 | 178 |
| plotters | 2.02 | 2.47 | 4.88 | 17.4 | 78.6 | 157 |
| kuva | 4.46 | 7.28 | 28.5 | 24.9 | 108 | 211 |
| charts-rs | 3.05 | 11.7 | 88.4 | 863 | 4275 | ERR |
| ggplot-rs | 1.39 | 2.60 | 13.4 | 109 | 532 | 1060 |
| matplotlib | 28.5 | 34.1 | 48.0 | 195 | 846 | 1702 |

#### Scatter (triangle)

| Library | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| charton | 5.81 | 9.09 | 31.3 | 25.4 | 102 | 193 |
| plotters | 1.95 | 2.68 | 7.23 | 47.0 | 205 | 408 |
| kuva | 5.26 | 9.85 | 41.6 | 154 | 766 | 1483 |
| charts-rs | 2.55 | 8.90 | 59.7 | 581 | 2853 | ERR |
| ggplot-rs | 1.33 | 2.89 | 16.9 | 146 | 724 | 1436 |
| matplotlib | 27.8 | 32.2 | 49.2 | 175 | 755 | 1527 |

#### Line

| Library | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| charton | 6.34 | 6.58 | 7.92 | 18.6 | 63.2 | 180 |
| plotters | 2.11 | 2.16 | 2.96 | 5.60 | 20.9 | 35.0 |
| kuva | 5.12 | 5.33 | 6.17 | 15.9 | 59.8 | 120 |
| charts-rs | 3.23 | 10.9 | 86.1 | 773 | 3711 | ERR |
| ggplot-rs | 1.28 | 1.54 | 3.62 | 24.1 | 112 | 223 |
| matplotlib | 31.2 | 31.4 | 35.3 | 47.1 | 75.9 | 113 |

#### Histogram

| Library | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| charton | 5.38 | 5.70 | 5.98 | 6.33 | 9.20 | 12.7 |
| plotters | 0.86 | 0.95 | 1.06 | 1.31 | 2.61 | 4.23 |
| kuva | 3.97 | 4.04 | 4.22 | 5.26 | 10.1 | 16.3 |
| charts-rs | 2.38 | 2.76 | 3.11 | 3.74 | 8.81 | 13.7 |
| ggplot-rs | 1.51 | 1.41 | 2.41 | 12.6 | 57.6 | 118 |
| matplotlib | 37.9 | 35.9 | 36.1 | 37.9 | 42.8 | 48.9 |

#### Box plot

| Library | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| charton | 4.56 | 4.60 | 5.99 | 18.7 | 73.1 | 138 |
| plotters | 0.75 | 0.71 | 0.98 | 2.64 | 11.0 | 22.3 |
| kuva | 3.91 | 3.84 | 4.26 | 8.65 | 30.6 | 60.2 |
| charts-rs | 1.44 | 1.38 | 1.68 | 4.23 | 17.3 | 35.5 |
| ggplot-rs | 1.33 | 1.66 | 6.27 | 52.7 | 269 | 523 |
| matplotlib | 23.6 | 19.5 | 20.3 | 22.5 | 30.6 | 44.5 |

### PDF

Plotters has no PDF backend and is therefore not listed in this section.

#### Scatter (circle)

| Library | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| charton | 0.90 | 8.98 | 91.0 | 912 | 4526 | 9050 |
| kuva | 29.4 | 38.8 | 143 | 1172 | 5734 | ERR |
| charts-rs | 2.54 | 14.3 | 132 | 1317 | 6543 | ERR |
| ggplot-rs | 1.95 | 11.8 | 110 | 1081 | 5372 | 10756 |
| matplotlib | 30.6 | 39.2 | 123 | 954 | 4757 | 9455 |

#### Scatter (triangle)

| Library | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| charton | 0.50 | 3.36 | 37.5 | 372 | 1847 | 3684 |
| kuva | 29.3 | 34.1 | 83.1 | 575 | 2792 | ERR |
| charts-rs | 1.69 | 6.16 | 51.5 | 516 | 2586 | ERR |
| ggplot-rs | 1.62 | 5.46 | 46.0 | 445 | 2197 | 4392 |
| matplotlib | 30.2 | 36.4 | 122 | 958 | 4699 | 9365 |

#### Line

| Library | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| charton | 0.39 | 1.05 | 10.9 | 120 | 563 | 1090 |
| kuva | 28.8 | 29.1 | 40.5 | 150 | 556 | 1065 |
| charts-rs | 2.62 | 15.9 | 163 | 1289 | 4424 | ERR |
| ggplot-rs | 1.40 | 2.13 | 13.9 | 137 | 644 | 1264 |
| matplotlib | 30.9 | 32.1 | 41.5 | 57.1 | 86.3 | 122 |

#### Histogram

| Library | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| charton | 0.39 | 0.40 | 0.44 | 1.28 | 3.90 | 7.48 |
| kuva | 28.0 | 28.4 | 29.4 | 29.4 | 35.6 | 44.6 |
| charts-rs | 1.42 | 1.52 | 1.71 | 2.38 | 7.16 | 13.5 |
| ggplot-rs | 1.31 | 1.53 | 2.46 | 12.8 | 58.5 | 116 |
| matplotlib | 41.7 | 39.8 | 41.1 | 41.8 | 44.5 | 49.7 |

#### Box plot

| Library | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| charton | 0.34 | 0.43 | 1.82 | 14.8 | 70.1 | 141 |
| kuva | 28.8 | 29.0 | 29.9 | 34.4 | 57.3 | 86.4 |
| charts-rs | 1.12 | 1.20 | 1.43 | 4.08 | 16.9 | 33.9 |
| ggplot-rs | 1.24 | 1.68 | 6.77 | 51.6 | 263 | 534 |
| matplotlib | 26.5 | 22.7 | 24.6 | 26.6 | 35.9 | 51.5 |

### wgpu

Only charton provides a wgpu backend; the table shows its warm `render -> RGBA` readback time (800x600x4 bytes, excluding device/pipeline initialization). The other libraries, including plotters, have no wgpu backend.

| Chart | 100 (ms) | 1,000 (ms) | 10,000 (ms) | 100,000 (ms) | 500,000 (ms) | 1,000,000 (ms) |
|---|---:|---:|---:|---:|---:|---:|
| scatter (circle) | 2.75 | 2.72 | 3.52 | 12.2 | 37.4 | 54.6 |
| scatter (triangle) | 2.59 | 2.87 | 4.04 | 17.9 | 39.9 | 66.9 |
| line | 2.53 | 2.53 | 3.28 | 20.5 | 36.2 | 58.4 |
| histogram | 2.87 | 3.13 | 3.04 | 3.52 | 6.17 | 9.92 |
| box plot | 2.56 | 2.81 | 3.49 | 16.6 | 69.3 | 137 |

> **Failed cases (8)**: all at 1,000,000 points, where SVG parsing hit the node limit:
>
> - kuva / pdf: scatter (circle, triangle) -> `SVG data parsing failed cause nodes limit reached`
> - charts-rs / png and charts-rs / pdf: scatter (circle, triangle), line -> `SVG data parsing failed cause nodes limit reached`

### Key observations

- **Small data sizes**: at 100-1,000 points, SVG generation for charton, kuva, charts-rs and plotters is mostly within ~1 ms; charts-rs PDF is ~1-16 ms at 1,000 points, charton PDF up to ~9 ms for scatter, and kuva PDF has a fixed conversion overhead of about 29-40 ms; matplotlib has a fixed per-figure overhead of about 20-42 ms. PNG times at these sizes are roughly 0.7-12 ms for plotters, ggplot-rs, charts-rs, kuva and charton, and about 20-40 ms for matplotlib.
- **SVG**: for 1,000,000-point circle scatter plots, charton is fastest (~75.5 ms), kuva ~160 ms, plotters ~495 ms, charts-rs ~873 ms, ggplot-rs ~1.44 s, matplotlib ~11.0 s. Line charts are generally faster; at 1,000,000 points charton is ~57 ms, plotters ~59 ms, kuva ~100 ms and matplotlib ~108 ms.
- **PNG**: plotters is fastest for histogram and box plot at every size (1,000,000 points: ~4.2 ms and ~22 ms), for circle scatter from 1,000 points upward (~157 ms at 1,000,000), and for line from 10,000 points upward (~35 ms at 1,000,000); charton is fastest for 1,000,000-point triangle scatter (~193 ms), while ggplot-rs is fastest at 100 points for scatter and at up to 1,000 points for line. charts-rs is slower through its resvg conversion (~4.3 s at 500,000 points, and hits the node limit error at 1,000,000 points for scatter and line); matplotlib has a fixed overhead of roughly 30-40 ms at small sizes and reaches ~1.5-1.7 s for 1,000,000-point scatter plots.
- **PDF** (plotters has no PDF backend): charton's line, histogram and box plot at 1,000,000 points take ~1.09 s, ~7.5 ms and ~141 ms respectively, while its circle scatter PDF takes ~9.05 s (triangle scatter ~3.68 s); ggplot-rs at 1,000,000 points takes ~10.8 s for circle scatter (~4.4 s triangle) and ~1.26 s for line; charts-rs takes ~2.6-6.5 s at 500,000 points and errors at 1,000,000 points for scatter/line; kuva's PDF has a fixed overhead starting at ~29 ms and errors for 1,000,000-point scatter; matplotlib's 1,000,000-point circle scatter takes ~9.46 s.
- **Histogram and box plot**: at 1,000,000 points, plotters is fastest in both SVG and PNG (histogram ~3.0 ms SVG / ~4.2 ms PNG; box plot ~21 ms SVG / ~22 ms PNG); charton, kuva and charts-rs are otherwise mostly in the 7-90 ms range for SVG/PNG/PDF (charton box PDF ~141 ms; charts-rs PDF box plot ~33.9 ms is the fastest PDF box plot); ggplot-rs grows clearly with data size, ~114 ms for histogram and ~523 ms for box plot; matplotlib stays roughly stable at 42-52 ms.
- **wgpu (charton only)**: ~2.5-4 ms at small sizes; at 1,000,000 points, scatter/line are ~55-67 ms, histogram ~9.9 ms, box plot ~137 ms (including statistics and grouping construction).
- **Output size reference**: for 1,000,000-point circle scatter plots, SVG sizes are charton 42.7 MB, kuva 57.8 MB, charts-rs 80.9 MB, ggplot-rs 91.9 MB, plotters 91.9 MB and matplotlib 106.7 MB; PNG is about 11-18 KB for charton, kuva, ggplot-rs and matplotlib, while plotters is ~109 KB; charton wgpu RGBA is a fixed 1.92 MB. For PDF, charton is ~69.6 MB, ggplot-rs ~79.6 MB and matplotlib ~16.0 MB (plotters has no PDF backend).

## Reproducing

1. Create the directories and files from the appendix below.
2. Build each Rust runner separately (to avoid feature unification across crates affecting dependencies):

   ```sh
   cd benchmarks
   for p in charton-bench kuva-bench charts-rs-bench ggplot-rs-bench plotters-bench; do
     cargo build --release -p "$p"
   done
   ```

3. Run the orchestration script; results are written line by line to `results.jsonl`:

   ```sh
   python run.py
   ```

   A single data size can be passed for a quick check, for example `python run.py 10000`. Delete `results.jsonl` first for a clean rerun. The runner commands use Windows `.exe` paths; on other platforms drop the `.exe` suffix.

## Appendix: complete code

Directory layout (create before running; only the code in this section needs to be kept after benchmarking):

```text
benchmarks/
  Cargo.toml
  charton-bench/Cargo.toml
  charton-bench/src/main.rs
  kuva-bench/Cargo.toml
  kuva-bench/src/main.rs
  charts-rs-bench/Cargo.toml
  charts-rs-bench/src/main.rs
  ggplot-rs-bench/Cargo.toml
  ggplot-rs-bench/src/main.rs
  plotters-bench/Cargo.toml
  plotters-bench/src/main.rs
  mpl_bench.py
  run.py
```

### Workspace and dependency configuration

`benchmarks/Cargo.toml`

```toml
[workspace]
members = ["charton-bench", "kuva-bench", "charts-rs-bench", "ggplot-rs-bench", "plotters-bench"]
resolver = "2"

[profile.release]
opt-level = 3
```

`benchmarks/charton-bench/Cargo.toml`

```toml
[package]
name = "charton-bench"
version = "0.1.0"
edition = "2021"

[dependencies]
charton = { version = "=0.10.1", features = ["png", "pdf", "wgpu"] }
```

`benchmarks/kuva-bench/Cargo.toml`

```toml
[package]
name = "kuva-bench"
version = "0.1.0"
edition = "2021"

[dependencies]
kuva = { version = "=0.6.0", features = ["png", "pdf", "embed_font"] }
```

`benchmarks/charts-rs-bench/Cargo.toml`

```toml
[package]
name = "charts-rs-bench"
version = "0.1.0"
edition = "2021"

[dependencies]
charts-rs = { version = "=2.9.0", features = ["png", "pdf"] }
```

`benchmarks/ggplot-rs-bench/Cargo.toml`

```toml
[package]
name = "ggplot-rs-bench"
version = "0.1.0"
edition = "2021"

[dependencies]
ggplot-rs = { version = "=0.78.1", features = ["png", "pdf"] }
```

`benchmarks/plotters-bench/Cargo.toml`

```toml
[package]
name = "plotters-bench"
version = "0.1.0"
edition = "2021"

[dependencies]
plotters = "=0.3.7"
png = "0.17"
```

### Benchmark runners

`benchmarks/charton-bench/src/main.rs`

```rust
use charton::prelude::*;
use std::hint::black_box;
use std::time::Instant;

fn hash(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e3779b97f4a7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}
fn u01(i: u64) -> f64 { ((hash(i) >> 11) as f64) / ((1u64 << 53) as f64) }
fn gen_xy(n: usize) -> (Vec<f64>, Vec<f64>) {
    let xs = (0..n).map(|i| u01((i as u64) * 2) * 100.0).collect();
    let ys = (0..n).map(|i| u01((i as u64) * 2 + 1) * 100.0).collect();
    (xs, ys)
}
fn gen_line(n: usize) -> (Vec<f64>, Vec<f64>) {
    let mut xs = Vec::with_capacity(n); let mut ys = Vec::with_capacity(n);
    for i in 0..n {
        let x = i as f64 * 100.0 / (n.max(2) - 1) as f64;
        let y = 10.0 * (x * 0.1).sin() + 0.1 * (u01((i as u64) * 2 + 7) - 0.5);
        xs.push(x); ys.push(y);
    }
    (xs, ys)
}
fn gen_dist(n: usize) -> Vec<f64> {
    (0..n).map(|i| {
        let i = i as u64 * 3;
        let s = u01(i) + u01(i + 1) + u01(i + 2);
        50.0 + 15.0 * (s - 1.5)
    }).collect()
}

enum Data { XY(Vec<f64>, Vec<f64>), Line(Vec<f64>, Vec<f64>), Dist(Vec<f64>), Group(Vec<String>, Vec<f64>) }

fn load(chart: &str, n: usize) -> Data {
    match chart {
        "scatter_circle" | "scatter_triangle" => { let (x, y) = gen_xy(n); Data::XY(x, y) }
        "line" => { let (x, y) = gen_line(n); Data::Line(x, y) }
        "hist" => Data::Dist(gen_dist(n)),
        "box" => Data::Group(vec!["all".to_string(); n], gen_dist(n)),
        _ => panic!("unknown chart {chart}"),
    }
}

fn build(chart: &str, data: &Data) -> Result<LayeredChart, String> {
    match (chart, data) {
        ("scatter_circle", Data::XY(xs, ys)) | ("scatter_triangle", Data::XY(xs, ys)) => {
            let ds = Dataset::new().with_column("x", xs.clone()).unwrap().with_column("y", ys.clone()).unwrap();
            let c = Chart::build(&ds).unwrap().mark_point().unwrap();
            let c = if chart == "scatter_triangle" {
                c.configure_point(|p| p.with_shape(PointShape::Triangle))
            } else { c };
            Ok(c.encode((alt::x("x"), alt::y("y"))).unwrap().with_size(800, 600))
        }
        ("line", Data::Line(xs, ys)) => {
            let ds = Dataset::new().with_column("x", xs.clone()).unwrap().with_column("y", ys.clone()).unwrap();
            Ok(Chart::build(&ds).unwrap().mark_line().unwrap()
                .encode((alt::x("x"), alt::y("y"))).unwrap().with_size(800, 600))
        }
        ("hist", Data::Dist(vals)) => {
            let ds = Dataset::new().with_column("x", vals.clone()).unwrap();
            Ok(Chart::build(&ds).unwrap().mark_hist().unwrap()
                .encode((alt::x("x").with_bins(30), alt::y("count"))).unwrap().with_size(800, 600))
        }
        ("box", Data::Group(g, vals)) => {
            let ds = Dataset::new().with_column("g", g.clone()).unwrap().with_column("v", vals.clone()).unwrap();
            Ok(Chart::build(&ds).unwrap().mark_boxplot().unwrap()
                .encode((alt::x("g"), alt::y("v"))).unwrap().with_size(800, 600))
        }
        _ => Err("data mismatch".into()),
    }
}

fn do_render(chart: &str, data: &Data, fmt: &str, renderer: &mut Option<charton::render::WgpuRenderer>) -> Result<Vec<u8>, String> {
    if fmt == "wgpu" {
        let r = renderer.as_mut().unwrap();
        let c = build(chart, data)?;
        return r.render(&c, 800, 600, 1.0).map_err(|e| e.to_string());
    }
    let c = build(chart, data)?;
    match fmt {
        "svg" => c.to_svg().map(|s| s.into_bytes()).map_err(|e| e.to_string()),
        "png" => c.to_png().map_err(|e| e.to_string()),
        "pdf" => c.to_pdf().map_err(|e| e.to_string()),
        _ => Err(format!("unknown format {fmt}")),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 { eprintln!("usage: charton-bench <chart> <n> <fmt>"); std::process::exit(2); }
    let chart = &args[1];
    let n: usize = args[2].parse().unwrap();
    let fmt = &args[3];
    let data = load(chart, n);
    let mut renderer = if fmt == "wgpu" { Some(charton::render::WgpuRenderer::new()) } else { None };
    if let Err(e) = do_render(chart, &data, fmt, &mut renderer) {
        println!("ERR\t{}", e.replace(['\t','\n'], " ")); std::process::exit(1);
    }
    let t = Instant::now();
    match do_render(chart, &data, fmt, &mut renderer) {
        Ok(bytes) => {
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            black_box(&bytes);
            println!("RESULT\t{:.3}\t{}", ms, bytes.len());
        }
        Err(e) => { println!("ERR\t{}", e.replace(['\t','\n'], " ")); std::process::exit(1); }
    }
}
```

`benchmarks/kuva-bench/src/main.rs`

```rust
use kuva::prelude::*;
use kuva::plot::scatter::MarkerShape;
use std::hint::black_box;
use std::time::Instant;

fn hash(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e3779b97f4a7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}
fn u01(i: u64) -> f64 { ((hash(i) >> 11) as f64) / ((1u64 << 53) as f64) }
fn gen_xy(n: usize) -> Vec<(f64, f64)> {
    (0..n).map(|i| (u01((i as u64) * 2) * 100.0, u01((i as u64) * 2 + 1) * 100.0)).collect()
}
fn gen_line(n: usize) -> Vec<(f64, f64)> {
    (0..n).map(|i| {
        let x = i as f64 * 100.0 / (n.max(2) - 1) as f64;
        let y = 10.0 * (x * 0.1).sin() + 0.1 * (u01((i as u64) * 2 + 7) - 0.5);
        (x, y)
    }).collect()
}
fn gen_dist(n: usize) -> Vec<f64> {
    (0..n).map(|i| {
        let i = i as u64 * 3;
        let s = u01(i) + u01(i + 1) + u01(i + 2);
        50.0 + 15.0 * (s - 1.5)
    }).collect()
}

enum Data { Points(Vec<(f64, f64)>), Dist(Vec<f64>) }
fn load(chart: &str, n: usize) -> Data {
    match chart {
        "scatter_circle" | "scatter_triangle" => Data::Points(gen_xy(n)),
        "line" => Data::Points(gen_line(n)),
        _ => Data::Dist(gen_dist(n)),
    }
}
fn build_plots(chart: &str, data: &Data) -> Result<Vec<Plot>, String> {
    match (chart, data) {
        ("scatter_circle", Data::Points(d)) | ("scatter_triangle", Data::Points(d)) => {
            let mut p = ScatterPlot::new().with_data(d.clone());
            if chart == "scatter_triangle" { p = p.with_marker(MarkerShape::Triangle); }
            Ok(vec![p.into()])
        }
        ("line", Data::Points(d)) => Ok(vec![LinePlot::new().with_data(d.clone()).into()]),
        ("hist", Data::Dist(d)) => Ok(vec![Histogram::new().with_data(d.clone()).with_bins(30).into()]),
        ("box", Data::Dist(d)) => Ok(vec![BoxPlot::new().with_group("all", d.clone()).into()]),
        _ => Err("data mismatch".into()),
    }
}
fn do_render(chart: &str, data: &Data, fmt: &str) -> Result<Vec<u8>, String> {
    let plots = build_plots(chart, data)?;
    let layout = Layout::auto_from_plots(&plots).with_width(800.0).with_height(600.0);
    match fmt {
        "svg" => Ok(kuva::render_to_svg(plots, layout).into_bytes()),
        "png" => kuva::render_to_png(plots, layout, 1.0),
        "pdf" => kuva::render_to_pdf(plots, layout),
        _ => Err(format!("unknown format {fmt}")),
    }
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 { eprintln!("usage: kuva-bench <chart> <n> <fmt>"); std::process::exit(2); }
    let chart = &args[1];
    let n: usize = args[2].parse().unwrap();
    let fmt = &args[3];
    let data = load(chart, n);
    if let Err(e) = do_render(chart, &data, fmt) {
        println!("ERR\t{}", e.replace(['\t','\n'], " ")); std::process::exit(1);
    }
    let t = Instant::now();
    match do_render(chart, &data, fmt) {
        Ok(bytes) => {
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            black_box(&bytes);
            println!("RESULT\t{:.3}\t{}", ms, bytes.len());
        }
        Err(e) => { println!("ERR\t{}", e.replace(['\t','\n'], " ")); std::process::exit(1); }
    }
}
```

`benchmarks/charts-rs-bench/src/main.rs`

```rust
use charts_rs::*;
use std::hint::black_box;
use std::time::Instant;

fn hash(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e3779b97f4a7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}
fn u01(i: u64) -> f64 { ((hash(i) >> 11) as f64) / ((1u64 << 53) as f64) }
fn gen_xy(n: usize) -> Vec<(f64, f64)> {
    (0..n).map(|i| (u01((i as u64) * 2) * 100.0, u01((i as u64) * 2 + 1) * 100.0)).collect()
}
fn gen_line(n: usize) -> Vec<f64> {
    (0..n).map(|i| {
        let x = i as f64 * 100.0 / (n.max(2) - 1) as f64;
        10.0 * (x * 0.1).sin() + 0.1 * (u01((i as u64) * 2 + 7) - 0.5)
    }).collect()
}
fn gen_dist(n: usize) -> Vec<f64> {
    (0..n).map(|i| {
        let i = i as u64 * 3;
        let s = u01(i) + u01(i + 1) + u01(i + 2);
        50.0 + 15.0 * (s - 1.5)
    }).collect()
}
fn quantile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() { return 0.0; }
    let pos = p * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    if lo == hi { sorted[lo] } else { sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo as f64) }
}
enum Data { Scatter(Vec<(f64, f64)>), Line(Vec<f64>), Dist(Vec<f64>) }
fn load(chart: &str, n: usize) -> Data {
    match chart {
        "scatter_circle" | "scatter_triangle" => Data::Scatter(gen_xy(n)),
        "line" => Data::Line(gen_line(n)),
        _ => Data::Dist(gen_dist(n)),
    }
}
enum ChartKind { Scatter(ScatterChart), Line(LineChart), Hist(HistogramChart), Box(BoxPlotChart) }
fn run(chart: &str, data: &Data, fmt: &str) -> Result<Vec<u8>, String> {
    let mut c = match (chart, data) {
        ("scatter_circle", Data::Scatter(d)) | ("scatter_triangle", Data::Scatter(d)) => {
            let flat: Vec<f32> = d.iter().flat_map(|(x, y)| [*x as f32, *y as f32]).collect();
            let mut sc = ScatterChart::new(vec![Series::new("s".to_string(), flat)]);
            if chart == "scatter_triangle" { sc.series_symbols = vec![Symbol::Triangle(0.0, None)]; }
            sc.width = 800.0; sc.height = 600.0;
            ChartKind::Scatter(sc)
        }
        ("line", Data::Line(ys)) => {
            let data_f: Vec<f32> = ys.iter().map(|v| *v as f32).collect();
            let labels: Vec<String> = (0..ys.len()).map(|i| {
                let x = i as f64 * 100.0 / (ys.len().max(2) - 1) as f64;
                format!("{x:.2}")
            }).collect();
            let mut lc = LineChart::new(vec![Series::new("s".to_string(), data_f)], labels);
            lc.width = 800.0; lc.height = 600.0;
            ChartKind::Line(lc)
        }
        ("hist", Data::Dist(vals)) => {
            let vals: Vec<f32> = vals.iter().map(|v| *v as f32).collect();
            let mut hc = HistogramChart::new(vec![Series::new("s".to_string(), vals)]);
            hc.bin_count = 30; hc.width = 800.0; hc.height = 600.0;
            ChartKind::Hist(hc)
        }
        ("box", Data::Dist(vals)) => {
            let mut sorted = vals.clone();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let min = sorted[0] as f32;
            let q1 = quantile(&sorted, 0.25) as f32;
            let med = quantile(&sorted, 0.5) as f32;
            let q3 = quantile(&sorted, 0.75) as f32;
            let max = sorted[sorted.len() - 1] as f32;
            let series = BoxPlotSeries { name: "s".to_string(), data: vec![[min, q1, med, q3, max]], index: None };
            let mut bc = BoxPlotChart::new(vec![series], vec!["all".to_string()]);
            bc.width = 800.0; bc.height = 600.0;
            ChartKind::Box(bc)
        }
        _ => return Err("data mismatch".into()),
    };
    let svg = match &c {
        ChartKind::Scatter(ch) => ch.svg().map_err(|e| e.to_string())?,
        ChartKind::Line(ch) => ch.svg().map_err(|e| e.to_string())?,
        ChartKind::Hist(ch) => ch.svg().map_err(|e| e.to_string())?,
        ChartKind::Box(ch) => ch.svg().map_err(|e| e.to_string())?,
    };
    black_box(&mut c);
    match fmt {
        "svg" => Ok(svg.into_bytes()),
        "png" => svg_to_png(&svg).map_err(|e| e.to_string()),
        "pdf" => svg_to_pdf(&svg).map_err(|e| e.to_string()),
        _ => Err(format!("unknown format {fmt}")),
    }
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 { eprintln!("usage: charts-rs-bench <chart> <n> <fmt>"); std::process::exit(2); }
    let chart = &args[1];
    let n: usize = args[2].parse().unwrap();
    let fmt = &args[3];
    let data = load(chart, n);
    if let Err(e) = run(chart, &data, fmt) {
        println!("ERR\t{}", e.replace(['\t','\n'], " ")); std::process::exit(1);
    }
    let t = Instant::now();
    match run(chart, &data, fmt) {
        Ok(bytes) => {
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            black_box(&bytes);
            println!("RESULT\t{:.3}\t{}", ms, bytes.len());
        }
        Err(e) => { println!("ERR\t{}", e.replace(['\t','\n'], " ")); std::process::exit(1); }
    }
}
```

`benchmarks/ggplot-rs-bench/src/main.rs`

```rust
use ggplot_rs::prelude::*;
use std::hint::black_box;
use std::time::Instant;

fn hash(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e3779b97f4a7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}
fn u01(i: u64) -> f64 { ((hash(i) >> 11) as f64) / ((1u64 << 53) as f64) }
fn gen_xy(n: usize) -> (Vec<f64>, Vec<f64>) {
    let xs = (0..n).map(|i| u01((i as u64) * 2) * 100.0).collect();
    let ys = (0..n).map(|i| u01((i as u64) * 2 + 1) * 100.0).collect();
    (xs, ys)
}
fn gen_line(n: usize) -> (Vec<f64>, Vec<f64>) {
    let mut xs = Vec::with_capacity(n); let mut ys = Vec::with_capacity(n);
    for i in 0..n {
        let x = i as f64 * 100.0 / (n.max(2) - 1) as f64;
        let y = 10.0 * (x * 0.1).sin() + 0.1 * (u01((i as u64) * 2 + 7) - 0.5);
        xs.push(x); ys.push(y);
    }
    (xs, ys)
}
fn gen_dist(n: usize) -> Vec<f64> {
    (0..n).map(|i| {
        let i = i as u64 * 3;
        let s = u01(i) + u01(i + 1) + u01(i + 2);
        50.0 + 15.0 * (s - 1.5)
    }).collect()
}
enum Data { XY(Vec<f64>, Vec<f64>), Dist(Vec<f64>) }
fn load(chart: &str, n: usize) -> Data {
    match chart {
        "scatter_circle" | "scatter_triangle" => { let (x, y) = gen_xy(n); Data::XY(x, y) }
        "line" => { let (x, y) = gen_line(n); Data::XY(x, y) }
        _ => Data::Dist(gen_dist(n)),
    }
}
fn run(chart: &str, data: &Data, fmt: &str) -> Result<Vec<u8>, String> {
    let gg = match (chart, data) {
        ("scatter_circle", Data::XY(xs, ys)) => {
            let df = ggplot_rs::prelude::polars::df! { "x" => xs.clone(), "y" => ys.clone() }.map_err(|e| e.to_string())?;
            GGPlot::new(df).aes(Aes::new().x("x").y("y")).geom_point()
        }
        ("scatter_triangle", Data::XY(xs, ys)) => {
            let shapes = vec![17.0_f64; xs.len()];
            let df = ggplot_rs::prelude::polars::df! { "x" => xs.clone(), "y" => ys.clone(), "shape" => shapes }.map_err(|e| e.to_string())?;
            GGPlot::new(df).aes(Aes::new().x("x").y("y").shape("shape")).scale_shape_identity().geom_point()
        }
        ("line", Data::XY(xs, ys)) => {
            let df = ggplot_rs::prelude::polars::df! { "x" => xs.clone(), "y" => ys.clone() }.map_err(|e| e.to_string())?;
            GGPlot::new(df).aes(Aes::new().x("x").y("y")).geom_line()
        }
        ("hist", Data::Dist(v)) => {
            let df = ggplot_rs::prelude::polars::df! { "v" => v.clone() }.map_err(|e| e.to_string())?;
            GGPlot::new(df).aes(Aes::new().x("v")).geom_histogram_with(GeomHistogram { bins: 30, ..Default::default() })
        }
        ("box", Data::Dist(v)) => {
            let groups: Vec<&str> = vec!["all"; v.len()];
            let df = ggplot_rs::prelude::polars::df! { "g" => groups, "v" => v.clone() }.map_err(|e| e.to_string())?;
            GGPlot::new(df).aes(Aes::new().x("g").y("v")).geom_boxplot()
        }
        _ => return Err("data mismatch".into()),
    };
    match fmt {
        "svg" => gg.render_svg_with_size(800, 600).map(|s| s.into_bytes()).map_err(|e| e.to_string()),
        "png" => gg.render_png_with_size(800, 600).map_err(|e| e.to_string()),
        "pdf" => gg.render_pdf_with_size(800, 600).map_err(|e| e.to_string()),
        _ => Err(format!("unknown format {fmt}")),
    }
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 { eprintln!("usage: ggplot-rs-bench <chart> <n> <fmt>"); std::process::exit(2); }
    let chart = &args[1];
    let n: usize = args[2].parse().unwrap();
    let fmt = &args[3];
    let data = load(chart, n);
    if let Err(e) = run(chart, &data, fmt) {
        println!("ERR\t{}", e.replace(['\t','\n'], " ")); std::process::exit(1);
    }
    let t = Instant::now();
    match run(chart, &data, fmt) {
        Ok(bytes) => {
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            black_box(&bytes);
            println!("RESULT\t{:.3}\t{}", ms, bytes.len());
        }
        Err(e) => { println!("ERR\t{}", e.replace(['\t','\n'], " ")); std::process::exit(1); }
    }
}
```

`benchmarks/plotters-bench/src/main.rs`

```rust
use plotters::prelude::*;
use std::hint::black_box;
use std::time::Instant;

const W: u32 = 800;
const H: u32 = 600;

fn hash(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e3779b97f4a7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}
fn u01(i: u64) -> f64 { ((hash(i) >> 11) as f64) / ((1u64 << 53) as f64) }
fn gen_xy(n: usize) -> Vec<(f64, f64)> {
    (0..n).map(|i| (u01((i as u64) * 2) * 100.0, u01((i as u64) * 2 + 1) * 100.0)).collect()
}
fn gen_line(n: usize) -> Vec<(f64, f64)> {
    (0..n).map(|i| {
        let x = i as f64 * 100.0 / (n.max(2) - 1) as f64;
        let y = 10.0 * (x * 0.1).sin() + 0.1 * (u01((i as u64) * 2 + 7) - 0.5);
        (x, y)
    }).collect()
}
fn gen_dist(n: usize) -> Vec<f64> {
    (0..n).map(|i| {
        let i = i as u64 * 3;
        let s = u01(i) + u01(i + 1) + u01(i + 2);
        50.0 + 15.0 * (s - 1.5)
    }).collect()
}

enum Data { Points(Vec<(f64, f64)>), Dist(Vec<f64>) }
fn load(chart: &str, n: usize) -> Data {
    match chart {
        "scatter_circle" | "scatter_triangle" => Data::Points(gen_xy(n)),
        "line" => Data::Points(gen_line(n)),
        _ => Data::Dist(gen_dist(n)),
    }
}

fn bounds(points: &[(f64, f64)]) -> (f64, f64, f64, f64) {
    let mut xmin = f64::INFINITY; let mut xmax = f64::NEG_INFINITY;
    let mut ymin = f64::INFINITY; let mut ymax = f64::NEG_INFINITY;
    for &(x, y) in points {
        if x < xmin { xmin = x; } if x > xmax { xmax = x; }
        if y < ymin { ymin = y; } if y > ymax { ymax = y; }
    }
    (xmin, xmax, ymin, ymax)
}
fn pad_range(a: f64, b: f64) -> (f64, f64) {
    let pad = ((b - a) * 0.05).max(0.5);
    (a - pad, b + pad)
}

fn draw_chart<DB: DrawingBackend>(
    root: &DrawingArea<DB, plotters::coord::Shift>, chart: &str, data: &Data,
) -> Result<(), String> {
    root.fill(&WHITE).map_err(|e| e.to_string())?;
    match (chart, data) {
        ("scatter_circle", Data::Points(p)) | ("scatter_triangle", Data::Points(p)) => {
            let (x0, x1, y0, y1) = bounds(p);
            let (y0, y1) = pad_range(y0, y1);
            let (x0, x1) = pad_range(x0, x1);
            let mut c = ChartBuilder::on(root)
                .margin(5)
                .x_label_area_size(40)
                .y_label_area_size(40)
                .build_cartesian_2d(x0..x1, y0..y1)
                .map_err(|e| e.to_string())?;
            c.configure_mesh().draw().map_err(|e| e.to_string())?;
            if chart == "scatter_circle" {
                c.draw_series(p.iter().map(|&(x, y)| Circle::new((x, y), 2, BLUE.filled())))
                    .map_err(|e| e.to_string())?;
            } else {
                c.draw_series(p.iter().map(|&(x, y)| TriangleMarker::new((x, y), 2, BLUE.filled())))
                    .map_err(|e| e.to_string())?;
            }
        }
        ("line", Data::Points(p)) => {
            let (x0, x1, y0, y1) = bounds(p);
            let (y0, y1) = pad_range(y0, y1);
            let mut c = ChartBuilder::on(root)
                .margin(5)
                .x_label_area_size(40)
                .y_label_area_size(40)
                .build_cartesian_2d(x0..x1, y0..y1)
                .map_err(|e| e.to_string())?;
            c.configure_mesh().draw().map_err(|e| e.to_string())?;
            c.draw_series(LineSeries::new(p.iter().cloned(), BLUE.stroke_width(1)))
                .map_err(|e| e.to_string())?;
        }
        ("hist", Data::Dist(v)) => {
            let mut min = f64::INFINITY; let mut max = f64::NEG_INFINITY;
            for &x in v { if x < min { min = x; } if x > max { max = x; } }
            let span = (max - min).max(1e-9);
            let mut counts = vec![0u32; 30];
            for &x in v {
                let mut idx = (((x - min) / span) * 30.0).floor() as usize;
                if idx >= 30 { idx = 29; }
                counts[idx] += 1;
            }
            let max_count = counts.iter().copied().max().unwrap_or(1);
            let mut c = ChartBuilder::on(root)
                .margin(5)
                .x_label_area_size(40)
                .y_label_area_size(40)
                .build_cartesian_2d((0u32..30u32).into_segmented(), 0u32..max_count + 1)
                .map_err(|e| e.to_string())?;
            c.configure_mesh().disable_x_mesh().draw().map_err(|e| e.to_string())?;
            c.draw_series(
                Histogram::vertical(&c)
                    .style(BLUE.mix(0.5).filled())
                    .margin(0)
                    .data((0..30u32).map(|i| (i, counts[i as usize]))),
            ).map_err(|e| e.to_string())?;
        }
        ("box", Data::Dist(v)) => {
            let q = Quartiles::new(v);
            let vals = q.values();
            let ymin = vals.iter().cloned().fold(f32::INFINITY, f32::min);
            let ymax = vals.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
            let pad = ((ymax - ymin) * 0.05).max(0.5);
            let groups = ["all"];
            let mut c = ChartBuilder::on(root)
                .margin(5)
                .x_label_area_size(40)
                .y_label_area_size(40)
                .build_cartesian_2d(groups[..].into_segmented(), (ymin - pad)..(ymax + pad))
                .map_err(|e| e.to_string())?;
            c.configure_mesh().draw().map_err(|e| e.to_string())?;
            c.draw_series(vec![Boxplot::new_vertical(SegmentValue::CenterOf(&"all"), &q)])
                .map_err(|e| e.to_string())?;
        }
        _ => return Err("data mismatch".into()),
    }
    Ok(())
}

fn render_svg(chart: &str, data: &Data) -> Result<Vec<u8>, String> {
    let mut svg = String::new();
    {
        let root = SVGBackend::with_string(&mut svg, (W, H)).into_drawing_area();
        draw_chart(&root, chart, data)?;
        root.present().map_err(|e| e.to_string())?;
    }
    Ok(svg.into_bytes())
}

fn render_png(chart: &str, data: &Data) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; (W as usize) * (H as usize) * 3];
    {
        let root = BitMapBackend::with_buffer(&mut buf, (W, H)).into_drawing_area();
        draw_chart(&root, chart, data)?;
        root.present().map_err(|e| e.to_string())?;
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, W, H);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&buf).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

fn render(chart: &str, fmt: &str, data: &Data) -> Result<Vec<u8>, String> {
    match fmt {
        "svg" => render_svg(chart, data),
        "png" => render_png(chart, data),
        _ => Err(format!("unsupported format {fmt}")),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 { eprintln!("usage: plotters-bench <chart> <n> <fmt>"); std::process::exit(2); }
    let chart = &args[1];
    let n: usize = args[2].parse().unwrap();
    let fmt = &args[3];
    let data = load(chart, n);
    if let Err(e) = render(chart, fmt, &data) {
        println!("ERR\t{}", e.replace(['\t','\n'], " ")); std::process::exit(1);
    }
    let t = Instant::now();
    match render(chart, fmt, &data) {
        Ok(bytes) => {
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            black_box(&bytes);
            println!("RESULT\t{:.3}\t{}", ms, bytes.len());
        }
        Err(e) => { println!("ERR\t{}", e.replace(['\t','\n'], " ")); std::process::exit(1); }
    }
}
```

### Orchestration scripts

`benchmarks/mpl_bench.py`

```python
import sys, time, io
import numpy as np
import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt

G = np.uint64(0x9E3779B97F4A7C15)
M1 = np.uint64(0xBF58476D1CE4E5B9)
M2 = np.uint64(0x94D049BB133111EB)
S53 = float(1 << 53)

def u01(idx):
    with np.errstate(over="ignore"):
        z = idx.astype(np.uint64) + G
        z = (z ^ (z >> np.uint64(30))) * M1
        z = (z ^ (z >> np.uint64(27))) * M2
        z = z ^ (z >> np.uint64(31))
    return (z >> np.uint64(11)).astype(np.float64) / S53

def gen_xy(n):
    i = np.arange(n, dtype=np.uint64)
    return u01(i * np.uint64(2)) * 100.0, u01(i * np.uint64(2) + np.uint64(1)) * 100.0

def gen_line(n):
    i = np.arange(n, dtype=np.float64)
    x = i * 100.0 / max(n - 1, 1)
    y = 10.0 * np.sin(x * 0.1) + 0.1 * (u01(np.arange(n, dtype=np.uint64) * np.uint64(2) + np.uint64(7)) - 0.5)
    return x, y

def gen_dist(n):
    i = np.arange(n, dtype=np.uint64) * np.uint64(3)
    s = u01(i) + u01(i + np.uint64(1)) + u01(i + np.uint64(2))
    return 50.0 + 15.0 * (s - 1.5)

def render(chart, x, y, fmt):
    fig, ax = plt.subplots(figsize=(8, 6), dpi=100)
    if chart == "scatter_circle":
        ax.scatter(x, y, marker="o")
    elif chart == "scatter_triangle":
        ax.scatter(x, y, marker="^")
    elif chart == "line":
        ax.plot(x, y)
    elif chart == "hist":
        ax.hist(x, bins=30)
    elif chart == "box":
        ax.boxplot([x])
    buf = io.BytesIO()
    fig.savefig(buf, format=fmt)
    plt.close(fig)
    return buf.getvalue()

def main():
    chart, n, fmt = sys.argv[1], int(sys.argv[2]), sys.argv[3]
    if chart in ("scatter_circle", "scatter_triangle"):
        x, y = gen_xy(n)
    elif chart == "line":
        x, y = gen_line(n)
    else:
        x, y = gen_dist(n), None
    try:
        _ = render(chart, x, y, fmt)
    except Exception as e:
        print("ERR\t" + str(e).replace("\t", " ").replace("\n", " "))
        return
    t = time.perf_counter()
    b = render(chart, x, y, fmt)
    ms = (time.perf_counter() - t) * 1000.0
    print(f"RESULT\t{ms:.3f}\t{len(b)}")

main()
```

`benchmarks/run.py`

```python
import subprocess, sys, json, time, os, statistics

ROOT = os.path.dirname(os.path.abspath(__file__))
LIBS = ["charton", "kuva", "charts-rs", "ggplot-rs", "plotters", "matplotlib"]
CHARTS = ["scatter_circle", "scatter_triangle", "line", "hist", "box"]
SIZES = [100, 1000, 10000, 100000, 500000, 1000000]
FORMATS = ["svg", "png", "pdf"]

def cmd(lib, chart, n, fmt):
    if lib == "charton":
        return [os.path.join(ROOT, "target/release/charton-bench.exe"), chart, str(n), fmt]
    if lib == "kuva":
        return [os.path.join(ROOT, "target/release/kuva-bench.exe"), chart, str(n), fmt]
    if lib == "charts-rs":
        return [os.path.join(ROOT, "target/release/charts-rs-bench.exe"), chart, str(n), fmt]
    if lib == "ggplot-rs":
        return [os.path.join(ROOT, "target/release/ggplot-rs-bench.exe"), chart, str(n), fmt]
    if lib == "plotters":
        return [os.path.join(ROOT, "target/release/plotters-bench.exe"), chart, str(n), fmt]
    if lib == "matplotlib":
        return [sys.executable, os.path.join(ROOT, "mpl_bench.py"), chart, str(n), fmt]

def repeats_for(lib, n, fmt):
    if n <= 10000: return 5
    if n == 100000: return 3
    if lib == "charton" and fmt == "wgpu": return 5
    return 1

def run_one(lib, chart, n, fmt, timeout=60):
    try:
        p = subprocess.run(cmd(lib, chart, n, fmt), capture_output=True, text=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return {"status": "timeout"}
    out = (p.stdout or "").strip().splitlines()
    for line in reversed(out):
        parts = line.split("\t")
        if parts[0] == "RESULT" and len(parts) >= 3:
            return {"status": "ok", "ms": float(parts[1]), "bytes": int(parts[2])}
        if parts[0] == "ERR":
            return {"status": "error", "msg": "\t".join(parts[1:])}
    return {"status": "error", "msg": (p.stderr or p.stdout or "no output").strip()[:300]}

def main():
    only_n = None
    if len(sys.argv) > 1:
        only_n = int(sys.argv[1])
    outpath = os.path.join(ROOT, "results.jsonl")
    done = set()
    if os.path.exists(outpath) and only_n is None:
        for line in open(outpath, encoding="utf-8"):
            try:
                r = json.loads(line)
                done.add((r["lib"], r["chart"], r["n"], r["fmt"]))
            except Exception:
                pass
    with open(outpath, "a", encoding="utf-8") as f:
        for n in ([only_n] if only_n else SIZES):
            for chart in CHARTS:
                for lib in LIBS:
                    if lib == "plotters":
                        fmts = ["svg", "png"]
                    else:
                        fmts = FORMATS + (["wgpu"] if lib == "charton" else [])
                    for fmt in fmts:
                        key = (lib, chart, n, fmt)
                        if key in done:
                            continue
                        reps = repeats_for(lib, n, fmt)
                        rec = {"lib": lib, "chart": chart, "n": n, "fmt": fmt, "repeats": reps, "runs": []}
                        status = "ok"
                        for i in range(reps):
                            r = run_one(lib, chart, n, fmt)
                            rec["runs"].append(r)
                            if r["status"] != "ok":
                                status = r["status"]
                                rec["msg"] = r.get("msg", "")
                                if status == "timeout":
                                    break
                        rec["status"] = status
                        oks = [r for r in rec["runs"] if r["status"] == "ok"]
                        if status == "ok" and oks:
                            rec["ms"] = round(statistics.median(r["ms"] for r in oks), 3)
                            rec["bytes"] = oks[-1]["bytes"]
                        f.write(json.dumps(rec, ensure_ascii=False) + "\n")
                        f.flush()
                        print(f"{lib:10s} {chart:16s} n={n:<7d} {fmt:4s} {status:7s} {rec.get('ms','')} ms {rec.get('bytes','')} B", flush=True)

main()
```

