//! The command line.
//!
//! Five commands, deliberately: `plot` for the common case, `render` for a
//! document, `validate` to check one, `schema` for editors and agents, and `mcp`
//! to serve the same dialect to an agent. Adding a flag for every core capability
//! is how a CLI turns into a second, worse interface — a complex chart is written
//! as a document, not as a hundred switches.
//!
//! # Flag vocabulary
//!
//! A channel flag names a *column*: `--x`, `--y`, `--color`, `--size`, `--shape`
//! and their siblings take a column name and become `encoding.<channel>.field` in
//! the emitted document. A fixed value is never spelled with a channel's name: it
//! either takes a `--mark-` name (`--mark-size 8`) or lives in the document.
//!
//! Only the five flags a person types most take a short form, and the Nushell
//! plugin gives the same five letters to the same five concepts: `-x`, `-y`,
//! `-c` (= `--color`), `-o` (= `--output`), `-t` (= `--title`). Everything else is
//! long-only, so a short flag always means one thing in either front-end.
//!
//! # Delivery
//!
//! Three destinations, one flag each, the same rules as the Nushell plugin (see
//! `charton::delivery`):
//!
//! - `-o FILE` saves a copy, and nothing else;
//! - `--inline [STYLE]` draws the chart in the terminal (the default when
//!   stdout is one, and the only way to draw into a redirect); naming a style
//!   chooses the renderer for this command;
//! - `--raw` writes the chart to stdout instead, with `--png` choosing PNG
//!   bytes.
//!
//! With no flag at all, a terminal shows the chart and a pipe writes
//! `chart.svg`. Without a style on the command line, the renderer comes from
//! `CHARTON_INLINE_STYLE`; the text renderer — which needs nothing from the
//! terminal — is the default.

use std::path::PathBuf;

use charton::spec::{ExtensionMark, MarkType};
use clap::{Args, Parser, Subcommand};

/// The command-line entry point.
#[derive(Debug, Parser)]
#[command(
    name = "charton",
    version,
    about = "Render charts from CSV, NDJSON or stdin — no Rust toolchain needed",
    long_about = "Charton speaks a subset of Vega-Lite v5. `plot` is the short path \
                  from a table to a chart; `render` takes a chart document; \
                  `validate` checks a document and explains what is wrong; \
                  `schema` prints the JSON Schema for editors and agents; \
                  `mcp` serves the same operations to an agent over stdio."
)]
pub struct Cli {
    /// The command to run.
    #[command(subcommand)]
    pub command: Command,
}

/// The five commands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Draw a chart from a table with a few flags.
    Plot(Box<PlotArgs>),
    /// Draw a chart from a JSON spec.
    Render(RenderArgs),
    /// Check a spec, and optionally its data.
    Validate(ValidateArgs),
    /// Print the JSON Schema for this build.
    Schema(SchemaArgs),
    /// Serve the Model Context Protocol tools over stdio.
    Mcp(Box<McpArgs>),
}

/// Where the rows come from.
#[derive(Debug, Args)]
pub struct InputArg {
    /// CSV or NDJSON file. Omit to read stdin.
    #[arg(value_name = "INPUT")]
    pub input: Option<PathBuf>,
}

/// Where the image goes, and how the terminal should show it.
///
/// These are host concerns, not grammar: the same names and rules are used by
/// the Nushell plugin (`charton::delivery`), so moving a command between the two
/// front-ends keeps the canvas, density, typography and destination.
#[derive(Debug, Args)]
pub struct OutputArgs {
    /// Output file: .svg, .png or .pdf.
    #[arg(short, long, value_name = "FILE")]
    pub output: Option<PathBuf>,

    /// Overwrite the output file if it exists.
    #[arg(long)]
    pub force: bool,

    /// Write the chart to stdout instead of drawing it (SVG; see --png).
    #[arg(long)]
    pub raw: bool,

    /// With --raw, write PNG bytes instead of SVG text.
    #[arg(long)]
    pub png: bool,

    /// Draw the chart in the terminal, optionally choosing the renderer.
    ///
    /// Bare `--inline` uses CHARTON_INLINE_STYLE, or text when it is unset.
    /// `--inline kitty` and `--inline halfblock` choose one for this command:
    /// text, halfblock, kitty, iterm2 or sixel. The renderer follows a space;
    /// the `--inline=STYLE` spelling is not accepted.
    #[arg(long, value_name = "STYLE", num_args = 0..=1)]
    pub inline: Option<Option<String>>,

    /// Pixel width of the rendered chart.
    #[arg(long, value_name = "PIXELS")]
    pub width: Option<u32>,

    /// Pixel height of the rendered chart.
    #[arg(long, value_name = "PIXELS")]
    pub height: Option<u32>,

    /// Raster pixel scale factor (default 1.0; >1 gives a higher-density asset).
    #[arg(long, value_name = "FACTOR")]
    pub scale: Option<f32>,

    /// Scale chart text and its surrounding spacing; default 1.5.
    #[arg(long, value_name = "FACTOR")]
    pub font_scale: Option<f64>,

