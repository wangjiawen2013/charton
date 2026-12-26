//! The compact view of the published JSON Schema.
//!
//! [`schema_core`](crate::spec::schema_core) derives from
//! [`schema`](crate::spec::schema): it keeps the top-level spine, drops prose
//! below the top level, collapses string constants into `enum`, inlines
//! `$ref`, and marks trimmed objects open (`"additionalProperties": true`).

use serde_json::{Map, Value, json};

const ROOT_KEEP: &[&str] = &[
    "$schema",
    "data",
    "mark",
    "charton",
    "encoding",
    "transform",
    "theme",
    "title",
    "config",
    "facet",
    "layer",
];

const CHANNELS: &[&str] = &[
    "x",
    "y",
    "y2",
    "color",
    "size",
    "shape",
    "text",
    "pathGroup",
];

const CHARTON_KEEP: &[&str] = &[
    "coord",
    "flip",
    "mark",
    "params",
    "facet",
    "facetStrategy",
    "innerRadius",
];

const FIELD_KEEP: &[&str] = &["field", "type", "aggregate", "scale", "stack"];

const SCALE_KEEP: &[&str] = &["type", "domain", "zero", "padding"];

/// What to keep under one instance path.
enum Rule {
    /// Keep every property.
    All,
    /// Keep only these properties; the rest are open.
    Only(&'static [&'static str]),
    /// Replace with an open object (or array) and one sentence.
    Open(&'static str),
}

fn rule_for(path: &str) -> Option<Rule> {
    if path.is_empty() {
        return Some(Rule::Only(ROOT_KEEP));
    }
    let segments: Vec<&str> = path.split('/').collect();
    match segments.as_slice() {
        ["data"] => Some(Rule::Only(&["url", "values"])),
        ["mark"] => Some(Rule::All),
        ["charton"] => Some(Rule::Only(CHARTON_KEEP)),
        ["encoding"] => Some(Rule::Only(CHANNELS)),
        ["encoding", _] => Some(Rule::Only(FIELD_KEEP)),
        ["encoding", _, "scale"] => Some(Rule::Only(SCALE_KEEP)),
        ["config"] => Some(Rule::Open(
            "Chart-wide appearance (palette, legend, grid, background, margins). See get_schema(tier=full).",
        )),
        ["facet"] => Some(Rule::Open(
            "Facet definition (wrap/row/column/columns). See get_schema(tier=full).",
        )),
        ["layer"] => Some(Rule::Open(
            "Layered chart: an array of mark records. See get_schema(tier=full).",
        )),
        _ => None,
    }
}

/// Build the core view from the full schema.
pub(super) fn build() -> Value {
    let full = super::schema::schema();
    let defs = full
        .get("$defs")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let trimmed = prune(&full, "", 0, &defs, &[]);
    let mut core = trimmed;
    if let Some(object) = core.as_object_mut() {
        object.remove("$defs");
        object.insert(
            "description".to_owned(),
            json!(
                "Core view of the Charton document format (a subset of Vega-Lite v5). \
                 Unknown fields are errors. See get_schema(tier=\"full\") for every field."
            ),
        );
        object.insert("$id".to_owned(), full["$id"].clone());
        object.insert("$schema".to_owned(), full["$schema"].clone());
        object.insert("title".to_owned(), full["title"].clone());
        object.insert("type".to_owned(), json!("object"));
        object.insert("additionalProperties".to_owned(), json!(true));
    }
    // The transform array stays open; list_transforms describes its entries.
    if let Some(properties) = core.get_mut("properties").and_then(Value::as_object_mut)
        && let Some(transform) = properties.get_mut("transform")
    {
        transform["items"] = json!({
            "type": "object",
            "additionalProperties": true,
            "description": "One transform entry: a Vega-Lite key (filter, fold, aggregate, bin, window) or a Charton {op} record (density, density-2d, contour, band, quantile-box). See list_transforms.",
        });
    }
    core
}

