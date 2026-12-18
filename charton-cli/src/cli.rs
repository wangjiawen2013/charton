//! Command-line definition and argument parsing.
//!
//! Mark subcommands are generated from [`charton_cli::vocabulary`], so each
//! command lists only the flags its mark supports. `recipe`, `render`,
//! `validate`, `schema` and `mcp` are declared explicitly.
//!
//! `--inline` takes an optional renderer name. Only a known renderer name is
//! consumed as its value; any other next argument stays a positional input.

use std::collections::BTreeMap;
use std::path::PathBuf;

use charton::spec::{ExpandSpec, ExtensionMark, FormatSpec, MarkType, Transform};
use clap::builder::PossibleValuesParser;
use clap::{Arg, ArgAction, ArgMatches, Command};

use charton_cli::vocabulary::{self, Flag, Kind};

/// The mark names, in the order help lists them: Vega-Lite's, then Charton's.
///
/// The list is the dialect's, not a copy of it: a mark exists here because
/// `MarkType` or `ExtensionMark` has it.
#[must_use]
pub fn mark_names() -> Vec<&'static str> {
    MarkType::ALL
        .iter()
        .map(|mark| mark.as_str())
        .chain(ExtensionMark::ALL.iter().map(|mark| mark.as_str()))
        .collect()
}

/// What the command line asked for.
pub enum Invocation {
    /// Draw a chart from a table with a mark and its flags.
    Mark(Box<MarkArgs>),
    /// Draw a named chart from a table.
    Recipe(Box<RecipeArgs>),
    /// Print the recipe catalogue.
    RecipeList,
    /// Draw a chart from a JSON document.
    Render(RenderArgs),
    /// Check a document, and optionally its data.
    Validate(ValidateArgs),
    /// Print the JSON Schema for this build.
    Schema(SchemaArgs),
    /// Serve the Model Context Protocol tools over stdio.
    Mcp(McpArgs),
}

// ---------------------------------------------------------------------------
// The command tree
// ---------------------------------------------------------------------------

/// The whole command line.
#[must_use]
pub fn root_command() -> Command {
    let mut command = Command::new("charton")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Render charts from CSV, TSV, JSON or stdin — no Rust toolchain needed")
        .long_about(
            "Charton speaks a subset of Vega-Lite v5. `charton <mark>` is the short \
             path from a table to a chart; `charton recipe <name>` draws a named \
             chart from the columns it needs; `render` takes a chart document; \
             `validate` checks a document and explains what is wrong; `schema` \
             prints the JSON Schema for editors and agents; `mcp` serves the same \
             operations to an agent over stdio.\n\n\
             The mark is the subcommand, and every flag either names a document \
             field or describes where the image goes. A chart nobody named is a \
             composition: `--layer` stacks a mark, `--transform` rewrites the \
             table first. `--emit-spec` prints the document, so the chart you saw \
             is the chart you can save, diff and replay.",
        )
        .subcommand_required(true)
        .arg_required_else_help(true)
        .disable_help_subcommand(true);

    for mark in mark_names() {
        command = command.subcommand(mark_command(mark));
    }
    command = command.subcommand(recipe_command());

    command
        .subcommand(
            Command::new("render")
                .about("Draw a chart from a JSON spec")
                .arg(
                    Arg::new("spec")
                        .value_name("SPEC")
                        .required(true)
                        .help("The chart document to render ('-' reads stdin)"),
                )
                .args(delivery_args()),
        )
        .subcommand(
            Command::new("validate")
                .about("Check a spec, and optionally its data")
                .arg(
                    Arg::new("spec")
                        .value_name("SPEC")
                        .required(true)
                        .help("The chart document to check ('-' reads stdin)"),
                )
                .arg(
                    Arg::new("data")
                        .long("data")
                        .value_name("DATA")
                        .help("Also check the spec against these rows"),
                )
                .arg(
                    Arg::new("json")
                        .long("json")
                        .action(ArgAction::SetTrue)
                        .help("Print the report as JSON on stdout"),
                ),
        )
        .subcommand(
            Command::new("schema")
                .about("Print the JSON Schema for this build")
                .arg(
                    Arg::new("output")
                        .short('o')
                        .long("output")
                        .value_name("FILE")
                        .help("Write the schema here instead of stdout"),
                )
                .arg(
                    Arg::new("force")
                        .long("force")
                        .action(ArgAction::SetTrue)
                        .help("Overwrite the output file if it exists"),
                ),
        )
        .subcommand(
            Command::new("mcp")
                .about("Serve the Model Context Protocol tools over stdio")
                .arg(
                    Arg::new("root")
                        .long("root")
                        .value_name("DIR")
                        .default_value(".")
                        .help("Root the tools are confined to"),
                )
                .arg(
                    Arg::new("allow-write")
                        .long("allow-write")
                        .action(ArgAction::SetTrue)
                        .help("Allow `export_spec` to write files inside the root"),
                ),
        )
}

