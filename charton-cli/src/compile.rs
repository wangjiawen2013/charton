//! Flag values and data compile to a validated chart document; also the flag
//! text parsers used by the CLI and the JSON converters used by the MCP server.

use std::collections::BTreeMap;

use charton::spec::{AggregateSpec, Data, ExpandSpec, FormatSpec, Spec, Transform, from_value};
use serde_json::{Map, Value, json};

use crate::diag::{Diagnostic, Failure};
use crate::recipes::Recipe;
use crate::vocabulary::{self, Kind};

/// One parsed flag value.
#[derive(Debug, Clone)]
pub enum FlagValue {
    /// A column name or any other text.
    Text(String),
    /// A number.
    Number(f64),
    /// A whole number.
    Int(u64),
    /// Axis padding: a fraction or a low/high pair.
    Expand(ExpandSpec),
    /// A switch that is present.
    Switch(bool),
    /// A transform chain.
    Transforms(Vec<Transform>),
    /// Extra layers.
    Layers(Vec<Value>),
    /// A numeric list.
    Numbers(Vec<f64>),
    /// A tick label format.
    Format(FormatSpec),
}

/// The flags a command was given, keyed by long name.
#[derive(Debug, Clone, Default)]
pub struct Flags {
    values: BTreeMap<&'static str, FlagValue>,
}

impl Flags {
    /// An empty flag table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one flag.
    pub fn insert(&mut self, name: &'static str, value: FlagValue) {
        self.values.insert(name, value);
    }

    /// A column or text flag.
    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.values.get(name) {
            Some(FlagValue::Text(text)) => Some(text),
            _ => None,
        }
    }

    /// A number flag.
    #[must_use]
    pub fn number(&self, name: &str) -> Option<f64> {
        match self.values.get(name) {
            Some(FlagValue::Number(number)) => Some(*number),
            _ => None,
        }
    }

    /// A whole-number flag.
    #[must_use]
    pub fn int(&self, name: &str) -> Option<u64> {
        match self.values.get(name) {
            Some(FlagValue::Int(number)) => Some(*number),
            _ => None,
        }
    }

    /// A boolean the flag writes, or `None` when the flag was not given.
    #[must_use]
    pub fn switch(&self, name: &str) -> Option<bool> {
        let present = matches!(self.values.get(name), Some(FlagValue::Switch(true)));
        if !present {
            return None;
        }
        Some(vocabulary::find(name).is_none_or(|flag| flag.writes))
    }

    /// The transform chain.
    #[must_use]
    pub fn transforms(&self) -> &[Transform] {
        match self.values.get("transform") {
            Some(FlagValue::Transforms(items)) => items,
            _ => &[],
        }
    }

    /// The extra layers.
    #[must_use]
    pub fn layers(&self) -> &[Value] {
        match self.values.get("layer") {
            Some(FlagValue::Layers(items)) => items,
            _ => &[],
        }
    }

    /// An axis padding flag.
    #[must_use]
    pub fn expand(&self, name: &str) -> Option<ExpandSpec> {
        match self.values.get(name) {
            Some(FlagValue::Expand(expand)) => Some(*expand),
            _ => None,
        }
    }

    /// A numeric list flag.
    #[must_use]
    pub fn numbers(&self, name: &str) -> Option<&[f64]> {
        match self.values.get(name) {
            Some(FlagValue::Numbers(numbers)) => Some(numbers),
            _ => None,
        }
    }

    /// A tick label format.
    #[must_use]
    pub fn format(&self, name: &str) -> Option<&FormatSpec> {
        match self.values.get(name) {
            Some(FlagValue::Format(format)) => Some(format),
            _ => None,
        }
    }

    /// Every flag that was given.
    pub fn present(&self) -> impl Iterator<Item = (&'static str, &FlagValue)> {
        self.values.iter().map(|(name, value)| (*name, value))
    }
}

