//! The `charton` Nushell plugin.
//!
//! A Nushell pipeline is a table; `charton` turns one into a chart and either
//! draws it inline in the terminal, saves it (`-o chart.svg`), or hands the
//! image back to the pipeline (`--raw`).
//!
//! A chart can be described two ways, and both end in the same [`deliver`]:
//! a mark subcommand reads flags against the pipeline table, while
//! `charton render` reads the JSON chart document that the CLI and the MCP
//! server also speak. The document fixes the grammar (marks, encodings,
//! transforms, layers, facets); the entry point fixes the canvas and how the
//! result leaves the process.
//!
//! # Commands
//!
//! Every mark is its own subcommand — `charton point`, `charton bar`,
//! `charton density`, ... — registered from [`MARKS`]. A subcommand declares
//! only the flags it understands, so `charton <TAB>` and `help charton bar`
//! stay focused. `charton` itself is a parent that lists the marks.
//!
//! `charton render` is the document path. It accepts the document as a path
//! (`charton render chart.json`) or from the pipeline (`open chart.json |
//! charton render`), and takes its data from the pipeline table when one is
//! present, otherwise from the document's inline `data.values`.
//!
//! The API follows Charton's grammar of graphics, in widening levels:
//! - **a mark** (`-x` / `-y` and friends) draws the rows;
//! - **`--layer`** stacks more marks on the same data;
//! - **`--transform`** rewrites the table first (Charton's public transforms).
//!
//! `--layer` and `--transform` combine into full recipes — ridgeline, ECDF,
//! candlestick, ... — the README's Level 4.
//!
//! # Layout
//!
//! The file is organised in three layers:
//! - the **command layer** (top): one [`MarkCommand`] per mark and
//!   [`RenderCommand`] for documents, their signatures ([`base_signature`]
//!   plus [`mark_signature`]), flag completions, and [`run_chart`] /
//!   [`run_render`], which turn a command line into a chart;
//! - the **delivery layer**: [`DeliveryOptions`] resolves the output flags once
//!   and [`deliver`] sends the finished chart inline, to a file, or back to the
//!   pipeline;
//! - the **build engine** (below): [`build_chart`] ingests the pipeline table
//!   and calls [`build_layer`] per layer, and [`finish`] applies the chart-wide
//!   options (title, theme, facets, coordinates, size).
//!
//! A layer is built by the big mark `match` in [`build_layer`] — or, when it
//! carries `--transform` or is a `path`/`polygon`, by [`build_primitive_layer`],
//! which walks the [`TransformSpec`] chain and then draws a Tier-1 mark.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

use charton::delivery::{Format, Plan, Request};
use charton::error::ChartonError;
use charton::prelude::{
    AnyValue, BandScale, BandSide, BandTransform, BandwidthType, Chart, ColorMap, ColorPalette,
    ContourTransform, CoordSystem, Dataset, Density2DTransform, DensityTransform, Expansion,
    FacetSpec, IntoLayered, KernelType, LabelFormat, LayeredChart, MarkArea, MarkBar, MarkBoxplot,
    MarkErrorBar, MarkLine, MarkPath, MarkPoint, MarkPolygon, MarkRect, MarkRule, MarkText,
    MarkTick, MarkViolin, Position, QuantileBoxTransform, RowAccessor, Scale, ThemeMode,
    WindowFieldDef, WindowOnlyOp, WindowTransform, alt, geojson_to_dataset,
};
use charton::spec::{self as chart_spec, AggregateSpec, SpecError, StackKind};
use charton::terminal::{self, InlineStyle, Presentation};
use nu_plugin::{DynamicCompletionCall, EngineInterface, EvaluatedCall, PluginCommand};
use nu_protocol::{
    DynamicSuggestion, Example, IntoPipelineData, LabeledError, PipelineData, Record, Signature,
    Span, Spanned, SyntaxShape, Type, Value, engine::ArgType,
};

use crate::ChartonPlugin;
use crate::config::{self, Config, LegendSetting};
use crate::converter::Table;
use crate::render;

/// Every mark subcommand: `(command suffix, charton geom)`.
///
/// The command name is `charton <suffix>`; the geom is the internal name used
/// by the build engine and by `--layer` records.
pub const MARKS: &[(&str, &str)] = &[
    // Tier 1 — geometry primitives (stat = identity).
    ("point", "point"),
    ("line", "line"),
    ("path", "path"),
    ("polygon", "polygon"),
    ("bar", "bar"),
    ("area", "area"),
    ("rect", "rect"),
    ("rule", "rule"),
    ("text", "text"),
    ("tick", "tick"),
    // Tier 2 — statistical atoms (canonical statistic × Tier-1 geometry).
    ("hist", "hist"),
    ("boxplot", "boxplot"),
    ("violin", "violin"),
    ("errorbar", "errorbar"),
    ("density", "density"),
    ("density-2d", "density_2d"),
    ("contour", "contour"),
];

/// The parent `charton` command.
///
/// It exists so that `help charton` lists every mark as a subcommand. The
/// actual drawing is done by [`MarkCommand`].
pub struct Charton;

impl PluginCommand for Charton {
    type Plugin = ChartonPlugin;

    fn name(&self) -> &str {
        "charton"
    }

    fn description(&self) -> &str {
        "Draw a chart from a pipeline table; pick a mark, e.g. `charton bar`"
    }

    fn signature(&self) -> Signature {
        Signature::build("charton").input_output_type(Type::Any, Type::Any)
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["plot", "chart", "graph", "visualize", "svg", "png"]
    }

    fn extra_description(&self) -> &str {
        "charton is a family of mark subcommands, plus `charton render` for a \
         JSON chart document. Call a mark with the encoding it needs, for \
         example `charton bar -x category -y value`. \
         `help commands | where name =~ '^charton'` lists every command."
    }

    fn run(
        &self,
        _plugin: &ChartonPlugin,
        _engine: &EngineInterface,
        call: &EvaluatedCall,
        _input: PipelineData,
    ) -> Result<PipelineData, LabeledError> {
        let names: Vec<&str> = MARKS.iter().map(|(name, _)| *name).collect();
        Ok(Value::string(
            format!(
                "charton: choose a mark, e.g. `charton bar`, or draw a document with \
                 `charton render`. Marks: {}",
                names.join(", ")
            ),
            call.head,
        )
        .into_pipeline_data())
    }
}

/// A `charton <mark>` subcommand.
pub struct MarkCommand {
    /// Full command name, e.g. `"charton bar"`.
    pub name: String,
    /// The charton mark this command draws, e.g. `"bar"`.
    pub mark: &'static str,
}

impl MarkCommand {
    pub fn new(name: String, mark: &'static str) -> Self {
        Self { name, mark }
    }
}

impl PluginCommand for MarkCommand {
    type Plugin = ChartonPlugin;

    fn name(&self) -> &str {
        &self.name
    }

    fn description(&self) -> &str {
        mark_description(self.mark)
    }

    fn signature(&self) -> Signature {
        mark_signature(&self.name, self.mark)
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["plot", "chart", "graph", "visualize", "svg", "png"]
    }

    fn extra_description(&self) -> &str {
        "Turns a pipeline table into a chart. The columns named by the flags drive \
         the plot; everything else is set by options. The result is drawn inline in \
         an image-capable terminal, or written to a file with `-o chart.svg`."
    }

    fn examples(&self) -> Vec<Example<'_>> {
        mark_examples(&self.name, self.mark)
    }

    #[allow(deprecated)]
    fn get_dynamic_completion(
        &self,
        _plugin: &ChartonPlugin,
        _engine: &EngineInterface,
        _call: DynamicCompletionCall,
        arg_type: ArgType,
        _experimental: nu_protocol::engine::ExperimentalMarker,
    ) -> Option<Vec<DynamicSuggestion>> {
        complete_arg(arg_type)
    }

    fn run(
        &self,
        _plugin: &ChartonPlugin,
        engine: &EngineInterface,
        call: &EvaluatedCall,
        input: PipelineData,
    ) -> Result<PipelineData, LabeledError> {
        run_chart(self.mark, _plugin, engine, call, input)
    }
}

/// `charton render` — draw a chart document instead of a flag recipe.
///
/// The command shares the mark commands' delivery surface (`-o`, `--raw`,
/// `--png`, `--inline`, ...) but not their grammar flags: every visual
/// choice comes from the document, so the same file renders the same chart in
/// the CLI, the MCP server and here.
pub struct RenderCommand;

impl PluginCommand for RenderCommand {
    type Plugin = ChartonPlugin;

    fn name(&self) -> &str {
        "charton render"
    }

    fn description(&self) -> &str {
        "Render a JSON chart document (a Vega-Lite v5 subset)"
    }

    fn signature(&self) -> Signature {
        render_signature()
    }

    fn search_terms(&self) -> Vec<&str> {
        vec!["plot", "chart", "spec", "json", "document", "svg", "png"]
    }

    fn extra_description(&self) -> &str {
        "The document is the dialect `charton schema` describes. Pass it as a \
         path, or pipe it. When a path is given the pipeline is the data table; \
         without one the document carries its data inline. A document read from \
         the pipeline cannot reference files: pipe the table instead."
    }

    fn examples(&self) -> Vec<Example<'_>> {
        vec![
            Example {
                example: "open chart.json | charton render",
                description: "Draw a document that carries its rows inline",
                result: None,
            },
            Example {
                example: "open sales.csv | charton render chart.json -o report.svg",
                description: "Draw a document against a pipeline table",
                result: None,
            },
        ]
    }

    fn run(
        &self,
        _plugin: &ChartonPlugin,
        engine: &EngineInterface,
        call: &EvaluatedCall,
        input: PipelineData,
    ) -> Result<PipelineData, LabeledError> {
        run_render(engine, call, input)
    }
}

/// The flags `charton render` shares with every chart command.
///
/// A document owns the grammar, so this signature has no encodings, marks or
/// themes — only where the result goes and how the terminal should show it.
fn render_signature() -> Signature {
    Signature::build("charton render")
        .optional(
            "spec",
            SyntaxShape::String,
            "Chart document to draw: a path; omit it to read the document from the pipeline",
        )
        .optional(
            "inline-style",
            SyntaxShape::String,
            "Renderer after --inline: text | halfblock | iterm2 | kitty | sixel",
        )
        .named(
            "output",
            SyntaxShape::String,
            "Save the chart to a file (.svg or .png)",
            Some('o'),
        )
        .named(
            "width",
            SyntaxShape::Int,
            "Pixel width of the rendered chart",
            None,
        )
        .named(
            "height",
            SyntaxShape::Int,
            "Pixel height of the rendered chart",
            None,
        )
        .named(
            "scale",
            SyntaxShape::Number,
            "Raster pixel scale factor (default 1.0; >1 gives a higher-density asset)",
            None,
        )
        .named(
            "font-scale",
            SyntaxShape::Number,
            "Scale chart text and its surrounding spacing; default 1.5",
            None,
        )
        .switch(
            "raw",
            "Return the raw image data (SVG string, or PNG with --png) instead of drawing inline",
            None,
        )
        .switch("png", "With --raw, return PNG bytes instead of SVG", None)
        .switch(
            "inline",
            "Draw in the terminal as well; optionally name the renderer after it: --inline kitty",
            None,
        )
        .optional(
            "inline-style",
            SyntaxShape::String,
            "Renderer after --inline: text | halfblock | iterm2 | kitty | sixel",
        )
        .input_output_type(Type::Any, Type::Any)
}

/// A one-line description for a mark, shown by `help charton <mark>`.
fn mark_description(mark: &str) -> &'static str {
    match mark {
        "point" => "Scatter/bubble plot: one shape per row",
        "line" => "Connect rows sorted by x to show a trend",
        "path" => "Connect rows in row order, grouped by --path-group (open)",
        "polygon" => "Close and fill rows grouped by --path-group",
        "bar" => "Rectangles from zero to y, one per category",
        "area" => "Filled area between y and a baseline",
        "rect" => "Heatmap cells: colour a value over an x/y grid",
        "rule" => "A horizontal or vertical line segment",
        "tick" => "A short tick mark per row",
        "text" => "Place a text label at each x/y",
        "hist" => "Histogram: count rows per bin",
        "boxplot" => "Five-number summary with Tukey outliers",
        "violin" => "Kernel density outline (violin plot)",
        "errorbar" => "Confidence interval / error bars",
        "density" => "1-D kernel density estimate",
        "density_2d" => "Joint 2-D kernel density drawn as a grid",
        "contour" => "Iso-lines of a scalar x/y/z grid",
        _ => "Draw a chart",
    }
}

/// Flags shared by every mark: encoding, axes, theme, facets, output.
fn base_signature(name: &str) -> Signature {
    Signature::build(name)
        .named("x", SyntaxShape::String, "Column mapped to the x axis", Some('x'))
        .named("y", SyntaxShape::String, "Column mapped to the y axis", Some('y'))
        .named(
            "color",
            SyntaxShape::String,
            "Column mapped to color/grouping",
            Some('c'),
        )
        .named(
            "path-group",
            SyntaxShape::String,
            "Column grouping rows into one path/polygon (for `path` and `polygon`)",
            None,
        )
        .named(
            "transform",
            SyntaxShape::Any,
            "Transform(s) applied before the mark: one record or a list, in order. \
             ops: density | density-2d | contour | band | quantile-box | window | calculate",
            None,
        )
        .named(
            "output",
            SyntaxShape::String,
            "Save the chart to a file (.svg or .png)",
            Some('o'),
        )
        .named("title", SyntaxShape::String, "Chart title", Some('t'))
        .named(
            "description",
            SyntaxShape::String,
            "Describe the chart for assistive technology; exported as the SVG <desc> and the PDF figure's alternative text, never drawn",
            None,
        )
        .named("x-label", SyntaxShape::String, "X axis label", None)
        .named("y-label", SyntaxShape::String, "Y axis label", None)
        .named("color-label", SyntaxShape::String, "Color legend label", None)
        .named("x-min", SyntaxShape::Number, "Override the x axis minimum", None)
        .named("x-max", SyntaxShape::Number, "Override the x axis maximum", None)
        .named("y-min", SyntaxShape::Number, "Override the y axis minimum", None)
        .named("y-max", SyntaxShape::Number, "Override the y axis maximum", None)
        .switch("flip", "Swap the x and y axes", None)
        .named(
            "coord",
            SyntaxShape::String,
            "Coordinate system: cartesian (default) | polar (rose, or pie when --x is omitted) | geo (GeoJSON polygons)",
            None,
        )
        .named(
            "inner-radius",
            SyntaxShape::Number,
            "Polar inner radius ratio 0.0-1.0 (turns a pie into a donut)",
            None,
        )
        .named("start-angle", SyntaxShape::Number, "Polar start angle in degrees (default 0)", None)
        .named("end-angle", SyntaxShape::Number, "Polar end angle in degrees (default 360)", None)
        .named(
            "stack",
            SyntaxShape::String,
            "Bar/area stacking: none | zero (alias: stacked) | normalize | center",
            None,
        )
        .switch("normalize", "Normalize y values (hist/bar) to proportions", None)
        .named(
            "aggregate",
            SyntaxShape::String,
            "Aggregate y per x group: sum | mean | median | min | max | count",
            None,
        )
        .named(
            "x-expand",
            SyntaxShape::Any,
            "Optional x padding: a number (fraction of the range) or [low, high] (data units)",
            None,
        )
        .named(
            "y-expand",
            SyntaxShape::Any,
            "Optional y padding: a number (fraction of the range) or [low, high] (data units)",
            None,
        )
        .named("x-ticks", SyntaxShape::Any, "Explicit x tick values, e.g. [0 1 2 3]", None)
        .named("y-ticks", SyntaxShape::Any, "Explicit y tick values, e.g. [0 1 2 3]", None)
        .named(
            "tick-count",
            SyntaxShape::Int,
            "Ask each axis for about this many ticks (default: as many as fit)",
            None,
        )
        .named(
            "margins",
            SyntaxShape::String,
            "Canvas margins as 'top,right,bottom,left' (fractions 0.0-1.0)",
            None,
        )
        .switch("grid", "Show grid lines", None)
        .switch("no-grid", "Hide grid lines", None)
        .named(
            "legend",
            SyntaxShape::String,
            "Legend position: left | right | top | bottom | none",
            None,
        )
        .named(
            "theme",
            SyntaxShape::String,
            "Color theme: auto | light | dark (default auto)",
            None,
        )
        .named("x-angle", SyntaxShape::Number, "X tick label angle in degrees", None)
        .named("mark-color", SyntaxShape::String, "Fixed color for the mark", None)
        .named("opacity", SyntaxShape::Number, "Mark opacity 0.0-1.0", None)
        .named("stroke", SyntaxShape::String, "Stroke color for the mark", None)
        .named("stroke-width", SyntaxShape::Number, "Stroke width for the mark", None)
        .named(
            "x-scale",
            SyntaxShape::String,
            "X axis scale: linear | log | discrete | temporal",
            None,
        )
        .named(
            "y-scale",
            SyntaxShape::String,
            "Y axis scale: linear | log | discrete | temporal",
            None,
        )
        .named(
            "color-map",
            SyntaxShape::String,
            "Continuous color map, e.g. viridis | magma | ylgnbu",
            None,
        )
        .named(
            "x-format",
            SyntaxShape::Any,
            "X tick label format: a preset like 'compact' or a record {prefix, suffix, precision, compact, thousands, multiplier}",
            None,
        )
        .named("y-format", SyntaxShape::Any, "Y tick label format (same forms as --x-format)", None)
        .named(
            "legend-format",
            SyntaxShape::Any,
            "Legend/colorbar label format (same forms as --x-format)",
            None,
        )
        .named(
            "background",
            SyntaxShape::String,
            "Chart background color (overrides --theme)",
            None,
        )
        .named("width", SyntaxShape::Int, "Pixel width of the rendered chart", None)
        .named("height", SyntaxShape::Int, "Pixel height of the rendered chart", None)
        .named(
            "font-scale",
            SyntaxShape::Number,
            "Scale chart text and its surrounding spacing (title, labels, ticks, legend); default 1.5",
            None,
        )
        .named(
            "scale",
            SyntaxShape::Number,
            "Raster pixel scale factor (default 1.0; >1 gives a higher-density asset)",
            None,
        )
        .switch(
            "raw",
            "Return the raw image data (SVG string, or PNG with --png) instead of drawing inline",
            None,
        )
        .switch("png", "With --raw, return PNG bytes instead of SVG", None)
        .switch(
            "inline",
            "Draw in the terminal as well; optionally name the renderer after it: --inline kitty",
            None,
        )
        .optional(
            "inline-style",
            SyntaxShape::String,
            "Renderer after --inline: text | halfblock | iterm2 | kitty | sixel",
        )
        .named(
            "layer",
            SyntaxShape::Any,
            "Extra layer(s): a geom name, a layer record, or a list of them",
            None,
        )
        .named("facet-wrap", SyntaxShape::String, "Wrap panels by this column", None)
        .named("facet-columns", SyntaxShape::Int, "Number of columns for --facet-wrap", None)
        .named("facet-row", SyntaxShape::String, "Row field for a facet grid", None)
        .named("facet-col", SyntaxShape::String, "Column field for a facet grid", None)
        .named(
            "facet-strategy",
            SyntaxShape::String,
            "Facet scale strategy: fixed | free (default fixed)",
            None,
        )
        .input_output_type(Type::Any, Type::Any)
}

/// The full signature for a mark: the shared flags plus only the flags that
/// mark understands.
fn mark_signature(name: &str, mark: &str) -> Signature {
    let sig = base_signature(name);
    match mark {
        "point" => sig
            .named(
                "mark-size",
                SyntaxShape::Number,
                "Fixed mark size; map a column instead with --size",
                None,
            )
            .named(
                "mark-shape",
                SyntaxShape::String,
                "Fixed point shape (circle | square | triangle | star | diamond | pentagon | hexagon | octagon); map a column instead with --shape",
                None,
            )
            .named(
                "size",
                SyntaxShape::String,
                "Column mapped to point size (bubble charts)",
                None,
            )
            .named("shape", SyntaxShape::String, "Column mapped to point shape", None)
            .named("size-label", SyntaxShape::String, "Size legend label", None)
            .named("shape-label", SyntaxShape::String, "Shape legend label", None)
            .named(
                "layout",
                SyntaxShape::String,
                "Point layout: standard | jitter | beeswarm | quasirandom",
                None,
            )
            .named(
                "quasirandom-method",
                SyntaxShape::String,
                "Quasirandom pairing: tukey | pseudorandom",
                None,
            )
            .named(
                "mark-width",
                SyntaxShape::Number,
                "Mark band width as a fraction 0.0-1.0",
                None,
            ),
        "line" => sig
            .named(
                "interpolation",
                SyntaxShape::String,
                "Line interpolation: linear | step | step-before",
                None,
            )
            .named("dash", SyntaxShape::String, "Dash pattern, e.g. '6,4' (on, off) in pixels", None)
            .switch("loess", "Smooth the line with LOESS", None)
            .named("loess-bandwidth", SyntaxShape::Number, "LOESS bandwidth 0.0-1.0", None),
        "bar" => sig
            .named(
                "mark-width",
                SyntaxShape::Number,
                "Bar width as a fraction 0.0-1.0",
                None,
            )
            .named(
                "y2",
                SyntaxShape::String,
                "Second y value; with -y it draws a floating bar from y to y2",
                None,
            ),
        "boxplot" => sig
            .named("mark-width", SyntaxShape::Number, "Box width as a fraction 0.0-1.0", None)
            .switch("no-outliers", "Hide boxplot outlier points", None)
            .named("outlier-size", SyntaxShape::Number, "Boxplot outlier point size", None)
            .named("outlier-color", SyntaxShape::String, "Outlier point color", None),
        "errorbar" => sig
            .named(
                "y2",
                SyntaxShape::String,
                "Upper bound column for the error bar",
                None,
            )
            .named("mark-width", SyntaxShape::Number, "Error bar width 0.0-1.0", None)
            .named("cap-length", SyntaxShape::Number, "Errorbar cap length in pixels", None)
            .switch("no-center", "Hide the center dot of error bars", None),
        "rule" => sig.named(
            "y2",
            SyntaxShape::String,
            "Second y value: draws a rule from -y to --y2",
            None,
        ),
        "hist" => sig.named("bins", SyntaxShape::Int, "Number of histogram bins", None),
        "density" => sig
            .named(
                "density-bandwidth",
                SyntaxShape::Number,
                "KDE bandwidth (in data units; default Scott's rule)",
                None,
            )
            .named(
                "density-kernel",
                SyntaxShape::String,
                "KDE kernel: normal | epanechnikov | uniform",
                None,
            )
            .switch("cumulative", "Cumulative density instead of density", None)
            .switch("counts", "Smoothed counts instead of probabilities", None),
        "density_2d" => sig
            .named(
                "grid-size",
                SyntaxShape::Int,
                "Grid size per axis for the 2-D density estimate (--bins is a synonym)",
                None,
            )
            .named(
                "bins",
                SyntaxShape::Int,
                "Alias of --grid-size",
                None,
            )
            .named(
                "cell-padding",
                SyntaxShape::Number,
                "Extra pixels per cell side: closes tile seams (default 0.5); negative opens a gap",
                None,
            ),
        "rect" => sig.named(
            "cell-padding",
            SyntaxShape::Number,
            "Extra pixels per cell side: closes tile seams (default 0.5); negative opens a gap",
            None,
        ),
        "contour" => sig
            .named(
                "z",
                SyntaxShape::String,
                "Value column; omit it to estimate a 2-D density first",
                None,
            )
            .named(
                "levels",
                SyntaxShape::Int,
                "Number of iso-levels (--bins is a synonym)",
                None,
            )
            .named("bins", SyntaxShape::Int, "Alias of --levels", None),
        "text" => sig
            .named("text", SyntaxShape::String, "Label column", None)
            .named("mark-size", SyntaxShape::Number, "Font size", None)
            .named(
                "anchor",
                SyntaxShape::String,
                "Text horizontal anchor: start | middle | end",
                None,
            )
            .named(
                "weight",
                SyntaxShape::String,
                "Text font weight: normal | bold | 100..900",
                None,
            )
            .switch("italic", "Italic text", None),
        "tick" => sig.named("mark-size", SyntaxShape::Number, "Tick thickness", None),
        "polygon" => sig.named(
            "geojson",
            SyntaxShape::String,
            "GeoJSON file to draw; pair it with --coord geo. In `charton plot` the same file is the input",
            None,
        ),
        _ => sig,
    }
}

