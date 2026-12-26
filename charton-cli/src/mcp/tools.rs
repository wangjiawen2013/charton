//! The nine MCP tools exposed by `charton mcp`: argument schemas, handlers and
//! result shaping.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use charton::core::data::Dataset;
use charton::spec::{Spec, from_json, from_value, validate, validate_with_data};
use charton::terminal::Presentation;
use serde_json::{Map, Value, json};

use charton_cli::catalog;
use charton_cli::compile::{self, Flags};
use charton_cli::describe;
use charton_cli::diag::{Diagnostic, Failure, FailureKind};
use charton_cli::limits;
use charton_cli::paths;
use charton_cli::schema_tier::{self, Tier};
use charton_cli::vocabulary;

use charton_cli::load::{self, Loaded};
use charton_cli::render;

/// One tool call.
pub struct Call<'a> {
    /// The tool arguments, as sent.
    pub arguments: &'a Value,
    /// The directory relative paths resolve against.
    pub base: &'a Path,
    /// The tool's name, for audit lines.
    pub tool: &'a str,
}

/// What a tool produced.
pub struct Outcome {
    /// Content the client will show the model.
    pub content: Vec<Content>,
    /// Structured payload, mirroring `outputSchema` when declared.
    pub structured: Option<Value>,
    /// Whether the tool failed. The content still explains what happened.
    pub is_error: bool,
}

impl Outcome {
    /// A JSON result: compact text content plus the structured value.
    fn ok(structured: Value) -> Self {
        let text = serde_json::to_string(&structured).unwrap_or_else(|_| structured.to_string());
        Self {
            content: vec![Content::Text(text)],
            structured: Some(structured),
            is_error: false,
        }
    }

    /// A failed result with the full diagnostic list.
    fn failure(failure: Failure) -> Self {
        let structured = failure.to_value();
        let mut text = String::new();
        for diagnostic in &failure.errors {
            text.push_str(&diagnostic.to_string());
            text.push('\n');
        }
        Self {
            content: vec![Content::Text(text)],
            structured: Some(structured),
            is_error: true,
        }
    }

    /// A failure from one diagnostic.
    fn diagnosed(kind: FailureKind, diagnostic: Diagnostic) -> Self {
        Self::failure(Failure::one(kind, diagnostic))
    }
}

/// One piece of content.
pub enum Content {
    /// Text, including JSON.
    Text(String),
    /// A base64 image.
    Image {
        /// The payload.
        data: String,
        /// The media type.
        mime: String,
    },
}

/// Tool annotations, from the MCP 2025-06-18 tool schema.
pub struct Annotations {
    /// Whether the tool only reads.
    pub read_only: bool,
    /// Whether the tool may overwrite an existing file.
    pub destructive: bool,
    /// Whether calling twice has the same effect.
    pub idempotent: bool,
    /// Whether the tool reaches outside the machine.
    pub open_world: bool,
}

/// A tool's definition.
pub struct Tool {
    /// Its name on the wire.
    pub name: &'static str,
    /// Short human-readable title.
    pub title: &'static str,
    /// What it does, in a paragraph a model can act on.
    pub description: &'static str,
    /// The JSON Schema of its arguments.
    pub schema: fn() -> Value,
    /// Keys every successful `structuredContent` carries (besides `ok`).
    pub output_keys: Option<&'static [&'static str]>,
    /// Tool hints.
    pub annotations: Annotations,
    /// The implementation.
    pub call: fn(Call<'_>) -> Outcome,
}

/// Every tool, in the order `tools/list` reports them.
pub fn all() -> &'static [Tool] {
    TOOLS
}

/// Look a tool up by name.
pub fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.name == name)
}

const READ_ONLY: Annotations = Annotations {
    read_only: true,
    destructive: false,
    idempotent: true,
    open_world: false,
};

const RENDER: Annotations = Annotations {
    read_only: false,
    destructive: true,
    idempotent: true,
    open_world: false,
};