/// One mark's subcommand: its positionals, then exactly the flags it reads.
fn mark_command(mark: &'static str) -> Command {
    let mut command = Command::new(mark)
        .about(format!("Draw a `{mark}` chart"))
        .arg(
            Arg::new("input")
                .value_name("INPUT")
                .help("CSV, TSV, JSON or GeoJSON file. Omit to read stdin"),
        )
        .args(delivery_args())
        .arg(
            Arg::new("emit-spec")
                .long("emit-spec")
                .value_name("FILE")
                .help("Write the equivalent document to a file ('-' for stdout)"),
        );

    for flag in vocabulary::flags_for(mark) {
        if flag.document.is_empty() {
            // The medium is added once, above, so every command has the same
            // delivery surface with the same spelling.
            continue;
        }
        command = command.arg(flag_arg(flag));
    }

    command
}

/// `charton recipe`: one subcommand per named chart, plus `list`.
///
/// The catalogue is data: a recipe declares the columns it needs, and its
/// subcommand is generated from them, so `charton recipe candlestick --help`
/// lists exactly the columns a candlestick reads.
fn recipe_command() -> Command {
    let mut command = Command::new("recipe")
        .about("Draw a named chart: a document template with the columns it needs")
        .subcommand_required(true)
        .arg_required_else_help(true)
        .subcommand(Command::new("list").about("List the recipes, and the columns each one takes"));

    for recipe in charton_cli::recipes::RECIPES {
        let mut sub = Command::new(recipe.name)
            .about(recipe.summary)
            .arg(
                Arg::new("input")
                    .value_name("INPUT")
                    .help("CSV, TSV, JSON or GeoJSON file. Omit to read stdin"),
            )
            .args(delivery_args())
            .arg(
                Arg::new("emit-spec")
                    .long("emit-spec")
                    .value_name("FILE")
                    .help("Write the equivalent document to a file ('-' for stdout)"),
            );
        for input in recipe.inputs {
            sub = sub.arg(
                Arg::new(input.flag)
                    .long(input.flag)
                    .value_name("COLUMN")
                    .required(true)
                    .help(input.help),
            );
        }
        command = command.subcommand(sub);
    }

    command
}

/// The flags every command that produces or consumes an image accepts.
fn delivery_args() -> Vec<Arg> {
    let mut args: Vec<Arg> = vocabulary::flags()
        .filter(|flag| flag.document.is_empty() && flag.name != "emit-spec")
        .map(flag_arg)
        .collect();
    args.shrink_to_fit();
    args
}