    /// Colour theme: auto | light | dark (default auto).
    ///
    /// `auto` follows the destination: a chart drawn in the terminal uses the
    /// terminal's background, and a saved file uses `COLORFGBG` (light when it
    /// says nothing). `dark` is the explicit choice when the background is not
    /// detectable. This is the same flag and precedence as the Nushell plugin;
    /// a document's own `theme` still wins unless this flag is given.
    #[arg(long, value_name = "THEME")]
    pub theme: Option<String>,
}

/// `charton plot`
#[derive(Debug, Args)]
pub struct PlotArgs {
    /// The rows to draw.
    #[command(flatten)]
    pub input: InputArg,

    /// The mark to draw.
    #[arg(long, value_name = "MARK", value_parser = mark_names(), default_value = "point")]
    pub mark: String,

    /// Column for the horizontal position.
    #[arg(short, long, value_name = "COLUMN")]
    pub x: Option<String>,

    /// Column for the vertical position.
    #[arg(short, long, value_name = "COLUMN")]
    pub y: Option<String>,

    /// Column for the far end of a vertical span.
    #[arg(long, value_name = "COLUMN")]
    pub y2: Option<String>,

    /// Column that drives colour.
    #[arg(short = 'c', long, value_name = "COLUMN")]
    pub color: Option<String>,

    /// Column that drives mark size.
    #[arg(long, value_name = "COLUMN")]
    pub size: Option<String>,

    /// Column that drives mark shape.
    #[arg(long, value_name = "COLUMN")]
    pub shape: Option<String>,

    /// Column that supplies label text.
    #[arg(long, value_name = "COLUMN")]
    pub text: Option<String>,

    /// Column that groups rows into separate lines.
    #[arg(long, value_name = "COLUMN")]
    pub path_group: Option<String>,

    /// Column holding the surface height, for `--mark contour`.
    #[arg(long, value_name = "COLUMN")]
    pub z: Option<String>,

    /// Stack bar/area series across the colour channel: none, zero, normalize or
    /// center. `stacked` is accepted as another name for `zero`.
    #[arg(long, value_name = "MODE")]
    pub stack: Option<String>,

    /// Summarise y per x group: sum, mean, median, min, max or count.
    ///
    /// `bar` and `area` already sum; this asks for another operator.
    #[arg(long, value_name = "OP")]
    pub aggregate: Option<String>,

    /// Bin count for a mark that bins (`hist`, `rect`); an alias for
    /// --grid-size on `density_2d` and --levels on `contour`.
    #[arg(long, value_name = "N")]
    pub bins: Option<usize>,

    /// Grid size per axis for `--mark density_2d`; --bins is an alias.
    #[arg(long, value_name = "N")]
    pub grid_size: Option<usize>,

    /// Number of iso-levels for `--mark contour`; --bins is an alias.
    #[arg(long, value_name = "N")]
    pub levels: Option<usize>,

    /// Split the chart into panels, wrapping by this column.
    #[arg(long, value_name = "COLUMN")]
    pub facet_wrap: Option<String>,

    /// Number of columns in the `--facet-wrap` grid.
    #[arg(long, value_name = "N", requires = "facet_wrap")]
    pub facet_columns: Option<usize>,

    /// Coordinate system: cartesian (default), polar (rose, or pie when --x is omitted), or geo for GeoJSON polygons.
    #[arg(long, value_name = "COORD")]
    pub coord: Option<String>,

    /// Polar inner radius ratio 0.0-1.0 (turns a pie into a donut).
    #[arg(long, value_name = "RATIO")]
    pub inner_radius: Option<f64>,

    /// X axis title, when it differs from the column name.
    #[arg(long, value_name = "TEXT")]
    pub x_label: Option<String>,

    /// Y axis title, when it differs from the column name.
    #[arg(long, value_name = "TEXT")]
    pub y_label: Option<String>,

    /// Colour legend title.
    #[arg(long, value_name = "TEXT")]
    pub color_label: Option<String>,

    /// Size legend title.
    #[arg(long, value_name = "TEXT")]
    pub size_label: Option<String>,

    /// Shape legend title.
    #[arg(long, value_name = "TEXT")]
    pub shape_label: Option<String>,

    /// X axis minimum; pair it with --x-max.
    #[arg(long, value_name = "VALUE", requires = "x_max")]
    pub x_min: Option<f64>,

    /// X axis maximum; pair it with --x-min.
    #[arg(long, value_name = "VALUE", requires = "x_min")]
    pub x_max: Option<f64>,

    /// Y axis minimum; pair it with --y-max.
    #[arg(long, value_name = "VALUE", requires = "y_max")]
    pub y_min: Option<f64>,

    /// Y axis maximum; pair it with --y-min.
    #[arg(long, value_name = "VALUE", requires = "y_min")]
    pub y_max: Option<f64>,

    /// X scale type: linear | log | band | point | ordinal | time | utc.
    #[arg(long, value_name = "SCALE")]
    pub x_scale: Option<String>,

    /// Y scale type: linear | log | band | point | ordinal | time | utc.
    #[arg(long, value_name = "SCALE")]
    pub y_scale: Option<String>,

    /// Chart title.
    #[arg(short = 't', long)]
    pub title: Option<String>,