static TOOLS: &[Tool] = &[
    Tool {
        name: "describe_data",
        title: "Describe a table",
        description: "Profile a table before charting it: row count, every column's name, type, \
                      missing count, distinct count, range or sample values, the first rows, and \
                      recommended columns for x / y / color / facet. `data` is a file path or a \
                      small inline table (array of row objects, or {\"values\": [...]}).",
        schema: describe_schema,
        output_keys: Some(&["rows", "columns", "sample", "recommendations"]),
        annotations: READ_ONLY,
        call: describe_data,
    },
    Tool {
        name: "list_recipes",
        title: "List chart recipes",
        description: "Named chart templates (dumbbell, candlestick, ecdf, ridgeline, …). Each \
                      recipe lists the columns it needs and carries a complete renderable example. \
                      Use `render_chart` with `recipe` and those column flags.",
        schema: empty_schema,
        output_keys: Some(&["recipes"]),
        annotations: READ_ONLY,
        call: list_recipes,
    },
    Tool {
        name: "list_marks",
        title: "List marks",
        description: "Every mark this build can draw: its namespace, required / one-of / forbidden \
                      encoding channels, the parameters it accepts (type, choices, document field) \
                      and a renderable example document.",
        schema: empty_schema,
        output_keys: Some(&["marks"]),
        annotations: READ_ONLY,
        call: list_marks,
    },
    Tool {
        name: "list_transforms",
        title: "List transforms",
        description: "Every transform a document's `transform` array may hold: its name, \
                      namespace, required keys, optional keys and what it does.",
        schema: empty_schema,
        output_keys: Some(&["transforms"]),
        annotations: READ_ONLY,
        call: list_transforms,
    },
    Tool {
        name: "list_themes",
        title: "List themes",
        description: "The built-in themes a chart document or `theme` argument may name.",
        schema: empty_schema,
        output_keys: Some(&["themes"]),
        annotations: READ_ONLY,
        call: list_themes,
    },
    Tool {
        name: "get_schema",
        title: "Get the document schema",
        description: "The JSON Schema of the chart document format (Draft 2020-12). Default \
                      `tier: \"core\"` is a compact view of the spine (data, mark, charton, \
                      encoding, transform, theme, title); `full` has every field and description. \
                      Pass `mark` to attach that mark's rules, parameters and example.",
        schema: get_schema_schema,
        output_keys: Some(&["tier", "schema", "examples"]),
        annotations: READ_ONLY,
        call: get_schema,
    },
    Tool {
        name: "validate_spec",
        title: "Validate a chart document",
        description: "Check a chart document (object or file path) and, when it names data or \
                      `data` is given, check the data too. Returns every problem with a stable \
                      code, a JSON Pointer, a message, a hint and candidate values.",
        schema: validate_schema,
        output_keys: Some(&["errors"]),
        annotations: READ_ONLY,
        call: validate_spec,
    },
    Tool {
        name: "render_chart",
        title: "Render a chart from a table",
        description: "The main entry point: give `data` (a file path or a small inline table), \
                      `mark` (or `recipe`), and the column names for its flags (same names as the \
                      CLI flags, e.g. x, y, color, title, bins). With `output` (extension .svg / \
                      .png / .pdf) the file is written, creating parent directories and reporting \
                      whether it replaced an existing file; a PNG preview is returned by default.",
        schema: render_chart_schema,
        output_keys: Some(&["saved", "spec", "summary"]),
        annotations: RENDER,
        call: render_chart,
    },
    Tool {
        name: "render_spec",
        title: "Render a chart document",
        description: "Render a full chart document (`spec`: object or file path). With `output` \
                      the file is written (extension picks svg/png/pdf, parents created, overwrite \
                      reported); a PNG preview is returned by default. Use this for transforms, \
                      layers, facets and other document-level control.",
        schema: render_spec_schema,
        output_keys: Some(&["saved", "spec", "summary"]),
        annotations: RENDER,
        call: render_spec,
    },
];

// Schemas

fn empty_schema() -> Value {
    json!({"type": "object", "properties": {}, "additionalProperties": false})
}

fn data_type() -> Value {
    json!({
        "description": "A file path (CSV, TSV, JSON, NDJSON or GeoJSON) or a small inline table (array of row objects, or {\"values\": [...]})",
        "anyOf": [
            {"type": "string"},
            {"type": "array", "items": {"type": "object"}},
            {"type": "object", "properties": {"url": {"type": "string"}}, "required": ["url"], "additionalProperties": false},
            {"type": "object", "properties": {"values": {"type": "array", "items": {"type": "object"}}}, "required": ["values"], "additionalProperties": false},
        ],
    })
}

fn presentation_properties() -> serde_json::Map<String, Value> {
    let mut properties = Map::new();
    properties.insert(
        "width".to_owned(),
        json!({"type": "integer", "minimum": 1, "maximum": 8192, "description": "Canvas width in pixels (default 800)"}),
    );
    properties.insert(
        "height".to_owned(),
        json!({"type": "integer", "minimum": 1, "maximum": 8192, "description": "Canvas height in pixels (default 600)"}),
    );
    properties.insert(
        "scale".to_owned(),
        json!({"type": "number", "exclusiveMinimum": 0, "description": "Raster pixel scale factor (default 1)"}),
    );
    properties.insert(
        "font_scale".to_owned(),
        json!({"type": "number", "exclusiveMinimum": 0, "description": "Font and spacing multiplier (default 1.5)"}),
    );
    properties.insert(
        "theme".to_owned(),
        json!({"type": "string", "enum": ["auto", "light", "dark"], "description": "Colour theme: auto (default), light or dark"}),
    );
    properties
}