/// The clap argument for one table row.
fn flag_arg(flag: &'static Flag) -> Arg {
    let mut arg = Arg::new(flag.name).long(flag.name).help(flag.help);
    if let Some(short) = flag.short {
        arg = arg.short(short);
    }
    if flag.name == "inline" {
        // A bare `--inline` asks for the default renderer; a value names one.
        // It follows a space, never `=`.
        return arg
            .value_name("STYLE")
            .num_args(0..=1)
            .value_parser(clap::value_parser!(String));
    }

    // The medium has its own value types: a width is a pixel count, a scale is
    // a float, and a destination flag is a switch.
    if flag.document.is_empty() {
        return match flag.name {
            "width" | "height" => arg
                .value_name("PIXELS")
                .value_parser(clap::value_parser!(u32)),
            "scale" => arg
                .value_name("FACTOR")
                .value_parser(clap::value_parser!(f32)),
            "font-scale" => arg
                .value_name("FACTOR")
                .value_parser(clap::value_parser!(f64)),
            "force" | "raw" | "png" => arg.action(ArgAction::SetTrue),
            "output" => arg
                .value_name("FILE")
                .value_parser(clap::value_parser!(String)),
            "theme" => arg
                .value_name("THEME")
                .value_parser(clap::value_parser!(String)),
            _ => arg
                .value_name("VALUE")
                .value_parser(clap::value_parser!(String)),
        };
    }

    if !flag.note.is_empty() {
        // The note is a second line of help: what the value must look like.
        arg = arg.long_help(format!("{} ({})", flag.help, flag.note));
    }

    if !flag.needs.is_empty() && !matches!(flag.kind, Kind::Text) {
        for need in flag.needs {
            arg = arg.requires(*need);
        }
    }

    match flag.kind {
        Kind::Switch => arg.action(ArgAction::SetTrue),
        Kind::OptionalSwitch => arg.action(ArgAction::SetTrue),
        Kind::Column => arg
            .value_name("COLUMN")
            .value_parser(clap::value_parser!(String)),
        Kind::Text if flag.values.is_empty() => arg
            .value_name("VALUE")
            .value_parser(clap::value_parser!(String)),
        Kind::Text => {
            let mut arg = arg
                .value_name("VALUE")
                .value_parser(PossibleValuesParser::new(flag.values));
            for need in flag.needs {
                arg = arg.requires(*need);
            }
            arg
        }
        Kind::Number => arg
            .value_name("NUMBER")
            .allow_hyphen_values(true)
            .value_parser(clap::value_parser!(f64)),
        Kind::Int => arg.value_name("N").value_parser(clap::value_parser!(u64)),
        Kind::Expand => arg
            .value_name("FRACTION|LOW,HIGH")
            .allow_hyphen_values(true)
            .value_parser(clap::builder::ValueParser::new(|value: &str| {
                parse_expand(value)
            })),
        Kind::Json => match flag.name {
            "transform" => arg
                .value_name("JSON|@FILE")
                .action(ArgAction::Append)
                .value_parser(clap::builder::ValueParser::new(|value: &str| {
                    parse_transform(value)
                })),
            _ => arg
                .value_name("JSON|@FILE")
                .action(ArgAction::Append)
                .value_parser(clap::builder::ValueParser::new(|value: &str| {
                    parse_layer(value)
                })),
        },
        Kind::Numbers => arg
            .value_name("N,N,..")
            .value_parser(clap::builder::ValueParser::new(|value: &str| {
                parse_numbers(value)
            })),
        Kind::Format => arg
            .value_name("FORMAT")
            .value_parser(clap::builder::ValueParser::new(|value: &str| {
                parse_format(value)
            })),
    }
}

// ---------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------

/// Parse the command line into an invocation.
///
/// # Errors
///
/// Returns clap's error, which already carries the usage text and exit code.
pub fn parse() -> Result<Invocation, clap::Error> {
    parse_from(std::env::args_os())
}