/// Compile flag values and a data block into a validated document.
/// `geometry` marks rows loaded from a GeoJSON FeatureCollection.
///
/// # Errors
///
/// Returns usage diagnostics for invalid flag combinations and spec
/// diagnostics from [`charton::spec::from_value`].
pub fn mark_spec(mark: &str, flags: &Flags, data: Data, geometry: bool) -> Result<Spec, Failure> {
    let mut document = Map::new();

    // The rows. `--geojson` fills `data.url` from its own flag below, so the
    // skeleton leaves the block empty in that case and the document names a
    // file rather than inlining geometry.
    if flags.text("geojson").is_some() {
        document.insert("data".to_owned(), Value::Object(Map::new()));
    } else {
        document.insert(
            "data".to_owned(),
            serde_json::to_value(&data).map_err(|error| {
                Failure::render(format!("cannot write the data block: {error}"))
            })?,
        );
    }

    // The mark. A Vega-Lite mark is a string until a property needs the object
    // form; a Charton mark is namespaced from the start.
    let vega = charton::spec::MarkType::from_wire(mark).is_some();
    if vega {
        document.insert("mark".to_owned(), json!(mark));
    } else {
        document.insert("charton".to_owned(), json!({ "mark": mark }));
    }

    let mut document = Value::Object(document);
    for (name, _) in flags.present() {
        let Some(flag) = vocabulary::find(name) else {
            continue;
        };
        if flag.document.is_empty() || is_json(flag.kind) {
            continue;
        }
        let Some(value) = document_value(flags, flag) else {
            continue;
        };
        set(&mut document, flag.document, value);
    }

    // Charton's bar and area sum the rows of each `(x, colour)` cell. The
    // document keeps aggregation explicit — a Vega-Lite reader would draw one
    // mark per row — so the sum is written down here. A ranged bar/area (`--y2`)
    // already names both ends of one rectangle and is never summed.
    if matches!(mark, "bar" | "area")
        && let Some(encoding) = document.get_mut("encoding").and_then(Value::as_object_mut)
        && !encoding.contains_key("y2")
        && let Some(y) = encoding.get_mut("y").and_then(Value::as_object_mut)
        && !y.contains_key("aggregate")
    {
        y.insert("aggregate".to_owned(), json!("sum"));
    }

    // Lists are the only fields a flag appends to rather than sets.
    if !flags.transforms().is_empty() {
        set(
            &mut document,
            "/transform",
            serde_json::to_value(flags.transforms())
                .map_err(|error| Failure::render(format!("cannot write transforms: {error}")))?,
        );
    }
    if !flags.layers().is_empty() {
        // A document is either one mark or a list of layers, never both. The
        // primary mark therefore becomes the first layer, and everything the
        // flags said about it moves with it. The root keeps the shared encoding,
        // which every layer inherits — that is exactly the overlay semantics the
        // `--layer` flag promises.
        let document = object_mut(&mut document);
        let mut primary = Map::new();
        if let Some(mark) = document.remove("mark") {
            primary.insert("mark".to_owned(), mark);
        }
        if let Some(Value::Object(mut ext)) = document.remove("charton") {
            let mut own = Map::new();
            for key in ["mark", "params", "z"] {
                if let Some(value) = ext.remove(key) {
                    own.insert(key.to_owned(), value);
                }
            }
            if !own.is_empty() {
                primary.insert("charton".to_owned(), Value::Object(own));
            }
            if !ext.is_empty() {
                document.insert("charton".to_owned(), Value::Object(ext));
            }
        }

        let mut layers = Vec::with_capacity(flags.layers().len() + 1);
        layers.push(Value::Object(primary));
        for layer in flags.layers() {
            layers.push(layer_record(layer));
        }
        document.insert("layer".to_owned(), Value::Array(layers));
    }

    // A legend title without the channel it titles would be a dangling field.
    for (label, channel) in [
        ("color-label", "color"),
        ("size-label", "size"),
        ("shape-label", "shape"),
        ("x-label", "x"),
        ("y-label", "y"),
    ] {
        if flags.text(label).is_some() && flags.text(channel).is_none() {
            return Err(Failure::usage(format!(
                "`--{label}` titles the `{channel}` channel; add `--{channel} <COLUMN>`"
            )));
        }
    }

    // Geometry is not a table: a GeoJSON source only makes sense as a polygon
    // under geo coordinates, whichever way the file arrived. Checked before the
    // document is validated, so the message is the one that helps rather than
    // "polygon needs an x channel".
    let from_geometry = flags.text("geojson").is_some() || geometry;
    if from_geometry && !(flags.text("coord") == Some("geo") && mark == "polygon") {
        return Err(Failure::usage(
            "a GeoJSON FeatureCollection is geometry; draw it with `polygon --coord geo`",
        ));
    }

    from_value(&document).map_err(Failure::spec)
}