fn flag_schema(flag: &vocabulary::Flag) -> Value {
    let mut schema = json!({
        "description": if flag.note.is_empty() {
            flag.help.to_owned()
        } else {
            format!("{} ({})", flag.help, flag.note)
        },
    });
    match flag.kind {
        vocabulary::Kind::Column | vocabulary::Kind::Text => {
            schema["type"] = json!("string");
            if !flag.values.is_empty() {
                schema["enum"] = json!(flag.values);
            }
        }
        vocabulary::Kind::Number => schema["type"] = json!("number"),
        vocabulary::Kind::Int => {
            schema["type"] = json!("integer");
            schema["minimum"] = json!(0);
        }
        vocabulary::Kind::Switch | vocabulary::Kind::OptionalSwitch => {
            schema["type"] = json!("boolean");
        }
        vocabulary::Kind::Expand => {
            schema["description"] = json!(format!(
                "{}: a number, or a [low, high] pair",
                schema["description"].as_str().unwrap_or("")
            ));
            schema["anyOf"] = json!([
                {"type": "number"},
                {"type": "array", "minItems": 2, "maxItems": 2, "items": {"type": "number"}},
            ]);
        }
        vocabulary::Kind::Numbers => {
            schema["anyOf"] = json!([
                {"type": "array", "items": {"type": "number"}},
                {"type": "string"},
            ]);
        }
        vocabulary::Kind::Json => {
            schema["anyOf"] = json!([{"type": "object"}, {"type": "array"}]);
        }
        vocabulary::Kind::Format => {
            schema["anyOf"] = json!([{"type": "string"}, {"type": "object"}]);
        }
    }
    schema
}

fn describe_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "data": data_type(),
            "sample_rows": {"type": "integer", "minimum": 0, "maximum": 50, "description": "How many sample rows to include (default 5)"},
        },
        "required": ["data"],
        "additionalProperties": false,
    })
}

fn get_schema_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "tier": {"type": "string", "enum": ["core", "full"], "description": "`core` (default) or `full`"},
            "mark": {"type": "string", "enum": catalog::mark_names(), "description": "Attach one mark's rules, parameters and example"},
        },
        "additionalProperties": false,
    })
}

fn validate_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "spec": {"description": "The chart document, or a path to it", "anyOf": [{"type": "object"}, {"type": "string"}]},
            "data": data_type(),
        },
        "required": ["spec"],
        "additionalProperties": false,
    })
}

fn render_spec_schema() -> Value {
    let mut properties = Map::new();
    properties.insert(
        "spec".to_owned(),
        json!({"description": "The chart document, or a path to it", "anyOf": [{"type": "object"}, {"type": "string"}]}),
    );
    properties.insert(
        "output".to_owned(),
        json!({"type": "string", "description": "Where to save the image; the extension picks .svg, .png or .pdf"}),
    );
    properties.insert(
        "preview".to_owned(),
        json!({"type": "boolean", "description": "Return a PNG preview image (default true)"}),
    );
    for (key, value) in presentation_properties() {
        properties.insert(key, value);
    }
    json!({
        "type": "object",
        "properties": properties,
        "required": ["spec"],
        "additionalProperties": false,
    })
}

fn render_chart_schema() -> Value {
    let mut properties = Map::new();
    properties.insert("data".to_owned(), data_type());
    properties.insert(
        "mark".to_owned(),
        json!({"type": "string", "enum": catalog::mark_names(), "description": "The mark to draw (give `mark` or `recipe`, not both)"}),
    );
    properties.insert(
        "recipe".to_owned(),
        json!({
            "type": "string",
            "enum": charton_cli::recipes::RECIPES.iter().map(|recipe| recipe.name).collect::<Vec<_>>(),
            "description": "A named recipe (give `mark` or `recipe`, not both)",
        }),
    );
    properties.insert(
        "output".to_owned(),
        json!({"type": "string", "description": "Where to save the image; the extension picks .svg, .png or .pdf. Parent directories are created and an existing file is replaced."}),
    );
    properties.insert(
        "preview".to_owned(),
        json!({"type": "boolean", "description": "Return a PNG preview image (default true)"}),
    );
    for (key, value) in presentation_properties() {
        properties.insert(key, value);
    }
    for flag in vocabulary::flags() {
        if flag.document.is_empty() || properties.contains_key(flag.name) {
            continue;
        }
        properties.insert(flag.name.to_owned(), flag_schema(flag));
    }
    json!({
        "type": "object",
        "properties": properties,
        "required": ["data"],
        "additionalProperties": false,
    })
}

