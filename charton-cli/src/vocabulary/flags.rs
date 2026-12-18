//! The complete flag table for `charton <mark>`.
//!
//! Flags with an empty document pointer affect delivery only (output size,
//! renderer, theme, and similar options).

use super::Flag;

/// Every mark name, in the order the CLI lists them.
pub const ALL: &[&str] = &[
    "point",
    "line",
    "bar",
    "area",
    "rect",
    "rule",
    "text",
    "tick",
    "boxplot",
    "errorbar",
    "polygon",
    "path",
    "violin",
    "density",
    "density_2d",
    "contour",
    "hist",
];

/// The flags, in help order: encodings, statistics, scales, appearance,
/// styling, delivery.
pub const FLAGS: &[Flag] = &[
    // --- Encodings: a channel flag names a column ---------------------------
    Flag::column("x", Some('x'), "/encoding/x/field", ALL)
        .doc("Column for the x axis")
        .sample("a"),
    Flag::column("y", Some('y'), "/encoding/y/field", ALL)
        .doc("Column for the y axis")
        .sample("v"),
    Flag::column("y2", None, "/encoding/y2/field", &["area", "bar", "rule", "errorbar"])
        .doc("Second y value: a floating bar's far edge, or a span's upper bound")
        .sample("b"),
    Flag::column("color", Some('c'), "/encoding/color/field", ALL)
        .doc("Column mapped to colour, and the grouping it implies")
        .sample("group"),
    Flag::column("size", None, "/encoding/size/field", &["point"])
        .doc("Column mapped to symbol size")
        .sample("v"),
    Flag::column("shape", None, "/encoding/shape/field", &["point"])
        .doc("Column mapped to symbol shape")
        .sample("group"),
    Flag::column(
        "text",
        None,
        "/encoding/text/field",
        &["text"],
    )
    .doc("Column that supplies the label")
    .sample("group"),
    Flag::column(
        "path-group",
        None,
        "/encoding/pathGroup/field",
        &["line", "path", "polygon"],
    )
    .doc("Column grouping rows into one path or polygon")
    .sample("group"),
    Flag::column("z", None, "/charton/z", &["contour"])
        .doc("Column holding the surface height")
        .sample("v"),
    Flag::column(
        "category-field",
        None,
        "/encoding/x/charton/categoryField",
        &["polygon", "violin", "boxplot", "rule"],
    )
    .doc("Category column that labels a continuous band position")
    .sample("group"),

    // --- Statistics and transforms ------------------------------------------
    Flag::json("transform", None, "/transform", ALL)
    .doc("A transform record, or @file; repeat to chain them in order")
    .sample(r#"{"op":"density","field":"v"}"#)
    .note("one entry per flag; order is the order given"),
    Flag::json("layer", None, "/layer", ALL)
        .doc("An extra layer: a mark name or a layer record; repeat to stack")
        .sample(r#"{"mark":"point"}"#),
    Flag::value("stack", None, "/encoding/y/stack", &["bar", "area"])
        .doc("Stacking across colour: none | zero | normalize | center")
        .sample("normalize")
        .values(&["none", "zero", "normalize", "center"]),
    Flag::value("aggregate", None, "/encoding/y/aggregate", &["bar", "area", "line", "point"])
        .doc("Summarise y per x group: sum | mean | median | min | max | count")
        .sample("mean")
        .values(&["sum", "mean", "median", "min", "max", "count", "average"]),
    Flag::switch("normalize", None, "/charton/params/normalize", &["bar", "hist"])
        .doc("Turn counts into proportions")
        .sample("true")
        .note("not the same knob as --stack normalize"),
    Flag::int("bins", None, "/encoding/x/bin/maxbins", &["hist", "rect"])
        .doc("Bin count for the horizontal axis")
        .sample("12"),
    Flag::int("y-bins", None, "/encoding/y/bin/maxbins", &["rect"])
        .doc("Bin count for the vertical axis")
        .sample("8"),
    Flag::int("grid-size", None, "/charton/params/gridSize", &["density_2d"])
        .doc("Cells per axis in a two-dimensional density grid")
        .sample("40"),
    Flag::int("levels", None, "/charton/params/levels", &["contour"])
        .doc("Number of iso-lines")
        .sample("6"),

    // --- Mark-level parameters ---------------------------------------------
    Flag::number("density-bandwidth", None, "/charton/params/bandwidth", &["density", "violin"])
        .doc("Kernel bandwidth in data units")
        .sample("0.4"),
    Flag::value("density-kernel", None, "/charton/params/kernel", &["density"])
        .doc("Kernel: normal | epanechnikov | uniform")
        .sample("epanechnikov")
        .values(&["normal", "epanechnikov", "uniform"]),
    Flag::switch("cumulative", None, "/charton/params/cumulative", &["density"])
        .doc("Draw the cumulative density")
        .sample("true"),
    Flag::switch("counts", None, "/charton/params/counts", &["density"])
        .doc("Draw smoothed counts instead of a density")
        .sample("true"),
    Flag::switch("loess", None, "/charton/params/loess", &["line"])
        .doc("Smooth the line with LOESS")
        .sample("true"),
    Flag::number("loess-bandwidth", None, "/charton/params/loessBandwidth", &["line"])
        .doc("LOESS bandwidth, 0.0 to 1.0")
        .sample("0.5"),
    Flag::number("cell-padding", None, "/charton/params/cellPadding", &["rect", "density_2d"])
        .doc("Heatmap cell padding in device pixels")
        .sample("0.5"),
    Flag::number("mark-width", None, "/charton/params/markWidth", &["bar", "point", "tick", "boxplot", "errorbar", "violin"])
        .doc("Band width as a fraction of the available slot")
        .sample("0.6"),
    Flag::number("cap-length", None, "/charton/params/capLength", &["errorbar"])
        .doc("Error bar cap length in device pixels")
        .sample("6"),
    Flag::number("spacing", None, "/charton/params/spacing", &["point", "bar", "errorbar", "boxplot"])
        .doc("Extra space between side-by-side marks, in device pixels")
        .sample("2"),
    Flag::number("span", None, "/charton/params/span", &["point", "bar", "errorbar", "boxplot", "violin"])
        .doc("Fraction of the available slot a mark group spans")
        .sample("0.7"),
    Flag::number("band-size", None, "/charton/params/bandSize", &["tick"])
        .doc("Tick length in device pixels")
        .sample("8"),
    Flag::switch("trim", None, "/charton/params/trim", &["density", "violin"])
        .doc("Trim the density curve to the observed range")
        .sample("true"),
    Flag::value("side", None, "/charton/params/side", &["violin"])
        .doc("Violin half to draw: both | left | right")
        .sample("right")
        .values(&["both", "left", "right"]),
    Flag::value("violin-scale", None, "/charton/params/scale", &["violin"])
        .doc("Violin width scale: global | per-group")
        .sample("per-group")
        .values(&["global", "per-group"])
        .note("distinct from the delivery flag --scale"),
    Flag::number("overlap", None, "/charton/params/overlap", &["violin"])
        .doc("How far neighbouring violins may overlap")
        .sample("1.2"),
    Flag::switch("split", None, "/charton/params/split", &["violin"])
        .doc("Split a violin into two halves, one per colour group")
        .sample("true"),
    Flag::switch("no-center", None, "/charton/params/center", &["errorbar"])
        .doc("Hide the error bar's centre mark")
        .writes(false)
        .sample("false"),
    Flag::switch("no-outliers", None, "/charton/params/outliers", &["boxplot"])
        .doc("Hide the boxplot's outlier points")
        .writes(false)
        .sample("false"),
    Flag::value("outlier-color", None, "/charton/params/outlierColor", &["boxplot"])
        .doc("Outlier point colour")
        .sample("grey"),
    Flag::number("outlier-size", None, "/charton/params/outlierSize", &["boxplot"])
        .doc("Outlier point size")
        .sample("3"),
    Flag::value("layout", None, "/charton/params/layout", &["point"])
        .doc("Symbol placement: standard | jitter | beeswarm | quasirandom")
        .sample("beeswarm")
        .values(&["standard", "jitter", "beeswarm", "quasirandom"]),
    Flag::value("quasirandom-method", None, "/charton/params/quasirandom", &["point"])
        .doc("Quasirandom pairing: tukey | pseudorandom")
        .sample("tukey")
        .values(&["tukey", "pseudorandom"]),
    Flag::value("anchor", None, "/charton/params/anchor", &["text"])
        .doc("Text anchor: start | middle | end")
        .sample("middle")
        .values(&["start", "middle", "end"]),
    Flag::value("weight", None, "/charton/params/weight", &["text"])
        .doc("Text weight: normal | bold | 100..900")
        .sample("bold"),
    Flag::switch("italic", None, "/charton/params/italic", &["text"])
        .doc("Italic text")
        .sample("true"),

    // --- Scales and axes ----------------------------------------------------
    Flag::value("x-scale", None, "/encoding/x/scale/type", ALL)
        .doc("X scale: linear | log | band | point | ordinal | time | utc")
        .sample("log")
        .values(&["linear", "log", "band", "point", "ordinal", "time", "utc"]),
    Flag::value("y-scale", None, "/encoding/y/scale/type", ALL)
        .doc("Y scale: linear | log | band | point | ordinal | time | utc")
        .sample("log")
        .values(&["linear", "log", "band", "point", "ordinal", "time", "utc"]),
    Flag::number("x-min", None, "/encoding/x/scale/domain/0", ALL)
        .doc("X axis minimum; give --x-max as well")
        .sample("0")
        .needs(&["x-max"]),
    Flag::number("x-max", None, "/encoding/x/scale/domain/1", ALL)
        .doc("X axis maximum; give --x-min as well")
        .sample("10")
        .needs(&["x-min"]),
    Flag::number("y-min", None, "/encoding/y/scale/domain/0", ALL)
        .doc("Y axis minimum; give --y-max as well")
        .sample("0")
        .needs(&["y-max"]),
    Flag::number("y-max", None, "/encoding/y/scale/domain/1", ALL)
        .doc("Y axis maximum; give --y-min as well")
        .sample("10")
        .needs(&["y-min"]),
    Flag::expand("x-expand", None, "/encoding/x/scale/padding", ALL)
        .doc("X padding: a fraction of the range, or LOW,HIGH in data units")
        .sample("0.05"),
    Flag::expand("y-expand", None, "/encoding/y/scale/padding", ALL)
        .doc("Y padding: a fraction of the range, or LOW,HIGH in data units")
        .sample("0.05"),
    Flag::numbers("x-ticks", None, "/encoding/x/axis/values", ALL)
        .doc("Explicit x tick values, comma separated")
        .sample("0,2,4"),
    Flag::numbers("y-ticks", None, "/encoding/y/axis/values", ALL)
        .doc("Explicit y tick values, comma separated")
        .sample("0,2,4"),
    Flag::format("x-format", None, "/encoding/x/axis/format", ALL)
        .doc("X tick format: a preset or a {prefix, suffix, precision, compact} record")
        .sample(r#"{"suffix":"%"}"#),
    Flag::format("y-format", None, "/encoding/y/axis/format", ALL)
        .doc("Y tick format; same forms as --x-format")
        .sample(r#"{"compact":true}"#),
    Flag::text("x-label", None, "/encoding/x/axis/title", ALL)
        .doc("X axis title, when it differs from the column name")
        .sample("Month"),
    Flag::text("y-label", None, "/encoding/y/axis/title", ALL)
        .doc("Y axis title, when it differs from the column name")
        .sample("Revenue"),
    Flag::text("color-label", None, "/encoding/color/axis/title", ALL)
        .doc("Colour legend title")
        .sample("Group"),
    Flag::text("size-label", None, "/encoding/size/axis/title", &["point"])
        .doc("Size legend title")
        .sample("Weight"),
    Flag::text("shape-label", None, "/encoding/shape/axis/title", &["point"])
        .doc("Shape legend title")
        .sample("Kind"),

    // --- Layout -------------------------------------------------------------
    Flag::switch("flip", None, "/charton/flip", ALL)
        .doc("Swap the horizontal and vertical axes")
        .sample("true"),
    Flag::text("facet-wrap", None, "/facet/field", ALL)
        .doc("Split the chart into panels, wrapping by this column")
        .sample("group"),
    Flag::int("facet-columns", None, "/facet/columns", ALL)
        .doc("Number of columns in the wrapped grid")
        .sample("2")
        .needs(&["facet-wrap"]),
    Flag::text("facet-row", None, "/facet/row", ALL)
        .doc("Row field for a facet grid")
        .sample("group"),
    Flag::text("facet-col", None, "/facet/column", ALL)
        .doc("Column field for a facet grid")
        .sample("group"),
    Flag::value("facet-strategy", None, "/charton/facetStrategy", ALL)
        .doc("How facet panels share scales: fixed | free | free-x | free-y")
        .sample("free")
        .values(&["fixed", "free", "free-x", "free-y"])
        .note("only meaningful with a facet"),
    Flag::value("coord", None, "/charton/coord", ALL)
        .doc("Coordinate system: cartesian | polar | geo")
        .sample("polar")
        .values(&["cartesian", "polar", "geo"]),
    Flag::number("inner-radius", None, "/charton/innerRadius", ALL)
        .doc("Polar inner radius ratio 0.0-1.0, turning a pie into a donut")
        .sample("0.5")
        .needs(&["coord"]),
    Flag::number("start-angle", None, "/charton/startAngle", ALL)
        .doc("Angle the first polar slice starts at, in degrees")
        .sample("90")
        .needs(&["coord"]),
    Flag::number("end-angle", None, "/charton/endAngle", ALL)
        .doc("Angle the polar sweep ends at, in degrees")
        .sample("270")
        .needs(&["coord"]),
    Flag::value("geojson", None, "/data/url", &["polygon"])
        .doc("GeoJSON file of the geometry; pair it with --coord geo")
        .sample("world.geojson")
        .needs(&["coord"]),

    // --- Chart-wide appearance ---------------------------------------------
    Flag::int("tick-count", None, "/config/tickCount", ALL)
        .doc("Aim for about this many ticks per axis")
        .sample("6"),
    Flag::number("x-angle", None, "/config/labelAngle", ALL)
        .doc("Rotate x tick labels by this many degrees")
        .sample("-45"),
    Flag::value("legend", None, "/config/legend", ALL)
        .doc("Legend position: left | right | top | bottom | none")
        .sample("bottom")
        .values(&["left", "right", "top", "bottom", "none"]),
    Flag::format("legend-format", None, "/config/legend/format", ALL)
        .doc("Legend label format; same forms as --x-format")
        .sample(r#"{"precision":0}"#),
    Flag::optional_switch("grid", None, "/config/grid", ALL)
        .doc("Force grid lines on")
        .sample("true"),
    Flag::switch("no-grid", None, "/config/grid", ALL)
        .doc("Force grid lines off")
        .writes(false)
        .sample("false"),
    Flag::text("background", None, "/config/background", ALL)
        .doc("Canvas background colour, overriding the theme's")
        .sample("white")
        .note("a named colour, #hex, or rgb()/hsl()/hwb()/oklab()/oklch()"),
    Flag::value("palette", None, "/config/palette", ALL)
        .doc("Categorical colour palette, e.g. tab10 | set2 | accent")
        .sample("set2")
        .values(&[
            "tab10", "tab20", "set1", "set2", "set3", "pastel1", "pastel2", "dark2", "accent",
        ]),
    Flag::value("color-map", None, "/config/colorMap", ALL)
        .doc("Continuous colour map, e.g. viridis")
        .sample("magma")
        .values(&[
            "viridis", "inferno", "magma", "plasma", "cividis", "blues", "greens", "greys",
            "oranges", "purples", "reds", "bugn", "bupu", "gnbu", "orrd", "pubugn", "pubu",
            "pured", "rdpu", "ylgnbu", "ylgn", "ylorbr", "ylorrd", "rainbow", "jet", "hot",
            "cool",
        ]),
    Flag::numbers("margins", None, "/config/margins", ALL)
        .doc("Canvas margins as top,right,bottom,left, as fractions of the canvas")
        .sample("0.05,0.03,0.08,0.06")
        .note("four comma-separated fractions of the canvas"),

    // --- Mark styling -------------------------------------------------------
    Flag::value("mark-color", None, "/mark/color", ALL)
        .doc("Fixed mark colour")
        .sample("steelblue")
        .note("a named colour, #hex, or rgb()/hsl()/hwb()/oklab()/oklch(); a fixed value, unlike the -c column"),
    Flag::number("opacity", None, "/mark/opacity", ALL)
        .doc("Fixed mark opacity, 0.0-1.0")
        .sample("0.5"),
    Flag::number("mark-size", None, "/mark/size", ALL)
        .doc("Fixed mark size")
        .sample("4"),
    Flag::value("stroke", None, "/mark/stroke", ALL)
        .doc("Outline colour")
        .sample("black"),
    Flag::number("stroke-width", None, "/mark/strokeWidth", ALL)
        .doc("Outline width in device pixels")
        .sample("1.5"),
    Flag::numbers("dash", None, "/mark/strokeDash", ALL)
        .doc("Outline dash pattern, e.g. 6,4")
        .sample("6,4"),
    Flag::value("mark-shape", None, "/mark/shape", &["point"])
        .doc("Fixed symbol shape: circle | square | triangle | star | diamond | pentagon | hexagon | octagon")
        .sample("square")
        .values(&["circle", "square", "triangle", "star", "diamond", "pentagon", "hexagon", "octagon"]),
    Flag::value("interpolation", None, "/mark/interpolate", &["line"])
        .doc("How a line joins its points: linear | step | step-before")
        .sample("step")
        .values(&["linear", "step", "step-before"]),

    // --- Titles -------------------------------------------------------------
    Flag::text("title", Some('t'), "/title", ALL)
        .doc("Chart title")
        .sample("Revenue"),
    Flag::text("description", None, "/description", ALL)
        .doc("Accessible description; exported, never drawn")
        .sample("Revenue by month"),

    // --- Delivery: the medium, not the chart -------------------------------
    Flag::medium("output", Some('o'))
        .doc("Save a copy to .svg, .png or .pdf")
        .note("the file extension picks the format"),
    Flag::switch("force", None, "", ALL)
        .doc("Overwrite the output file if it exists"),
    Flag::switch("raw", None, "", ALL).doc("Write the image to stdout"),
    Flag::switch("png", None, "", ALL).doc("With --raw, write PNG bytes"),
    Flag::medium("inline", None).doc("Draw the chart in the terminal, optionally naming a renderer"),
    Flag::medium("width", None).doc("Canvas width in pixels (default 800)"),
    Flag::medium("height", None).doc("Canvas height in pixels (default 600)"),
    Flag::medium("scale", None).doc("Raster pixel scale factor (default 1.0)"),
    Flag::medium("font-scale", None).doc("Multiply every chart font and its spacing (default 1.5)"),
    Flag::medium("theme", None).doc("Colour theme: auto | light | dark"),
    Flag::medium("emit-spec", None).doc("Write the equivalent document to a file ('-' for stdout)"),
];