/// Compile a recipe's columns and data block into a validated document.
///
/// # Errors
///
/// Returns a usage diagnostic naming a missing column, or spec diagnostics.
pub fn recipe_spec(
    recipe: &Recipe,
    columns: &BTreeMap<&'static str, String>,
    data: Data,
) -> Result<Spec, Failure> {
    let data = serde_json::to_value(&data)
        .map_err(|error| Failure::render(format!("cannot write the data block: {error}")))?;
    let document = crate::recipes::expand(recipe, columns, data).map_err(|missing| {
        Failure::one(
            crate::diag::FailureKind::Usage,
            Diagnostic::usage(format!("the recipe needs the column `{missing}`"))
                .hint(format!("pass --{missing} <COLUMN>"))
                .expected(recipe.inputs.iter().map(|input| input.flag)),
        )
    })?;
    from_value(&document).map_err(Failure::spec)
}

/// The JSON a flag writes, before it is placed at its pointer.
fn document_value(flags: &Flags, flag: &vocabulary::Flag) -> Option<Value> {
    match flag.name {
        "stack" => return Some(json!(flags.text("stack")?)),
        "aggregate" => {
            let word = flags.text("aggregate")?;
            let op = AggregateSpec::from_wire(word)?;
            return Some(json!(op.as_str()));
        }
        _ => {}
    }
    Some(match flag.kind {
        Kind::Column | Kind::Text => json!(flags.text(flag.name)?),
        Kind::Number => json!(flags.number(flag.name)?),
        Kind::Int => json!(flags.int(flag.name)?),
        Kind::Switch | Kind::OptionalSwitch => json!(flags.switch(flag.name)?),
        Kind::Expand => serde_json::to_value(flags.expand(flag.name)?).ok()?,
        Kind::Numbers => json!(flags.numbers(flag.name)?),
        Kind::Format => serde_json::to_value(flags.format(flag.name)?).ok()?,
        Kind::Json => return None,
    })
}

const fn is_json(kind: Kind) -> bool {
    matches!(kind, Kind::Json)
}

/// Expand a `--layer` record's channel shorthand into document form.
fn layer_record(layer: &Value) -> Value {
    let mut layer = layer.clone();
    let Some(record) = layer.as_object_mut() else {
        return layer;
    };

    let channels = [
        "x",
        "y",
        "y2",
        "color",
        "size",
        "shape",
        "text",
        "path-group",
    ];
    let mut encoding = record
        .get("encoding")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for channel in channels {
        if let Some(field) = record.remove(channel) {
            let key = if channel == "path-group" {
                "pathGroup"
            } else {
                channel
            };
            encoding
                .entry(key)
                .or_insert_with(|| json!({ "field": field }));
        }
    }
    // A generated lane position on a categorical axis names the category it
    // sits in; the record spells both on one line.
    if let Some(category) = record.remove("category-field")
        && let Some(x) = encoding.get_mut("x").and_then(Value::as_object_mut)
    {
        x.insert("charton".to_owned(), json!({ "categoryField": category }));
    }
    if !encoding.is_empty() {
        record.insert("encoding".to_owned(), Value::Object(encoding));
    }
    layer
}

fn object_mut(document: &mut Value) -> &mut Map<String, Value> {
    document.as_object_mut().expect("the skeleton is an object")
}