/// The `outputSchema` for a tool: success and failure shapes together.
#[must_use]
pub fn output_schema(keys: Option<&[&str]>) -> Value {
    let diagnostic = json!({
        "type": "object",
        "required": ["code", "at", "message"],
        "properties": {
            "code": {"type": "string"},
            "at": {"type": "string"},
            "message": {"type": "string"},
            "hint": {"type": "string"},
            "expected": {"type": "array", "items": {"type": "string"}},
        },
        "additionalProperties": false,
    });
    let mut success_required = vec![json!("ok")];
    for key in keys.unwrap_or(&[]) {
        success_required.push(json!(key));
    }
    json!({
        "type": "object",
        "required": ["ok"],
        "properties": {
            "ok": {"type": "boolean"},
            "errors": {"type": "array", "items": diagnostic},
        },
        "additionalProperties": true,
        "anyOf": [
            {
                "required": success_required,
                "properties": {"ok": {"const": true}},
            },
            {
                "required": ["ok", "errors"],
                "properties": {
                    "ok": {"const": false},
                    "errors": {"type": "array", "minItems": 1},
                },
            },
        ],
    })
}

// Argument handling

/// The arguments object, whatever the client sent (absent means empty).
fn arguments_map(value: &Value) -> Result<Map<String, Value>, Outcome> {
    match value {
        Value::Object(map) => Ok(map.clone()),
        Value::Null => Ok(Map::new()),
        _ => Err(Outcome::diagnosed(
            FailureKind::Usage,
            Diagnostic::usage("arguments must be an object"),
        )),
    }
}

/// The arguments object, refusing any key outside `allowed`.
fn allowed_arguments(arguments: &Value, allowed: &[&str]) -> Result<Map<String, Value>, Outcome> {
    let map = arguments_map(arguments)?;
    reject_unknown(&map, allowed)?;
    Ok(map)
}

/// Refuse keys outside `allowed`, naming both sides.
fn reject_unknown(map: &Map<String, Value>, allowed: &[&str]) -> Result<(), Outcome> {
    let mut unknown: Vec<&str> = map
        .keys()
        .map(String::as_str)
        .filter(|key| !allowed.contains(key))
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    unknown.sort_unstable();
    let mut expected: Vec<&str> = allowed.to_vec();
    expected.sort_unstable();
    let diagnostic = Diagnostic::usage(format!("unknown argument(s): {}", unknown.join(", ")))
        .expected(expected);
    Err(Outcome::diagnosed(FailureKind::Usage, diagnostic))
}

fn string_arg(map: &Map<String, Value>, key: &str) -> Result<Option<String>, Outcome> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(Outcome::diagnosed(
            FailureKind::Usage,
            Diagnostic::usage(format!("`{key}` must be a string")),
        )),
    }
}

fn bool_arg(map: &Map<String, Value>, key: &str, default: bool) -> Result<bool, Outcome> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(Outcome::diagnosed(
            FailureKind::Usage,
            Diagnostic::usage(format!("`{key}` must be a boolean")),
        )),
    }
}

// Tools: read

fn describe_data(call: Call<'_>) -> Outcome {
    let map = match allowed_arguments(call.arguments, &["data", "sample_rows"]) {
        Ok(map) => map,
        Err(outcome) => return outcome,
    };
    let Some(data) = map.get("data") else {
        return Outcome::diagnosed(
            FailureKind::Usage,
            Diagnostic::usage("`data` is required").expected(["data"]),
        );
    };
    let (loaded, _) = match load_data(data, call.base, call.tool) {
        Ok(loaded) => loaded,
        Err(failure) => return Outcome::failure(failure),
    };
    let sample_rows = match map.get("sample_rows") {
        None | Some(Value::Null) => 5,
        Some(value) => match value.as_u64() {
            Some(rows) => rows as usize,
            None => {
                return Outcome::diagnosed(
                    FailureKind::Usage,
                    Diagnostic::usage("`sample_rows` must be a non-negative integer"),
                );
            }
        },
    };
    let mut profile = describe::profile(&loaded.dataset, sample_rows);
    if let Some(object) = profile.as_object_mut() {
        object.insert("ok".to_owned(), Value::Bool(true));
    }
    Outcome::ok(profile)
}