/// Static examples for a mark. `Box::leak` is used so the example strings can
/// carry the subcommand name while still being `&'static str`; this runs only
/// during plugin registration / `help`.
fn mark_examples(name: &str, mark: &str) -> Vec<Example<'static>> {
    fn ex(description: &'static str, example: String) -> Example<'static> {
        Example {
            example: Box::leak(example.into_boxed_str()),
            description,
            result: None,
        }
    }
    let data = "[[x y g]; [1 2 a] [2 3 b] [3 5 a] [4 4 b]]";
    match mark {
        "point" => vec![ex(
            "Scatter plot of two columns",
            format!("{data} | {name} -x x -y y -c g"),
        )],
        "line" => vec![ex(
            "Line chart with a step interpolation",
            format!("{data} | {name} -x x -y y --interpolation step"),
        )],
        "bar" => vec![ex(
            "Bar chart per category",
            format!("{data} | {name} -x g -y y --aggregate mean"),
        )],
        "density" => vec![ex(
            "Kernel density estimate",
            format!("{data} | {name} -x y"),
        )],
        "hist" => vec![ex(
            "Histogram with 5 bins",
            format!("{data} | {name} -x y --bins 5"),
        )],
        _ => vec![],
    }
}

/// Build a completion list for a flag value.
fn complete_arg(arg_type: ArgType) -> Option<Vec<DynamicSuggestion>> {
    let ArgType::Flag(flag) = arg_type else {
        return None;
    };
    let values: &[(&str, &str)] = match flag.as_ref() {
        "coord" => &[
            ("cartesian", "default"),
            ("polar", "rose / pie / donut"),
            ("geo", "GeoJSON polygons"),
        ],
        "stack" => &[
            ("none", "no stacking"),
            ("stacked", "stack values"),
            ("normalize", "stack to proportions"),
            ("center", "centered stream"),
        ],
        "aggregate" => &[
            ("sum", ""),
            ("mean", ""),
            ("median", ""),
            ("min", ""),
            ("max", ""),
            ("count", ""),
        ],
        "density-kernel" => &[
            ("normal", "Gaussian"),
            ("epanechnikov", ""),
            ("uniform", ""),
        ],
        "shape" => &[
            ("circle", ""),
            ("square", ""),
            ("triangle", ""),
            ("star", ""),
            ("diamond", ""),
            ("pentagon", ""),
            ("hexagon", ""),
            ("octagon", ""),
        ],
        "interpolation" => &[("linear", ""), ("step", ""), ("step-before", "")],
        "anchor" => &[("start", ""), ("middle", ""), ("end", "")],
        "weight" => &[("normal", ""), ("bold", "")],
        "layout" => &[
            ("standard", ""),
            ("jitter", ""),
            ("beeswarm", ""),
            ("quasirandom", ""),
        ],
        "quasirandom-method" => &[("tukey", ""), ("pseudorandom", "")],
        "x-scale" | "y-scale" => &[
            ("linear", ""),
            ("log", ""),
            ("discrete", ""),
            ("temporal", ""),
        ],
        "legend" => &[
            ("left", ""),
            ("right", ""),
            ("top", ""),
            ("bottom", ""),
            ("none", "hide the legend"),
        ],
        "theme" => &[("auto", ""), ("light", ""), ("dark", "")],
        "facet-strategy" => &[("fixed", ""), ("free", ""), ("free_x", ""), ("free_y", "")],
        "color-map" => &[
            ("viridis", ""),
            ("magma", ""),
            ("inferno", ""),
            ("plasma", ""),
            ("cividis", ""),
            ("blues", ""),
            ("greens", ""),
            ("ylgnbu", ""),
        ],
        "layer" => &[
            ("point", "add a point layer"),
            ("line", "add a line layer"),
            ("bar", "add a bar layer"),
            ("rule", "add a rule layer"),
            ("errorbar", "add an error bar layer"),
            ("text", "add a text layer"),
        ],
        _ => return None,
    };
    Some(
        values
            .iter()
            .map(|(value, description)| DynamicSuggestion {
                value: (*value).to_string(),
                description: (!description.is_empty()).then(|| (*description).to_string()),
                ..Default::default()
            })
            .collect(),
    )
}

pub(crate) fn run_chart(
    geom: &str,
    _plugin: &ChartonPlugin,
    engine: &EngineInterface,
    call: &EvaluatedCall,
    input: PipelineData,
) -> Result<PipelineData, LabeledError> {
    let span = call.head;

    let geom = geom.to_string();
    let cfg = Config::load(engine)
        .map_err(|e| LabeledError::new("Invalid charton config").with_label(e, span))?;

    let x: Option<String> = call.get_flag("x")?;
    let y: Option<String> = call.get_flag("y")?;
    let z: Option<String> = call.get_flag("z")?;
    let color: Option<String> = call.get_flag("color")?;
    let y2: Option<String> = call.get_flag("y2")?;
    let text: Option<String> = call.get_flag("text")?;
    let path_group: Option<String> = call.get_flag("path-group")?;
    let transforms = parse_transforms(call.get_flag::<Value>("transform")?, span)?;
    let geojson: Option<String> = call.get_flag("geojson")?;
    let title: Option<String> = call.get_flag("title")?;
    let description: Option<String> = call.get_flag("description")?;
    let x_label: Option<String> = call.get_flag("x-label")?;
    let y_label: Option<String> = call.get_flag("y-label")?;
    let color_label: Option<String> = call.get_flag("color-label")?;
    let x_min = call.get_flag::<f64>("x-min")?;
    let x_max = call.get_flag::<f64>("x-max")?;
    let y_min = call.get_flag::<f64>("y-min")?;
    let y_max = call.get_flag::<f64>("y-max")?;
    let flip = call.has_flag("flip")?;
    let legend_flag: Option<String> = call.get_flag("legend")?;
    let x_angle_flag = call.get_flag::<f64>("x-angle")?;
    let style = Style {
        color: call.get_flag("mark-color")?,
        opacity: call.get_flag::<f64>("opacity")?,
        size: call.get_flag::<f64>("mark-size")?,
        stroke: call.get_flag("stroke")?,
        stroke_width: call.get_flag::<f64>("stroke-width")?,
        shape: call.get_flag("mark-shape")?,
        dash: call
            .get_flag::<String>("dash")?
            .map(|s| parse_dash(&s, span))
            .transpose()?,
        interpolation: call.get_flag("interpolation")?,
        outlier_color: call.get_flag("outlier-color")?,
        anchor: call.get_flag("anchor")?,
        weight: call.get_flag("weight")?,
        italic: if call.has_flag("italic")? {
            Some(true)
        } else {
            None
        },
        layout: call.get_flag("layout")?,
        quasirandom_method: call.get_flag("quasirandom-method")?,
        mark_width: call.get_flag("mark-width")?,
        cell_padding: call.get_flag("cell-padding")?,
        cap_length: call.get_flag("cap-length")?,
        center: if call.has_flag("no-center")? {
            Some(false)
        } else {
            None
        },
        show_outliers: if call.has_flag("no-outliers")? {
            Some(false)
        } else {
            None
        },
        outlier_size: call.get_flag("outlier-size")?,
        loess: call.has_flag("loess")?,
        loess_bandwidth: call.get_flag("loess-bandwidth")?,
    };
    let x_scale = call
        .get_flag::<String>("x-scale")?
        .map(|s| parse_scale(&s, span))
        .transpose()?;
    let y_scale = call
        .get_flag::<String>("y-scale")?
        .map(|s| parse_scale(&s, span))
        .transpose()?;
    let color_map = match call.get_flag::<String>("color-map")? {
        Some(name) => Some(
            config::to_color_map(&name)
                .map_err(|e| LabeledError::new("Invalid color map").with_label(e, span))?,
        ),
        None => cfg.color_map,
    };
    let x_format = call
        .get_flag::<Value>("x-format")?
        .map(|v| parse_label_format(&v, span))
        .transpose()?;
    let y_format = call
        .get_flag::<Value>("y-format")?
        .map(|v| parse_label_format(&v, span))
        .transpose()?;
    let legend_format = call
        .get_flag::<Value>("legend-format")?
        .map(|v| parse_label_format(&v, span))
        .transpose()?;
    let background = call
        .get_flag::<String>("background")?
        .or_else(|| cfg.background.clone());
    let coord = parse_coord(call.get_flag::<String>("coord")?, span)?;
    let inner_radius = call.get_flag::<f64>("inner-radius")?;
    let start_angle = call.get_flag::<f64>("start-angle")?;
    let end_angle = call.get_flag::<f64>("end-angle")?;
    let stack = match call.get_flag::<String>("stack")? {
        Some(s) => Some(parse_stack(&s, span)?),
        None => None,
    };
    let normalize = call.has_flag("normalize")?;
    let size_field: Option<String> = call.get_flag("size")?;
    let shape_field: Option<String> = call.get_flag("shape")?;
    let size_label: Option<String> = call.get_flag("size-label")?;
    let shape_label: Option<String> = call.get_flag("shape-label")?;
    let aggregate = match call.get_flag::<String>("aggregate")? {
        Some(s) => Some(parse_aggregate(&s, span)?),
        None => None,
    };
    // Each mark names the number it reads: `--bins` for a histogram's bins,
    // `--levels` for a contour's iso-lines, `--grid-size` for the 2-D density's
    // cells. All three resolve into the same fields, so the synonyms draw the
    // same chart byte for byte.
    let bins_flag = call.get_flag::<i64>("bins")?.map(|n| n.max(1) as usize);
    let levels_flag = call.get_flag::<i64>("levels")?.map(|n| n.max(1) as usize);
    let grid_flag = call
        .get_flag::<i64>("grid-size")?
        .map(|n| n.max(1) as usize);
    let bins = bins_flag.or(levels_flag).or(grid_flag);
    let levels = levels_flag.or(bins_flag);
    let grid_size = grid_flag.or(bins_flag);
    let x_expand = parse_expansion(call.get_flag::<Value>("x-expand")?, "--x-expand", span)?;
    let y_expand = parse_expansion(call.get_flag::<Value>("y-expand")?, "--y-expand", span)?;
    let margins = match call.get_flag::<String>("margins")? {
        Some(s) => Some(parse_margins(&s, span)?),
        None => None,
    };
    let x_ticks = parse_ticks(call.get_flag::<Value>("x-ticks")?, span)?;
    let y_ticks = parse_ticks(call.get_flag::<Value>("y-ticks")?, span)?;
    // Per-chart only: `None` leaves charton's automatic, label-aware fit alone.
    let tick_count = call
        .get_flag::<i64>("tick-count")?
        .map(|n| n.max(1) as usize);
    let density_bandwidth = call.get_flag::<f64>("density-bandwidth")?;
    let density_kernel = match call.get_flag::<String>("density-kernel")? {
        Some(s) => Some(parse_kernel(&s, span)?),
        None => None,
    };
    let density_cumulative = call.has_flag("cumulative")?;
    let density_counts = call.has_flag("counts")?;
    let inline_style = inline_style_token(call, span)?;
    let mut delivery =
        DeliveryOptions::from_call(engine, call, &cfg, span, inline_style.as_deref())?;

    let palette = match &cfg.palette {
        Some(p) => Some(
            config::to_color_palette(p)
                .map_err(|e| LabeledError::new("Invalid palette").with_label(e, span))?,
        ),
        None => None,
    };

    // Faceting: --facet-wrap, or --facet-row + --facet-col.
    let facet_strategy = call
        .get_flag::<String>("facet-strategy")?
        .unwrap_or_else(|| "fixed".to_string());
    let facet = match (
        call.get_flag::<String>("facet-wrap")?,
        call.get_flag::<String>("facet-row")?,
        call.get_flag::<String>("facet-col")?,
    ) {
        (Some(field), _, _) => {
            let mut spec = FacetSpec::wrap(&field).with_strategy(facet_strategy.as_str());
            if let Some(cols) = call.get_flag::<i64>("facet-columns")? {
                spec = spec.with_columns(cols.max(1) as usize);
            }
            Some(spec)
        }
        (None, Some(row), Some(col)) => {
            Some(FacetSpec::grid(&row, &col).with_strategy(facet_strategy.as_str()))
        }
        (None, Some(_), None) | (None, None, Some(_)) => {
            return Err(LabeledError::new("Incomplete facet")
                .with_label("--facet-row and --facet-col must be given together", span));
        }
        (None, None, None) => None,
    };

    // 1. Ingest the pipeline and resolve file-backed inputs.
    let values: Vec<Value> = input.into_iter().collect();
    let geojson_path = match geojson.as_deref() {
        Some(p) => {
            let requested = Path::new(p);
            Some(if requested.is_absolute() {
                requested.to_path_buf()
            } else {
                Path::new(&engine.get_current_dir()?).join(requested)
            })
        }
        None => None,
    };

    // 2. Combine the primary layer with any `--layer` overlays.
    let primary = LayerOpts {
        geom: geom.clone(),
        x: x.clone(),
        y: y.clone(),
        z: z.clone(),
        y2: y2.clone(),
        color: color.clone(),
        text: text.clone(),
        path_group: path_group.clone(),
        transforms: transforms.clone(),
        style: style.clone(),
        x_scale,
        y_scale,
        stack,
        normalize,
        size_field,
        shape_field,
        aggregate,
        bins,
        levels,
        grid_size,
        x_expand,
        y_expand,
        density_bandwidth,
        density_kernel,
        density_cumulative,
        density_counts,
    };
    let layers = parse_layers(call.get_flag::<Value>("layer")?, &primary, span)?;

    // Domain overrides must be complete pairs.
    let x_domain = domain_pair(x_min, x_max, "--x-min", "--x-max", span)?;
    let y_domain = domain_pair(y_min, y_max, "--y-min", "--y-max", span)?;

    let grid = if call.has_flag("grid")? {
        Some(true)
    } else if call.has_flag("no-grid")? {
        Some(false)
    } else {
        cfg.grid
    };
    let legend = match legend_flag {
        Some(s) => Some(
            LegendSetting::parse(&s)
                .map_err(|e| LabeledError::new("Invalid legend").with_label(e, span))?,
        ),
        None => cfg.legend,
    };
    let theme = resolve_theme(
        call.get_flag::<String>("theme")?
            .or_else(|| cfg.theme.clone()),
        span,
    )?;
    delivery.presentation.theme = Some(delivery.preset(theme));

    // 3. Build the (layered) chart.
    let opts = BuildOpts {
        primary,
        layers,
        title: title.as_deref(),
        description: description.as_deref(),
        x_label: x_label.as_deref(),
        y_label: y_label.as_deref(),
        color_label: color_label.as_deref(),
        x_domain,
        y_domain,
        flip,
        geojson: geojson_path.as_deref(),
        facet,
        grid,
        palette,
        legend,
        x_angle: x_angle_flag.or(cfg.x_angle),
        background,
        color_map,
        x_format,
        y_format,
        legend_format,
        coord,
        inner_radius,
        start_angle,
        end_angle,
        size_label: size_label.as_deref(),
        shape_label: shape_label.as_deref(),
        margins,
        x_ticks,
        y_ticks,
        tick_count,
        presentation: delivery.presentation,
        span,
    };
    let chart = build_chart(&values, &opts, engine)?;
    deliver(chart, &delivery, span)
}

/// Delivery choices resolved from a command line and the plugin config.
///
/// Every command that ends in a chart uses this one resolution: flag first,
/// then the plugin config, then the default. `charton render` and the mark
/// commands therefore put the same canvas, density and inline protocol behind
/// the same flags; only the source of the chart differs. The destination itself
/// is decided by `charton::delivery`, which the CLI runs as well, so the two
/// front-ends cannot disagree about what `-o`, `--raw` and `--inline`
/// mean.
/// The renderer named after `--inline` on a mark command.
///
/// Nushell has no optional flag values, so the renderer occupies one optional
/// positional slot: `--inline kitty` is the switch plus the token `kitty`.
/// A renderer without `--inline` is refused instead of silently ignored.
fn inline_style_token(call: &EvaluatedCall, span: Span) -> Result<Option<String>, LabeledError> {
    let style = call.opt::<String>(0)?;
    match (call.has_flag("inline")?, style) {
        (true, style) => Ok(style),
        (false, Some(_)) => Err(LabeledError::new("A renderer needs --inline")
            .with_label("write `--inline kitty`, not just `kitty`", span)),
        (false, None) => Ok(None),
    }
}

/// The optional document and renderer of `charton render`.
///
/// The signature gives the document one optional positional slot and the
/// renderer another, so `charton render chart.json --inline kitty` and
/// `open chart.json | charton render --inline kitty` both work. When only one
/// token is present, a known renderer name is the renderer (no document path)
/// and anything else is the document.
fn render_positionals(
    call: &EvaluatedCall,
    span: Span,
) -> Result<(Option<String>, Option<String>), LabeledError> {
    let has_inline = call.has_flag("inline")?;
    let tokens: Vec<String> = call
        .positional
        .iter()
        .filter_map(|value| value.as_str().ok().map(str::to_owned))
        .collect();

    match tokens.as_slice() {
        [] => Ok((None, None)),
        [token] => {
            if has_inline && InlineStyle::parse(token).is_ok() {
                Ok((None, Some(token.clone())))
            } else {
                Ok((Some(token.clone()), None))
            }
        }
        [first, second] => {
            if !has_inline {
                return Err(
                    LabeledError::new("Only one document path may be given").with_label(
                        "a second positional argument follows `--inline` and names a renderer",
                        span,
                    ),
                );
            }
            // The usual order is document then renderer; a renderer first also
            // works, because a token that is not a known renderer is the path.
            let style_index = if InlineStyle::parse(second).is_ok() {
                1
            } else if InlineStyle::parse(first).is_ok() {
                0
            } else {
                1
            };
            let spec = if style_index == 0 { second } else { first };
            let style = if style_index == 0 { first } else { second };
            Ok((Some(spec.clone()), Some(style.clone())))
        }
        _ => Err(LabeledError::new("Too many arguments").with_label(
            "expected a document path and, after `--inline`, a renderer",
            span,
        )),
    }
}

struct DeliveryOptions {
    plan: Plan,
    /// Canvas, density, typography and terminal cell size. One definition is
    /// shared with the CLI, so the two front-ends use the same defaults.
    presentation: Presentation,
}

impl DeliveryOptions {
    /// The light or dark preset for this delivery, when the caller left it to
    /// `auto`.
    ///
    /// The chart is read on the terminal's own background, so drawing inline
    /// picks the terminal's preset; a file is looked at on its own, so it keeps
    /// the light one unless `COLORFGBG` says otherwise.
    fn preset(&self, requested: Option<ThemeMode>) -> ThemeMode {
        requested.unwrap_or_else(|| {
            if self.plan.terminal.is_some() {
                terminal::theme_mode_for_terminal()
            } else {
                terminal::theme_mode_from_environment()
            }
        })
    }

    fn from_call(
        engine: &EngineInterface,
        call: &EvaluatedCall,
        cfg: &Config,
        span: Span,
        inline_style: Option<&str>,
    ) -> Result<Self, LabeledError> {
        let scale_flag = call.get_flag::<f64>("scale")?;
        // The command line wins for one command; the environment and the config
        // are the per-machine defaults. There is deliberately no terminal-brand
        // detection: the text renderer needs nothing from the terminal, and the
        // bitmap protocols are not discoverable portably.
        let named = inline_style
            .map(str::to_owned)
            .or_else(|| std::env::var("CHARTON_INLINE_STYLE").ok())
            .or_else(|| cfg.inline_style.clone());
        let renderer = match named.as_deref() {
            Some(name) => InlineStyle::parse(name)
                .map_err(|e| LabeledError::new("Invalid inline style").with_label(e, span))?,
            None => InlineStyle::default(),
        };

        let mut presentation = Presentation::default();
        presentation.width = call
            .get_flag::<i64>("width")?
            .map(|v| v.max(16) as u32)
            .or(cfg.width)
            .unwrap_or(presentation.width);
        presentation.height = call
            .get_flag::<i64>("height")?
            .map(|v| v.max(16) as u32)
            .or(cfg.height)
            .unwrap_or(presentation.height);
        // `None` keeps charton's default (1.0: the PNG is exactly
        // `width × height`). A non-positive value is treated as absent.
        presentation.scale = scale_flag
            .map(|v| v as f32)
            .or(cfg.scale)
            .filter(|s| *s > 0.0);
        presentation.font_scale = call
            .get_flag::<f64>("font-scale")?
            .or(cfg.font_scale)
            .filter(|s| *s > 0.0)
            .unwrap_or(terminal::DEFAULT_FONT_SCALE);
        presentation.cell_w = cfg
            .cell_width
            .map(|v| v as usize)
            .unwrap_or(terminal::DEFAULT_CELL_W);
        presentation.cell_h = cfg
            .cell_height
            .map(|v| v as usize)
            .unwrap_or(terminal::DEFAULT_CELL_H);

        let plan = Request {
            output: call
                .get_flag::<String>("output")?
                .map(|path| resolve_path(engine, &path))
                .transpose()?,
            raw: call.has_flag("raw")?,
            png: call.has_flag("png")?,
            inline: call.has_flag("inline")?,
            renderer,
            // A plugin in stdio mode has no terminal on stdout: the protocol
            // runs over it.
            stdout_is_terminal: !engine.is_using_stdio() && std::io::stdout().is_terminal(),
            stdout_reserved: false,
        }
        .plan()
        .map_err(|e| LabeledError::new("Cannot deliver the chart").with_label(e, span))?;

        Ok(Self { plan, presentation })
    }
}