/// Parse an explicit argument list, so the tests can drive the surface without a
/// process.
///
/// # Errors
///
/// As [`parse`].
pub fn parse_from<I, T>(args: I) -> Result<Invocation, clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    let args = normalize_inline(args.into_iter().map(Into::into).collect());
    let mut command = root_command();
    let matches = command.try_get_matches_from_mut(args)?;
    let Some((name, sub)) = matches.subcommand() else {
        // `subcommand_required` makes this unreachable.
        return Err(clap::Error::raw(
            clap::error::ErrorKind::MissingSubcommand,
            "a command is required",
        ));
    };
    let name = name.to_owned();

    if name == "recipe" {
        let Some((recipe, sub)) = sub.subcommand() else {
            return Err(clap::Error::raw(
                clap::error::ErrorKind::MissingSubcommand,
                "a recipe is required",
            ));
        };
        if recipe == "list" {
            return Ok(Invocation::RecipeList);
        }
        return Ok(Invocation::Recipe(Box::new(RecipeArgs::from_matches(
            recipe, sub,
        ))));
    }

    if let Some(mark) = mark_names().into_iter().find(|mark| *mark == name) {
        return Ok(Invocation::Mark(Box::new(MarkArgs::from_matches(
            mark, sub,
        )?)));
    }

    match name.as_str() {
        "render" => Ok(Invocation::Render(RenderArgs {
            spec: PathBuf::from(string(sub, "spec")),
            delivery: DeliveryArgs::from_matches(sub),
        })),
        "validate" => Ok(Invocation::Validate(ValidateArgs {
            spec: PathBuf::from(string(sub, "spec")),
            data: sub.get_one::<String>("data").map(PathBuf::from),
            json: sub.get_flag("json"),
        })),
        "schema" => Ok(Invocation::Schema(SchemaArgs {
            output: sub.get_one::<String>("output").map(PathBuf::from),
            force: sub.get_flag("force"),
        })),
        "mcp" => Ok(Invocation::Mcp(McpArgs {
            root: PathBuf::from(string(sub, "root")),
            allow_write: sub.get_flag("allow-write"),
        })),
        other => Err(clap::Error::raw(
            clap::error::ErrorKind::InvalidSubcommand,
            format!("unknown command `{other}`"),
        )),
    }
}

/// Disambiguate a bare `--inline` before clap sees it.
///
/// `--inline` takes an optional style after a space, so `charton point --inline
/// data.csv -x a -y b` would make clap consume `data.csv` as the style. The
/// only values `--inline` can take are renderer names, so when the next argument
/// is not one, the flag is moved to the end of the command line as a bare flag
/// and every positional keeps its place. `--inline data.csv` therefore means
/// "draw inline, read data.csv", while `--inline text` still names the renderer.
fn normalize_inline(args: Vec<std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    use charton::terminal::InlineStyle;

    let mut normalized = Vec::with_capacity(args.len());
    let mut bare = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let current = &args[index];
        if current != "--inline" {
            normalized.push(current.clone());
            index += 1;
            continue;
        }
        let next = args.get(index + 1);
        let next_text = next.and_then(|value| value.to_str());
        let is_style = next_text.is_some_and(|value| InlineStyle::parse(value).is_ok());
        // A token that names an input (an existing path, `-`, a path with a
        // separator, or one of the documented table/spec extensions) is a
        // positional, not a misspelled renderer name. Everything else stays
        // attached to `--inline`, so `--inline nope` still reports the style
        // vocabulary instead of reading a file named `nope`.
        let looks_like_input = next_text.is_some_and(|value| {
            value == "-"
                || std::path::Path::new(value).exists()
                || value.contains('/')
                || value.contains('\\')
                || [
                    "csv", "tsv", "json", "ndjson", "jsonl", "geojson",
                ]
                .iter()
                .any(|extension| {
                    std::path::Path::new(value)
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
                })
        });
        if is_style || !looks_like_input {
            normalized.push(current.clone());
            if let Some(next) = next {
                normalized.push(next.clone());
            }
            index += 2;
        } else {
            bare.push(current.clone());
            index += 1;
        }
    }
    normalized.extend(bare);
    normalized
}