fn list_recipes(call: Call<'_>) -> Outcome {
    if let Err(outcome) = allowed_arguments(call.arguments, &[]) {
        return outcome;
    }
    Outcome::ok(json!({ "ok": true, "recipes": catalog::recipes() }))
}

fn list_marks(call: Call<'_>) -> Outcome {
    if let Err(outcome) = allowed_arguments(call.arguments, &[]) {
        return outcome;
    }
    Outcome::ok(json!({ "ok": true, "marks": catalog::marks() }))
}

fn list_transforms(call: Call<'_>) -> Outcome {
    if let Err(outcome) = allowed_arguments(call.arguments, &[]) {
        return outcome;
    }
    Outcome::ok(json!({
        "ok": true,
        "field": "transform",
        "transforms": catalog::transforms(),
    }))
}

fn list_themes(call: Call<'_>) -> Outcome {
    if let Err(outcome) = allowed_arguments(call.arguments, &[]) {
        return outcome;
    }
    Outcome::ok(json!({
        "ok": true,
        "field": "theme",
        "themes": catalog::themes(),
    }))
}

fn get_schema(call: Call<'_>) -> Outcome {
    let map = match allowed_arguments(call.arguments, &["tier", "mark"]) {
        Ok(map) => map,
        Err(outcome) => return outcome,
    };
    let tier = match string_arg(&map, "tier") {
        Ok(Some(text)) => match Tier::parse(&text) {
            Ok(tier) => tier,
            Err(diagnostic) => return Outcome::diagnosed(FailureKind::Usage, diagnostic),
        },
        Ok(None) => Tier::Core,
        Err(outcome) => return outcome,
    };
    let mark = match string_arg(&map, "mark") {
        Ok(mark) => mark,
        Err(outcome) => return outcome,
    };
    match schema_tier::get_schema(tier, mark.as_deref()) {
        Ok(mut value) => {
            if let Some(object) = value.as_object_mut() {
                object.insert("ok".to_owned(), Value::Bool(true));
            }
            Outcome::ok(value)
        }
        Err(diagnostic) => Outcome::diagnosed(FailureKind::Usage, diagnostic),
    }
}

fn validate_spec(call: Call<'_>) -> Outcome {
    let map = match allowed_arguments(call.arguments, &["spec", "data"]) {
        Ok(map) => map,
        Err(outcome) => return outcome,
    };
    let Some(spec_value) = map.get("spec") else {
        return Outcome::diagnosed(
            FailureKind::Usage,
            Diagnostic::usage("`spec` is required").expected(["spec"]),
        );
    };
    let parsed = match parse_spec(spec_value, call.base, call.tool) {
        Ok(parsed) => parsed,
        Err(failure) => return Outcome::failure(failure),
    };

    let errors = if let Some(data) = map.get("data") {
        match load_data(data, call.base, call.tool) {
            Ok((loaded, _)) => validate_with_data(&parsed.spec, &loaded.dataset),
            Err(failure) => return Outcome::failure(failure),
        }
    } else if spec_has_data(&parsed.spec) {
        match dataset_for_spec(&parsed, call.tool) {
            Ok(dataset) => validate_with_data(&parsed.spec, &dataset),
            Err(failure) => return Outcome::failure(failure),
        }
    } else {
        validate(&parsed.spec)
    };

    if errors.is_empty() {
        Outcome::ok(json!({ "ok": true, "errors": [] }))
    } else {
        Outcome::failure(Failure::spec(errors))
    }
}

fn spec_has_data(spec: &Spec) -> bool {
    spec.data
        .as_ref()
        .is_some_and(|data| data.url.is_some() || data.values.is_some())
}

// Tools: render