/// Send a finished chart where the command asked for it.
///
/// `charton render` and the mark commands share this tail, so an inline chart,
/// a saved file and a `--raw` value can never diverge between a document and a
/// flag recipe. `-o` writes a file, `--inline` draws the chart, `--raw` returns
/// the bytes; the first two compose, and `--raw` never touches the terminal.
fn deliver(
    chart: LayeredChart,
    opts: &DeliveryOptions,
    span: Span,
) -> Result<PipelineData, LabeledError> {
    if let Some(style) = opts.plan.terminal {
        let (cols, rows) = terminal_size::terminal_size()
            .map(|(w, h)| (w.0 as usize, h.0 as usize))
            .unwrap_or((terminal::FALLBACK_COLS, terminal::FALLBACK_ROWS));
        let (max_cols, max_rows) = terminal::cell_budget(cols, rows);

        // The library selects the renderer and frames the cursor; the plugin
        // only decides that stdout is the destination.
        let inline_error =
            |e: String| LabeledError::new("Inline rendering failed").with_label(e, span);
        let frame =
            terminal::frame_for_chart(&chart, &opts.presentation, style, max_cols, max_rows)
                .map_err(inline_error)?;

        let mut out = std::io::stdout().lock();
        frame
            .write_to(&mut out)
            .and_then(|()| out.flush())
            .map_err(|e| {
                inline_error(format!(
                    "could not write the {} chart to the terminal: {e}",
                    style.name()
                ))
            })?;
    }

    // Save a copy, so `-o` works whether or not the terminal also shows the
    // chart. Plugins run with their executable's directory as the process CWD,
    // so relative paths were already resolved against the shell context.
    if let Some(path) = opts.plan.save.as_deref() {
        write_output(&chart, path, span)?;
    }

    if let Some(format) = opts.plan.emit {
        return match format {
            Format::Png => {
                let bytes = render::to_png(&chart)
                    .map_err(|e| LabeledError::new("PNG rendering failed").with_label(e, span))?;
                Ok(Value::binary(bytes, span).into_pipeline_data())
            }
            Format::Svg => {
                let svg = render::to_svg(&chart)
                    .map_err(|e| LabeledError::new("SVG rendering failed").with_label(e, span))?;
                Ok(Value::string(svg, span).into_pipeline_data())
            }
        };
    }

    // Drawn or saved already? Return nothing; otherwise hand the SVG back, so a
    // plain `... | charton bar | save plot.svg` still works.
    if opts.plan.terminal.is_some() || opts.plan.save.is_some() {
        return Ok(Value::nothing(span).into_pipeline_data());
    }
    let svg = render::to_svg(&chart)
        .map_err(|e| LabeledError::new("SVG rendering failed").with_label(e, span))?;
    Ok(Value::string(svg, span).into_pipeline_data())
}

/// `charton render`: a document plus optional pipeline data into a chart.
///
/// The document may come from a path argument or from the pipeline. When a
/// path is given the pipeline is the table; when the document itself arrives
/// through the pipeline, its rows must be inline. `data.url` is not resolved in
/// that case because the plugin has no document directory to anchor it to. The
/// exception is a geo-coordinate document read from a path: its GeoJSON source
/// is loaded relative to that document.
fn run_render(
    engine: &EngineInterface,
    call: &EvaluatedCall,
    input: PipelineData,
) -> Result<PipelineData, LabeledError> {
    let span = call.head;
    let cfg = Config::load(engine)
        .map_err(|e| LabeledError::new("Invalid charton config").with_label(e, span))?;
    let (document, inline_style) = render_positionals(call, span)?;
    let mut delivery =
        DeliveryOptions::from_call(engine, call, &cfg, span, inline_style.as_deref())?;

    let values: Vec<Value> = input.into_iter().collect();
    let document_path = document
        .as_deref()
        .map(|path| resolve_path(engine, path))
        .transpose()?;
    let (mut document, table) = match document_path.as_ref() {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| {
                LabeledError::new("Cannot read the chart document")
                    .with_label(format!("{}: {e}", path.display()), span)
            })?;
            (parse_json(&text, span)?, Some(values))
        }
        None => (document_from_pipeline(&values, engine, span)?, None),
    };
    let table = table.filter(|values| !values.is_empty());

    // A piped table is the data source: it replaces whatever `data` the
    // document names. The dialect still requires a root source, so the document
    // records `url: "-"` — the same caller-supplied convention the CLI uses for
    // stdin — and the rows below come from the table.
    if table.is_some()
        && let Some(object) = document.as_object_mut()
    {
        object.insert("data".to_owned(), serde_json::json!({ "url": "-" }));
    }

    let spec = chart_spec::from_value(&document).map_err(|errors| {
        LabeledError::new("The chart document is invalid").with_label(diagnostics(&errors), span)
    })?;

    let data = match table {
        Some(values) => Table::from_values(&values, span)?.to_dataset()?,
        None => {
            let inline = chart_spec::inline_dataset_of(&spec).map_err(|e| {
                LabeledError::new("The document's inline data is invalid")
                    .with_label(e.to_string(), span)
            })?;
            match inline {
                Some(data) => data,
                // GeoJSON is the one document data source the shell cannot
                // hand over as a pipeline table: its rows are geometry, not
                // records. A document read from a path anchors the relative URL.
                None if is_geo(&spec) => {
                    let Some(path) = document_path.as_deref() else {
                        return Err(LabeledError::new("The document has no rows to draw")
                            .with_label(
                                "a geo-coordinate document read from the pipeline cannot reference files; \
                                 pass its path instead (`charton render chart.json`)",
                                span,
                            ));
                    };
                    geo_dataset_from_document(&spec, path, span)?
                }
                None => {
                    let label = if spec
                        .data
                        .as_ref()
                        .and_then(|data| data.url.as_deref())
                        .is_some()
                    {
                        "the plugin draws tables from the pipeline, not from `data.url`: `open sales.csv | charton render chart.json`"
                    } else {
                        "inline `data.values`, or pipe the table: `open sales.csv | charton render chart.json`"
                    };
                    return Err(LabeledError::new("The document has no rows to draw")
                        .with_label(label, span));
                }
            }
        }
    };

    let errors = chart_spec::validate_with_data(&spec, &data);
    if !errors.is_empty() {
        return Err(LabeledError::new("The chart document has problems")
            .with_label(diagnostics(&errors), span));
    }
    let chart = chart_spec::lower(&spec, data).map_err(|errors| {
        LabeledError::new("The chart could not be built").with_label(diagnostics(&errors), span)
    })?;

    // The document owns the grammar and the theme; the entry point owns the
    // canvas. A document that names no theme gets the light/dark preset of
    // whatever it is being sent to, exactly as a mark command does.
    if spec.theme.is_none() {
        delivery.presentation.theme = Some(delivery.preset(None));
    }
    let chart = delivery.presentation.apply(chart);

    deliver(chart, &delivery, span)
}

/// Whether this document uses the geographic coordinate system.
fn is_geo(spec: &chart_spec::Spec) -> bool {
    spec.charton.as_ref().and_then(|ext| ext.coord) == Some(chart_spec::CoordSpec::Geo)
}

/// Load the GeoJSON a geo-coordinate document names.
///
/// A relative path is resolved against the document's directory. This is the
/// one data source the plugin reads itself because a GeoJSON FeatureCollection
/// is geometry, not a pipeline table.
fn geo_dataset_from_document(
    spec: &chart_spec::Spec,
    document_path: &Path,
    span: Span,
) -> Result<Dataset, LabeledError> {
    let url = spec
        .data
        .as_ref()
        .and_then(|data| data.url.as_deref())
        .ok_or_else(|| {
            LabeledError::new("The geo-coordinate document names no GeoJSON").with_label(
                "Add `data.url` pointing at a `.geojson` FeatureCollection.",
                span,
            )
        })?;

    let requested = Path::new(url);
    let path = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        document_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(requested)
    };

    let text = std::fs::read_to_string(&path).map_err(|e| {
        LabeledError::new("Cannot read the GeoJSON")
            .with_label(format!("{}: {e}", path.display()), span)
    })?;
    geojson_to_dataset(&text)
        .map_err(|e| LabeledError::new("The GeoJSON is invalid").with_label(e.to_string(), span))
}

/// Read the document the pipeline carries.
///
/// `open chart.json` yields a record and `open --raw chart.json` a string, so
/// both are accepted, as is a bare path. A table is data, not a document.
fn document_from_pipeline(
    values: &[Value],
    engine: &EngineInterface,
    span: Span,
) -> Result<serde_json::Value, LabeledError> {
    let [value] = values else {
        return Err(LabeledError::new("No chart document").with_label(
            "pass a document path (`charton render chart.json`), or pipe one (`open chart.json | charton render`)",
            span,
        ));
    };
    match value {
        Value::Record { .. } => value_to_json(value).map_err(|kind| {
            LabeledError::new("The document holds a value JSON cannot express")
                .with_label(format!("{kind} is not part of the chart dialect"), span)
        }),
        Value::String { val, .. } => {
            if val.trim_start().starts_with('{') {
                parse_json(val, span)
            } else {
                let path = resolve_path(engine, val)?;
                let text = std::fs::read_to_string(&path).map_err(|e| {
                    LabeledError::new("Cannot read the chart document")
                        .with_label(format!("{}: {e}", path.display()), span)
                })?;
                parse_json(&text, span)
            }
        }
        other => Err(LabeledError::new("No chart document").with_label(
            format!(
                "found a {}, not a document; a table is the data, so pass the document too",
                other.get_type()
            ),
            span,
        )),
    }
}

/// Turn the values a JSON document is made of into their JSON form.
fn value_to_json(value: &Value) -> Result<serde_json::Value, String> {
    use serde_json::Value as Json;
    Ok(match value {
        Value::Nothing { .. } => Json::Null,
        Value::Bool { val, .. } => Json::Bool(*val),
        Value::Int { val, .. } => Json::Number((*val).into()),
        Value::Float { val, .. } => serde_json::Number::from_f64(*val)
            .map(Json::Number)
            .unwrap_or(Json::Null),
        Value::String { val, .. } => Json::String(val.clone()),
        Value::List { vals, .. } => Json::Array(
            vals.iter()
                .map(value_to_json)
                .collect::<Result<Vec<_>, _>>()?,
        ),
        Value::Record { val, .. } => {
            let mut map = serde_json::Map::with_capacity(val.len());
            for (key, item) in val.iter() {
                map.insert(key.clone(), value_to_json(item)?);
            }
            Json::Object(map)
        }
        other => return Err(other.get_type().to_string()),
    })
}

fn parse_json(text: &str, span: Span) -> Result<serde_json::Value, LabeledError> {
    serde_json::from_str(text).map_err(|e| {
        LabeledError::new("The chart document is not valid JSON").with_label(e.to_string(), span)
    })
}