fn string(matches: &ArgMatches, name: &str) -> String {
    matches.get_one::<String>(name).cloned().unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

/// One parsed flag value.
#[derive(Debug, Clone)]
pub enum Value {
    Text(String),
    Number(f64),
    Int(u64),
    Expand(ExpandSpec),
    Switch(bool),
    Transforms(Vec<Transform>),
    Layers(Vec<serde_json::Value>),
    Numbers(Vec<f64>),
    Format(FormatSpec),
}

/// A mark invocation: the mark, its rows, its flags, and where the image goes.
pub struct MarkArgs {
    mark: &'static str,
    input: Option<PathBuf>,
    emit_spec: Option<PathBuf>,
    delivery: DeliveryArgs,
    values: BTreeMap<&'static str, Value>,
}

impl MarkArgs {
    fn from_matches(mark: &'static str, matches: &ArgMatches) -> Result<Self, clap::Error> {
        let mut values: BTreeMap<&'static str, Value> = BTreeMap::new();

        for flag in vocabulary::flags_for(mark) {
            if flag.document.is_empty() {
                continue;
            }
            let stored = match flag.kind {
                Kind::Switch => Value::Switch(matches.get_flag(flag.name)),
                Kind::OptionalSwitch => Value::Switch(matches.get_flag(flag.name)),
                Kind::Column | Kind::Text => match matches.get_one::<String>(flag.name) {
                    Some(text) => Value::Text(text.clone()),
                    None => continue,
                },
                Kind::Number => match matches.get_one::<f64>(flag.name) {
                    Some(number) => Value::Number(*number),
                    None => continue,
                },
                Kind::Int => match matches.get_one::<u64>(flag.name) {
                    Some(number) => Value::Int(*number),
                    None => continue,
                },
                Kind::Expand => match matches.get_one::<ExpandSpec>(flag.name) {
                    Some(expand) => Value::Expand(*expand),
                    None => continue,
                },
                Kind::Json => match flag.name {
                    "transform" => match matches.get_many::<Vec<Transform>>(flag.name) {
                        Some(items) => Value::Transforms(items.flatten().cloned().collect()),
                        None => continue,
                    },
                    _ => match matches.get_many::<serde_json::Value>(flag.name) {
                        Some(items) => Value::Layers(items.cloned().collect()),
                        None => continue,
                    },
                },
                Kind::Numbers => match matches.get_one::<Vec<f64>>(flag.name) {
                    Some(numbers) => Value::Numbers(numbers.clone()),
                    None => continue,
                },
                Kind::Format => match matches.get_one::<FormatSpec>(flag.name) {
                    Some(format) => Value::Format(format.clone()),
                    None => continue,
                },
            };
            values.insert(flag.name, stored);
        }

        Ok(Self {
            mark,
            input: matches.get_one::<String>("input").map(PathBuf::from),
            emit_spec: matches.get_one::<String>("emit-spec").map(PathBuf::from),
            delivery: DeliveryArgs::from_matches(matches),
            values,
        })
    }

    /// The mark this command draws.
    #[must_use]
    pub fn mark(&self) -> &'static str {
        self.mark
    }

    /// The table, when the rows come from a file.
    #[must_use]
    pub fn input(&self) -> Option<&std::path::Path> {
        self.input.as_deref()
    }

    /// Where to write the equivalent document, when asked.
    #[must_use]
    pub fn emit_spec(&self) -> Option<&std::path::Path> {
        self.emit_spec.as_deref()
    }

    /// Where the image goes.
    #[must_use]
    pub fn delivery(&self) -> &DeliveryArgs {
        &self.delivery
    }

    /// A column or text flag.
    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.values.get(name) {
            Some(Value::Text(text)) => Some(text),
            _ => None,
        }
    }

    /// A number flag.
    #[must_use]
    pub fn number(&self, name: &str) -> Option<f64> {
        match self.values.get(name) {
            Some(Value::Number(number)) => Some(*number),
            _ => None,
        }
    }

    /// A whole-number flag.
    #[must_use]
    pub fn int(&self, name: &str) -> Option<u64> {
        match self.values.get(name) {
            Some(Value::Int(number)) => Some(*number),
            _ => None,
        }
    }

    /// A boolean the flag writes, or `None` when the flag was not given.
    ///
    /// A `--no-…` row writes `false` when it is present; the table says which,
    /// so the name never has to be interpreted.
    #[must_use]
    pub fn switch(&self, name: &str) -> Option<bool> {
        let present = matches!(self.values.get(name), Some(Value::Switch(true)));
        if !present {
            return None;
        }
        Some(vocabulary::find(name).is_none_or(|flag| flag.writes))
    }

    /// The transform chain, in the order the flags were given.
    #[must_use]
    pub fn transforms(&self) -> &[Transform] {
        match self.values.get("transform") {
            Some(Value::Transforms(items)) => items,
            _ => &[],
        }
    }

    /// The extra layers, in the order the flags were given.
    #[must_use]
    pub fn layers(&self) -> &[serde_json::Value] {
        match self.values.get("layer") {
            Some(Value::Layers(items)) => items,
            _ => &[],
        }
    }

    /// An axis padding flag: a fraction, or a low/high pair in data units.
    #[must_use]
    pub fn expand(&self, name: &str) -> Option<ExpandSpec> {
        match self.values.get(name) {
            Some(Value::Expand(expand)) => Some(*expand),
            _ => None,
        }
    }

    /// A numeric list flag, like `--x-ticks 0,2,4`.
    #[must_use]
    pub fn numbers(&self, name: &str) -> Option<&[f64]> {
        match self.values.get(name) {
            Some(Value::Numbers(numbers)) => Some(numbers),
            _ => None,
        }
    }

    /// A tick label format.
    #[must_use]
    pub fn format(&self, name: &str) -> Option<&FormatSpec> {
        match self.values.get(name) {
            Some(Value::Format(format)) => Some(format),
            _ => None,
        }
    }

    /// Every flag that was given, for the generic document writer.
    pub fn present(&self) -> impl Iterator<Item = (&'static str, &Value)> {
        self.values.iter().map(|(name, value)| (*name, value))
    }
}