    /// Accessible description.
    #[arg(long)]
    pub description: Option<String>,

    /// Write the equivalent spec to this file (`-` for stdout).
    #[arg(long, value_name = "FILE")]
    pub emit_spec: Option<PathBuf>,

    /// Where the image goes.
    #[command(flatten)]
    pub output: OutputArgs,
}

/// `charton render`
#[derive(Debug, Args)]
pub struct RenderArgs {
    /// The spec to render.
    #[arg(value_name = "SPEC")]
    pub spec: PathBuf,

    /// Where the image goes.
    #[command(flatten)]
    pub output: OutputArgs,
}

/// `charton validate`
#[derive(Debug, Args)]
pub struct ValidateArgs {
    /// The spec to check.
    #[arg(value_name = "SPEC")]
    pub spec: PathBuf,

    /// Also check the spec against these rows.
    #[arg(long, value_name = "DATA")]
    pub data: Option<PathBuf>,

    /// Print the report as JSON on stdout.
    #[arg(long)]
    pub json: bool,
}

/// `charton mcp`
#[derive(Debug, Args)]
pub struct McpArgs {
    /// Root the tools are confined to: every path resolves against it, and
    /// nothing outside it is reachable.
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub root: PathBuf,

    /// Allow `export_spec` to write files inside the root.
    #[arg(long)]
    pub allow_write: bool,
}

/// `charton schema`
#[derive(Debug, Args)]
pub struct SchemaArgs {
    /// Write the schema here instead of stdout.
    #[arg(short, long, value_name = "FILE")]
    pub output: Option<PathBuf>,

    /// Overwrite the output file if it exists.
    #[arg(long)]
    pub force: bool,
}

/// Every mark name `--mark` accepts: Vega-Lite's, then Charton's own.
///
/// The canonical spelling is the document's, which is snake_case
/// (`density_2d`); the hyphenated form Nushell spells as a subcommand
/// (`charton density-2d`) is accepted as a hidden alias, so a person moving
/// between the two front-ends does not have to remember which one renames.
fn mark_names() -> clap::builder::PossibleValuesParser {
    let names = MarkType::ALL
        .iter()
        .map(|mark| mark.as_str())
        .chain(ExtensionMark::ALL.iter().map(|mark| mark.as_str()))
        .map(|name| {
            let value = clap::builder::PossibleValue::new(name);
            if name.contains('_') {
                value.alias(name.replace('_', "-"))
            } else {
                value
            }
        });
    clap::builder::PossibleValuesParser::new(names)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use clap::CommandFactory;

    use super::Cli;

    /// Exactly five flags take a short form, and they are the five the Nushell
    /// plugin declares with the same letters. A sixth would make `-o` the
    /// arbitrary exception again, and a letter that means something else in the
    /// plugin is worse than no short flag at all.
    #[test]
    fn only_five_flags_have_a_short_form() {
        let command = Cli::command();
        let mut short: Vec<(String, char)> = command
            .get_arguments()
            .chain(
                command
                    .get_subcommands()
                    .flat_map(clap::Command::get_arguments),
            )
            // `-h` and `-V` are clap's, not ours.
            .filter(|arg| !matches!(arg.get_id().as_str(), "help" | "version"))
            .filter_map(|arg| {
                let short = arg.get_short()?;
                Some((arg.get_long().unwrap_or_default().to_owned(), short))
            })
            .collect();
        // `--output` is declared by three commands with the same letter; the
        // rule is about the letter-to-name mapping, not how often it appears.
        short.sort();
        short.dedup();

        assert_eq!(
            short,
            [
                ("color".to_owned(), 'c'),
                ("output".to_owned(), 'o'),
                ("title".to_owned(), 't'),
                ("x".to_owned(), 'x'),
                ("y".to_owned(), 'y'),
            ]
        );
    }
    /// `plot`'s surface is the coverage table's `plot` column, exactly: no flag
    /// without a row, and no row without a flag.
    ///
    /// The table (`charton_cli::vocabulary`) is also checked against the
    /// Nushell plugin's signatures in that crate, so this test is what keeps the
    /// two shells honest about one vocabulary. Adding a flag here fails until it
    /// is given a row — and saying how the plugin spells it.
    #[test]
    fn the_plot_surface_matches_the_coverage_table() {
        let command = Cli::command();
        let plot = command
            .get_subcommands()
            .find(|sub| sub.get_name() == "plot")
            .expect("the plot subcommand exists");

        let declared: BTreeMap<String, Option<char>> = plot
            .get_arguments()
            // `-h` and `-V` are clap's, not ours.
            .filter(|arg| !matches!(arg.get_id().as_str(), "help" | "version"))
            .filter_map(|arg| {
                arg.get_long()
                    .map(|long| (long.to_owned(), arg.get_short()))
            })
            .collect();

        let in_table: BTreeMap<String, Option<char>> = charton_cli::vocabulary::plot_flags()
            .map(|flag| (flag.name.to_owned(), flag.short))
            .collect();

        assert_eq!(
            declared, in_table,
            "`charton plot` and the published vocabulary table disagree"
        );
    }
}