/// One actionable line per diagnostic: pointer, code, message, fix.
fn diagnostics(errors: &[SpecError]) -> String {
    errors
        .iter()
        .map(|error| {
            let mut line = if error.at.is_empty() {
                format!("{}: {}", error.code, error.message)
            } else {
                format!("{}: {}: {}", error.at, error.code, error.message)
            };
            if let Some(hint) = &error.hint {
                line.push_str(&format!(" ({hint})"));
            }
            if !error.expected.is_empty() {
                line.push_str(&format!(" expected: {}", error.expected.join(", ")));
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Resolve a path against the shell's current directory.
///
/// Plugins run with their executable's directory as the process CWD, so every
/// path a user types has to be anchored to the shell context instead.
fn resolve_path(engine: &EngineInterface, path: &str) -> Result<PathBuf, LabeledError> {
    let requested = Path::new(path);
    Ok(if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        Path::new(&engine.get_current_dir()?).join(requested)
    })
}

/// One chart layer: the mark to draw and the columns that feed it.
///
/// Only `geom` is required. When a `--layer` overlay omits a field, it falls
/// back to the primary layer, so an overlay only states what it changes.
#[derive(Clone)]
struct LayerOpts {
    geom: String,
    x: Option<String>,
    y: Option<String>,
    /// Scalar field for `contour`.
    z: Option<String>,
    y2: Option<String>,
    color: Option<String>,
    text: Option<String>,
    /// Column grouping rows into one `path`/`polygon`.
    path_group: Option<String>,
    /// Ordered transforms applied to the table before the mark runs. Each one
    /// replaces the table, exactly like charton's public `transform_*` steps.
    transforms: Vec<TransformSpec>,
    /// Style for this layer. Extra layers inherit the primary's unless the
    /// layer record carries its own `style` record.
    style: Style,
    x_scale: Option<Scale>,
    y_scale: Option<Scale>,
    /// Stacking mode, in the document's vocabulary: `zero`, `normalize`,
    /// `center`, `none`. `--stack stacked` parses to `zero`.
    stack: Option<StackKind>,
    normalize: bool,
    size_field: Option<String>,
    shape_field: Option<String>,
    /// Aggregate operator, as the document's own value (`avg` parses to `Mean`).
    aggregate: Option<AggregateSpec>,
    /// Bin count: histogram bins, and the bin any other mark opts into.
    bins: Option<usize>,
    /// `contour` iso-levels (`--levels`); `--bins` is accepted as an alias.
    levels: Option<usize>,
    /// `density_2d` cells per axis (`--grid-size`); `--bins` is an alias.
    grid_size: Option<usize>,
    /// `--x-expand`: see [`parse_expansion`].
    x_expand: Option<Expansion>,
    y_expand: Option<Expansion>,
    density_bandwidth: Option<f64>,
    density_kernel: Option<KernelType>,
    density_cumulative: bool,
    density_counts: bool,
}

/// One step of a `--transform` chain: a Nushell record mapped onto a charton
/// public transform. The vocabulary is closed — this is the whole list.
#[derive(Clone)]
enum TransformSpec {
    Density(DensityTransform),
    Density2D(Density2DTransform),
    Contour(ContourTransform),
    /// `transform_calculate`: add a column from a Nushell closure run per row.
    Calculate {
        as_: String,
        expr: Value,
    },
    /// `center` is the categorical column the band sits on. It is kept here so
    /// the encoder can label the x axis with it (`with_category_labels`), which
    /// is what lets a hand-written violin/ridge share a discrete scale with points.
    Band {
        transform: BandTransform,
        center: Option<String>,
    },
    QuantileBox {
        transform: QuantileBoxTransform,
        category: Option<String>,
    },
    Window(WindowTransform),
}

/// The whole chart: every layer, plus the options that are shared across them
/// (title, theme, facets, coordinate system, size) rather than belonging to one
/// mark.
struct BuildOpts<'a> {
    primary: LayerOpts,
    layers: Vec<LayerOpts>,
    title: Option<&'a str>,
    description: Option<&'a str>,
    x_label: Option<&'a str>,
    y_label: Option<&'a str>,
    color_label: Option<&'a str>,
    x_domain: Option<(f64, f64)>,
    y_domain: Option<(f64, f64)>,
    flip: bool,
    geojson: Option<&'a Path>,
    facet: Option<FacetSpec>,
    grid: Option<bool>,
    palette: Option<ColorPalette>,
    legend: Option<LegendSetting>,
    x_angle: Option<f64>,
    background: Option<String>,
    color_map: Option<ColorMap>,
    x_format: Option<LabelFormat>,
    y_format: Option<LabelFormat>,
    legend_format: Option<LabelFormat>,
    coord: Option<CoordSystem>,
    inner_radius: Option<f64>,
    start_angle: Option<f64>,
    end_angle: Option<f64>,
    size_label: Option<&'a str>,
    shape_label: Option<&'a str>,
    margins: Option<[f64; 4]>,
    x_ticks: Option<Vec<f64>>,
    y_ticks: Option<Vec<f64>>,
    tick_count: Option<usize>,
    /// The canvas, density, typography and theme the entry point applies. The
    /// document/mark grammar never sets these.
    presentation: Presentation,
    span: Span,
}

/// Mark-level visual overrides for one layer.
///
/// Every field is optional: `None` (or `false` for `loess`) keeps the mark's own
/// default. The primary layer fills these from its CLI flags; a `--layer` may
/// carry a `style` record that overrides them for that layer only. A flag a mark
/// does not declare is rejected by the CLI parser, and an unknown key in a
/// `style` record is rejected by [`parse_style_record`].
#[derive(Clone, Default)]
struct Style {
    color: Option<String>,
    opacity: Option<f64>,
    size: Option<f64>,
    stroke: Option<String>,
    stroke_width: Option<f64>,
    shape: Option<String>,
    dash: Option<Vec<f64>>,
    interpolation: Option<String>,
    outlier_color: Option<String>,
    anchor: Option<String>,
    weight: Option<String>,
    italic: Option<bool>,
    layout: Option<String>,
    quasirandom_method: Option<String>,
    mark_width: Option<f64>,
    cell_padding: Option<f64>,
    cap_length: Option<f64>,
    /// `Some(false)` when `--no-center` is given; `None` keeps the default.
    center: Option<bool>,
    /// `Some(false)` when `--no-outliers` is given.
    show_outliers: Option<bool>,
    outlier_size: Option<f64>,
    loess: bool,
    loess_bandwidth: Option<f64>,
}

fn style_point(mut m: MarkPoint, s: &Style) -> MarkPoint {
    if let Some(c) = &s.color {
        m = m.with_color(c.as_str());
    }
    if let Some(o) = s.opacity {
        m = m.with_opacity(o);
    }
    if let Some(v) = s.size {
        m = m.with_size(v);
    }
    if let Some(c) = &s.stroke {
        m = m.with_stroke(c.as_str());
    }
    if let Some(w) = s.stroke_width {
        m = m.with_stroke_width(w);
    }
    if let Some(shape) = &s.shape {
        m = m.with_shape(shape.as_str());
    }
    if let Some(layout) = &s.layout {
        m = m.with_layout(layout.as_str());
    }
    if let Some(method) = &s.quasirandom_method {
        m = m.with_quasirandom_method(method.as_str());
    }
    if let Some(w) = s.mark_width {
        m = m.with_width(w);
    }
    m
}

fn style_line(mut m: MarkLine, s: &Style) -> MarkLine {
    if let Some(c) = &s.color {
        m = m.with_color(c.as_str());
    }
    if let Some(o) = s.opacity {
        m = m.with_opacity(o);
    }
    if let Some(w) = s.stroke_width {
        m = m.with_stroke_width(w);
    }
    if let Some(dash) = &s.dash {
        m = m.with_dash(dash.clone());
    }
    if let Some(interpolation) = &s.interpolation {
        m = m.with_interpolation(interpolation.as_str());
    }
    if s.loess || s.loess_bandwidth.is_some() {
        m = m.with_loess(true);
    }
    if let Some(bw) = s.loess_bandwidth {
        m = m.with_loess_bandwidth(bw);
    }
    m
}

fn style_bar(mut m: MarkBar, s: &Style) -> MarkBar {
    if let Some(c) = &s.color {
        m = m.with_color(c.as_str());
    }
    if let Some(o) = s.opacity {
        m = m.with_opacity(o);
    }
    if let Some(c) = &s.stroke {
        m = m.with_stroke(c.as_str());
    }
    if let Some(w) = s.stroke_width {
        m = m.with_stroke_width(w);
    }
    if let Some(w) = s.mark_width {
        m = m.with_width(w);
    }
    m
}

fn style_area(mut m: MarkArea, s: &Style) -> MarkArea {
    if let Some(c) = &s.color {
        m = m.with_color(c.as_str());
    }
    if let Some(o) = s.opacity {
        m = m.with_opacity(o);
    }
    if let Some(c) = &s.stroke {
        m = m.with_stroke(c.as_str());
    }
    if let Some(w) = s.stroke_width {
        m = m.with_stroke_width(w);
    }
    m
}

fn style_rect(mut m: MarkRect, s: &Style) -> MarkRect {
    if let Some(c) = &s.color {
        m = m.with_color(c.as_str());
    }
    if let Some(o) = s.opacity {
        m = m.with_opacity(o);
    }
    if let Some(c) = &s.stroke {
        m = m.with_stroke(c.as_str());
    }
    if let Some(w) = s.stroke_width {
        m = m.with_stroke_width(w);
    }
    if let Some(p) = s.cell_padding {
        m = m.with_cell_padding(p);
    }
    m
}

fn style_polygon(mut m: MarkPolygon, s: &Style) -> MarkPolygon {
    if let Some(c) = &s.color {
        m = m.with_fill(c.as_str());
    }
    if let Some(o) = s.opacity {
        m = m.with_opacity(o);
    }
    if let Some(c) = &s.stroke {
        m = m.with_stroke(c.as_str());
    }
    if let Some(w) = s.stroke_width {
        m = m.with_stroke_width(w);
    }
    if let Some(d) = &s.dash {
        m = m.with_dash(d.clone());
    }
    m
}

fn style_path(mut m: MarkPath, s: &Style) -> MarkPath {
    if let Some(c) = &s.color {
        m = m.with_stroke(c.as_str());
    }
    if let Some(o) = s.opacity {
        m = m.with_opacity(o);
    }
    if let Some(c) = &s.stroke {
        m = m.with_stroke(c.as_str());
    }
    if let Some(w) = s.stroke_width {
        m = m.with_stroke_width(w);
    }
    if let Some(d) = &s.dash {
        m = m.with_dash(d.clone());
    }
    m
}

fn style_boxplot(mut m: MarkBoxplot, s: &Style) -> MarkBoxplot {
    if let Some(c) = &s.color {
        m = m.with_color(c.as_str());
    }
    if let Some(o) = s.opacity {
        m = m.with_opacity(o);
    }
    if let Some(c) = &s.stroke {
        m = m.with_stroke(c.as_str());
    }
    if let Some(w) = s.stroke_width {
        m = m.with_stroke_width(w);
    }
    if let Some(c) = &s.outlier_color {
        m = m.with_outlier_color(c.as_str());
    }
    if let Some(w) = s.mark_width {
        m = m.with_width(w);
    }
    if let Some(show) = s.show_outliers {
        m = m.with_outliers(show);
    }
    if let Some(size) = s.outlier_size {
        m = m.with_outlier_size(size);
    }
    m
}

fn style_violin(mut m: MarkViolin, s: &Style) -> MarkViolin {
    if let Some(c) = &s.color {
        m = m.with_color(c.as_str());
    }
    if let Some(o) = s.opacity {
        m = m.with_opacity(o);
    }
    if let Some(c) = &s.stroke {
        m = m.with_stroke(c.as_str());
    }
    if let Some(w) = s.stroke_width {
        m = m.with_stroke_width(w);
    }
    m
}

fn style_tick(mut m: MarkTick, s: &Style) -> MarkTick {
    if let Some(c) = &s.color {
        m = m.with_color(c.as_str());
    }
    if let Some(o) = s.opacity {
        m = m.with_opacity(o);
    }
    if let Some(c) = &s.stroke {
        m = m.with_stroke(c.as_str());
    }
    if let Some(v) = s.size {
        m = m.with_thickness(v);
    }
    m
}

fn style_text(mut m: MarkText, s: &Style) -> MarkText {
    if let Some(c) = &s.color {
        m = m.with_color(c.as_str());
    }
    if let Some(o) = s.opacity {
        m = m.with_opacity(o);
    }
    if let Some(v) = s.size {
        m = m.with_size(v);
    }
    if let Some(anchor) = &s.anchor {
        m = m.with_anchor(anchor.as_str());
    }
    if let Some(weight) = &s.weight {
        m = m.with_weight(weight.as_str());
    }
    if let Some(italic) = s.italic {
        m = m.with_italic(italic);
    }
    m
}

fn style_rule(mut m: MarkRule, s: &Style) -> MarkRule {
    if let Some(c) = &s.color {
        m = m.with_color(c.as_str());
    }
    if let Some(o) = s.opacity {
        m = m.with_opacity(o);
    }
    if let Some(w) = s.stroke_width {
        m = m.with_stroke_width(w);
    }
    m
}

fn style_errorbar(mut m: MarkErrorBar, s: &Style) -> MarkErrorBar {
    if let Some(c) = &s.color {
        m = m.with_color(c.as_str());
    }
    if let Some(o) = s.opacity {
        m = m.with_opacity(o);
    }
    if let Some(w) = s.stroke_width {
        m = m.with_stroke_width(w);
    }
    if let Some(w) = s.mark_width {
        m = m.with_width(w);
    }
    if let Some(l) = s.cap_length {
        m = m.with_cap_length(l);
    }
    if let Some(show) = s.center {
        m = m.with_center(show);
    }
    m
}

fn chart_err(span: Span, e: ChartonError) -> LabeledError {
    LabeledError::new("Chart build error").with_label(e.to_string(), span)
}

fn missing(geom: &str, what: &str, span: Span) -> LabeledError {
    LabeledError::new("Missing required option")
        .with_label(format!("`charton {geom}` requires {what}"), span)
}

/// Combine a min/max flag pair, requiring both or neither.
fn domain_pair(
    min: Option<f64>,
    max: Option<f64>,
    min_flag: &str,
    max_flag: &str,
    span: Span,
) -> Result<Option<(f64, f64)>, LabeledError> {
    match (min, max) {
        (Some(a), Some(b)) => Ok(Some((a, b))),
        (None, None) => Ok(None),
        _ => Err(LabeledError::new("Incomplete domain").with_label(
            format!("{min_flag} and {max_flag} must be given together"),
            span,
        )),
    }
}

/// Check every column named by the layers against the pipeline table, so a typo
/// reports the available columns instead of a low-level charton error.
fn validate_columns(table: &Table, opts: &BuildOpts<'_>) -> Result<(), LabeledError> {
    let span = opts.span;
    let available: Vec<&str> = table
        .columns
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    let check = |col: &Option<String>, flag: &str| -> Result<(), LabeledError> {
        let Some(name) = col else { return Ok(()) };
        if !available.contains(&name.as_str()) {
            return Err(LabeledError::new("Unknown column").with_label(
                format!(
                    "`{flag}` refers to column '{name}', but the table only has: {}",
                    available.join(", ")
                ),
                span,
            ));
        }
        Ok(())
    };
    let mut layers: Vec<&LayerOpts> = vec![&opts.primary];
    layers.extend(opts.layers.iter());
    for layer in layers {
        // A transform chain rewrites the table, so its output columns
        // (density, x, path_group, ...) are not in the pipeline table yet.
        if !layer.transforms.is_empty() {
            continue;
        }
        check(&layer.x, "--x")?;
        check(&layer.y, "--y")?;
        check(&layer.z, "--z")?;
        check(&layer.y2, "--y2")?;
        check(&layer.path_group, "--path-group")?;
        check(&layer.color, "--color")?;
        check(&layer.text, "--text")?;
        check(&layer.size_field, "--size")?;
        check(&layer.shape_field, "--shape")?;
    }
    Ok(())
}

fn build_chart(
    values: &[Value],
    opts: &BuildOpts<'_>,
    engine: &EngineInterface,
) -> Result<LayeredChart, LabeledError> {
    let span = opts.span;

    // --- A GeoJSON file feeds the ordinary polygon mark under geo coordinates. ---
    if let Some(path) = opts.geojson {
        if opts.primary.geom != "polygon" {
            return Err(LabeledError::new("`--geojson` only draws the polygon mark")
                .with_label("call `charton polygon --geojson <path> --coord geo`", span));
        }
        if opts.coord != Some(CoordSystem::Geo) {
            return Err(LabeledError::new("`--geojson` needs geo coordinates")
                .with_label("add `--coord geo`", span));
        }
        if !opts.layers.is_empty() {
            return Err(
                LabeledError::new("Layers are not supported with `--geojson`")
                    .with_label("remove `--layer` when drawing a GeoJSON file", span),
            );
        }
        let text = std::fs::read_to_string(path).map_err(|e| {
            LabeledError::new("Failed to read GeoJSON")
                .with_label(format!("{}: {e}", path.display()), span)
        })?;
        let ds = geojson_to_dataset(&text).map_err(|e| chart_err(span, e))?;
        let c = Chart::build(ds)
            .map_err(|e| chart_err(span, e))?
            .mark_polygon()
            .map_err(|e| chart_err(span, e))?;
        let c = match opts.primary.color.as_deref() {
            Some(col) => c.encode((
                alt::x("_lon"),
                alt::y("_lat"),
                alt::path_group("_path_id").with_subpath("_ring_id"),
                alt::color(col),
            )),
            None => c.encode((
                alt::x("_lon"),
                alt::y("_lat"),
                alt::path_group("_path_id").with_subpath("_ring_id"),
            )),
        }
        .map_err(|e| chart_err(span, e))?;
        let layered: LayeredChart = c.into();
        return Ok(finish(
            layered.with_coord(CoordSystem::Geo).with_grid(true),
            opts,
        ));
    }

    // --- Tabular marks read from the pipeline table; layers share the dataset. ---
    let table = Table::from_values(values, span)?;
    validate_columns(&table, opts)?;
    let dataset = table.to_dataset()?;

    let mut layered = build_layer(dataset.clone(), &opts.primary, opts.coord, span, engine)?;
    for extra in &opts.layers {
        layered = layered.and(build_layer(
            dataset.clone(),
            extra,
            opts.coord,
            span,
            engine,
        )?);
    }
    Ok(finish(layered, opts))
}

/// Build a single chart layer. Layers are combined with `.and()` so they share
/// one scale and coordinate system.
fn build_layer(
    dataset: Dataset,
    layer: &LayerOpts,
    coord: Option<CoordSystem>,
    span: Span,
    engine: &EngineInterface,
) -> Result<LayeredChart, LabeledError> {
    let geom = layer.geom.as_str();
    // `path`/`polygon` (and anything with an explicit `--transform` chain) are
    // drawn from the grammar primitives: apply the transforms, then the mark.
    if !layer.transforms.is_empty() || matches!(geom, "path" | "polygon") {
        return build_primitive_layer(dataset, layer, span, engine);
    }
    let (x, y, y2) = (layer.x.as_deref(), layer.y.as_deref(), layer.y2.as_deref());
    let z = layer.z.as_deref();
    let color = layer.color.as_deref();
    let style = &layer.style;
    let (x_scale, y_scale) = (layer.x_scale, layer.y_scale);
    let stack = layer.stack;
    let normalize = layer.normalize;
    let (size_field, shape_field) = (layer.size_field.as_deref(), layer.shape_field.as_deref());
    let aggregate = layer.aggregate;
    let bins = layer.bins;
    let (x_expand, y_expand) = (layer.x_expand, layer.y_expand);

    // Build an x or y encoding from this layer's settings. The x encoder carries
    // the axis scale, binning and padding; the y encoder additionally carries
    // stacking, normalization and aggregation.
    let make_x = |field: &str| {
        let mut e = match x_scale {
            Some(s) => alt::x(field).with_scale(s),
            None => alt::x(field),
        };
        if let Some(n) = bins {
            e = e.with_bins(n);
        }
        if let Some(exp) = x_expand {
            e = e.with_expansion(exp);
        }
        e
    };
    let make_y = |field: &str| {
        let mut e = match y_scale {
            Some(s) => alt::y(field).with_scale(s),
            None => alt::y(field),
        };
        if let Some(mode) = stack {
            e = e.with_stack(mode.stack_mode());
        }
        if normalize {
            e = e.with_normalize(true);
        }
        if let Some(op) = aggregate {
            e = e.with_aggregate(op.operation());
        }
        if let Some(exp) = y_expand {
            e = e.with_expansion(exp);
        }
        e
    };

    // Encode x and y (both required) together with whichever of the
    // color/size/shape channels this layer uses. Styling is applied to the mark
    // before encoding, so mark-dependent transforms see the final settings.
    macro_rules! enc_xy_color {
        ($chart:expr) => {{
            let (x, y) = match (x, y) {
                (Some(x), Some(y)) => (x, y),
                _ => return Err(missing(geom, "both --x and --y", span)),
            };
            let xe = make_x(x);
            let ye = make_y(y);
            match (color, size_field, shape_field) {
                (None, None, None) => $chart.encode((xe, ye)),
                (Some(c), None, None) => $chart.encode((xe, ye, alt::color(c))),
                (None, Some(sz), None) => $chart.encode((xe, ye, alt::size(sz))),
                (None, None, Some(sh)) => $chart.encode((xe, ye, alt::shape(sh))),
                (Some(c), Some(sz), None) => $chart.encode((xe, ye, alt::color(c), alt::size(sz))),
                (Some(c), None, Some(sh)) => $chart.encode((xe, ye, alt::color(c), alt::shape(sh))),
                (None, Some(sz), Some(sh)) => {
                    $chart.encode((xe, ye, alt::size(sz), alt::shape(sh)))
                }
                (Some(c), Some(sz), Some(sh)) => {
                    $chart.encode((xe, ye, alt::color(c), alt::size(sz), alt::shape(sh)))
                }
            }
            .map_err(|e| chart_err(span, e))?
        }};
    }

    let layered: LayeredChart = match geom {
        "point" | "scatter" => {
            let c = Chart::build(dataset)
                .map_err(|e| chart_err(span, e))?
                .mark_point()
                .map_err(|e| chart_err(span, e))?
                .configure_point(|m| style_point(m, style));
            enc_xy_color!(c).into()
        }
        "line" => {
            let c = Chart::build(dataset)
                .map_err(|e| chart_err(span, e))?
                .mark_line()
                .map_err(|e| chart_err(span, e))?
                .configure_line(|m| style_line(m, style));
            enc_xy_color!(c).into()
        }
        "area" => {
            let c = Chart::build(dataset)
                .map_err(|e| chart_err(span, e))?
                .mark_area()
                .map_err(|e| chart_err(span, e))?
                .configure_area(|m| style_area(m, style));
            enc_xy_color!(c).into()
        }
        "bar" => {
            let c = Chart::build(dataset)
                .map_err(|e| chart_err(span, e))?
                .mark_bar()
                .map_err(|e| chart_err(span, e))?
                .configure_bar(|m| style_bar(m, style));
            // Polar bar charts have two forms, matching charton's semantics:
            //   * with `-x`, x is the angle and y the radius — a rose / Nightingale
            //     chart;
            //   * without `-x`, charton uses pie mode: y becomes the slices
            //     (aggregated per colour) and the bar width is the radial extent —
            //     a pie, or a donut with `--inner-radius`.
            let pie = coord == Some(CoordSystem::Polar) && x.map(str::is_empty).unwrap_or(true);
            if pie {
                let y = y.ok_or_else(|| missing(geom, "--y", span))?;
                let (xe, ye) = (alt::x(""), make_y(y));
                let c = match color {
                    Some(col) => c.encode((xe, ye, alt::color(col))),
                    None => c.encode((xe, ye)),
                }
                .map_err(|e| chart_err(span, e))?;
                c.into()
            } else if let Some(y2col) = y2 {
                // Floating bar: the rectangle spans y to y2 (candlestick body,
                // waterfall step). See charton's `mark_bar`.
                let x = x.ok_or_else(|| missing(geom, "--x", span))?;
                let y = y.ok_or_else(|| missing(geom, "--y", span))?;
                let (xe, ye) = (make_x(x), make_y(y));
                match color {
                    Some(col) => c.encode((xe, ye, alt::y2(y2col), alt::color(col))),
                    None => c.encode((xe, ye, alt::y2(y2col))),
                }
                .map_err(|e| chart_err(span, e))?
                .into()
            } else {
                enc_xy_color!(c).into()
            }
        }
        "boxplot" | "box" => {
            let c = Chart::build(dataset)
                .map_err(|e| chart_err(span, e))?
                .mark_boxplot()
                .map_err(|e| chart_err(span, e))?
                .configure_boxplot(|m| style_boxplot(m, style));
            enc_xy_color!(c).into()
        }
        "violin" | "violinplot" => {
            // `mark_violin` is the atom the document dialect also lowers to: a
            // trimmed density per group drawn as a band polygon. `-y` is the
            // value column; `-x` is the category lane and is optional (one
            // violin needs no lane); `-c` splits each lane into groups. Building
            // The mark is the same one `charton plot --mark violin` lowers to,
            // so the two front-ends cannot drift on the shape of a violin or on
            // which channels it needs.
            let y = y.ok_or_else(|| missing(geom, "--y (the value column)", span))?;
            let mut violin = Chart::build(dataset)
                .map_err(|e| chart_err(span, e))?
                .mark_violin()
                .map_err(|e| chart_err(span, e))?
                .configure_violin(|m| style_violin(m, style));
            if let Some(bandwidth) = layer.density_bandwidth {
                violin =
                    violin.configure_violin(|m| m.with_bandwidth(BandwidthType::Fixed(bandwidth)));
            }
            let theme = match (x, color) {
                (Some(x), Some(col)) => violin.encode((alt::x(x), alt::y(y), alt::color(col))),
                (Some(x), None) => violin.encode((alt::x(x), alt::y(y))),
                (None, Some(col)) => violin.encode((alt::y(y), alt::color(col))),
                (None, None) => violin.encode(alt::y(y)),
            }
            .map_err(|e| chart_err(span, e))?;
            theme.into()
        }
        "tick" => {
            let c = Chart::build(dataset)
                .map_err(|e| chart_err(span, e))?
                .mark_tick()
                .map_err(|e| chart_err(span, e))?
                .configure_tick(|m| style_tick(m, style));
            enc_xy_color!(c).into()
        }
        "text" | "label" => {
            let x = x.ok_or_else(|| missing(geom, "--x", span))?;
            let y = y.ok_or_else(|| missing(geom, "--y", span))?;
            let label = layer
                .text
                .as_deref()
                .ok_or_else(|| missing(geom, "--text <column>", span))?;
            let c = Chart::build(dataset)
                .map_err(|e| chart_err(span, e))?
                .mark_text()
                .map_err(|e| chart_err(span, e))?
                .configure_text(|m| style_text(m, style));
            let c = match color {
                Some(col) => c.encode((alt::x(x), alt::y(y), alt::text(label), alt::color(col))),
                None => c.encode((alt::x(x), alt::y(y), alt::text(label))),
            }
            .map_err(|e| chart_err(span, e))?;
            c.into()
        }
        "rect" | "heatmap" => {
            let x = x.ok_or_else(|| missing(geom, "--x", span))?;
            let y = y.ok_or_else(|| missing(geom, "--y", span))?;
            let col = color.ok_or_else(|| missing(geom, "--color <value column>", span))?;
            let c = Chart::build(dataset)
                .map_err(|e| chart_err(span, e))?
                .mark_rect()
                .map_err(|e| chart_err(span, e))?
                .configure_rect(|m| style_rect(m, style));
            c.encode((alt::x(x), alt::y(y), alt::color(col)))
                .map_err(|e| chart_err(span, e))?
                .into()
        }
        "rule" => {
            let x = x.ok_or_else(|| missing(geom, "--x", span))?;
            let y = y.ok_or_else(|| missing(geom, "--y", span))?;
            let c = Chart::build(dataset)
                .map_err(|e| chart_err(span, e))?
                .mark_rule()
                .map_err(|e| chart_err(span, e))?
                .configure_rule(|m| style_rule(m, style));
            let c = match (y2, color) {
                (Some(y2), Some(col)) => {
                    c.encode((alt::x(x), alt::y(y), alt::y2(y2), alt::color(col)))
                }
                (Some(y2), None) => c.encode((alt::x(x), alt::y(y), alt::y2(y2))),
                (None, Some(col)) => c.encode((alt::x(x), alt::y(y), alt::color(col))),
                (None, None) => c.encode((alt::x(x), alt::y(y))),
            }
            .map_err(|e| chart_err(span, e))?;
            c.into()
        }
        "errorbar" => {
            let x = x.ok_or_else(|| missing(geom, "--x", span))?;
            let y = y.ok_or_else(|| missing(geom, "--y", span))?;
            let xe = make_x(x);
            let ye = make_y(y);
            let c = Chart::build(dataset)
                .map_err(|e| chart_err(span, e))?
                .mark_errorbar()
                .map_err(|e| chart_err(span, e))?
                .configure_errorbar(|m| style_errorbar(m, style));
            // With --y2: explicit min/max columns. Without: charton aggregates
            // the raw y values per group into mean +/- std.
            let c = match (y2, color) {
                (Some(y2), Some(col)) => c.encode((xe, ye, alt::y2(y2), alt::color(col))),
                (Some(y2), None) => c.encode((xe, ye, alt::y2(y2))),
                (None, Some(col)) => c.encode((xe, ye, alt::color(col))),
                (None, None) => c.encode((xe, ye)),
            }
            .map_err(|e| chart_err(span, e))?;
            c.into()
        }
        "density" | "kde" => {
            let x = x.ok_or_else(|| missing(geom, "--x", span))?;
            let mut dt = DensityTransform::new(x)
                .with_as(x, "density")
                .with_cumulative(layer.density_cumulative)
                .with_counts(layer.density_counts);
            if let Some(group) = color {
                dt = dt.with_groupbys([group]);
            }
            if let Some(kernel) = layer.density_kernel {
                dt = dt.with_kernel(kernel);
            }
            if let Some(bw) = layer.density_bandwidth {
                dt = dt.with_bandwidth(BandwidthType::Fixed(bw));
            }
            let c = Chart::build(dataset)
                .map_err(|e| chart_err(span, e))?
                .mark_area()
                .map_err(|e| chart_err(span, e))?
                .configure_area(|m| style_area(m, style))
                .transform_density(dt)
                .map_err(|e| chart_err(span, e))?;
            let xe = make_x(x);
            let ye = make_y("density");
            match color {
                Some(col) => c.encode((xe, ye, alt::color(col))),
                None => c.encode((xe, ye)),
            }
            .map_err(|e| chart_err(span, e))?
            .into()
        }
        "hist" | "histogram" => {
            let x = x.ok_or_else(|| missing(geom, "--x", span))?;
            let xe = make_x(x);
            let c = Chart::build(dataset)
                .map_err(|e| chart_err(span, e))?
                .mark_hist()
                .map_err(|e| chart_err(span, e))?;
            // charton computes the bin counts into the y field named here.
            c.encode((xe, make_y("count")))
                .map_err(|e| chart_err(span, e))?
                .into()
        }
        "contour" | "isoline" => {
            let x = x.ok_or_else(|| missing(geom, "--x", span))?;
            let y = y.ok_or_else(|| missing(geom, "--y", span))?;
            let levels = layer.levels.unwrap_or(10);

            // Two forms, both ending in the same iso-line table:
            //   * with `--z`: contours of that scalar grid;
            //   * without `--z`: a 2D density is estimated from the x/y points
            //     first, so the classic scatter → density contour works.
            let contours = match z {
                Some(z) => Chart::build(dataset)
                    .map_err(|e| chart_err(span, e))?
                    .transform_contour(ContourTransform::new(x, y, z).with_levels(levels))
                    .map_err(|e| chart_err(span, e))?,
                None => Chart::build(dataset)
                    .map_err(|e| chart_err(span, e))?
                    .transform_density_2d(Density2DTransform::new(x, y))
                    .map_err(|e| chart_err(span, e))?
                    .transform_contour(
                        ContourTransform::new("x", "y", "density").with_levels(levels),
                    )
                    .map_err(|e| chart_err(span, e))?,
            };

            let c = contours
                .mark_path()
                .map_err(|e| chart_err(span, e))?
                .configure_path(|m| style_path(m, style));

            // By default the lines are coloured by their level. A single-colour
            // contour is requested with `--stroke`, which drops the colour
            // channel so the mark's own stroke shows through.
            if style.stroke.is_some() {
                c.encode((make_x("x"), make_y("y"), alt::path_group("path_group")))
                    .map_err(|e| chart_err(span, e))?
                    .into()
            } else {
                c.encode((
                    make_x("x"),
                    make_y("y"),
                    alt::path_group("path_group"),
                    alt::color("level"),
                ))
                .map_err(|e| chart_err(span, e))?
                .into()
            }
        }
        "density_2d" | "density-2d" | "density2d" | "density-heatmap" => {
            let x = x.ok_or_else(|| missing(geom, "--x", span))?;
            let y = y.ok_or_else(|| missing(geom, "--y", span))?;
            // A 2D kernel density drawn as a grid of cells. `--grid-size` is
            // the grid size per axis (`--bins` is a synonym); the rect
            // bin count is set to match, so each cell holds exactly one grid
            // node and nothing is merged.
            let grid = layer.grid_size.unwrap_or(50);
            let mut density = Density2DTransform::new(x, y).with_grid_size(grid);
            if let Some(bw) = layer.density_bandwidth {
                density = density.with_bandwidth(BandwidthType::Fixed(bw));
            }
            let c = Chart::build(dataset)
                .map_err(|e| chart_err(span, e))?
                .transform_density_2d(density)
                .map_err(|e| chart_err(span, e))?
                .mark_rect()
                .map_err(|e| chart_err(span, e))?
                .configure_rect(|m| style_rect(m, style));
            c.encode((
                alt::x("x").with_bins(grid),
                alt::y("y").with_bins(grid),
                alt::color("density"),
            ))
            .map_err(|e| chart_err(span, e))?
            .with_x_label(x)
            .with_y_label(y)
        }
        other => {
            return Err(LabeledError::new("Unknown geom").with_label(
                format!(
                    "'{other}' is not a mark; try point, line, path, polygon, area, bar, \
                     boxplot, violin, errorbar, rule, tick, text, rect, hist, density, \
                     density_2d, contour, or geo"
                ),
                span,
            ));
        }
    };

    Ok(layered)
}

/// Draw a layer through the grammar primitives: apply the `--transform` chain
/// (each step replaces the table), then draw a Tier-1 mark from the columns the
/// transforms emitted. `path` and `polygon` also take this route because they
/// read a `--path-group` column.
fn build_primitive_layer(
    dataset: Dataset,
    layer: &LayerOpts,
    span: Span,
    engine: &EngineInterface,
) -> Result<LayeredChart, LabeledError> {
    let geom = layer.geom.as_str();
    let style = &layer.style;

    // 1. stat: each transform replaces the table, like charton's `transform_*`.
    let mut chart = Chart::build(dataset).map_err(|e| chart_err(span, e))?;
    for t in &layer.transforms {
        chart = match t {
            TransformSpec::Density(d) => chart.transform_density(d.clone()),
            TransformSpec::Density2D(d) => chart.transform_density_2d(d.clone()),
            TransformSpec::Contour(d) => chart.transform_contour(d.clone()),
            TransformSpec::Band { transform, .. } => chart.transform_band(transform.clone()),
            TransformSpec::QuantileBox { transform, .. } => {
                chart.transform_quantile_box(transform.clone())
            }
            TransformSpec::Window(d) => chart.transform_window(d.clone()),
            TransformSpec::Calculate { as_, expr } => chart
                .transform_calculate(as_.as_str(), |row| calculate_row(engine, expr, &row, span)),
        }
        .map_err(|e| chart_err(span, e))?;
    }

    // 2. encode: map the emitted columns to channels, then draw the mark.
    let x = layer
        .x
        .as_deref()
        .ok_or_else(|| missing(geom, "--x", span))?;
    let y = layer
        .y
        .as_deref()
        .ok_or_else(|| missing(geom, "--y", span))?;
    // A band or quantile-box places its shape on a categorical axis. Label the
    // x axis with that column (as charton's hand-written violin does) so the
    // layer shares a discrete scale with points and boxes.
    let category_label = layer.transforms.iter().find_map(|t| match t {
        TransformSpec::Band { center, .. } => center.as_deref(),
        TransformSpec::QuantileBox { category, .. } => category.as_deref(),
        _ => None,
    });
    let encoders = || {
        let mut xe = match layer.x_scale {
            Some(s) => alt::x(x).with_scale(s),
            None => alt::x(x),
        };
        if let Some(label) = category_label {
            xe = xe.with_category_labels(label);
        }
        if let Some(exp) = layer.x_expand {
            xe = xe.with_expansion(exp);
        }
        let mut ye = match layer.y_scale {
            Some(s) => alt::y(y).with_scale(s),
            None => alt::y(y),
        };
        if let Some(mode) = layer.stack {
            ye = ye.with_stack(mode.stack_mode());
        }
        if layer.normalize {
            ye = ye.with_normalize(true);
        }
        if let Some(op) = layer.aggregate {
            ye = ye.with_aggregate(op.operation());
        }
        if let Some(exp) = layer.y_expand {
            ye = ye.with_expansion(exp);
        }
        (xe, ye)
    };

    // x plus whichever of path-group/color the layer uses.
    macro_rules! encode_xy {
        ($c:expr) => {{
            let (xe, ye) = encoders();
            let r = match (layer.path_group.as_deref(), layer.color.as_deref()) {
                (Some(pg), Some(c)) => $c.encode((xe, ye, alt::path_group(pg), alt::color(c))),
                (Some(pg), None) => $c.encode((xe, ye, alt::path_group(pg))),
                (None, Some(c)) => $c.encode((xe, ye, alt::color(c))),
                (None, None) => $c.encode((xe, ye)),
            };
            r.map_err(|e| chart_err(span, e))?
        }};
    }

    let layered: LayeredChart = match geom {
        "point" => {
            let c = chart
                .mark_point()
                .map_err(|e| chart_err(span, e))?
                .configure_point(|m| style_point(m, style));
            encode_xy!(c).into()
        }
        "line" => {
            let c = chart
                .mark_line()
                .map_err(|e| chart_err(span, e))?
                .configure_line(|m| style_line(m, style));
            encode_xy!(c).into()
        }
        "path" => {
            // The document dialect requires `pathGroup` for both of these: it is
            // what tells the mark which rows form one shape, and without it the
            // whole table becomes a single ring. Asking here keeps the two
            // front-ends' requirements identical.
            if layer.path_group.is_none() {
                return Err(missing(geom, "--path-group", span));
            }
            let c = chart
                .mark_path()
                .map_err(|e| chart_err(span, e))?
                .configure_path(|m| style_path(m, style));
            encode_xy!(c).into()
        }
        "polygon" => {
            if layer.path_group.is_none() {
                return Err(missing(geom, "--path-group", span));
            }
            let c = chart
                .mark_polygon()
                .map_err(|e| chart_err(span, e))?
                .configure_polygon(|m| style_polygon(m, style));
            encode_xy!(c).into()
        }
        "bar" => {
            let c = chart
                .mark_bar()
                .map_err(|e| chart_err(span, e))?
                .configure_bar(|m| style_bar(m, style));
            // A `--y2` bound makes the bar float between `y` and `y2` (a
            // waterfall step, a candlestick body) instead of growing from zero.
            // Encoding `y2` also tells charton not to dodge colour into lanes,
            // so each step keeps a single bar — matching `examples/waterfall.rs`.
            let (xe, ye) = encoders();
            match (layer.y2.as_deref(), layer.color.as_deref()) {
                (Some(h), Some(col)) => c.encode((xe, ye, alt::y2(h), alt::color(col))),
                (Some(h), None) => c.encode((xe, ye, alt::y2(h))),
                (None, Some(col)) => c.encode((xe, ye, alt::color(col))),
                (None, None) => c.encode((xe, ye)),
            }
            .map_err(|e| chart_err(span, e))?
            .into()
        }
        "area" => {
            let c = chart
                .mark_area()
                .map_err(|e| chart_err(span, e))?
                .configure_area(|m| style_area(m, style));
            encode_xy!(c).into()
        }
        "rect" => {
            let c = chart
                .mark_rect()
                .map_err(|e| chart_err(span, e))?
                .configure_rect(|m| style_rect(m, style));
            encode_xy!(c).into()
        }
        "tick" => {
            let c = chart
                .mark_tick()
                .map_err(|e| chart_err(span, e))?
                .configure_tick(|m| style_tick(m, style));
            encode_xy!(c).into()
        }
        "rule" => {
            let c = chart
                .mark_rule()
                .map_err(|e| chart_err(span, e))?
                .configure_rule(|m| style_rule(m, style));
            let (xe, ye) = encoders();
            match (layer.y2.as_deref(), layer.color.as_deref()) {
                (Some(h), Some(col)) => c.encode((xe, ye, alt::y2(h), alt::color(col))),
                (Some(h), None) => c.encode((xe, ye, alt::y2(h))),
                (None, Some(col)) => c.encode((xe, ye, alt::color(col))),
                (None, None) => c.encode((xe, ye)),
            }
            .map_err(|e| chart_err(span, e))?
            .into()
        }
        "text" => {
            let label = layer
                .text
                .as_deref()
                .ok_or_else(|| missing(geom, "--text <column>", span))?;
            let c = chart
                .mark_text()
                .map_err(|e| chart_err(span, e))?
                .configure_text(|m| style_text(m, style));
            let (xe, ye) = encoders();
            match layer.color.as_deref() {
                Some(col) => c.encode((xe, ye, alt::text(label), alt::color(col))),
                None => c.encode((xe, ye, alt::text(label))),
            }
            .map_err(|e| chart_err(span, e))?
            .into()
        }
        other => {
            return Err(
                LabeledError::new("Unsupported mark for --transform").with_label(
                    format!("`{other}` cannot be combined with --transform; use a Tier-1 mark"),
                    span,
                ),
            );
        }
    };
    Ok(layered)
}

/// Evaluate a `calculate` closure against one charton row, returning its number.
///
/// The row is handed to the closure as a Nushell record (every column name to
/// its value), so `{|r| ... }` can read any column produced by an earlier
/// transform. Non-numeric or errored results become `None` (a null cell).
fn calculate_row(
    engine: &EngineInterface,
    expr: &Value,
    row: &RowAccessor<'_>,
    span: Span,
) -> Option<f64> {
    let Value::Closure { val, .. } = expr else {
        return None;
    };
    let mut record = Record::new();
    for (name, value) in row.entries() {
        record.push(name, any_to_value(&value, span));
    }
    let closure = Spanned {
        item: (**val).clone(),
        span: expr.span(),
    };
    let out = engine
        .eval_closure(&closure, vec![Value::record(record, span)], None)
        .ok()?;
    out.as_float()
        .ok()
        .or_else(|| out.as_int().ok().map(|i| i as f64))
}

/// Convert one charton cell into the closest Nushell value.
fn any_to_value(value: &AnyValue<'_>, span: Span) -> Value {
    match value {
        AnyValue::Null => Value::nothing(span),
        AnyValue::Boolean(b) => Value::bool(*b, span),
        AnyValue::Int8(i) => Value::int(*i as i64, span),
        AnyValue::Int16(i) => Value::int(*i as i64, span),
        AnyValue::Int32(i) => Value::int(*i as i64, span),
        AnyValue::Int64(i) => Value::int(*i, span),
        AnyValue::UInt32(u) => Value::int(*u as i64, span),
        AnyValue::UInt64(u) => Value::int(*u as i64, span),
        AnyValue::Float32(f) => Value::float(*f as f64, span),
        AnyValue::Float64(f) => Value::float(*f, span),
        AnyValue::String(s) => Value::string(*s, span),
        AnyValue::Date(d) => Value::int(*d as i64, span),
        AnyValue::Datetime(ts, _) => Value::int(*ts, span),
        AnyValue::Duration(d) => Value::int(*d, span),
        AnyValue::Time(t) => Value::int(*t, span),
    }
}

fn bad_transform(span: Span, msg: String) -> LabeledError {
    LabeledError::new("Invalid transform").with_label(msg, span)
}

/// Parse `--transform`: one record, or a list of records applied in order.
fn parse_transforms(value: Option<Value>, span: Span) -> Result<Vec<TransformSpec>, LabeledError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let items = match value {
        Value::List { vals, .. } => vals.into_owned(),
        other => vec![other],
    };
    items.iter().map(|v| parse_transform(v, span)).collect()
}

fn parse_transform(value: &Value, span: Span) -> Result<TransformSpec, LabeledError> {
    let Value::Record { val, .. } = value else {
        return Err(bad_transform(
            span,
            format!("expected a record, got {}", value.get_type()),
        ));
    };
    let sf = |k: &str| val.get(k).and_then(|v| v.as_str().ok().map(str::to_string));
    let list = |k: &str| -> Vec<String> {
        val.get(k)
            .and_then(|v| match v {
                Value::List { vals, .. } => Some(
                    vals.iter()
                        .filter_map(|x| x.as_str().ok().map(str::to_string))
                        .collect(),
                ),
                _ => None,
            })
            .unwrap_or_default()
    };
    let num = |k: &str| {
        val.get(k).and_then(|v| {
            v.as_float()
                .ok()
                .or_else(|| v.as_int().ok().map(|i| i as f64))
        })
    };
    let boolean = |k: &str| val.get(k).and_then(|v| v.as_bool().ok());
    let op = sf("op").ok_or_else(|| bad_transform(span, "transform is missing `op`".into()))?;
    let norm = op.to_ascii_lowercase().replace(['-', '_'], "");

    match norm.as_str() {
        "density" | "kde" => {
            let field =
                sf("field").ok_or_else(|| bad_transform(span, "density needs `field`".into()))?;
            let as_ = list("as");
            let ve = as_.first().cloned().unwrap_or_else(|| field.clone());
            let de = as_.get(1).cloned().unwrap_or_else(|| "density".into());
            let mut d = DensityTransform::new(field).with_as(ve, de);
            let groups = list("group-by");
            if !groups.is_empty() {
                d = d.with_groupbys(groups);
            }
            if let Some(bw) = num("bandwidth") {
                d = d.with_bandwidth(BandwidthType::Fixed(bw));
            }
            if let Some(k) = sf("kernel") {
                d = d.with_kernel(parse_kernel(&k, span)?);
            }
            if let Some(c) = boolean("cumulative") {
                d = d.with_cumulative(c);
            }
            if let Some(c) = boolean("counts") {
                d = d.with_counts(c);
            }
            if let Some(t) = boolean("trim") {
                d = d.with_trim(t);
            }
            Ok(TransformSpec::Density(d))
        }
        "density2d" => {
            let x = sf("x").ok_or_else(|| bad_transform(span, "density-2d needs `x`".into()))?;
            let y = sf("y").ok_or_else(|| bad_transform(span, "density-2d needs `y`".into()))?;
            let as_ = list("as");
            let mut d = Density2DTransform::new(x, y);
            if as_.len() >= 3 {
                d = d.with_as(as_[0].clone(), as_[1].clone(), as_[2].clone());
            }
            if let Some(g) = val.get("grid-size").and_then(|v| v.as_int().ok()) {
                d = d.with_grid_size(g.max(1) as usize);
            }
            if let Some(bw) = num("bandwidth") {
                d = d.with_bandwidth(BandwidthType::Fixed(bw));
            }
            if let Some(p) = num("padding") {
                d = d.with_padding(p);
            }
            Ok(TransformSpec::Density2D(d))
        }
        "contour" => {
            let x = sf("x").ok_or_else(|| bad_transform(span, "contour needs `x`".into()))?;
            let y = sf("y").ok_or_else(|| bad_transform(span, "contour needs `y`".into()))?;
            let z = sf("z").ok_or_else(|| bad_transform(span, "contour needs `z`".into()))?;
            let as_ = list("as");
            let mut d = ContourTransform::new(x, y, z);
            if as_.len() >= 3 {
                d = d.with_as(as_[0].clone(), as_[1].clone(), as_[2].clone());
            }
            if let Some(level_as) = sf("level-as") {
                d = d.with_level_as(level_as);
            }
            if let Some(n) = val.get("levels").and_then(|v| v.as_int().ok()) {
                d = d.with_levels(n.max(1) as usize);
            } else if let Some(vals) = val.get("levels").and_then(|v| match v {
                Value::List { vals, .. } => {
                    let out: Vec<f64> = vals.iter().filter_map(|x| x.as_float().ok()).collect();
                    (!out.is_empty()).then_some(out)
                }
                _ => None,
            }) {
                d = d.with_levels_values(vals);
            }
            Ok(TransformSpec::Contour(d))
        }
        "band" => {
            let value =
                sf("value").ok_or_else(|| bad_transform(span, "band needs `value`".into()))?;
            let width = sf("width")
                .ok_or_else(|| bad_transform(span, "band needs `width` (the column)".into()))?;
            let as_ = list("as");
            let mut d = BandTransform::new(value, width);
            if as_.len() >= 3 {
                d = d.with_as(as_[0].clone(), as_[1].clone(), as_[2].clone());
            }
            let center = sf("center");
            if let Some(c) = &center {
                d = d.with_center(c.clone());
            }
            let group = sf("group");
            if let Some(g) = &group {
                d = d.with_group(g.clone());
            }
            if let Some(side) = sf("side") {
                d = d.with_side(parse_band_side(&side));
            }
            if let Some(scale) = sf("scale") {
                d = d.with_scale(BandScale::from(scale.as_str()));
            }
            if let Some(w) = num("band-width") {
                d = d.with_width(w);
            }
            if let Some(o) = num("overlap") {
                d = d.with_overlap(o);
            }
            if let Some(s) = num("span") {
                d = d.with_span(s);
            }
            if let Some(sp) = boolean("split") {
                d = d.with_split(sp);
            }
            if sf("position").as_deref() == Some("dodge") {
                d = d.with_position(Position::dodge());
            }
            Ok(TransformSpec::Band {
                transform: d,
                center,
            })
        }
        "quantilebox" | "box" => {
            let value = sf("value")
                .ok_or_else(|| bad_transform(span, "quantile-box needs `value`".into()))?;
            let as_ = list("as");
            let mut d = QuantileBoxTransform::new(value);
            let category = sf("category");
            if let Some(c) = &category {
                d = d.with_category(c.clone());
            }
            let group = sf("group");
            if let Some(g) = &group {
                d = d.with_group(g.clone());
            }
            if as_.len() >= 3 {
                d = d.with_as(as_[0].clone(), as_[1].clone(), as_[2].clone());
            }
            if let Some(w) = num("width") {
                d = d.with_width(w);
            }
            if let Some(w) = num("box-width") {
                d = d.with_box_width(w);
            }
            if let Some(s) = num("span") {
                d = d.with_span(s);
            }
            if sf("position").as_deref() == Some("dodge") {
                d = d.with_position(Position::dodge());
            }
            Ok(TransformSpec::QuantileBox {
                transform: d,
                category,
            })
        }
        "window" => {
            let field =
                sf("field").ok_or_else(|| bad_transform(span, "window needs `field`".into()))?;
            let kind = sf("kind").unwrap_or_else(|| "cume-dist".into());
            let op = parse_window_op(&kind, span)?;
            let as_ = sf("as").unwrap_or_else(|| kind.clone());
            let mut d = WindowTransform::new(WindowFieldDef::new(&field, op, as_));
            let groups = list("group-by");
            if !groups.is_empty() {
                d = d.with_groupbys(groups);
            }
            if let Some(n) = boolean("normalize") {
                d = d.with_normalize(n);
            }
            Ok(TransformSpec::Window(d))
        }
        "calculate" | "calc" => {
            let as_ = sf("as").ok_or_else(|| bad_transform(span, "calculate needs `as`".into()))?;
            let expr = val
                .get("expr")
                .cloned()
                .ok_or_else(|| bad_transform(span, "calculate needs `expr` (a closure)".into()))?;
            if !matches!(expr, Value::Closure { .. }) {
                return Err(bad_transform(
                    span,
                    "calculate `expr` must be a closure, e.g. {|row| $row.a + $row.b}".into(),
                ));
            }
            Ok(TransformSpec::Calculate { as_, expr })
        }
        other => Err(bad_transform(
            span,
            format!(
                "unknown transform `{other}`; try density, density-2d, contour, band, \
                 quantile-box, window, or calculate"
            ),
        )),
    }
}

fn parse_window_op(spec: &str, span: Span) -> Result<WindowOnlyOp, LabeledError> {
    Ok(
        match spec.to_ascii_lowercase().replace(['-', '_'], "").as_str() {
            "rownumber" | "row" => WindowOnlyOp::RowNumber,
            "rank" => WindowOnlyOp::Rank,
            "denserank" => WindowOnlyOp::DenseRank,
            "percentrank" => WindowOnlyOp::PercentRank,
            "cumedist" | "ecdf" => WindowOnlyOp::CumeDist,
            "cumulativesum" | "cumsum" => WindowOnlyOp::CumulativeSum,
            other => {
                return Err(bad_transform(
                    span,
                    format!("unknown window kind `{other}`"),
                ));
            }
        },
    )
}

fn parse_band_side(spec: &str) -> BandSide {
    match spec.to_ascii_lowercase().as_str() {
        "left" => BandSide::Left,
        "right" => BandSide::Right,
        _ => BandSide::Both,
    }
}

/// Parse the `--layer` flag into extra layers. An item is either a mark name
/// (shorthand for `{geom: <name>}`) or a record; any field it omits — `x`, `y`,
/// `y2`, `color`, `text`, `path_group`, `transforms`, ... — falls back to the
/// primary layer.
fn parse_layers(
    value: Option<Value>,
    primary: &LayerOpts,
    span: Span,
) -> Result<Vec<LayerOpts>, LabeledError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let records = match value {
        Value::List { vals, .. } => vals.into_owned(),
        other => vec![other],
    };

    let mut out = Vec::with_capacity(records.len());
    for (i, record) in records.into_iter().enumerate() {
        let layer_span = record.span();
        // `--layer point` is shorthand for `{geom: point}`: the layer inherits
        // every encoding it does not state from the primary layer.
        if let Value::String { val: geom_name, .. } = &record {
            out.push(LayerOpts {
                geom: geom_name.to_lowercase(),
                ..primary.clone()
            });
            continue;
        }
        let Value::Record { val, .. } = &record else {
            return Err(LabeledError::new("Invalid layer").with_label(
                format!("layer {i} must be a geom name or a record"),
                layer_span,
            ));
        };
        let field = |k: &str| val.get(k).and_then(|v| v.as_str().ok().map(str::to_string));
        let geom = field("geom").or_else(|| field("mark")).ok_or_else(|| {
            LabeledError::new("Invalid layer")
                .with_label(format!("layer {i} is missing `geom`"), span)
        })?;
        // A layer may carry its own style record and axis scales; otherwise it
        // inherits the primary layer's.
        let style = match val.get("style") {
            Some(Value::Record { val: style_rec, .. }) => {
                parse_style_record(style_rec, &primary.style)?
            }
            _ => primary.style.clone(),
        };
        let scale_field = |k: &str, legacy: &str| -> Result<Option<Scale>, LabeledError> {
            match field(k).or_else(|| field(legacy)) {
                Some(s) => Ok(Some(parse_scale(&s, layer_span)?)),
                None => Ok(None),
            }
        };
        let x_scale = scale_field("x_scale", "x-scale")?.or(primary.x_scale);
        let y_scale = scale_field("y_scale", "y-scale")?.or(primary.y_scale);
        let stack = match field("stack") {
            Some(s) => Some(parse_stack(&s, layer_span)?),
            None => primary.stack,
        };
        let normalize = field("normalize")
            .and_then(|s| s.parse::<bool>().ok())
            .unwrap_or(primary.normalize);
        out.push(LayerOpts {
            geom: geom.to_lowercase(),
            x: field("x").or_else(|| primary.x.clone()),
            y: field("y").or_else(|| primary.y.clone()),
            z: field("z").or_else(|| primary.z.clone()),
            y2: field("y2").or_else(|| primary.y2.clone()),
            color: field("color").or_else(|| primary.color.clone()),
            text: field("text").or_else(|| primary.text.clone()),
            path_group: field("path_group")
                .or_else(|| field("path-group"))
                .or_else(|| primary.path_group.clone()),
            transforms: match val.get("transforms").or_else(|| val.get("transform")) {
                Some(v) => parse_transforms(Some(v.clone()), layer_span)?,
                None => primary.transforms.clone(),
            },
            style,
            x_scale,
            y_scale,
            stack,
            normalize,
            size_field: field("size").or_else(|| primary.size_field.clone()),
            shape_field: field("shape").or_else(|| primary.shape_field.clone()),
            aggregate: match field("aggregate") {
                Some(s) => Some(parse_aggregate(&s, layer_span)?),
                None => primary.aggregate,
            },
            bins: field("bins").and_then(|s| s.parse().ok()).or(primary.bins),
            levels: field("levels")
                .and_then(|s| s.parse().ok())
                .or(primary.levels),
            grid_size: field("grid_size")
                .or_else(|| field("grid-size"))
                .and_then(|s| s.parse().ok())
                .or(primary.grid_size),
            x_expand: primary.x_expand,
            y_expand: primary.y_expand,
            density_bandwidth: primary.density_bandwidth,
            density_kernel: primary.density_kernel,
            density_cumulative: primary.density_cumulative,
            density_counts: primary.density_counts,
        });
    }
    Ok(out)
}