/// A recipe invocation: the recipe, the columns it needs, and the destination.
pub struct RecipeArgs {
    name: String,
    input: Option<PathBuf>,
    emit_spec: Option<PathBuf>,
    delivery: DeliveryArgs,
    columns: BTreeMap<&'static str, String>,
}

impl RecipeArgs {
    fn from_matches(name: &str, matches: &ArgMatches) -> Self {
        let recipe = charton_cli::recipes::find(name).expect("the subcommand came from a recipe");
        let mut columns = BTreeMap::new();
        for input in recipe.inputs {
            let value = matches
                .get_one::<String>(input.flag)
                .cloned()
                .unwrap_or_default();
            columns.insert(input.placeholder, value);
        }
        Self {
            name: name.to_owned(),
            input: matches.get_one::<String>("input").map(PathBuf::from),
            emit_spec: matches.get_one::<String>("emit-spec").map(PathBuf::from),
            delivery: DeliveryArgs::from_matches(matches),
            columns,
        }
    }

    /// The recipe to expand.
    #[must_use]
    pub fn recipe(&self) -> &'static charton_cli::recipes::Recipe {
        charton_cli::recipes::find(&self.name).expect("a recipe was parsed")
    }

    /// The table, when the rows come from a file.
    #[must_use]
    pub fn input(&self) -> Option<&std::path::Path> {
        self.input.as_deref()
    }

    /// Where to write the equivalent document, when asked.
    #[must_use]
    pub fn emit_spec(&self) -> Option<&std::path::Path> {
        self.emit_spec.as_deref()
    }

    /// Where the image goes.
    #[must_use]
    pub fn delivery(&self) -> &DeliveryArgs {
        &self.delivery
    }

    /// The columns the recipe needs, keyed by placeholder.
    #[must_use]
    pub fn columns(&self) -> &BTreeMap<&'static str, String> {
        &self.columns
    }
}

// ---------------------------------------------------------------------------
// Delivery args
// ---------------------------------------------------------------------------

/// The flags that describe the medium, not the chart.
#[derive(Debug, Default)]
pub struct DeliveryArgs {
    /// Save a copy here.
    pub output: Option<PathBuf>,
    /// Overwrite an existing output file.
    pub force: bool,
    /// Write the image to stdout.
    pub raw: bool,
    /// With `--raw`, write PNG bytes.
    pub png: bool,
    /// Draw in the terminal, optionally naming a renderer.
    pub inline: Option<Option<String>>,
    /// Canvas width in pixels.
    pub width: Option<u32>,
    /// Canvas height in pixels.
    pub height: Option<u32>,
    /// Raster pixel scale.
    pub scale: Option<f32>,
    /// Font and spacing multiplier.
    pub font_scale: Option<f64>,
    /// Colour theme.
    pub theme: Option<String>,
}