fn render_chart(call: Call<'_>) -> Outcome {
    let map = match arguments_map(call.arguments) {
        Ok(map) => map,
        Err(outcome) => return outcome,
    };

    let mark = match string_arg(&map, "mark") {
        Ok(mark) => mark,
        Err(outcome) => return outcome,
    };
    let recipe = match string_arg(&map, "recipe") {
        Ok(recipe) => recipe,
        Err(outcome) => return outcome,
    };
    let (mark, recipe) = match (mark, recipe) {
        (Some(mark), None) => (Some(mark), None),
        (None, Some(recipe)) => (None, Some(recipe)),
        (Some(_), Some(_)) => {
            return Outcome::diagnosed(
                FailureKind::Usage,
                Diagnostic::usage("give `mark` or `recipe`, not both"),
            );
        }
        (None, None) => {
            return Outcome::diagnosed(
                FailureKind::Usage,
                Diagnostic::usage("give `mark` or `recipe`")
                    .hint("call list_marks or list_recipes to see the choices"),
            );
        }
    };

    // Common arguments plus the flags this mark or recipe reads.
    let mut allowed: Vec<&str> = vec![
        "data",
        "mark",
        "recipe",
        "output",
        "preview",
        "width",
        "height",
        "scale",
        "font_scale",
        "theme",
    ];
    let mut flag_names: Vec<&'static str> = Vec::new();
    if let Some(mark) = mark.as_deref() {
        if let Err(diagnostic) = catalog::mark_entry(mark) {
            return Outcome::diagnosed(FailureKind::Usage, diagnostic);
        }
        for flag in vocabulary::flags_for(mark) {
            if !flag.document.is_empty() {
                flag_names.push(flag.name);
                allowed.push(flag.name);
            }
        }
    }
    if let Some(recipe_name) = recipe.as_deref() {
        let recipe = match catalog::recipe_by_name(recipe_name) {
            Ok(recipe) => recipe,
            Err(diagnostic) => return Outcome::diagnosed(FailureKind::Usage, diagnostic),
        };
        for input in recipe.inputs {
            flag_names.push(input.flag);
            allowed.push(input.flag);
        }
    }
    if let Err(outcome) = reject_unknown(&map, &allowed) {
        return outcome;
    }

    let Some(data_value) = map.get("data") else {
        return Outcome::diagnosed(
            FailureKind::Usage,
            Diagnostic::usage("`data` is required").expected(["data"]),
        );
    };
    let (loaded, _) = match load_data(data_value, call.base, call.tool) {
        Ok(loaded) => loaded,
        Err(failure) => return Outcome::failure(failure),
    };
    let rows = loaded.dataset.height();

    let spec = if let Some(mark) = mark.as_deref() {
        let mut flags = Flags::new();
        for name in &flag_names {
            let Some(flag) = vocabulary::find(name) else {
                continue;
            };
            let Some(value) = map.get(*name) else {
                continue;
            };
            match compile::flag_from_json(flag, value) {
                Ok(parsed) => flags.insert(flag.name, parsed),
                Err(diagnostic) => return Outcome::diagnosed(FailureKind::Usage, diagnostic),
            }
        }
        match compile::mark_spec(mark, &flags, loaded.data, loaded.geojson) {
            Ok(spec) => spec,
            Err(failure) => return Outcome::failure(failure),
        }
    } else {
        let recipe = match catalog::recipe_by_name(recipe.as_deref().unwrap_or_default()) {
            Ok(recipe) => recipe,
            Err(diagnostic) => return Outcome::diagnosed(FailureKind::Usage, diagnostic),
        };
        let mut columns: BTreeMap<&'static str, String> = BTreeMap::new();
        for input in recipe.inputs {
            match map.get(input.flag) {
                Some(Value::String(text)) => {
                    columns.insert(input.placeholder, text.clone());
                }
                Some(_) => {
                    return Outcome::diagnosed(
                        FailureKind::Usage,
                        Diagnostic::usage(format!("`{}` must be a column name", input.flag)),
                    );
                }
                None => {
                    return Outcome::diagnosed(
                        FailureKind::Usage,
                        Diagnostic::usage(format!(
                            "the recipe `{}` needs `{}` ({})",
                            recipe.name, input.flag, input.help
                        ))
                        .expected(recipe.inputs.iter().map(|input| input.flag)),
                    );
                }
            }
        }
        match compile::recipe_spec(recipe, &columns, loaded.data) {
            Ok(spec) => spec,
            Err(failure) => return Outcome::failure(failure),
        }
    };

    let summary_label = mark.clone().or_else(|| recipe.clone()).unwrap_or_default();
    deliver(&map, &spec, loaded.dataset, &summary_label, rows, call)
}

fn render_spec(call: Call<'_>) -> Outcome {
    let map = match allowed_arguments(
        call.arguments,
        &[
            "spec",
            "output",
            "preview",
            "width",
            "height",
            "scale",
            "font_scale",
            "theme",
        ],
    ) {
        Ok(map) => map,
        Err(outcome) => return outcome,
    };
    let Some(spec_value) = map.get("spec") else {
        return Outcome::diagnosed(
            FailureKind::Usage,
            Diagnostic::usage("`spec` is required").expected(["spec"]),
        );
    };
    let parsed = match parse_spec(spec_value, call.base, call.tool) {
        Ok(parsed) => parsed,
        Err(failure) => return Outcome::failure(failure),
    };
    let dataset = match dataset_for_spec(&parsed, call.tool) {
        Ok(dataset) => dataset,
        Err(failure) => return Outcome::failure(failure),
    };
    let rows = dataset.height();
    let label = mark_label(&parsed.spec);
    deliver(&map, &parsed.spec, dataset, &label, rows, call)
}