fn prune(
    node: &Value,
    path: &str,
    depth: usize,
    defs: &Map<String, Value>,
    stack: &[String],
) -> Value {
    let Some(object) = node.as_object() else {
        return node.clone();
    };

    // Resolve a `$ref` by inlining its definition.
    if let Some(reference) = object.get("$ref").and_then(Value::as_str) {
        let name = reference.rsplit('/').next().unwrap_or("");
        if name == "#" || stack.iter().any(|seen| seen == name) {
            return json!({"type": "object", "additionalProperties": true});
        }
        if let Some(target) = defs.get(name) {
            let mut next_stack = stack.to_vec();
            next_stack.push(name.to_owned());
            return prune(target, path, depth, defs, &next_stack);
        }
        return json!({});
    }

    // Prune union branches, collapse string constants into `enum`, merge a
    // single surviving branch.
    for combinator in ["anyOf", "oneOf"] {
        if let Some(branches) = object.get(combinator).and_then(Value::as_array) {
            let mut pruned: Vec<Value> = Vec::new();
            for branch in branches {
                let value = if branch.get("type").and_then(Value::as_str) == Some("null") {
                    json!({"type": "null"})
                } else {
                    prune(branch, path, depth + 1, defs, stack)
                };
                if !pruned.contains(&value) {
                    pruned.push(value);
                }
            }
            let mut out = Map::new();
            if pruned.iter().all(|branch| {
                branch.as_object().is_some_and(|branch| {
                    branch.get("type").and_then(Value::as_str) == Some("string")
                        && branch.get("const").is_some()
                        && branch.keys().all(|key| key == "type" || key == "const")
                })
            }) && !pruned.is_empty()
            {
                let choices: Vec<Value> = pruned
                    .iter()
                    .filter_map(|branch| branch.get("const").cloned())
                    .collect();
                out.insert("type".to_owned(), json!("string"));
                out.insert("enum".to_owned(), Value::Array(choices));
            } else if pruned.len() == 1 {
                if let Some(only) = pruned.pop().and_then(|value| value.as_object().cloned()) {
                    out = only;
                }
            } else {
                out.insert(combinator.to_owned(), Value::Array(pruned));
            }
            if let Some(kind) = object.get("type")
                && !out.contains_key("type")
            {
                out.insert("type".to_owned(), kind.clone());
            }
            if depth <= 1
                && let Some(description) = object.get("description").and_then(Value::as_str)
            {
                out.entry("description".to_owned())
                    .or_insert_with(|| json!(first_sentence(description)));
            }
            return Value::Object(out);
        }
    }

    // A rule that opens an object or array.
    if let Some(Rule::Open(description)) = rule_for(path) {
        let open_array = object
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|kind| kind == "array")
            || object
                .get("items")
                .is_some_and(|items| items.is_object() && path == "layer");
        let mut out = Map::new();
        out.insert("description".to_owned(), json!(description));
        if open_array {
            out.insert("type".to_owned(), json!("array"));
            out.insert(
                "items".to_owned(),
                json!({"type": "object", "additionalProperties": true}),
            );
        } else {
            out.insert("type".to_owned(), json!("object"));
            out.insert("additionalProperties".to_owned(), json!(true));
        }
        return Value::Object(out);
    }

    let mut out = Map::new();
    for key in [
        "type", "format", "enum", "const", "minimum", "maximum", "minItems", "maxItems",
    ] {
        if let Some(value) = object.get(key) {
            out.insert(key.to_owned(), value.clone());
        }
    }
    if depth <= 1
        && let Some(description) = object.get("description").and_then(Value::as_str)
    {
        out.insert("description".to_owned(), json!(first_sentence(description)));
    }

    if let Some(properties) = object.get("properties").and_then(Value::as_object) {
        let rule = rule_for(path);
        let allowed: Option<Vec<&str>> = match &rule {
            Some(Rule::All) => None,
            Some(Rule::Only(list)) => Some(list.to_vec()),
            _ => Some(Vec::new()),
        };
        let mut kept = Map::new();
        let mut dropped = false;
        for (name, value) in properties {
            let keep = match &allowed {
                None => true,
                Some(list) => list.contains(&name.as_str()),
            };
            if keep {
                let child = if path.is_empty() {
                    name.clone()
                } else {
                    format!("{path}/{name}")
                };
                kept.insert(name.clone(), prune(value, &child, depth + 1, defs, stack));
            } else {
                dropped = true;
            }
        }
        out.insert("properties".to_owned(), Value::Object(kept));
        if let Some(required) = object.get("required").and_then(Value::as_array) {
            let required: Vec<Value> = required
                .iter()
                .filter(|name| {
                    name.as_str()
                        .is_some_and(|name| out["properties"].get(name).is_some())
                })
                .cloned()
                .collect();
            if !required.is_empty() {
                out.insert("required".to_owned(), Value::Array(required));
            }
        }
        if !out.contains_key("type") {
            out.insert("type".to_owned(), json!("object"));
        }
        let open = dropped
            || object
                .get("additionalProperties")
                .is_some_and(|value| value == &Value::Bool(true));
        out.insert("additionalProperties".to_owned(), json!(open));
        return Value::Object(out);
    }

    if let Some(items) = object.get("items") {
        let child = if path.is_empty() {
            "*".to_owned()
        } else {
            format!("{path}/*")
        };
        out.insert(
            "items".to_owned(),
            prune(items, &child, depth + 1, defs, stack),
        );
        return Value::Object(out);
    }

    if let Some(additional) = object.get("additionalProperties") {
        if additional.is_object() {
            let child = if path.is_empty() {
                "*".to_owned()
            } else {
                format!("{path}/*")
            };
            out.insert(
                "additionalProperties".to_owned(),
                prune(additional, &child, depth + 1, defs, stack),
            );
            out.insert("type".to_owned(), json!("object"));
        } else {
            out.insert("additionalProperties".to_owned(), additional.clone());
        }
    }
    Value::Object(out)
}

fn first_sentence(text: &str) -> String {
    text.lines().next().unwrap_or("").trim().to_owned()
}