/// Write `value` at a JSON Pointer, creating the path. A numeric segment
/// creates an array; `/mark/<property>` and `/config/legend/<property>`
/// promote the shorthand to the object form.
fn set(document: &mut Value, pointer: &str, value: Value) {
    let mut segments: Vec<&str> = pointer
        .trim_start_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    if segments.is_empty() {
        return;
    }

    // `mark` is a string by default; a property promotes it to an object. A
    // Charton-only mark keeps its style in the same shape, one namespace deeper.
    if segments.len() > 1 && segments[0] == "mark" {
        let object = document.as_object_mut().expect("the skeleton is an object");
        match object.get("mark").cloned() {
            Some(Value::String(name)) => {
                object.insert("mark".to_owned(), json!({ "type": name }));
            }
            Some(_) => {}
            None => {
                if let Some(charton) = object.get_mut("charton").and_then(Value::as_object_mut)
                    && let Some(Value::String(name)) = charton.get("mark").cloned()
                {
                    charton.insert("mark".to_owned(), json!({ "type": name }));
                }
                segments.insert(0, "charton");
            }
        }
    }
    // The legend is a position by default; a format promotes it to a record.
    if segments.len() > 2 && segments[0] == "config" && segments[1] == "legend" {
        let config = document
            .as_object_mut()
            .expect("the skeleton is an object")
            .entry("config".to_owned())
            .or_insert_with(|| json!({}));
        if let Some(object) = config.as_object_mut()
            && let Some(Value::String(position)) = object.get("legend").cloned()
        {
            object.insert("legend".to_owned(), json!({ "position": position }));
        }
    }

    let last = segments.pop().expect("non-empty");
    let mut node = document;
    for segment in segments {
        node = slot(node, segment);
    }
    *slot(node, last) = value;
}

/// The child slot for one pointer segment, creating it when missing.
fn slot<'a>(node: &'a mut Value, segment: &str) -> &'a mut Value {
    if let Ok(index) = segment.parse::<usize>() {
        if !node.is_array() {
            *node = Value::Array(Vec::new());
        }
        let array = node.as_array_mut().expect("just made an array");
        while array.len() <= index {
            array.push(Value::Null);
        }
        return &mut array[index];
    }

    if !node.is_object() {
        *node = json!({});
    }
    node.as_object_mut()
        .expect("just made an object")
        .entry(segment.to_owned())
        .or_insert(Value::Null)
}