/// Parse `--x-scale` / `--y-scale`: `linear`, `log`, `discrete`, or `temporal`.
fn parse_scale(spec: &str, span: Span) -> Result<Scale, LabeledError> {
    Ok(match spec.trim().to_ascii_lowercase().as_str() {
        "linear" | "lin" => Scale::Linear,
        "log" | "log10" | "logarithmic" => Scale::Log,
        "discrete" | "category" | "categorical" => Scale::Discrete,
        "temporal" | "time" | "date" | "datetime" => Scale::Temporal,
        other => {
            return Err(LabeledError::new("Invalid axis scale").with_label(
                format!("unknown scale '{other}'; expected linear, log, discrete, or temporal"),
                span,
            ));
        }
    })
}

/// Parse `--coord`: `cartesian` (the default), `polar`, or `geo`.
fn parse_coord(spec: Option<String>, span: Span) -> Result<Option<CoordSystem>, LabeledError> {
    let Some(spec) = spec else {
        return Ok(None);
    };
    Ok(match spec.trim().to_ascii_lowercase().as_str() {
        "cartesian" | "cartesian2d" | "xy" => None,
        "polar" => Some(CoordSystem::Polar),
        "geo" => Some(CoordSystem::Geo),
        other => {
            return Err(LabeledError::new("Invalid coordinate system").with_label(
                format!("unknown coord '{other}'; expected cartesian, polar, or geo"),
                span,
            ));
        }
    })
}