impl DeliveryArgs {
    fn from_matches(matches: &ArgMatches) -> Self {
        // `--inline` takes a value only after a space: the presence of the flag
        // is what asks for a terminal drawing, the value is which renderer.
        let inline = if matches.value_source("inline").is_some() {
            Some(matches.get_one::<String>("inline").cloned())
        } else {
            None
        };

        Self {
            output: matches.get_one::<String>("output").map(PathBuf::from),
            force: matches.get_flag("force"),
            raw: matches.get_flag("raw"),
            png: matches.get_flag("png"),
            inline,
            width: matches.get_one::<u32>("width").copied(),
            height: matches.get_one::<u32>("height").copied(),
            scale: matches.get_one::<f32>("scale").copied(),
            font_scale: matches.get_one::<f64>("font-scale").copied(),
            theme: matches.get_one::<String>("theme").cloned(),
        }
    }
}

// ---------------------------------------------------------------------------
// The other commands
// ---------------------------------------------------------------------------

/// `charton render`
pub struct RenderArgs {
    /// The document to draw.
    pub spec: PathBuf,
    /// Where the image goes.
    pub delivery: DeliveryArgs,
}

/// `charton validate`
pub struct ValidateArgs {
    /// The document to check.
    pub spec: PathBuf,
    /// Also check the document against these rows.
    pub data: Option<PathBuf>,
    /// Print the report as JSON.
    pub json: bool,
}

/// `charton schema`
pub struct SchemaArgs {
    /// Write the schema here instead of stdout.
    pub output: Option<PathBuf>,
    /// Overwrite the output file.
    pub force: bool,
}

/// `charton mcp`
pub struct McpArgs {
    /// The root the tools are confined to.
    pub root: PathBuf,
    /// Whether `export_spec` may write.
    pub allow_write: bool,
}

// ---------------------------------------------------------------------------
// Value parsers
// ---------------------------------------------------------------------------

/// Read `@file` or return the text itself.
fn whole_text(value: &str) -> Result<String, String> {
    match value.strip_prefix('@') {
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .map_err(|error| format!("cannot read `{path}`: {error}"))?;
            Ok(crate::input::strip_bom(text))
        }
        None => Ok(crate::input::strip_bom(value.to_owned())),
    }
}

/// Parse a record: strict JSON first, then the same record with bare keys and
/// values.
fn parse_record(text: &str) -> Result<serde_json::Value, String> {
    match serde_json::from_str(text) {
        Ok(value) => Ok(value),
        Err(strict) => crate::relaxed_json::parse(text).map_err(|_| strict.to_string()),
    }
}

/// A transform flag: one record, or an array of them.
///
/// The array spelling is what a document holds, so a pipeline copied out of a
/// document replays without being split by hand.
fn parse_transform(value: &str) -> Result<Vec<Transform>, String> {
    let text = whole_text(value)?;
    let parsed = parse_record(&text).map_err(|error| {
        format!(
            "{error}\nA transform is a record with an `op` ({}) or a Vega-Lite key (window).",
            "density, density-2d, contour, band, quantile-box"
        )
    })?;
    let entries = match parsed {
        serde_json::Value::Array(entries) => entries,
        other => vec![other],
    };
    entries
        .into_iter()
        .map(|entry| {
            serde_json::from_value(entry).map_err(|error| {
                format!(
                    "{error}\nA transform is a record with an `op` ({}) or a Vega-Lite key (window).",
                    "density, density-2d, contour, band, quantile-box"
                )
            })
        })
        .collect()
}

/// A layer flag: a mark name, or a record inline or from `@file`.
fn parse_layer(value: &str) -> Result<serde_json::Value, String> {
    let from_file = value.starts_with('@');
    let text = whole_text(value)?;
    let parsed = match parse_record(&text) {
        Ok(parsed) => parsed,
        Err(error) => {
            // A bare word is a mark name. A record — inline or from a file —
            // must parse as a record.
            let trimmed = text.trim_start();
            if from_file || trimmed.starts_with('{') || trimmed.starts_with('[') {
                return Err(format!(
                    "{error}\nA layer is a mark name or a JSON record. \
                     For a record with punctuation, write it to a UTF-8 file \
                     and use `--layer \"@layer.json\"`."
                ));
            }
            return Ok(serde_json::json!({ "mark": value }));
        }
    };
    match parsed {
        serde_json::Value::String(mark) => Ok(serde_json::json!({ "mark": mark })),
        value @ serde_json::Value::Object(_) => Ok(value),
        _ => Err("a layer is a mark name or a record".to_owned()),
    }
}