/// The mark a document draws, for the summary line.
fn mark_label(spec: &Spec) -> String {
    spec.resolved_mark()
        .map_or_else(|| "spec".to_owned(), |mark| mark.as_str().to_owned())
}

/// Build the chart, write the output, take the preview and shape the result.
fn deliver(
    map: &Map<String, Value>,
    spec: &Spec,
    dataset: Dataset,
    label: &str,
    rows: usize,
    call: Call<'_>,
) -> Outcome {
    let (presentation, width, height) = match presentation_of(map) {
        Ok(presentation) => presentation,
        Err(outcome) => return outcome,
    };
    let preview = match bool_arg(map, "preview", true) {
        Ok(preview) => preview,
        Err(outcome) => return outcome,
    };
    let output = match string_arg(map, "output") {
        Ok(output) => output,
        Err(outcome) => return outcome,
    };
    let output_path = output.map(|path| paths::resolve(call.base, &path));

    let chart = match render::build_chart(
        spec,
        dataset,
        &presentation,
        charton::terminal::theme_mode_from_environment(),
    ) {
        Ok(chart) => chart,
        Err(errors) => return Outcome::failure(Failure::spec(errors)),
    };

    let saved = match output_path.as_deref() {
        Some(path) => {
            let format = match paths::format_for(path) {
                Ok(format) => format,
                Err(diagnostic) => return Outcome::diagnosed(FailureKind::Usage, diagnostic),
            };
            let bytes = match render::render_bytes(&chart, format) {
                Ok(bytes) => bytes,
                Err(failure) => return Outcome::failure(failure),
            };
            match paths::write_atomic(path, &bytes, limits::MAX_OUTPUT_BYTES, Some(call.tool)) {
                Ok(written) => Some((written, format)),
                Err(diagnostic) => {
                    return Outcome::failure(Failure::from_diagnostic(diagnostic));
                }
            }
        }
        None => None,
    };

    let preview_png = if preview {
        match chart.to_png() {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                return Outcome::failure(Failure::render(format!(
                    "cannot render the PNG preview: {error}"
                )));
            }
        }
    } else {
        None
    };

    let (returned, truncated) = returned_spec(spec);
    let saved_value = match &saved {
        Some((written, format)) => json!({
            "path": written.path.display().to_string(),
            "bytes": written.bytes,
            "format": format.name(),
            "overwritten": written.overwritten,
        }),
        None => Value::Null,
    };
    let structured = json!({
        "ok": true,
        "saved": saved_value,
        "spec": returned,
        "spec_truncated": truncated,
        "summary": {
            "rows": rows,
            "mark": label,
            "width": width,
            "height": height,
        },
    });

    let mut summary = String::new();
    match &saved {
        Some((written, format)) => summary.push_str(&format!(
            "saved {} ({} bytes, {}{})\n",
            written.path.display(),
            written.bytes,
            format.name(),
            if written.overwritten {
                ", overwritten"
            } else {
                ""
            }
        )),
        None => summary.push_str("rendered; not saved (no `output` given)\n"),
    }
    summary.push_str(&format!(
        "mark: {label}; rows: {rows}; canvas: {width}x{height}"
    ));
    if truncated {
        summary.push_str("; inline data truncated in the returned spec");
    }

    let mut content = Vec::new();
    if let Some(png) = preview_png {
        content.push(Content::Image {
            data: charton::base64::encode(&png),
            mime: "image/png".to_owned(),
        });
    }
    content.push(Content::Text(summary));

    Outcome {
        content,
        structured: Some(structured),
        is_error: false,
    }
}

fn presentation_of(map: &Map<String, Value>) -> Result<(Presentation, u32, u32), Outcome> {
    let width = optional_u32(map, "width")?;
    let height = optional_u32(map, "height")?;
    let scale = optional_f64(map, "scale")?;
    let font_scale = optional_f64(map, "font_scale")?;
    let theme = string_arg(map, "theme")?;
    let presentation = render::presentation(
        width,
        height,
        scale.map(|value| value as f32),
        font_scale,
        theme.as_deref(),
    )
    .map_err(|diagnostic| Outcome::diagnosed(FailureKind::Usage, diagnostic))?;
    let (width, height) = (presentation.width, presentation.height);
    Ok((presentation, width, height))
}

fn optional_u32(map: &Map<String, Value>, key: &str) -> Result<Option<u32>, Outcome> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => match value.as_u64().and_then(|value| u32::try_from(value).ok()) {
            Some(number) => Ok(Some(number)),
            None => Err(Outcome::diagnosed(
                FailureKind::Usage,
                Diagnostic::usage(format!("`{key}` must be a non-negative integer")),
            )),
        },
    }
}