/// Parse `--stack` into the document's vocabulary.
///
/// `stacked` and `zero` are the same request, and so are `normalize`/`percent`
/// and `center`/`stream`: [`StackKind::from_wire`] is the only place that
/// decides, so `charton plot` accepts exactly the same words.
fn parse_stack(spec: &str, span: Span) -> Result<StackKind, LabeledError> {
    StackKind::from_wire(spec).ok_or_else(|| {
        LabeledError::new("Invalid stack mode").with_label(
            format!(
                "unknown stack '{}'; expected one of {}",
                spec.trim(),
                words(StackKind::ALL.iter().map(|mode| mode.as_str()))
            ),
            span,
        )
    })
}

/// Parse `--aggregate`: `avg` and `average` are `mean`, and the result is the
/// document's value, not a string.
///
/// [`AggregateSpec::from_wire`] is shared with `charton plot`, so both
/// front-ends accept one set of words.
fn parse_aggregate(spec: &str, span: Span) -> Result<AggregateSpec, LabeledError> {
    AggregateSpec::from_wire(spec).ok_or_else(|| {
        LabeledError::new("Invalid aggregate").with_label(
            format!(
                "unknown aggregate '{}'; expected one of {}",
                spec.trim(),
                words(AggregateSpec::ALL.iter().map(|op| op.as_str()))
            ),
            span,
        )
    })
}

/// A comma-separated list for an error message.
fn words<'a>(words: impl Iterator<Item = &'a str>) -> String {
    words.collect::<Vec<_>>().join(", ")
}

/// Parse `--density-kernel`: `normal`, `epanechnikov`, or `uniform`.
fn parse_kernel(spec: &str, span: Span) -> Result<KernelType, LabeledError> {
    Ok(match spec.trim().to_ascii_lowercase().as_str() {
        "normal" | "gaussian" | "gauss" => KernelType::Normal,
        "epanechnikov" | "epan" => KernelType::Epanechnikov,
        "uniform" | "box" => KernelType::Uniform,
        other => {
            return Err(LabeledError::new("Invalid density kernel").with_label(
                format!("unknown kernel '{other}'; expected normal, epanechnikov, or uniform"),
                span,
            ));
        }
    })
}

/// Parse `--margins` as four fractions: `top,right,bottom,left`.
fn parse_margins(spec: &str, span: Span) -> Result<[f64; 4], LabeledError> {
    let parts: Result<Vec<f64>, _> = spec
        .split([',', ' '])
        .filter(|p| !p.trim().is_empty())
        .map(|p| p.trim().parse::<f64>())
        .collect();
    let parts = parts.map_err(|_| {
        LabeledError::new("Invalid margins").with_label(
            format!("'{spec}' is not four numbers; try '0.05,0.03,0.08,0.06'"),
            span,
        )
    })?;
    parts.try_into().map_err(|_| {
        LabeledError::new("Invalid margins").with_label(
            format!("'{spec}' must be exactly top,right,bottom,left"),
            span,
        )
    })
}

/// Parse `--x-ticks` / `--y-ticks` from a list of numbers (or a single number).
fn parse_ticks(value: Option<Value>, span: Span) -> Result<Option<Vec<f64>>, LabeledError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let values = match value {
        Value::List { vals, .. } => vals.into_owned(),
        other => vec![other],
    };
    let mut ticks = Vec::with_capacity(values.len());
    for v in values {
        let n = v
            .as_float()
            .ok()
            .or_else(|| v.as_int().ok().map(|i| i as f64));
        match n {
            Some(n) => ticks.push(n),
            None => {
                return Err(LabeledError::new("Invalid ticks").with_label(
                    format!("tick value must be a number, got {}", v.get_type()),
                    span,
                ));
            }
        }
    }
    Ok(Some(ticks))
}

/// Parse `--x-expand` / `--y-expand`.
///
/// A single number pads both ends by that fraction of the range (the
/// historical behavior). A `[low, high]` list instead pads the low and high
/// ends by that many data units. Padding is optional: positional axes already
/// grow to cover the geometry a transform emits (a ridgeline's overlap, a
/// dodged lane), so these flags only fine-tune the breathing room.
fn parse_expansion(
    value: Option<Value>,
    flag: &str,
    span: Span,
) -> Result<Option<Expansion>, LabeledError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let number = |v: &Value| {
        v.as_float()
            .ok()
            .or_else(|| v.as_int().ok().map(|i| i as f64))
    };
    let bad = || {
        LabeledError::new("Invalid axis expansion").with_label(
            format!(
                "{flag} expects a number or a [low, high] pair, got {}",
                value.get_type()
            ),
            span,
        )
    };
    match &value {
        Value::Int { .. } | Value::Float { .. } => {
            let v = number(&value).ok_or_else(bad)?;
            Ok(Some(Expansion {
                mult: (v, v),
                add: (0.0, 0.0),
            }))
        }
        Value::List { vals, .. } if vals.len() == 2 => {
            let lo = number(&vals[0]).ok_or_else(bad)?;
            let hi = number(&vals[1]).ok_or_else(bad)?;
            Ok(Some(Expansion {
                mult: (0.0, 0.0),
                add: (lo, hi),
            }))
        }
        _ => Err(bad()),
    }
}

/// Parse `--dash`, e.g. `"6,4"` or `"2 2"`, into an on/off pattern in pixels.
fn parse_dash(spec: &str, span: Span) -> Result<Vec<f64>, LabeledError> {
    let parts: Result<Vec<f64>, _> = spec
        .split([',', ' '])
        .filter(|p| !p.trim().is_empty())
        .map(|p| p.trim().parse::<f64>())
        .collect();
    let parts = parts.map_err(|_| {
        LabeledError::new("Invalid dash pattern").with_label(
            format!("'{spec}' is not a list of numbers; try '6,4'"),
            span,
        )
    })?;
    if parts.is_empty() || parts.iter().any(|v| !v.is_finite() || *v < 0.0) {
        return Err(LabeledError::new("Invalid dash pattern").with_label(
            format!("'{spec}' must contain non-negative numbers; try '6,4'"),
            span,
        ));
    }
    Ok(parts)
}

/// Parse `--x-format` / `--y-format` / `--legend-format`.
///
/// Accepts the preset string `compact` (or `plain`), or a record such as
/// `{prefix: "$", compact: true, precision: 0}`.
fn parse_label_format(value: &Value, span: Span) -> Result<LabelFormat, LabeledError> {
    let bad = |msg: String| LabeledError::new("Invalid label format").with_label(msg, span);
    match value {
        Value::String { val, .. } => match val.trim().to_ascii_lowercase().as_str() {
            "compact" | "short" => Ok(LabelFormat::new().with_compact_notation()),
            "plain" | "none" | "default" => Ok(LabelFormat::new()),
            other => Err(bad(format!(
                "unknown format preset '{other}'; use 'compact' or a record like \
                 {{compact: true, prefix: \"$\"}}"
            ))),
        },
        Value::Record { val, .. } => {
            let mut format = LabelFormat::new();
            let strf = |k: &str| val.get(k).and_then(|v| v.as_str().ok());
            let numf = |k: &str| {
                val.get(k).and_then(|v| {
                    v.as_float()
                        .ok()
                        .or_else(|| v.as_int().ok().map(|i| i as f64))
                })
            };
            if let Some(p) = strf("prefix") {
                format = format.with_prefix(p);
            }
            if let Some(suf) = strf("suffix") {
                format = format.with_suffix(suf);
            }
            if let Some(p) = numf("precision") {
                format = format.with_precision(p.max(0.0) as usize);
            }
            if val
                .get("compact")
                .and_then(|v| v.as_bool().ok())
                .unwrap_or(false)
            {
                format = format.with_compact_notation();
            }
            if let Some(sep) = strf("thousands").and_then(|s| s.chars().next()) {
                format = format.with_thousands_separator(sep);
            }
            if let Some(m) = numf("multiplier") {
                format = format.with_multiplier(m);
            }
            Ok(format)
        }
        other => Err(bad(format!(
            "expected a string preset or a record, got {}",
            other.get_type()
        ))),
    }
}

/// Canonical keys of a `--layer` `style` record, in kebab-case. Snake-case
/// spellings are accepted too; the list is shown when a key is not recognised.
const STYLE_KEYS: &[&str] = &[
    "color",
    "opacity",
    "size",
    "stroke",
    "stroke-width",
    "shape",
    "dash",
    "interpolation",
    "outlier-color",
    "anchor",
    "weight",
    "italic",
    "layout",
    "quasirandom-method",
    "mark-width",
    "cell-padding",
    "cap-length",
    "center",
    "outliers",
    "outlier-size",
    "loess",
    "loess-bandwidth",
];

/// Coerce a style value to a string, or name the type that was expected.
fn style_string(value: &Value) -> Result<String, &'static str> {
    value.as_str().map(str::to_string).map_err(|_| "a string")
}

/// Coerce a style value to a number (int or float), or name the expected type.
fn style_number(value: &Value) -> Result<f64, &'static str> {
    value
        .as_float()
        .ok()
        .or_else(|| value.as_int().ok().map(|i| i as f64))
        .ok_or("a number")
}

/// Coerce a style value to a boolean, or name the expected type.
fn style_bool(value: &Value) -> Result<bool, &'static str> {
    value.as_bool().map_err(|_| "a boolean")
}

/// Build a per-layer [`Style`] by overriding `base` with the fields present in
/// a `--layer` `style` record.
///
/// Keys may be kebab-case or snake_case; they name the same style a per-mark
/// flag sets, but without the `--mark-` prefix the flags need — a channel flag
/// owns the bare name (`--size` is a column, `--color` is a column), so a fixed
/// value is written `--mark-size` on the command line and `size: 12` inside a
/// `style` record. The two negative switches are written as booleans:
/// `center: false` is `--no-center`, and `outliers: false` is `--no-outliers`. A
/// wrong value type or an unknown key is an error, so a typo surfaces instead of
/// leaving the field at its default.
fn parse_style_record(rec: &Record, base: &Style) -> Result<Style, LabeledError> {
    let mut s = base.clone();
    for (key, value) in rec.iter() {
        let key = key.replace('-', "_");
        let bad = |expected: &str| {
            LabeledError::new("Invalid layer style")
                .with_label(format!("`{key}` expects {expected}"), value.span())
        };
        match key.as_str() {
            "color" => s.color = Some(style_string(value).map_err(bad)?),
            "opacity" => s.opacity = Some(style_number(value).map_err(bad)?),
            "size" => s.size = Some(style_number(value).map_err(bad)?),
            "stroke" => s.stroke = Some(style_string(value).map_err(bad)?),
            "stroke_width" => s.stroke_width = Some(style_number(value).map_err(bad)?),
            "shape" => s.shape = Some(style_string(value).map_err(bad)?),
            "dash" => {
                let pattern = style_string(value).map_err(bad)?;
                s.dash = Some(parse_dash(&pattern, value.span())?);
            }
            "interpolation" => s.interpolation = Some(style_string(value).map_err(bad)?),
            "outlier_color" => s.outlier_color = Some(style_string(value).map_err(bad)?),
            "anchor" => s.anchor = Some(style_string(value).map_err(bad)?),
            "weight" => s.weight = Some(style_string(value).map_err(bad)?),
            "italic" => s.italic = Some(style_bool(value).map_err(bad)?),
            "layout" => s.layout = Some(style_string(value).map_err(bad)?),
            "quasirandom_method" => s.quasirandom_method = Some(style_string(value).map_err(bad)?),
            "mark_width" => s.mark_width = Some(style_number(value).map_err(bad)?),
            "cell_padding" => s.cell_padding = Some(style_number(value).map_err(bad)?),
            "cap_length" => s.cap_length = Some(style_number(value).map_err(bad)?),
            "center" => s.center = Some(style_bool(value).map_err(bad)?),
            "outliers" | "show_outliers" => s.show_outliers = Some(style_bool(value).map_err(bad)?),
            "outlier_size" => s.outlier_size = Some(style_number(value).map_err(bad)?),
            "loess" => s.loess = style_bool(value).map_err(bad)?,
            "loess_bandwidth" => s.loess_bandwidth = Some(style_number(value).map_err(bad)?),
            other => {
                return Err(LabeledError::new("Unknown layer style key").with_label(
                    format!(
                        "`{other}` is not a style field; try one of: {}",
                        STYLE_KEYS.join(", ")
                    ),
                    value.span(),
                ));
            }
        }
    }
    Ok(s)
}

/// Resolve the `--theme` flag (or plugin config) into a preset.
///
/// `auto` — the default — returns `None`, leaving the choice to
/// [`DeliveryOptions::theme`], which knows whether the chart is going to a
/// terminal or to a file.
fn resolve_theme(setting: Option<String>, span: Span) -> Result<Option<ThemeMode>, LabeledError> {
    let value = setting.unwrap_or_else(|| "auto".to_string());
    if value.eq_ignore_ascii_case("auto") {
        return Ok(None);
    }
    value
        .parse::<ThemeMode>()
        .map(Some)
        .map_err(|e| LabeledError::new("Invalid theme").with_label(e, span))
}

fn finish(layered: LayeredChart, opts: &BuildOpts<'_>) -> LayeredChart {
    // Canvas, raster density, typography and the light/dark preset come from
    // the shared Presentation, so a saved file and an inline chart differ only
    // in density and the CLI cannot disagree with the plugin.
    let mut l = opts.presentation.apply(layered);
    if let Some(title) = opts.title {
        l = l.with_title(title);
    }
    if let Some(description) = opts.description {
        l = l.with_description(description);
    }
    if let Some(x) = opts.x_label {
        l = l.with_x_label(x);
    }
    if let Some(y) = opts.y_label {
        l = l.with_y_label(y);
    }
    if let Some(c) = opts.color_label {
        l = l.with_color_label(c);
    }
    if let Some(s) = opts.size_label {
        l = l.with_size_label(s);
    }
    if let Some(s) = opts.shape_label {
        l = l.with_shape_label(s);
    }
    if let Some((min, max)) = opts.x_domain {
        l = l.with_x_domain(min, max);
    }
    if let Some((min, max)) = opts.y_domain {
        l = l.with_y_domain(min, max);
    }
    // Canvas margins come from the theme; `--margins` overrides them.
    if let Some([top, right, bottom, left]) = opts.margins {
        l = l.with_margins(top, right, bottom, left);
    }
    if let Some(ticks) = opts.x_ticks.clone() {
        l = l.with_x_ticks(ticks);
    }
    if let Some(ticks) = opts.y_ticks.clone() {
        l = l.with_y_ticks(ticks);
    }
    if opts.flip {
        l = l.coord_flip();
    }
    if let Some(coord) = opts.coord {
        l = l.with_coord(coord);
    }
    if let Some(r) = opts.inner_radius {
        l = l.with_inner_radius(r);
    }
    if let Some(a) = opts.start_angle {
        l = l.with_start_angle(a.to_radians());
    }
    if let Some(a) = opts.end_angle {
        l = l.with_end_angle(a.to_radians());
    }
    if let Some(facet) = &opts.facet {
        l = l.facet(facet.clone());
    }
    if let Some(grid) = opts.grid {
        l = l.with_grid(grid);
    }
    // The light/dark preset and font scale are already in place from
    // `Presentation::apply`; layer the per-chart overrides on top. An explicit
    // `--background` always wins over the theme's background.
    l = l.configure_theme(|mut t| {
        // An explicit count replaces charton's automatic, label-aware fit.
        if let Some(count) = opts.tick_count {
            t = t.with_tick_count(count);
        }
        if let Some(p) = &opts.palette {
            t = t.with_palette(p.clone());
        }
        if let Some(legend) = opts.legend {
            match legend {
                LegendSetting::Off => t = t.with_show_legend(false),
                LegendSetting::Position(pos) => t = t.with_legend_position(pos),
            }
        }
        if let Some(angle) = opts.x_angle {
            t = t.with_x_tick_label_angle(angle);
        }
        if let Some(map) = opts.color_map {
            t = t.with_color_map(map);
        }
        if let Some(bg) = &opts.background {
            t = t.with_background_color(bg.as_str());
        }
        t
    });
    if let Some(format) = opts.x_format.clone() {
        l = l.with_x_label_format(format);
    }
    if let Some(format) = opts.y_format.clone() {
        l = l.with_y_label_format(format);
    }
    if let Some(format) = opts.legend_format.clone() {
        l = l.with_legend_label_format(format);
    }
    l
}