fn parse_numbers(value: &str) -> Result<Vec<f64>, String> {
    if let Ok(list) = serde_json::from_str::<Vec<f64>>(value) {
        return Ok(list);
    }
    value
        .split(',')
        .map(|part| {
            part.trim()
                .parse::<f64>()
                .map_err(|_| format!("`{}` is not a number", part.trim()))
        })
        .collect()
}

/// Axis padding: one number is a fraction of the range; two are data units.
fn parse_expand(value: &str) -> Result<ExpandSpec, String> {
    let numbers = parse_numbers(value)?;
    match numbers.as_slice() {
        [fraction] => Ok(ExpandSpec::Fraction(*fraction)),
        [low, high] => Ok(ExpandSpec::Span([*low, *high])),
        _ => Err(format!("`{value}` is not a fraction or a LOW,HIGH pair")),
    }
}

/// A tick label format: a preset name, or a record of the fields.
fn parse_format(value: &str) -> Result<FormatSpec, String> {
    let text = value.trim();
    if let Ok(format) = serde_json::from_str::<FormatSpec>(text) {
        return Ok(format);
    }
    match text.to_ascii_lowercase().as_str() {
        "compact" => Ok(FormatSpec {
            compact: Some(true),
            ..FormatSpec::default()
        }),
        "percent" => Ok(FormatSpec {
            suffix: Some("%".to_owned()),
            ..FormatSpec::default()
        }),
        "thousands" => Ok(FormatSpec {
            thousands: Some(",".to_owned()),
            ..FormatSpec::default()
        }),
        _ => Err(format!(
            "`{text}` is not a format; write `compact`, `percent`, `thousands`, or a \
             record like {{\"prefix\":\"$\",\"precision\":2}}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_list_is_the_dialects() {
        let names = mark_names();
        assert_eq!(names.len(), MarkType::ALL.len() + ExtensionMark::ALL.len());
        assert!(names.contains(&"density_2d"));
        assert!(!names.contains(&"beeswarm"));
        assert!(!names.contains(&"quantile_box"));
    }

    #[test]
    fn exactly_five_flags_have_a_short_form() {
        let mut shorts: Vec<(String, char)> = vocabulary::flags()
            .filter_map(|flag| flag.short.map(|short| (flag.name.to_owned(), short)))
            .collect();
        shorts.sort();
        assert_eq!(
            shorts,
            [
                ("color".to_owned(), 'c'),
                ("output".to_owned(), 'o'),
                ("title".to_owned(), 't'),
                ("x".to_owned(), 'x'),
                ("y".to_owned(), 'y'),
            ]
        );
    }

    /// The clap surface of every mark is the table's surface: no flag without a
    /// row, no row the mark claims without a flag.
    #[test]
    fn every_mark_command_matches_its_rows() {
        let root = root_command();
        for sub in root.get_subcommands() {
            let name = sub.get_name().to_owned();
            if !mark_names().contains(&name.as_str()) {
                continue;
            }
            let mut declared: Vec<String> = sub
                .get_arguments()
                .filter_map(|arg| arg.get_long().map(str::to_owned))
                .collect();
            declared.push("help".to_owned());
            let mut expected: Vec<String> = vocabulary::flags_for(&name)
                .map(|flag| flag.name.to_owned())
                .collect();
            expected.push("help".to_owned());
            declared.sort_unstable();
            expected.sort_unstable();
            assert_eq!(declared, expected, "`{name}` disagrees with the table");
        }
    }

    #[test]
    fn the_root_command_is_well_formed() {
        root_command().debug_assert();
    }
}