/// Convert a JSON argument from the MCP surface into one flag value, checking
/// the shape against the vocabulary.
///
/// # Errors
///
/// Returns a usage diagnostic naming the flag and what it accepts.
pub fn flag_from_json(flag: &vocabulary::Flag, value: &Value) -> Result<FlagValue, Diagnostic> {
    let accepted = match flag.kind {
        Kind::Column | Kind::Text => "a string",
        Kind::Number => "a number",
        Kind::Int => "a non-negative integer",
        Kind::Expand => "a number, or a [low, high] pair",
        Kind::Switch | Kind::OptionalSwitch => "a boolean",
        Kind::Json => "a JSON object or array",
        Kind::Numbers => "an array of numbers",
        Kind::Format => "a format name or object",
    };
    let wrong = |detail: &str| {
        Diagnostic::usage(format!("`{}` takes {accepted}{detail}", flag.name)).hint(flag.help)
    };

    let parsed = match flag.kind {
        Kind::Column | Kind::Text => match value {
            Value::String(text) => FlagValue::Text(text.clone()),
            _ => return Err(wrong("")),
        },
        Kind::Number => match value.as_f64() {
            Some(number) => FlagValue::Number(number),
            None => return Err(wrong("")),
        },
        Kind::Int => match value.as_u64() {
            Some(number) => FlagValue::Int(number),
            None => return Err(wrong("")),
        },
        Kind::Switch | Kind::OptionalSwitch => match value.as_bool() {
            Some(enabled) => FlagValue::Switch(enabled),
            None => return Err(wrong("")),
        },
        Kind::Expand => match value {
            Value::Number(number) => match number.as_f64() {
                Some(fraction) => FlagValue::Expand(ExpandSpec::Fraction(fraction)),
                None => return Err(wrong("")),
            },
            Value::Array(items) if items.len() == 2 => {
                match (items[0].as_f64(), items[1].as_f64()) {
                    (Some(low), Some(high)) => FlagValue::Expand(ExpandSpec::Span([low, high])),
                    _ => return Err(wrong("")),
                }
            }
            _ => return Err(wrong("")),
        },
        Kind::Numbers => match value {
            Value::Array(items) => {
                let mut numbers = Vec::with_capacity(items.len());
                for item in items {
                    match item.as_f64() {
                        Some(number) => numbers.push(number),
                        None => return Err(wrong("")),
                    }
                }
                FlagValue::Numbers(numbers)
            }
            Value::String(text) => {
                let mut numbers = Vec::new();
                for part in text.split(',').filter(|part| !part.trim().is_empty()) {
                    match part.trim().parse::<f64>() {
                        Ok(number) => numbers.push(number),
                        Err(_) => return Err(wrong("")),
                    }
                }
                FlagValue::Numbers(numbers)
            }
            _ => return Err(wrong("")),
        },
        Kind::Format => match value {
            Value::String(text) => match parse_format(text).ok() {
                Some(format) => FlagValue::Format(format),
                None => return Err(wrong("")),
            },
            Value::Object(_) => match serde_json::from_value::<FormatSpec>(value.clone()) {
                Ok(format) => FlagValue::Format(format),
                Err(_) => return Err(wrong("")),
            },
            _ => return Err(wrong("")),
        },
        Kind::Json => match flag.name {
            "transform" => {
                let entries = match value {
                    Value::Array(items) => items.clone(),
                    Value::Object(_) => vec![value.clone()],
                    _ => return Err(wrong("")),
                };
                let mut transforms = Vec::with_capacity(entries.len());
                for entry in entries {
                    match serde_json::from_value::<Transform>(entry) {
                        Ok(transform) => transforms.push(transform),
                        Err(error) => {
                            return Err(wrong("").hint(format!(
                                "a transform is a record with an `op` or a Vega-Lite key: {error}"
                            )));
                        }
                    }
                }
                FlagValue::Transforms(transforms)
            }
            _ => {
                let layers = match value {
                    Value::Array(items) => items.clone(),
                    Value::Object(_) => vec![value.clone()],
                    Value::String(mark) => vec![json!({ "mark": mark })],
                    _ => return Err(wrong("")),
                };
                let layers = layers
                    .into_iter()
                    .map(|layer| match layer {
                        Value::String(mark) => json!({ "mark": mark }),
                        other => other,
                    })
                    .collect();
                FlagValue::Layers(layers)
            }
        },
    };

    // A flag with a closed value list is checked here, so the MCP surface gives
    // the same candidate list the command line does.
    if matches!(flag.kind, Kind::Column | Kind::Text)
        && !flag.values.is_empty()
        && let FlagValue::Text(text) = &parsed
        && !flag.values.contains(&text.as_str())
    {
        return Err(
            Diagnostic::usage(format!("`{}` is not a value of `--{}`", text, flag.name))
                .hint(flag.help)
                .expected(flag.values.iter().copied()),
        );
    }

    Ok(parsed)
}

/// Read `@file` or return the text itself.
fn whole_text(value: &str) -> Result<String, String> {
    match value.strip_prefix('@') {
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .map_err(|error| format!("cannot read `{path}`: {error}"))?;
            Ok(crate::paths::strip_bom(text))
        }
        None => Ok(crate::paths::strip_bom(value.to_owned())),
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
pub fn parse_transform(value: &str) -> Result<Vec<Transform>, String> {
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
pub fn parse_layer(value: &str) -> Result<serde_json::Value, String> {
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

pub fn parse_numbers(value: &str) -> Result<Vec<f64>, String> {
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
pub fn parse_expand(value: &str) -> Result<ExpandSpec, String> {
    let numbers = parse_numbers(value)?;
    match numbers.as_slice() {
        [fraction] => Ok(ExpandSpec::Fraction(*fraction)),
        [low, high] => Ok(ExpandSpec::Span([*low, *high])),
        _ => Err(format!("`{value}` is not a fraction or a LOW,HIGH pair")),
    }
}

/// A tick label format: a preset name, or a record of the fields.
pub fn parse_format(value: &str) -> Result<FormatSpec, String> {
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