fn write_output(chart: &LayeredChart, path: &Path, span: Span) -> Result<(), LabeledError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| {
            LabeledError::new("Failed to create output directory").with_label(e.to_string(), span)
        })?;
    }
    let write_err = |e: std::io::Error| {
        LabeledError::new("Failed to write output").with_label(e.to_string(), span)
    };

    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext.eq_ignore_ascii_case("png") {
        let bytes = render::to_png(chart)
            .map_err(|e| LabeledError::new("PNG rendering failed").with_label(e, span))?;
        std::fs::write(path, bytes).map_err(write_err)?;
    } else if ext.is_empty() || ext.eq_ignore_ascii_case("svg") {
        let svg = render::to_svg(chart)
            .map_err(|e| LabeledError::new("SVG rendering failed").with_label(e, span))?;
        std::fs::write(path, svg).map_err(write_err)?;
    } else {
        return Err(LabeledError::new("Unsupported output format")
            .with_label(format!("'.{ext}' is not supported; use .svg or .png"), span));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nu_plugin_test_support::PluginTest;
    use nu_protocol::{IntoPipelineData, ShellError, Span, Value, record};

    fn table() -> Value {
        Value::test_list(vec![
            Value::test_record(record! {
                "species" => Value::test_string("setosa"),
                "petal_length" => Value::test_float(1.4),
                "t" => Value::test_int(0),
                "lo" => Value::test_float(1.0),
                "hi" => Value::test_float(1.8),
                "grp" => Value::test_string("x"),
            }),
            Value::test_record(record! {
                "species" => Value::test_string("setosa"),
                "petal_length" => Value::test_float(1.6),
                "t" => Value::test_int(1),
                "lo" => Value::test_float(1.2),
                "hi" => Value::test_float(2.0),
                "grp" => Value::test_string("y"),
            }),
            Value::test_record(record! {
                "species" => Value::test_string("virginica"),
                "petal_length" => Value::test_float(6.0),
                "t" => Value::test_int(2),
                "lo" => Value::test_float(5.5),
                "hi" => Value::test_float(6.5),
                "grp" => Value::test_string("x"),
            }),
        ])
    }

    fn run(src: &str) -> Result<Value, ShellError> {
        PluginTest::new("charton", crate::ChartonPlugin.into())?
            .eval_with(src, table().into_pipeline_data())?
            .into_value(Span::test_data())
    }

    /// A regular `x`/`y`/`z` grid, for the contour test.
    fn grid() -> Value {
        let mut rows = Vec::new();
        for i in 0..5 {
            for j in 0..5 {
                let x = i as f64;
                let y = j as f64;
                let z = ((x - 2.0).powi(2) + (y - 2.0).powi(2)).sqrt();
                rows.push(Value::test_record(record! {
                    "x" => Value::test_float(x),
                    "y" => Value::test_float(y),
                    "z" => Value::test_float(z),
                }));
            }
        }
        Value::test_list(rows)
    }

    fn run_on(table: Value, src: &str) -> Result<Value, ShellError> {
        PluginTest::new("charton", crate::ChartonPlugin.into())?
            .eval_with(src, table.into_pipeline_data())?
            .into_value(Span::test_data())
    }

    #[test]
    fn bar_returns_svg() -> Result<(), ShellError> {
        let out = run("charton bar -x species -y petal_length")?;
        assert!(out.as_str()?.trim_start().starts_with("<svg"));
        Ok(())
    }

    /// `--description` is metadata only: it reaches the exported document (SVG
    /// `<desc>`, and the PDF figure's alternative text) and never the drawing.
    #[test]
    fn description_reaches_the_document_but_not_the_drawing() -> Result<(), ShellError> {
        let plain = run("charton point -x t -y petal_length --title Output")?;
        let described = run(
            "charton point -x t -y petal_length --title Output              --description 'Petal length over time.'",
        )?;

        let svg = described.as_str()?;
        assert!(svg.contains("<desc"), "no <desc> element");
        assert!(svg.contains("Petal length over time."));
        assert!(svg.contains("role=\"img\""));

        // Same shapes, same coordinates: only the metadata differs.
        let shapes = |doc: &str| -> Vec<String> {
            doc.lines()
                .filter(|line| {
                    ["<rect", "<line", "<path", "<circle", "<polygon", "<text"]
                        .iter()
                        .any(|start| line.starts_with(start))
                })
                .map(str::to_owned)
                .collect()
        };
        assert_eq!(shapes(plain.as_str()?), shapes(svg));
        Ok(())
    }

    /// The flag's whole point is the exported file, so the written SVG must carry
    /// the description as well as the inline result.
    #[test]
    fn description_reaches_an_exported_svg_file() -> Result<(), ShellError> {
        let path = std::env::temp_dir().join("charton_test_description.svg");
        let arg = path.to_string_lossy().replace('\\', "/");
        run(&format!(
            "charton line -x t -y petal_length -t Revenue --description 'Revenue grows steadily.' -o '{arg}'"
        ))?;

        let svg = std::fs::read_to_string(&path).expect("the exported file");
        let _ = std::fs::remove_file(&path);
        assert!(svg.contains("<desc"), "no <desc> in the exported file");
        assert!(svg.contains("Revenue grows steadily."));
        assert!(svg.contains("aria-describedby="));
        Ok(())
    }

    #[test]
    fn theme_dark_uses_dark_background() -> Result<(), ShellError> {
        let out = run("charton bar -x species -y petal_length --theme dark")?;
        // Catppuccin Mocha base #1E1E2E renders as rgba(30,30,46,1.000).
        assert!(out.as_str()?.contains("rgba(30,30,46,1.000)"));
        Ok(())
    }

    #[test]
    fn font_scale_changes_the_render() -> Result<(), ShellError> {
        let base = run("charton bar -x species -y petal_length")?;
        let big = run("charton bar -x species -y petal_length --font-scale 2.0")?;
        assert_ne!(base.as_str()?, big.as_str()?);
        Ok(())
    }

    /// The plugin applies `--font-scale` through the theme, so it must widen the
    /// axis-title gap, not only the glyphs. This is the regression behind the
    /// y-axis title crowding its tick labels at the default scale of 1.5.
    ///
    /// The tick values are pinned on purpose. With the automatic density a
    /// larger font asks for fewer labels, so the widest y label can change from
    /// `1.5` to `2` and the gap would be measured against a *narrower* label;
    /// pinning the ticks keeps the compared labels identical.
    #[test]
    fn font_scale_scales_the_axis_title_gap() -> Result<(), ShellError> {
        let base = "charton point -x t -y petal_length --y-label 'Sepal width' --y-ticks [2 4 6]";
        let small = run(&format!("{base} --font-scale 1.0"))?;
        let large = run(&format!("{base} --font-scale 1.5"))?;
        let small_svg = small.as_str()?;
        let large_svg = large.as_str()?;

        let small_gap = y_tick_right(small_svg) - axis_title_x(small_svg, "Sepal width");
        let large_gap = y_tick_right(large_svg) - axis_title_x(large_svg, "Sepal width");
        assert!(
            large_gap > small_gap * 1.3,
            "font scale should widen the axis-title gap: 1.0 -> {small_gap}, 1.5 -> {large_gap}"
        );
        Ok(())
    }

    /// `--tick-count` replaces the automatic fit for both axes.
    #[test]
    fn tick_count_sets_the_number_of_labels() -> Result<(), ShellError> {
        let auto = run("charton point -x t -y petal_length --font-scale 1.0")?;
        let pinned = run("charton point -x t -y petal_length --font-scale 1.0 --tick-count 3")?;

        let auto_n = y_tick_count(auto.as_str()?);
        let pinned_n = y_tick_count(pinned.as_str()?);
        assert!(
            pinned_n < auto_n,
            "--tick-count 3 should be sparser than the automatic fit ({pinned_n} vs {auto_n})"
        );
        // The scale snaps 3 to nice values, so the axis may get a few more.
        assert!(
            (3..=5).contains(&pinned_n),
            "expected about 3 y labels, got {pinned_n}"
        );
        Ok(())
    }

    /// Explicit tick values still win over `--tick-count`.
    #[test]
    fn explicit_ticks_win_over_tick_count() -> Result<(), ShellError> {
        let out = run("charton point -x t -y petal_length --tick-count 8 --y-ticks [2 6]")?;
        assert_eq!(y_tick_count(out.as_str()?), 2);
        Ok(())
    }

    #[test]
    fn raincloud_layers_share_one_scale() -> Result<(), ShellError> {
        // A violin atom, a quantile-box layer, and the raw points. The box
        // transform's `category` labels the x axis as discrete, so the three
        // layers line up instead of conflicting on linear vs discrete.
        let out = run("charton violin -x species -y petal_length \
             --layer {geom: polygon, x: qx, y: qy, path_group: qpg, \
                      transforms: [{op: quantile-box, value: petal_length, category: species, as: [qx, qy, qpg]}]} \
             --layer {geom: point, x: species, y: petal_length}")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn calculate_transform_adds_a_column() -> Result<(), ShellError> {
        // `calculate` runs a Nushell closure per row; the row is a record built
        // from the current (transformed) table.
        let out = run("charton bar -x species -y doubled \
             --transform [{op: calculate, as: doubled, expr: {|r| $r.petal_length * 2}}]")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn calculate_sees_earlier_transform_output() -> Result<(), ShellError> {
        // A window transform adds `total`, and `calculate` can read it.
        let out = run("charton bar -x species -y base --y2 total --transform [\
             {op: window, field: petal_length, kind: cumulative-sum, as: total}, \
             {op: calculate, as: base, expr: {|r| $r.total - $r.petal_length}}]")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn theme_light_uses_white_background() -> Result<(), ShellError> {
        let out = run("charton bar -x species -y petal_length --theme light")?;
        assert!(out.as_str()?.contains("rgba(255,255,255,1.000)"));
        Ok(())
    }

    #[test]
    fn unknown_theme_is_an_error() {
        assert!(run("charton bar -x species -y petal_length --theme blue").is_err());
    }

    #[test]
    fn hist_returns_svg() -> Result<(), ShellError> {
        let out = run("charton hist -x petal_length")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn beeswarm_layout_returns_svg() -> Result<(), ShellError> {
        // A beeswarm is `point` plus a layout parameter, not a mark.
        let out = run("charton point -x species -y petal_length --layout beeswarm")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn area_returns_svg() -> Result<(), ShellError> {
        let out = run("charton area -x t -y petal_length")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn boxplot_returns_svg() -> Result<(), ShellError> {
        let out = run("charton boxplot -x species -y petal_length")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn contour_returns_svg() -> Result<(), ShellError> {
        let out = run_on(grid(), "charton contour -x x -y y --z z")?;
        assert!(out.as_str()?.contains("<svg"));
        // `--bins` sets the number of iso-levels.
        let out = run_on(grid(), "charton contour -x x -y y --z z --bins 4")?;
        assert!(out.as_str()?.contains("<svg"));
        // `--stroke` gives a single-colour contour instead of a level colormap.
        let out = run_on(grid(), "charton contour -x x -y y --z z --stroke black")?;
        assert!(out.as_str()?.contains("<svg"));
        // Without `--z`, a 2D density is estimated first (density contour).
        let out = run_on(grid(), "charton contour -x x -y y")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn density_2d_returns_svg() -> Result<(), ShellError> {
        // A 2D kernel density drawn as a heatmap.
        let out = run_on(grid(), "charton density-2d -x x -y y")?;
        assert!(out.as_str()?.contains("<svg"));
        // `--bins` sets the grid size per axis.
        let out = run_on(grid(), "charton density-2d -x x -y y --bins 20")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn violin_returns_svg() -> Result<(), ShellError> {
        // One violin per category: the plain density outline, matching
        // `examples/violin.rs`.
        let out = run("charton violin -x species -y petal_length")?;
        assert!(out.as_str()?.contains("<svg"));
        // Grouped (dodged) violins, one per `grp`.
        let out = run("charton violin -x species -y petal_length -c grp")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn violin_box_is_a_composition() -> Result<(), ShellError> {
        // The inner-box violin (`examples/violin_box.rs`) is not a mark: it is
        // the `violin` outline plus a `quantile-box` layer, so it must differ
        // from the plain outline for the same data.
        let box_layer = "{geom: polygon, x: qx, y: qy, path_group: qpg, \
             transforms: [{op: quantile-box, value: petal_length, category: species, \
                          as: [qx, qy, qpg]}]}";
        let outline = run("charton violin -x species -y petal_length")?;
        let with_box = run(&format!(
            "charton violin -x species -y petal_length --layer {box_layer}"
        ))?;
        assert!(with_box.as_str()?.contains("<svg"));
        assert_ne!(outline.as_str()?, with_box.as_str()?);
        Ok(())
    }

    #[test]
    fn violin_accepts_columns_named_x_and_y() -> Result<(), ShellError> {
        // The composition's intermediate columns are namespaced, so a category
        // column literally called `x` (and a value column called `y`) is fine.
        let table = Value::test_list(vec![
            Value::test_record(record! {
                "x" => Value::test_string("a"),
                "y" => Value::test_float(1.0),
            }),
            Value::test_record(record! {
                "x" => Value::test_string("a"),
                "y" => Value::test_float(2.0),
            }),
            Value::test_record(record! {
                "x" => Value::test_string("b"),
                "y" => Value::test_float(3.0),
            }),
            Value::test_record(record! {
                "x" => Value::test_string("b"),
                "y" => Value::test_float(4.0),
            }),
        ]);
        let out = run_on(table, "charton violin -x x -y y")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn errorbar_aggregates_without_y2() -> Result<(), ShellError> {
        let out = run("charton errorbar -x species -y petal_length")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn errorbar_accepts_explicit_bounds() -> Result<(), ShellError> {
        let out = run("charton errorbar -x t -y lo --y2 hi")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn geo_reads_geojson_file() -> Result<(), ShellError> {
        let path = std::env::temp_dir().join("charton_test_geo.geojson");
        // A square with a square hole: the CLI must keep both rings and feed
        // them as one even-odd polygon.
        std::fs::write(
            &path,
            r#"{"type":"FeatureCollection","features":[{"type":"Feature","properties":{"name":"A"},"geometry":{"type":"Polygon","coordinates":[[[0.0,0.0],[4.0,0.0],[4.0,4.0],[0.0,4.0],[0.0,0.0]],[[1.0,1.0],[1.0,3.0],[3.0,3.0],[3.0,1.0],[1.0,1.0]]]}}]}"#,
        )
        .unwrap();
        let arg = path.to_string_lossy().replace('\\', "/");
        let out = run(&format!("charton polygon --geojson '{arg}' --coord geo"))?;
        let _ = std::fs::remove_file(&path);
        let svg = out.as_str()?;
        assert!(svg.contains("<svg"));
        assert!(
            svg.contains(r#"fill-rule="evenodd""#),
            "the CLI must feed both rings as one even-odd polygon"
        );
        Ok(())
    }

    #[test]
    fn facet_wrap_returns_svg() -> Result<(), ShellError> {
        let out = run("charton point -x t -y petal_length --facet-wrap species")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn facet_grid_returns_svg() -> Result<(), ShellError> {
        let out = run("charton point -x t -y petal_length --facet-row species --facet-col grp")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn incomplete_facet_grid_is_an_error() {
        assert!(run("charton point -x t -y petal_length --facet-row species").is_err());
    }

    #[test]
    fn rect_returns_svg() -> Result<(), ShellError> {
        let out = run("charton rect -x species -y grp -c petal_length")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn rule_returns_svg() -> Result<(), ShellError> {
        let out = run("charton rule -x t -y lo --y2 hi")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn text_returns_svg() -> Result<(), ShellError> {
        let out = run("charton text -x t -y petal_length --text species")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn text_weight_and_italic_reach_the_svg() -> Result<(), ShellError> {
        let out = run("charton text -x t -y petal_length --text species --weight bold --italic")?;
        let svg = out.as_str()?;
        assert!(svg.contains(r#"font-weight="bold""#), "{svg}");
        assert!(svg.contains(r#"font-style="italic""#), "{svg}");
        Ok(())
    }

    #[test]
    fn text_requires_text_column() {
        assert!(run("charton text -x t -y petal_length").is_err());
    }

    #[test]
    fn tick_returns_svg() -> Result<(), ShellError> {
        let out = run("charton tick -x t -y petal_length")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn layer_overlay_returns_svg() -> Result<(), ShellError> {
        let out = run("charton line -x t -y petal_length --layer {geom: point}")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn layer_list_and_bad_layer() -> Result<(), ShellError> {
        let out =
            run("charton line -x t -y petal_length --layer [{geom: point} {geom: rule, y2: hi}]")?;
        assert!(out.as_str()?.contains("<svg"));
        assert!(run("charton line -x t -y petal_length --layer {x: t}").is_err());
        Ok(())
    }

    #[test]
    fn labels_appear_in_svg() -> Result<(), ShellError> {
        let out = run(
            "charton bar -x species -y petal_length --x-label FooAxis --y-label BarAxis --color-label ColAxis -c grp",
        )?;
        let svg = out.as_str()?;
        assert!(svg.contains("FooAxis") && svg.contains("BarAxis") && svg.contains("ColAxis"));
        Ok(())
    }

    #[test]
    fn style_and_flip_render() -> Result<(), ShellError> {
        let out = run(
            "charton point -x t -y petal_length --opacity 0.5 --mark-size 8 --mark-color red --flip",
        )?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn incomplete_domain_is_an_error() {
        assert!(run("charton point -x t -y petal_length --x-min 0").is_err());
        assert!(run("charton point -x t -y petal_length --y-max 10").is_err());
    }

    #[test]
    fn full_domain_renders() -> Result<(), ShellError> {
        let out =
            run("charton point -x t -y petal_length --x-min 0 --x-max 10 --y-min 0 --y-max 10")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn missing_xy_is_an_error() {
        assert!(run("charton bar").is_err());
    }

    #[test]
    fn unknown_geom_is_an_error() {
        assert!(run("charton pie -x species -y petal_length").is_err());
    }

    #[test]
    fn log_scale_renders() -> Result<(), ShellError> {
        let out = run("charton point -x t -y petal_length --y-scale log")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn invalid_scale_is_an_error() {
        assert!(run("charton point -x t -y petal_length --y-scale nope").is_err());
    }

    #[test]
    fn color_map_renders_and_rejects_unknown() -> Result<(), ShellError> {
        let out = run("charton rect -x species -y grp -c petal_length --color-map magma")?;
        assert!(out.as_str()?.contains("<svg"));
        assert!(run("charton rect -x species -y grp -c petal_length --color-map nope").is_err());
        Ok(())
    }

    #[test]
    fn label_format_preset_and_record_render() -> Result<(), ShellError> {
        let out = run("charton bar -x species -y petal_length --y-format compact")?;
        assert!(out.as_str()?.contains("<svg"));
        let out =
            run("charton bar -x species -y petal_length --y-format {compact: true, prefix: '$'}")?;
        assert!(out.as_str()?.contains("<svg"));
        assert!(run("charton bar -x species -y petal_length --y-format nope").is_err());
        Ok(())
    }

    #[test]
    fn mark_options_render() -> Result<(), ShellError> {
        let out = run("charton point -x t -y petal_length --mark-shape square")?;
        assert!(out.as_str()?.contains("<svg"));
        let out = run("charton line -x t -y petal_length --dash 6,4 --interpolation step")?;
        assert!(out.as_str()?.contains("<svg"));
        let out = run("charton boxplot -x species -y petal_length --outlier-color red")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn invalid_dash_is_an_error() {
        assert!(run("charton line -x t -y petal_length --dash abc").is_err());
    }

    #[test]
    fn layer_style_override_renders() -> Result<(), ShellError> {
        let out = run(
            "charton bar -x species -y petal_length --layer {geom: point, style: {color: red, size: 4}}",
        )?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn documented_transform_records_render() -> Result<(), ShellError> {
        // Spot-check the transform examples in the docs: each must render
        // using only the default output names (`as` omitted).
        let out = run(
            "charton area -x petal_length -y density --transform {op: density, field: petal_length}",
        )?;
        assert!(out.as_str()?.contains("<svg"));
        let out = run_on(
            grid(),
            "charton rect -x x -y y -c density --transform {op: density-2d, x: x, y: y}",
        )?;
        assert!(out.as_str()?.contains("<svg"));
        let out = run_on(
            grid(),
            "charton path -x x -y y --path-group path_group -c level \
             --transform {op: contour, x: x, y: y, z: z}",
        )?;
        assert!(out.as_str()?.contains("<svg"));
        let out = run("charton polygon -x x -y y --path-group path_group \
             --transform {op: quantile-box, value: petal_length, category: species}")?;
        assert!(out.as_str()?.contains("<svg"));
        // The book's two-step scatter → density-2d → contour pipeline: the
        // second step reads the first step's default `density` column.
        let out = run_on(
            grid(),
            "charton path -x x -y y --path-group path_group -c level --transform [\
             {op: density-2d, x: x, y: y}, {op: contour, x: x, y: y, z: density}]",
        )?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn layer_inherits_the_primary_transform_chain() -> Result<(), ShellError> {
        // A layer that states no `transforms` reuses the primary's chain, so
        // an overlay can be added with just `--layer point` even when the
        // primary rewrites the table (`petal_length` -> `value` / `density`).
        let out = run("charton area -x value -y density \
             --transform {op: density, field: petal_length, as: [value, density]} --layer point")?;
        assert!(out.as_str()?.contains("<svg"));
        // A window keeps the other columns, so `--layer point` draws the same
        // ranks as the line (the bump recipe).
        let out = run("charton line -x t -y rank -c grp \
             --transform {op: window, field: petal_length, kind: rank, as: rank, group-by: [grp]} \
             --layer point")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn layer_with_empty_transforms_reads_original_rows() -> Result<(), ShellError> {
        // `transforms: []` replaces the inherited chain, so this point layer
        // reads the original `t` / `petal_length` columns even though the
        // primary rewrote the table into `value` / `density`.
        let out = run("charton area -x value -y density \
             --transform {op: density, field: petal_length, as: [value, density]} \
             --layer {geom: point, x: t, y: petal_length, transforms: []}")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn layer_style_record_maps_every_field() {
        // A field settable by a CLI flag must be settable from a layer `style`
        // record too, or the two parsing paths drift apart. This covers the
        // fields that are not simple `color`/`size` overrides.
        let rec = record! {
            "mark-width" => Value::test_float(0.5),
            "cell-padding" => Value::test_float(-1.0),
            "cap-length" => Value::test_float(4.0),
            "center" => Value::test_bool(false),
            "outliers" => Value::test_bool(false),
            "outlier-size" => Value::test_float(3.0),
            "loess" => Value::test_bool(true),
            "loess-bandwidth" => Value::test_float(0.4),
        };
        let s = parse_style_record(&rec, &Style::default()).unwrap();
        assert_eq!(s.mark_width, Some(0.5));
        assert_eq!(s.cell_padding, Some(-1.0));
        assert_eq!(s.cap_length, Some(4.0));
        assert_eq!(s.center, Some(false));
        assert_eq!(s.show_outliers, Some(false));
        assert_eq!(s.outlier_size, Some(3.0));
        assert!(s.loess);
        assert_eq!(s.loess_bandwidth, Some(0.4));
    }

    #[test]
    fn layer_style_record_takes_kebab_or_snake_case() {
        let rec = record! {
            "mark_width" => Value::test_float(0.25),
            "outlier-color" => Value::test_string("red"),
            "quasirandom_method" => Value::test_string("tukey"),
        };
        let s = parse_style_record(&rec, &Style::default()).unwrap();
        assert_eq!(s.mark_width, Some(0.25));
        assert_eq!(s.outlier_color.as_deref(), Some("red"));
        assert_eq!(s.quasirandom_method.as_deref(), Some("tukey"));
    }

    #[test]
    fn layer_style_record_rejects_typos_and_wrong_types() {
        // An unknown key or a value of the wrong type is an error, not a field
        // that is silently left at its default.
        let typo = record! { "colour" => Value::test_string("red") };
        assert!(parse_style_record(&typo, &Style::default()).is_err());
        let wrong_type = record! { "opacity" => Value::test_string("lots") };
        assert!(parse_style_record(&wrong_type, &Style::default()).is_err());
    }

    #[test]
    fn background_flag_overrides_theme() -> Result<(), ShellError> {
        let out =
            run("charton bar -x species -y petal_length --theme dark --background '#ff0000'")?;
        assert!(out.as_str()?.contains("rgba(255,0,0,1.000)"));
        Ok(())
    }

    #[test]
    fn polar_charts_render() -> Result<(), ShellError> {
        // Rose / Nightingale: `-x` maps to the angle (bar mark in polar).
        let out = run("charton bar -x species -y petal_length --coord polar")?;
        assert!(out.as_str()?.contains("<svg"));
        // Donut adds an inner radius.
        let out = run("charton bar -x species -y petal_length --coord polar --inner-radius 0.5")?;
        assert!(out.as_str()?.contains("<svg"));
        // A partial angular span (rose / nightingale style).
        let out = run(
            "charton bar -x species -y petal_length --coord polar --start-angle 0 --end-angle 270",
        )?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn polar_pie_and_donut_without_x() -> Result<(), ShellError> {
        // Omitting `-x` selects charton's pie mode: the y values become the
        // slices and the colour column separates them, so percentage labels
        // are drawn.
        let pie = run("charton bar -y petal_length -c species --coord polar")?;
        assert!(pie.as_str()?.contains('%'), "pie mode should draw % labels");
        let donut = run("charton bar -y petal_length -c species --coord polar --inner-radius 0.5")?;
        assert!(donut.as_str()?.contains("<svg"));
        // Outside polar coordinates, an omitted x is still an error.
        assert!(run("charton bar -y petal_length").is_err());
        Ok(())
    }

    #[test]
    fn invalid_coord_is_an_error() {
        assert!(run("charton bar -x species -y petal_length --coord spherical").is_err());
    }

    #[test]
    fn stacking_renders() -> Result<(), ShellError> {
        let out = run("charton bar -x species -y petal_length -c grp --stack stacked")?;
        assert!(out.as_str()?.contains("<svg"));
        let out = run("charton area -x t -y petal_length -c grp --stack normalize")?;
        assert!(out.as_str()?.contains("<svg"));
        let out = run("charton bar -x species -y petal_length -c grp --normalize")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    /// The requirements the document dialect states are the requirements here.
    ///
    /// `violin` needs only its value column (the core generates the lane);
    /// `path`/`polygon` need `--path-group`; an `errorbar` without `--y2`
    /// summarises each x group and so needs a category.
    #[test]
    fn required_channels_match_the_document_dialect() -> Result<(), ShellError> {
        assert!(run("charton violin -y petal_length").is_ok());
        assert!(run("charton violin -x species -y petal_length").is_ok());

        assert!(run("charton path -x t -y petal_length").is_err());
        assert!(run("charton polygon -x t -y petal_length").is_err());
        assert!(run("charton path -x t -y petal_length --path-group grp").is_ok());
        assert!(run("charton polygon -x t -y petal_length --path-group grp").is_ok());

        // Manual bounds allow a continuous x; the summarised form does not.
        assert!(run("charton errorbar -x species -y petal_length").is_ok());
        assert!(run("charton errorbar -x t -y lo --y2 hi").is_ok());
        assert!(run("charton errorbar -x t -y petal_length").is_err());
        Ok(())
    }

    #[test]
    fn invalid_stack_is_an_error() {
        assert!(run("charton bar -x species -y petal_length -c grp --stack wobble").is_err());
    }

    /// `stacked` and `zero` are one request: the shared parser decides, and the
    /// document and the plugin speak the same word.
    #[test]
    fn stack_spellings_are_interchangeable() -> Result<(), ShellError> {
        let modern = run("charton bar -x species -y petal_length -c grp --stack zero")?;
        let older = run("charton bar -x species -y petal_length -c grp --stack stacked")?;
        assert_eq!(modern.as_str()?, older.as_str()?);
        Ok(())
    }

    /// `--aggregate` takes the words the CLI takes: `avg` is `mean`, and the
    /// chart is the same either way.
    #[test]
    fn aggregate_spellings_are_interchangeable() -> Result<(), ShellError> {
        let mean = run("charton bar -x species -y petal_length --aggregate mean")?;
        let avg = run("charton bar -x species -y petal_length --aggregate avg")?;
        assert_eq!(mean.as_str()?, avg.as_str()?);
        Ok(())
    }

    /// `contour` calls its number `--levels` and `density-2d` calls it
    /// `--grid-size`; `--bins` still works on both, so no script breaks.
    #[test]
    fn the_precise_names_and_their_alias_draw_the_same_chart() -> Result<(), ShellError> {
        let levels = run_on(grid(), "charton contour -x x -y y --z z --levels 4")?;
        let alias = run_on(grid(), "charton contour -x x -y y --z z --bins 4")?;
        assert_eq!(levels.as_str()?, alias.as_str()?);

        let size = run_on(grid(), "charton density-2d -x x -y y --grid-size 20")?;
        let alias = run_on(grid(), "charton density-2d -x x -y y --bins 20")?;
        assert_eq!(size.as_str()?, alias.as_str()?);
        Ok(())
    }

    /// The mark commands and the shared coverage table must agree: every flag a
    /// command declares is a row, with the same short letter and the same mark
    /// scope, and every row that claims the plugin is declared somewhere.
    ///
    /// This is what makes the published vocabulary table true: a flag
    /// added to `base_signature` or `mark_signature` without a row fails here.
    #[test]
    fn every_signature_flag_is_in_the_coverage_table() {
        let signatures: Vec<(&str, Signature)> = MARKS
            .iter()
            .map(|(suffix, mark)| (*mark, mark_signature(&format!("charton {suffix}"), mark)))
            .collect();

        let mut declared: Vec<(String, Option<char>)> = Vec::new();
        for (_, signature) in &signatures {
            for flag in &signature.named {
                declared.push((flag.long.clone(), flag.short));
            }
        }
        declared.sort();
        declared.dedup();

        for (long, short) in &declared {
            // `--help` is Nushell's, not ours.
            if long == "help" {
                continue;
            }
            let row = charton_cli::vocabulary::find(long)
                .unwrap_or_else(|| panic!("`--{long}` is a mark flag with no coverage row"));
            assert!(
                row.plugin,
                "`--{long}` is a mark flag but the table says plugin: no"
            );
            assert_eq!(
                row.short, *short,
                "`--{long}` declares a short letter the table does not"
            );
            let mut scope: Vec<&str> = signatures
                .iter()
                .filter(|(_, signature)| signature.named.iter().any(|flag| &flag.long == long))
                .map(|(mark, _)| *mark)
                .collect();
            scope.sort_unstable();
            let mut declared_by = row.marks.unwrap_or(&[]).to_vec();
            declared_by.sort_unstable();
            match row.marks {
                Some(_) => assert_eq!(
                    scope, declared_by,
                    "`--{long}` is declared by {scope:?}, but the table says {declared_by:?}"
                ),
                None => assert_eq!(
                    scope.len(),
                    signatures.len(),
                    "`--{long}` is not declared by every mark, so the table must name its marks"
                ),
            }
        }

        for row in charton_cli::vocabulary::plugin_flags() {
            assert!(
                declared.iter().any(|(long, _)| long == row.name),
                "the table says the plugin offers `--{}`, but no mark command declares it",
                row.name
            );
        }
    }

    #[test]
    fn mark_geometry_options_render() -> Result<(), ShellError> {
        let out = run("charton bar -x species -y petal_length --mark-width 0.5")?;
        assert!(out.as_str()?.contains("<svg"));
        let out = run("charton errorbar -x t -y lo --y2 hi --cap-length 4 --no-center")?;
        assert!(out.as_str()?.contains("<svg"));
        let out = run("charton boxplot -x species -y petal_length --no-outliers --outlier-size 3")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn size_and_shape_encoding_render() -> Result<(), ShellError> {
        let out =
            run("charton point -x t -y petal_length --size petal_length --size-label Weight")?;
        assert!(out.as_str()?.contains("<svg"));
        let out = run("charton point -x t -y petal_length --shape species --shape-label Species")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    /// A channel flag names a column, here as in the CLI: `--size` is a field,
    /// and a fixed size is `--mark-size`. A number where a column is expected is
    /// an error, not a silently drawn chart.
    #[test]
    fn size_is_a_column_and_mark_size_is_a_value() {
        assert!(run("charton point -x t -y petal_length --mark-size 8").is_ok());
        assert!(run("charton point -x t -y petal_length --size 8").is_err());
    }

    #[test]
    fn unsupported_output_extension_is_an_error() {
        let path = std::env::temp_dir().join("charton_test_output.pdf");
        let arg = path.to_string_lossy().replace('\\', "/");
        let res = run(&format!(
            "charton bar -x species -y petal_length -o '{arg}'"
        ));
        let _ = std::fs::remove_file(&path);
        assert!(
            res.is_err(),
            "a .pdf output must be rejected, not written as SVG"
        );
    }

    #[test]
    fn density_and_ecdf_render() -> Result<(), ShellError> {
        let out = run("charton density -x petal_length")?;
        assert!(out.as_str()?.contains("<svg"));
        let out = run("charton density -x petal_length -c species --cumulative")?;
        assert!(out.as_str()?.contains("<svg"));
        let out = run("charton density -x petal_length --density-kernel uniform")?;
        assert!(out.as_str()?.contains("<svg"));
        // ECDF is the CumeDist window transform + a step line, not a mark.
        let out = run(
            "charton line -x petal_length -y ecdf -c species --interpolation step --transform {op: window, field: petal_length, kind: cume-dist, as: ecdf, group-by: [species]}",
        )?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn density_opacity_is_opt_in() -> Result<(), ShellError> {
        // No implicit transparency: like charton's KDE example, the caller asks
        // for a translucent fill explicitly.
        let out = run("charton density -x petal_length -c species")?;
        assert!(!out.as_str()?.contains("fill-opacity=\"0.500\""));
        // --opacity is applied as written.
        let out = run("charton density -x petal_length -c species --opacity 0.5")?;
        assert!(out.as_str()?.contains("fill-opacity=\"0.500\""));
        Ok(())
    }

    #[test]
    fn invalid_density_kernel_is_an_error() {
        assert!(run("charton density -x petal_length --density-kernel cosine").is_err());
    }

    #[test]
    fn aggregate_bins_and_loess_render() -> Result<(), ShellError> {
        let out = run("charton bar -x species -y petal_length --aggregate mean")?;
        assert!(out.as_str()?.contains("<svg"));
        let out = run("charton hist -x petal_length --bins 5")?;
        assert!(out.as_str()?.contains("<svg"));
        let out = run("charton line -x t -y petal_length --loess --loess-bandwidth 0.5")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn invalid_aggregate_is_an_error() {
        assert!(run("charton bar -x species -y petal_length --aggregate mode").is_err());
    }

    #[test]
    fn layout_overrides_render() -> Result<(), ShellError> {
        let out = run(
            "charton point -x t -y petal_length --margins 0.1,0.1,0.1,0.1 --x-expand 0.2 --y-ticks [0 2 4 6]",
        )?;
        assert!(out.as_str()?.contains("<svg"));
        assert!(run("charton point -x t -y petal_length --margins 1,2,3").is_err());
        assert!(run("charton point -x t -y petal_length --y-ticks a").is_err());
        Ok(())
    }

    #[test]
    fn axis_expansion_accepts_number_or_pair() {
        assert!(
            parse_expansion(None, "--x-expand", Span::test_data())
                .unwrap()
                .is_none()
        );
        // A number stays a symmetric fraction of the range.
        let number = parse_expansion(
            Some(Value::test_float(0.1)),
            "--x-expand",
            Span::test_data(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(number.mult, (0.1, 0.1));
        assert_eq!(number.add, (0.0, 0.0));
        // A pair is an asymmetric additive padding, in axis units.
        let pair = parse_expansion(
            Some(Value::test_list(vec![
                Value::test_float(0.4),
                Value::test_float(1.5),
            ])),
            "--x-expand",
            Span::test_data(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(pair.mult, (0.0, 0.0));
        assert_eq!(pair.add, (0.4, 1.5));
        // A string, or a list that is not a pair, is rejected.
        assert!(
            parse_expansion(
                Some(Value::test_string("wide")),
                "--x-expand",
                Span::test_data()
            )
            .is_err()
        );
        assert!(
            parse_expansion(
                Some(Value::test_list(vec![Value::test_float(1.0)])),
                "--x-expand",
                Span::test_data(),
            )
            .is_err()
        );
    }

    #[test]
    fn primitive_path_honours_axis_expansion() -> Result<(), ShellError> {
        // `--x-expand` must also reach the `--transform` / `path` / `polygon`
        // route, not just the direct mark route.
        let base =
            "charton point -x x -y y --transform {op: density, field: petal_length, as: [x, y]}";
        let expanded = "charton point -x x -y y --x-expand [0.4, 1.5] \
                        --transform {op: density, field: petal_length, as: [x, y]}";
        assert_ne!(run(base)?.as_str()?, run(expanded)?.as_str()?);
        Ok(())
    }

    #[test]
    fn waterfall_calculate_with_if_else_renders() -> Result<(), ShellError> {
        // The README's waterfall record: a `calculate` closure with an if/else
        // must parse (the record needs its own closing brace).
        let out = run("charton bar -x species -y base --y2 total --transform [\
             {op: window, field: petal_length, kind: cumulative-sum, as: total}, \
             {op: calculate, as: base, expr: {|row| if $row.species == 'setosa' { 0 } else { $row.total - $row.petal_length }}}]")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn waterfall_recipe_matches_the_example() -> Result<(), ShellError> {
        // The README's waterfall recipe, run on the same data as
        // `examples/waterfall.rs`: a `window` running total and a `calculate`
        // lower edge, drawn as floating bars. The `Total` steps anchor at zero,
        // so the opening and closing totals span the full height.
        let step = ["Start", "Q1", "Q2", "Q3", "Q4", "End"];
        let delta = [200.0, 50.0, 30.0, -20.0, -10.0, 0.0];
        let kind = [
            "Total", "Increase", "Increase", "Decrease", "Decrease", "Total",
        ];
        let waterfall = Value::test_list(
            (0..step.len())
                .map(|i| {
                    Value::test_record(record! {
                        "step" => Value::test_string(step[i]),
                        "delta" => Value::test_float(delta[i]),
                        "kind" => Value::test_string(kind[i]),
                    })
                })
                .collect(),
        );
        let out = run_on(
            waterfall,
            "charton bar -x step -y base --y2 total -c kind --mark-width 0.6 --transform [\
             {op: window, field: delta, kind: cumulative-sum, as: total}, \
             {op: calculate, as: base, expr: {|row| if $row.kind == 'Total' { 0 } else { $row.total - $row.delta }}}]",
        )?;
        assert!(out.as_str()?.contains("<svg"));
        // `--y2` must reach the mark on the `--transform` path: six floating
        // bars (one per step), not a dodged Cartesian product of step × kind.
        assert_eq!(out.as_str()?.matches(" Z\" fill=\"rgba(").count(), 6);
        Ok(())
    }

    /// Tier-3 recipes are not marks: each is written here from the grammar
    /// primitives (`--transform` + `--layer`) and must render to SVG.
    #[test]
    fn compositions_render_svg() -> Result<(), ShellError> {
        for src in [
            // ridgeline: a one-sided band over a per-category density. The
            // category axis covers the band's overlap automatically, so the
            // recipe needs no `--x-expand`.
            "charton polygon -x x -y y --path-group pg -c species --flip \
             --transform [{op: density, field: petal_length, as: [value, density], group-by: [species]}, \
              {op: band, value: value, width: density, center: species, side: right, scale: per-group, overlap: 2.5, band-width: 1.0, as: [x, y, pg]}]",
            // candlestick: a low--high rule wick plus a floating bar body.
            "charton rule -x species -y lo --y2 hi -c grp --layer {geom: bar, y: lo, y2: hi}",
            // dumbbell: one rule joined by a dot at each end.
            "charton rule -x species -y lo --y2 hi --layer [{geom: point, y: lo}, {geom: point, y: hi}]",
            // slope: a line with its points on top.
            "charton line -x t -y petal_length -c grp --layer point",
            // range: just a rule.
            "charton rule -x species -y lo --y2 hi",
        ] {
            let out = run(src)?;
            assert!(out.as_str()?.contains("<svg"), "no SVG for `{src}`");
        }
        Ok(())
    }

    /// The plugin path must inherit the automatic category fit: `--transform`
    /// emits the numeric band positions, the band's centre becomes the axis
    /// labels, and the ridge must still sit inside the panel.
    #[test]
    fn ridge_axis_covers_the_band_overlap() -> Result<(), ShellError> {
        let out = run(
            "charton polygon -x x -y y --path-group pg -c species --flip \
             --transform [{op: density, field: petal_length, as: [value, density], group-by: [species]}, \
              {op: band, value: value, width: density, center: species, side: right, scale: per-group, overlap: 2.5, band-width: 1.0, as: [x, y, pg]}]",
        )?;
        let svg = out.as_str()?;
        let (px, py, pw, ph) = panel_rect(svg);
        let points = clipped_mark_points(svg);
        assert!(!points.is_empty(), "the ridge produced no mark points");

        for (x, y) in &points {
            assert!(
                *x >= px - 1e-6 && *x <= px + pw + 1e-6,
                "mark x={x} is outside the panel [{px}, {}]",
                px + pw
            );
            assert!(
                *y >= py - 1e-6 && *y <= py + ph + 1e-6,
                "mark y={y} is outside the panel [{py}, {}]",
                py + ph
            );
        }

        // The tallest ridge keeps the axis padding above it instead of
        // touching the clip boundary.
        let top = points
            .into_iter()
            .map(|(_, y)| y)
            .fold(f64::INFINITY, f64::min);
        assert!(
            top > py + 1.0,
            "the tallest ridge is flush with the panel top: {top} vs {py}"
        );
        Ok(())
    }

    fn attr(line: &str, name: &str) -> f64 {
        line.split(&format!("{name}=\""))
            .nth(1)
            .and_then(|value| value.split('"').next())
            .unwrap_or_else(|| panic!("expected attribute {name} in: {line}"))
            .parse::<f64>()
            .unwrap_or_else(|_| panic!("attribute {name} should be numeric in: {line}"))
    }

    /// The x coordinate of a rendered text element, found by its content.
    fn axis_title_x(svg: &str, title: &str) -> f64 {
        let marker = format!(">{title}</text>");
        let line = svg
            .lines()
            .find(|line| line.contains(&marker))
            .unwrap_or_else(|| panic!("expected the axis title {title:?}"));
        attr(line, "x")
    }

    /// The rightmost y-axis tick label: it uses `text-anchor="end"` while the
    /// x-axis labels are centred.
    fn y_tick_right(svg: &str) -> f64 {
        svg.lines()
            .filter(|line| {
                line.contains("<text ")
                    && line.contains("text-anchor=\"end\"")
                    && line.contains("dominant-baseline=\"central\"")
            })
            .map(|line| attr(line, "x"))
            .fold(f64::NEG_INFINITY, f64::max)
    }

    /// How many labels the y axis drew.
    fn y_tick_count(svg: &str) -> usize {
        svg.lines()
            .filter(|line| {
                line.contains("<text ")
                    && line.contains("text-anchor=\"end\"")
                    && line.contains("dominant-baseline=\"central\"")
            })
            .count()
    }

    /// The plot panel rectangle, taken from the clip path the plot group uses.
    fn panel_rect(svg: &str) -> (f64, f64, f64, f64) {
        let line = svg
            .lines()
            .find(|line| line.contains("<clipPath id="))
            .expect("expected the plot panel clip rect");
        (
            attr(line, "x"),
            attr(line, "y"),
            attr(line, "width"),
            attr(line, "height"),
        )
    }

    /// The body of the plot scope, i.e. everything the clip protects.
    ///
    /// The group is found by its semantic class and its nesting is tracked, so
    /// this returns the whole subtree rather than its first child.
    fn plot_body(svg: &str) -> &str {
        let marker = "class=\"charton-plot\"";
        let found = svg.find(marker).expect("expected a plot group");
        let body_start = found + svg[found..].find('>').expect("open tag") + 1;
        let mut depth = 1usize;
        let mut index = body_start;
        while index < svg.len() {
            let rest = &svg[index..];
            if rest.starts_with("</g>") {
                depth -= 1;
                if depth == 0 {
                    return &svg[body_start..index];
                }
                index += 4;
            } else if rest.starts_with("<g") {
                depth += 1;
                index += 2;
            } else {
                index += rest.chars().next().map_or(1, char::len_utf8);
            }
        }
        panic!("unbalanced <g> around the plot group");
    }

    fn clipped_mark_points(svg: &str) -> Vec<(f64, f64)> {
        let mut points = Vec::new();
        for path in plot_body(svg).split("d=\"").skip(1) {
            let data = path.split('"').next().unwrap_or_default();
            let mut tokens = data.split_whitespace();
            while let Some(command) = tokens.next() {
                if command == "M" || command == "L" {
                    let x: f64 = tokens
                        .next()
                        .expect("x coordinate")
                        .parse()
                        .expect("numeric x coordinate");
                    let y: f64 = tokens
                        .next()
                        .expect("y coordinate")
                        .parse()
                        .expect("numeric y coordinate");
                    points.push((x, y));
                }
            }
        }
        points
    }

    #[test]
    fn removed_recipe_names_are_not_commands() {
        // The old convenience geoms are gone; the mark must be composed.
        for name in [
            "ridge",
            "candlestick",
            "waterfall",
            "ecdf",
            "beeswarm",
            "geo",
        ] {
            assert!(run(&format!("charton {name} -x species -y petal_length")).is_err());
        }
    }

    #[test]
    fn layer_geom_name_shorthand_renders() -> Result<(), ShellError> {
        let out = run("charton line -x t -y petal_length --layer point")?;
        assert!(out.as_str()?.contains("<svg"));
        Ok(())
    }

    #[test]
    fn unknown_column_lists_available_columns() {
        let err = run("charton bar -x nope -y petal_length").unwrap_err();
        // The details live in the label, which `Display` does not include.
        let msg = format!("{err:?}");
        assert!(msg.contains("nope"), "{msg}");
        assert!(msg.contains("petal_length"), "{msg}");
    }

    #[test]
    fn completion_offers_flag_values() {
        use nu_protocol::engine::ArgType;
        let suggestions = complete_arg(ArgType::Flag(std::borrow::Cow::Borrowed("interpolation")))
            .expect("interpolation should complete");
        assert!(suggestions.iter().any(|s| s.value == "step"));
    }

    /// A document that arrives through the pipeline is the chart; its inline
    /// rows are the data. `open chart.json | charton render` is this value.
    #[test]
    fn render_draws_a_document_from_the_pipeline() -> Result<(), ShellError> {
        let document = Value::test_record(record! {
            "mark" => Value::test_string("bar"),
            "data" => Value::test_record(record! {
                "values" => Value::test_list(vec![
                    Value::test_record(record! {
                        "region" => Value::test_string("north"),
                        "sales" => Value::test_float(1.0),
                    }),
                    Value::test_record(record! {
                        "region" => Value::test_string("south"),
                        "sales" => Value::test_float(2.0),
                    }),
                ]),
            }),
            "encoding" => Value::test_record(record! {
                "x" => Value::test_record(record! { "field" => Value::test_string("region") }),
                "y" => Value::test_record(record! { "field" => Value::test_string("sales") }),
            }),
        });
        let out = run_on(document, "charton render")?;
        assert!(out.as_str()?.trim_start().starts_with("<svg"));
        Ok(())
    }

    /// A path names the document and the pipeline is then the table, so a
    /// document can stay free of data and be replayed against any table.
    #[test]
    fn render_draws_a_document_against_a_pipeline_table() -> Result<(), ShellError> {
        let path = std::env::temp_dir().join("charton_test_render_table.json");
        std::fs::write(
            &path,
            r#"{
                "mark": "point",
                "encoding": {
                    "x": { "field": "species" },
                    "y": { "field": "petal_length" }
                }
            }"#,
        )
        .expect("the document is written");
        let arg = path.to_string_lossy().replace('\\', "/");
        let out = run_on(table(), &format!("charton render '{arg}'"))?;
        let _ = std::fs::remove_file(&path);
        assert!(out.as_str()?.trim_start().starts_with("<svg"));
        Ok(())
    }

    /// `--inline` takes the renderer as the next token, in the plugin as in the
    /// CLI. A renderer without `--inline` is a mistake, not a silent default.
    #[test]
    fn inline_takes_the_renderer_after_a_space() {
        assert!(run("charton bar -x species -y petal_length --inline text").is_ok());
        assert!(run("charton bar -x species -y petal_length --inline nope").is_err());
        assert!(
            run("charton bar -x species -y petal_length --inline=kitty").is_err(),
            "the renderer follows a space, not equals"
        );
        assert!(
            run("charton bar -x species -y petal_length kitty").is_err(),
            "a renderer needs --inline"
        );
    }

    /// `charton render` accepts the same `--inline STYLE` shape, with or without
    /// a document path, because both the file and the renderer are positional
    /// tokens in the signature.
    #[test]
    fn render_takes_the_inline_renderer_after_a_space() -> Result<(), ShellError> {
        let path = std::env::temp_dir().join("charton_test_render_inline.json");
        std::fs::write(
            &path,
            r#"{
                "mark": "point",
                "encoding": {
                    "x": { "field": "species" },
                    "y": { "field": "petal_length" }
                }
            }"#,
        )
        .expect("the document is written");
        let arg = path.to_string_lossy().replace('\\', "/");
        assert!(
            run_on(table(), &format!("charton render '{arg}' --inline text")).is_ok(),
            "the document and the renderer are both positional"
        );
        let _ = std::fs::remove_file(&path);
        Ok(())
    }

    /// A rejected document carries the same pointer-and-code diagnosis the CLI
    /// prints, so an agent can fix the node instead of guessing.
    #[test]
    fn render_reports_a_problem_with_its_pointer() {
        let document = Value::test_record(record! {
            "marks" => Value::test_string("bar"),
        });
        let err = run_on(document, "charton render").unwrap_err();
        let msg = format!("{err:?}");
        assert!(msg.contains("/marks"), "{msg}");
        assert!(msg.contains("E_UNKNOWN_FIELD"), "{msg}");
    }

    /// The plugin does not read files for a document; a `data.url`-only
    /// document has to be given its table through the pipeline.
    #[test]
    fn render_explains_a_document_without_rows() {
        let document = Value::test_record(record! {
            "mark" => Value::test_string("bar"),
            "data" => Value::test_record(record! {
                "url" => Value::test_string("sales.csv"),
            }),
            "encoding" => Value::test_record(record! {
                "x" => Value::test_record(record! { "field" => Value::test_string("region") }),
                "y" => Value::test_record(record! { "field" => Value::test_string("sales") }),
            }),
        });
        let err = run_on(document, "charton render").unwrap_err();
        let msg = format!("{err:?}");
        assert!(msg.contains("has no rows"), "{msg}");
        assert!(msg.contains("open sales.csv"), "{msg}");
    }
}
