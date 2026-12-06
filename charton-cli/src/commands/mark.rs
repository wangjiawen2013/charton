//! `charton <mark>` — a table and a few flags into a chart.
//!
//! The flags become a document, and the document is rendered by the same path
//! `render` uses. Nothing here touches the chart builder directly: one meaning,
//! one build path, and `--emit-spec` is exactly what was drawn.
//!
//! The document is assembled *through the published flag table*: each row names
//! a JSON Pointer and this module writes the flag's value there. That is why the
//! table, the help text and the document cannot drift apart — there is one
//! description of a flag, and it is executable.

use std::path::Path;

use charton::spec::{SPEC_SCHEMA_URL, Spec, from_value};
use serde_json::{Map, Value, json};

use crate::cli::MarkArgs;
use crate::commands::{self, Delivery};
use crate::errors::CliError;
use crate::input::{self, Loaded};
use crate::output;
use charton_cli::vocabulary::{self, Kind};

/// Run one mark command.
///
/// # Errors
///
/// Fails on unreadable data (exit 3), an inconsistent combination of flags or a
/// bad delivery plan (exit 2), a document that does not validate (exit 4), or a
/// failed render (exit 5).
pub fn run(args: MarkArgs) -> Result<(), CliError> {
    // `--emit-spec -` owns stdout; the terminal renderer must not write escape
    // sequences over the document.
    let stdout_reserved = args.emit_spec() == Some(Path::new("-"));
    let delivery = Delivery::from_args(args.delivery(), stdout_reserved)?;

    let loaded = load(&args)?;
    let spec = spec_from(&args, &loaded)?;

    // Written before rendering: a document you can keep is worth more than a
    // half-finished render, and it is the same bytes either way.
    if let Some(path) = args.emit_spec() {
        let text = commands::canonical(&spec)?;
        output::write_text(&text, Some(path), args.delivery().force)?;
    }

    let chart = commands::build_chart(
        &spec,
        loaded.dataset,
        delivery.presentation(),
        delivery.fallback_theme(),
    )
    .map_err(|errors| CliError::spec(errors, false))?;
    delivery.send(&chart)
}

/// Where the rows come from.
///
/// `--geojson` names geometry rather than a table, so it *is* the input; giving
/// both would be two sources for one document.
fn load(args: &MarkArgs) -> Result<Loaded, CliError> {
    let geojson = args.text("geojson");
    match (geojson, args.input()) {
        (Some(path), None) => input::load(Some(Path::new(path))),
        (Some(_), Some(_)) => Err(CliError::usage(
            "`--geojson` names the file to draw, so it cannot be combined with an input table",
        )),
        (None, input) => input::load(input),
    }
}