fn optional_f64(map: &Map<String, Value>, key: &str) -> Result<Option<f64>, Outcome> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => match value.as_f64() {
            Some(number) => Ok(Some(number)),
            None => Err(Outcome::diagnosed(
                FailureKind::Usage,
                Diagnostic::usage(format!("`{key}` must be a number")),
            )),
        },
    }
}

// Data and spec plumbing

/// Load `data`: a path (absolute path recorded in the spec) or an inline table.
fn load_data(value: &Value, base: &Path, tool: &str) -> Result<(Loaded, Option<PathBuf>), Failure> {
    match value {
        Value::String(requested) => {
            if requested == "-" {
                return Err(Failure::usage(
                    "stdin carries the MCP protocol; `data` cannot be `-`",
                ));
            }
            if paths::is_remote(requested) {
                return Err(Failure::usage(format!(
                    "`{requested}` is a remote address; charton reads local files only"
                )));
            }
            let resolved = paths::absolutize(&paths::resolve(base, requested));
            let loaded = load_path_table(&resolved, tool)?;
            Ok((loaded, Some(resolved)))
        }
        Value::Object(object) if object.get("values").is_none() => match object.get("url") {
            Some(Value::String(requested)) if object.len() == 1 => {
                load_data(&Value::String(requested.clone()), base, tool)
            }
            _ => Err(Failure::usage(
                "`data` must be a file path or an inline table (array of rows, or {\"values\": [...]})",
            )),
        },
        Value::Array(_) | Value::Object(_) => {
            let loaded = load::dataset_from_values(value)?;
            Ok((loaded, None))
        }
        _ => Err(Failure::usage(
            "`data` must be a file path or an inline table (array of rows, or {\"values\": [...]})",
        )),
    }
}

fn load_path_table(path: &Path, tool: &str) -> Result<Loaded, Failure> {
    load::load_with_audit(Some(path), Some(tool))
}

struct ParsedSpec {
    spec: Spec,
    base_dir: PathBuf,
}

fn parse_spec(value: &Value, base: &Path, tool: &str) -> Result<ParsedSpec, Failure> {
    match value {
        Value::String(requested) => {
            if requested == "-" {
                return Err(Failure::usage(
                    "stdin carries the MCP protocol; `spec` cannot be `-`",
                ));
            }
            if paths::is_remote(requested) {
                return Err(Failure::usage(format!(
                    "`{requested}` is a remote address; charton reads local files only"
                )));
            }
            let resolved = paths::absolutize(&paths::resolve(base, requested));
            let text = load::read_text(&resolved, Some(tool))?;
            let spec = from_json(&text).map_err(Failure::spec)?;
            let base_dir = resolved
                .parent()
                .map_or_else(|| base.to_path_buf(), Path::to_path_buf);
            Ok(ParsedSpec { spec, base_dir })
        }
        Value::Object(_) => {
            let text = serde_json::to_string(value)
                .map_err(|error| Failure::render(format!("cannot read the spec: {error}")))?;
            limits::check_document_bytes(text.len(), "spec")?;
            let spec = from_value(value).map_err(Failure::spec)?;
            Ok(ParsedSpec {
                spec,
                base_dir: base.to_path_buf(),
            })
        }
        _ => Err(Failure::usage("`spec` must be an object or a path")),
    }
}

fn dataset_for_spec(parsed: &ParsedSpec, tool: &str) -> Result<Dataset, Failure> {
    load::dataset_for_with(&parsed.spec, Some(tool), |url| {
        if url == "-" {
            return Err(Failure::usage(
                "stdin carries the MCP protocol; `data.url` cannot be `-`",
            ));
        }
        if paths::is_remote(url) {
            return Err(Failure::usage(format!(
                "`{url}` is a remote address; charton reads local files only"
            )));
        }
        Ok(Some(paths::absolutize(&paths::resolve(
            &parsed.base_dir,
            url,
        ))))
    })
}

/// The returned spec, with oversized inline data truncated so the response
/// stays small. The flag says whether truncation happened.
fn returned_spec(spec: &Spec) -> (Value, bool) {
    let mut value = serde_json::to_value(spec).unwrap_or(Value::Null);
    let rows = spec
        .data
        .as_ref()
        .and_then(|data| data.values.as_ref())
        .map_or(0, Vec::len);
    if rows <= 20 {
        return (value, false);
    }
    if let Some(Value::Array(values)) = value.pointer_mut("/data/values") {
        values.truncate(20);
    }
    (value, true)
}