/// The document these flags describe.
fn spec_from(args: &MarkArgs, loaded: &Loaded) -> Result<Spec, CliError> {
    let mark = args.mark();
    let mut document = Map::new();
    document.insert("$schema".to_owned(), json!(SPEC_SCHEMA_URL));

    // The rows. `--geojson` fills `data.url` from its own row below, so the
    // skeleton leaves the block empty in that case and the document names a
    // file rather than inlining geometry.
    if args.text("geojson").is_some() {
        document.insert("data".to_owned(), Value::Object(Map::new()));
    } else {
        document.insert(
            "data".to_owned(),
            serde_json::to_value(&loaded.data).map_err(|error| {
                CliError::render(format!("cannot write the data block: {error}"))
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
    for (name, _) in args.present() {
        let Some(flag) = vocabulary::find(name) else {
            continue;
        };
        if flag.document.is_empty() || is_json(flag.kind) {
            continue;
        }
        let Some(value) = document_value(args, flag) else {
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
    if !args.transforms().is_empty() {
        set(
            &mut document,
            "/transform",
            serde_json::to_value(args.transforms())
                .map_err(|error| CliError::render(format!("cannot write transforms: {error}")))?,
        );
    }
    if !args.layers().is_empty() {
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

        let mut layers = Vec::with_capacity(args.layers().len() + 1);
        layers.push(Value::Object(primary));
        for layer in args.layers() {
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
        if args.text(label).is_some() && args.text(channel).is_none() {
            return Err(CliError::usage(format!(
                "`--{label}` titles the `{channel}` channel; add `--{channel} <COLUMN>`"
            )));
        }
    }

    // Geometry is not a table: a GeoJSON source only makes sense as a polygon
    // under geo coordinates, whichever way the file arrived. Checked before the
    // document is validated, so the message is the one that helps rather than
    // "polygon needs an x channel".
    let geometry = args.text("geojson").is_some() || loaded.geojson;
    if geometry && !(args.text("coord") == Some("geo") && args.mark() == "polygon") {
        return Err(CliError::usage(
            "a GeoJSON FeatureCollection is geometry; draw it with `polygon --coord geo`",
        ));
    }

    let spec = from_value(&document).map_err(|errors| CliError::spec(errors, false))?;
    check_combination(args, &spec)?;
    Ok(spec)
}

/// The JSON a flag writes, before it is placed at its pointer.
fn document_value(args: &MarkArgs, flag: &vocabulary::Flag) -> Option<Value> {
    // Two flags accept the words people actually type; the document keeps one
    // spelling per mode, so the alias is folded here rather than stored.
    match flag.name {
        "stack" => {
            let word = args.text("stack")?;
            let mode = match word {
                "stacked" | "stack" => "zero",
                other => other,
            };
            return Some(json!(mode));
        }
        "aggregate" => {
            let word = args.text("aggregate")?;
            let op = charton::spec::AggregateSpec::from_wire(word)?;
            return Some(json!(op.as_str()));
        }
        _ => {}
    }
    Some(match flag.kind {
        Kind::Column | Kind::Text => json!(args.text(flag.name)?),
        Kind::Number => json!(args.number(flag.name)?),
        Kind::Int => json!(args.int(flag.name)?),
        Kind::Switch | Kind::OptionalSwitch => json!(args.switch(flag.name)?),
        Kind::Expand => serde_json::to_value(args.expand(flag.name)?).ok()?,
        Kind::Numbers => json!(args.numbers(flag.name)?),
        Kind::Format => serde_json::to_value(args.format(flag.name)?).ok()?,
        Kind::Json => return None,
    })
}

const fn is_json(kind: Kind) -> bool {
    matches!(kind, Kind::Json)
}

/// A `--layer` record, in the document's shape.
///
/// A layer is a document node, so its channels live under `encoding` — but on a
/// command line `{"mark": "point", "y": "y2021"}` is what a person writes. The
/// shorthand is expanded here, once, so the emitted document is the long form
/// and the two spellings cannot mean different things.
fn layer_record(layer: &Value) -> Value {
    let mut layer = layer.clone();
    let Some(record) = layer.as_object_mut() else {
        return layer;
    };
    if let Some(geom) = record.remove("geom") {
        record.insert("mark".to_owned(), geom);
    }
    if let Some(transforms) = record.remove("transforms") {
        record.insert("transform".to_owned(), transforms);
    }

    let channels = [
        "x",
        "y",
        "y2",
        "color",
        "size",
        "shape",
        "text",
        "path-group",
        "path_group",
    ];
    let mut encoding = record
        .remove("encoding")
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    for channel in channels {
        if let Some(field) = record.remove(channel) {
            let key = channel.replace("path_group", "pathGroup");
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

/// A combination the document cannot state on its own.
fn check_combination(_args: &MarkArgs, _spec: &Spec) -> Result<(), CliError> {
    // Everything a mark command can express is a document the dialect accepts;
    // a combination it cannot express is caught by `from_value` with a pointer.
    Ok(())
}

fn object_mut(document: &mut Value) -> &mut Map<String, Value> {
    document.as_object_mut().expect("the skeleton is an object")
}

/// Write `value` at a JSON Pointer, creating the path.
///
/// The pointer comes from the flag table, so this is the one function that turns
/// a flag into a document field. A numeric segment creates an array (`--x-min`
/// writes `/encoding/x/scale/domain/0`), so a flag never has to know that a
/// document field is a list.
///
/// Two shapes need help, because the document's shape is richer than one
/// pointer: `/mark/<property>` needs `mark` to be the object form, and
/// `/config/legend/<property>` needs the legend to be the record form.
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

/// The child slot for one pointer segment, created when missing.
///
/// A segment that is a whole number addresses an array element; anything else
/// addresses an object key.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_creates_its_path() {
        let mut document = json!({});
        set(&mut document, "/encoding/x/field", json!("a"));
        assert_eq!(document, json!({ "encoding": { "x": { "field": "a" } } }));
    }

    #[test]
    fn a_numeric_segment_creates_an_array() {
        let mut document = json!({});
        set(&mut document, "/encoding/x/scale/domain/0", json!(0.0));
        set(&mut document, "/encoding/x/scale/domain/1", json!(10.0));
        assert_eq!(
            document,
            json!({ "encoding": { "x": { "scale": { "domain": [0.0, 10.0] } } } })
        );
    }

    #[test]
    fn a_mark_property_promotes_the_shorthand() {
        let mut document = json!({ "mark": "bar" });
        set(&mut document, "/mark/color", json!("red"));
        assert_eq!(
            document,
            json!({ "mark": { "type": "bar", "color": "red" } })
        );
    }

    #[test]
    fn a_charton_mark_property_stays_in_its_namespace() {
        let mut document = json!({ "charton": { "mark": "density" } });
        set(&mut document, "/mark/opacity", json!(0.5));
        assert_eq!(
            document,
            json!({ "charton": { "mark": { "type": "density", "opacity": 0.5 } } })
        );
    }

    #[test]
    fn a_legend_format_promotes_the_position() {
        let mut document = json!({});
        set(&mut document, "/config/legend", json!("bottom"));
        set(
            &mut document,
            "/config/legend/format",
            json!({"precision": 0}),
        );
        assert_eq!(
            document,
            json!({ "config": { "legend": { "position": "bottom", "format": { "precision": 0 } } } })
        );
    }
}
