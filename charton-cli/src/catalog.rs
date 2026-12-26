//! Capability catalogue: marks, recipes, transforms and themes with metadata
//! and renderable examples.

use std::collections::BTreeMap;

use charton::spec::{
    ExtensionMark, MarkType, SpecMark, TRANSFORM_CATALOGUE, ThemeName, mark_requirements,
};
use serde_json::{Value, json};

use crate::diag::Diagnostic;
use crate::recipes::{RECIPES, Recipe};
use crate::vocabulary;

/// The MCP tool names, in `tools/list` order.
pub const TOOL_NAMES: &[&str] = &[
    "describe_data",
    "list_recipes",
    "list_marks",
    "list_transforms",
    "list_themes",
    "get_schema",
    "validate_spec",
    "render_chart",
    "render_spec",
];

/// Every mark name, in the dialect's order.
#[must_use]
pub fn mark_names() -> Vec<&'static str> {
    MarkType::ALL
        .iter()
        .map(|mark| mark.as_str())
        .chain(ExtensionMark::ALL.iter().map(|mark| mark.as_str()))
        .collect()
}

/// The catalogue of marks, each with its channel rules, parameters and an
/// example document.
#[must_use]
pub fn marks() -> Vec<Value> {
    mark_names()
        .into_iter()
        .map(|name| mark_entry(name).expect("a listed mark has metadata"))
        .collect()
}

/// One mark's catalogue entry.
///
/// # Errors
///
/// Returns a usage diagnostic listing every mark when `name` is unknown.
pub fn mark_entry(name: &str) -> Result<Value, Diagnostic> {
    let mark = mark_of(name).ok_or_else(|| {
        Diagnostic::usage(format!("unknown mark `{name}`"))
            .hint("call list_marks for the catalogue")
            .expected(mark_names())
    })?;
    let supported = match mark {
        SpecMark::Vega(_) => true,
        SpecMark::Extension(extension) => {
            charton::spec::SUPPORTED_EXTENSION_MARKS.contains(&extension)
        }
    };
    let requirements = mark_requirements(mark);
    let note = charton::spec::mark_note(mark);

    let params: Vec<Value> = vocabulary::flags_for(name)
        .filter(|flag| !flag.document.is_empty())
        .map(|flag| {
            let mut entry = json!({
                "flag": flag.name,
                "kind": flag.kind.label(),
                "help": flag.help,
                "document": flag.document,
            });
            if !flag.values.is_empty() {
                entry["choices"] = json!(flag.values);
            }
            if !flag.needs.is_empty() {
                entry["needs"] = json!(flag.needs);
            }
            if !flag.note.is_empty() {
                entry["note"] = json!(flag.note);
            }
            entry
        })
        .collect();

    let mut entry = json!({
        "name": mark.as_str(),
        "namespace": if matches!(mark, SpecMark::Vega(_)) { "vega" } else { "charton" },
        "supported": supported,
        "required": requirements.required,
        "one_of": requirements.one_of,
        "forbidden": requirements.forbidden,
        "params": params,
        "example": example_for_mark(name),
    });
    if !note.is_empty() {
        entry["note"] = json!(note);
    }
    Ok(entry)
}

fn mark_of(name: &str) -> Option<SpecMark> {
    MarkType::ALL
        .iter()
        .find(|mark| mark.as_str() == name)
        .map(|mark| SpecMark::Vega(*mark))
        .or_else(|| {
            ExtensionMark::ALL
                .iter()
                .find(|mark| mark.as_str() == name)
                .map(|mark| SpecMark::Extension(*mark))
        })
}

/// The recipe catalogue, each recipe with an example document.
#[must_use]
pub fn recipes() -> Vec<Value> {
    RECIPES.iter().map(recipe_entry).collect()
}

/// One recipe's catalogue entry.
#[must_use]
pub fn recipe_entry(recipe: &Recipe) -> Value {
    let inputs: Vec<Value> = recipe
        .inputs
        .iter()
        .map(|input| {
            json!({
                "flag": input.flag,
                "placeholder": input.placeholder,
                "help": input.help,
                "required": true,
            })
        })
        .collect();
    json!({
        "name": recipe.name,
        "summary": recipe.summary,
        "inputs": inputs,
        "example": example_for_recipe(recipe),
    })
}

/// One recipe by name.
///
/// # Errors
///
/// Returns a usage diagnostic listing every recipe when `name` is unknown.
pub fn recipe_by_name(name: &str) -> Result<&'static Recipe, Diagnostic> {
    crate::recipes::find(name).ok_or_else(|| {
        Diagnostic::usage(format!("unknown recipe `{name}`"))
            .hint("call list_recipes for the catalogue")
            .expected(RECIPES.iter().map(|recipe| recipe.name))
    })
}

/// Every transform in the dialect.
#[must_use]
pub fn transforms() -> Vec<Value> {
    TRANSFORM_CATALOGUE
        .iter()
        .map(|entry| {
            json!({
                "name": entry.name,
                "namespace": entry.namespace,
                "required": entry.required,
                "optional": entry.optional,
                "description": entry.description,
            })
        })
        .collect()
}

/// Every built-in theme.
#[must_use]
pub fn themes() -> Vec<Value> {
    ThemeName::ALL
        .iter()
        .map(|theme| json!({ "name": theme.as_str() }))
        .collect()
}

// Examples

fn numeric_fixture() -> Value {
    json!([
        {"x": 1.0, "y": 2.0, "z": 1.0, "g": "a", "label": "one"},
        {"x": 2.0, "y": 3.5, "z": 2.0, "g": "b", "label": "two"},
        {"x": 3.0, "y": 2.5, "z": 3.0, "g": "a", "label": "three"},
        {"x": 4.0, "y": 5.0, "z": 2.0, "g": "b", "label": "four"},
        {"x": 5.0, "y": 4.0, "z": 4.0, "g": "c", "label": "five"},
        {"x": 6.0, "y": 6.5, "z": 3.0, "g": "c", "label": "six"},
        {"x": 7.0, "y": 5.5, "z": 5.0, "g": "a", "label": "seven"},
        {"x": 8.0, "y": 7.0, "z": 4.0, "g": "b", "label": "eight"}
    ])
}

fn grid_fixture() -> Value {
    let mut rows = Vec::new();
    for x in 1..=4 {
        for y in 1..=4 {
            let xf = f64::from(x);
            let yf = f64::from(y);
            rows.push(json!({
                "x": xf,
                "y": yf,
                "z": xf * yf,
                "g": format!("g{}", (x + y) % 3),
                "label": format!("{x}x{y}"),
            }));
        }
    }
    Value::Array(rows)
}

fn categorical_fixture() -> Value {
    json!([
        {"g": "A", "v": 3.0, "w": 1.0, "label": "first"},
        {"g": "A", "v": 5.0, "w": 2.0, "label": "second"},
        {"g": "A", "v": 4.0, "w": 3.0, "label": "third"},
        {"g": "B", "v": 6.0, "w": 4.0, "label": "fourth"},
        {"g": "B", "v": 8.0, "w": 5.0, "label": "fifth"},
        {"g": "B", "v": 7.0, "w": 6.0, "label": "sixth"},
        {"g": "C", "v": 2.0, "w": 7.0, "label": "seventh"},
        {"g": "C", "v": 4.0, "w": 8.0, "label": "eighth"},
        {"g": "C", "v": 3.0, "w": 9.0, "label": "ninth"}
    ])
}

/// A minimal renderable document for one mark.
#[must_use]
pub fn example_for_mark(name: &str) -> Value {
    let (data, encoding, mut charton) = match name {
        "point" | "line" | "area" | "tick" => (
            numeric_fixture(),
            json!({"x": {"field": "x"}, "y": {"field": "y"}}),
            Value::Null,
        ),
        "bar" => (
            categorical_fixture(),
            json!({"x": {"field": "g"}, "y": {"field": "v", "aggregate": "sum"}}),
            Value::Null,
        ),
        "rule" | "boxplot" | "errorbar" | "violin" => (
            categorical_fixture(),
            json!({"x": {"field": "g"}, "y": {"field": "v"}}),
            Value::Null,
        ),
        "rect" => (
            categorical_fixture(),
            json!({"x": {"field": "g"}, "y": {"field": "label"}, "color": {"field": "v"}}),
            Value::Null,
        ),
        "text" => (
            categorical_fixture(),
            json!({"x": {"field": "g"}, "y": {"field": "v"}, "text": {"field": "label"}}),
            Value::Null,
        ),
        "path" => (
            numeric_fixture(),
            json!({"x": {"field": "x"}, "y": {"field": "y"}, "pathGroup": {"field": "g"}}),
            Value::Null,
        ),
        "polygon" => (
            grid_fixture(),
            json!({"x": {"field": "x"}, "y": {"field": "y"}, "pathGroup": {"field": "g"}}),
            Value::Null,
        ),
        "density" | "hist" => (numeric_fixture(), json!({"x": {"field": "x"}}), Value::Null),
        "density_2d" => (
            grid_fixture(),
            json!({"x": {"field": "x"}, "y": {"field": "y"}}),
            Value::Null,
        ),
        "contour" => (
            grid_fixture(),
            json!({"x": {"field": "x"}, "y": {"field": "y"}}),
            json!({"z": "z"}),
        ),
        _ => (
            numeric_fixture(),
            json!({"x": {"field": "x"}, "y": {"field": "y"}}),
            Value::Null,
        ),
    };

    let mut document = json!({
        "data": { "values": data },
        "encoding": encoding,
    });
    if MarkType::from_wire(name).is_some() {
        document["mark"] = json!(name);
    } else {
        if !charton.is_object() {
            charton = json!({});
        }
        charton["mark"] = json!(name);
        document["charton"] = charton;
    }
    document
}

/// The column mapping and example rows for one recipe.
struct RecipeExample {
    name: &'static str,
    rows: &'static str,
    columns: &'static [(&'static str, &'static str)],
}

const RECIPE_EXAMPLES: &[RecipeExample] = &[
    RecipeExample {
        name: "dumbbell",
        rows: r#"[{"country":"Belarus","y2011":6.17,"y2021":4.74},{"country":"Ireland","y2011":15.35,"y2021":6.63},{"country":"Moldova","y2011":6.68,"y2021":3.96}]"#,
        columns: &[
            ("category", "country"),
            ("start", "y2011"),
            ("end", "y2021"),
        ],
    },
    RecipeExample {
        name: "candlestick",
        rows: r#"[{"date":"2024-07-01","open":100,"high":104,"low":99,"close":102,"direction":"Up"},{"date":"2024-07-02","open":102,"high":105,"low":100,"close":101,"direction":"Down"},{"date":"2024-07-03","open":101,"high":104,"low":99,"close":104,"direction":"Up"},{"date":"2024-07-04","open":104,"high":107,"low":102,"close":103,"direction":"Down"}]"#,
        columns: &[
            ("date", "date"),
            ("low", "low"),
            ("high", "high"),
            ("open", "open"),
            ("close", "close"),
            ("color", "direction"),
        ],
    },
    RecipeExample {
        name: "range",
        rows: r#"[{"month":"Jan","low":-2,"high":3},{"month":"Feb","low":-1,"high":5},{"month":"Mar","low":2,"high":10},{"month":"Apr","low":6,"high":15}]"#,
        columns: &[("category", "month"), ("low", "low"), ("high", "high")],
    },
    RecipeExample {
        name: "lollipop",
        rows: r#"[{"language":"Python","share":28},{"language":"JavaScript","share":22},{"language":"Rust","share":12},{"language":"Go","share":8},{"language":"C++","share":7}]"#,
        columns: &[("category", "language"), ("value", "share")],
    },
    RecipeExample {
        name: "slope",
        rows: r#"[{"country":"Belarus","period":2011,"rate":6.17},{"country":"Belarus","period":2021,"rate":4.74},{"country":"Ireland","period":2011,"rate":15.35},{"country":"Ireland","period":2021,"rate":6.63},{"country":"Moldova","period":2011,"rate":6.68},{"country":"Moldova","period":2021,"rate":3.96},{"country":"Malta","period":2011,"rate":6.38},{"country":"Malta","period":2021,"rate":3.5}]"#,
        columns: &[("x", "period"), ("y", "rate"), ("series", "country")],
    },
    RecipeExample {
        name: "ecdf",
        rows: r#"[{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.4,"group":"setosa"},{"score":1.4,"group":"versicolor"},{"score":1.5,"group":"versicolor"},{"score":1.5,"group":"versicolor"},{"score":1.3,"group":"versicolor"},{"score":1.5,"group":"versicolor"},{"score":1.3,"group":"versicolor"},{"score":2.5,"group":"virginica"},{"score":1.9,"group":"virginica"},{"score":2.1,"group":"virginica"},{"score":1.8,"group":"virginica"},{"score":2.2,"group":"virginica"},{"score":2.1,"group":"virginica"}]"#,
        columns: &[("value", "score"), ("group", "group")],
    },
    RecipeExample {
        name: "bump",
        rows: r#"[{"year":2019,"country":"Argentina","value":10},{"year":2019,"country":"Brazil","value":12},{"year":2019,"country":"Chile","value":8},{"year":2019,"country":"Denmark","value":6},{"year":2019,"country":"Egypt","value":14},{"year":2020,"country":"Argentina","value":13},{"year":2020,"country":"Brazil","value":9},{"year":2020,"country":"Chile","value":7},{"year":2020,"country":"Denmark","value":11},{"year":2020,"country":"Egypt","value":6},{"year":2021,"country":"Argentina","value":7},{"year":2021,"country":"Brazil","value":11}]"#,
        columns: &[("x", "year"), ("y", "value"), ("series", "country")],
    },
    RecipeExample {
        name: "ridgeline",
        rows: r#"[{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.4,"group":"setosa"},{"score":0.3,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.1,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":1.4,"group":"versicolor"},{"score":1.5,"group":"versicolor"},{"score":1.5,"group":"versicolor"},{"score":1.3,"group":"versicolor"},{"score":1.5,"group":"versicolor"},{"score":1.3,"group":"versicolor"},{"score":1.6,"group":"versicolor"},{"score":1.0,"group":"versicolor"},{"score":1.3,"group":"versicolor"},{"score":1.4,"group":"versicolor"},{"score":1.0,"group":"versicolor"},{"score":1.5,"group":"versicolor"},{"score":2.5,"group":"virginica"},{"score":1.9,"group":"virginica"},{"score":2.1,"group":"virginica"},{"score":1.8,"group":"virginica"},{"score":2.2,"group":"virginica"},{"score":2.1,"group":"virginica"},{"score":1.7,"group":"virginica"},{"score":1.8,"group":"virginica"},{"score":1.8,"group":"virginica"},{"score":2.5,"group":"virginica"},{"score":2.0,"group":"virginica"},{"score":1.9,"group":"virginica"}]"#,
        columns: &[("value", "score"), ("category", "group")],
    },
    RecipeExample {
        name: "violin-box",
        rows: r#"[{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.4,"group":"setosa"},{"score":0.3,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.1,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":1.4,"group":"versicolor"},{"score":1.5,"group":"versicolor"},{"score":1.5,"group":"versicolor"},{"score":1.3,"group":"versicolor"},{"score":1.5,"group":"versicolor"},{"score":1.3,"group":"versicolor"},{"score":1.6,"group":"versicolor"},{"score":1.0,"group":"versicolor"},{"score":1.3,"group":"versicolor"},{"score":1.4,"group":"versicolor"},{"score":1.0,"group":"versicolor"},{"score":1.5,"group":"versicolor"},{"score":2.5,"group":"virginica"},{"score":1.9,"group":"virginica"},{"score":2.1,"group":"virginica"},{"score":1.8,"group":"virginica"},{"score":2.2,"group":"virginica"},{"score":2.1,"group":"virginica"},{"score":1.7,"group":"virginica"},{"score":1.8,"group":"virginica"},{"score":1.8,"group":"virginica"},{"score":2.5,"group":"virginica"},{"score":2.0,"group":"virginica"},{"score":1.9,"group":"virginica"}]"#,
        columns: &[("value", "score"), ("category", "group")],
    },
    RecipeExample {
        name: "raincloud",
        rows: r#"[{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.4,"group":"setosa"},{"score":0.3,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.1,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":0.2,"group":"setosa"},{"score":1.4,"group":"versicolor"},{"score":1.5,"group":"versicolor"},{"score":1.5,"group":"versicolor"},{"score":1.3,"group":"versicolor"},{"score":1.5,"group":"versicolor"},{"score":1.3,"group":"versicolor"},{"score":1.6,"group":"versicolor"},{"score":1.0,"group":"versicolor"},{"score":1.3,"group":"versicolor"},{"score":1.4,"group":"versicolor"},{"score":1.0,"group":"versicolor"},{"score":1.5,"group":"versicolor"},{"score":2.5,"group":"virginica"},{"score":1.9,"group":"virginica"},{"score":2.1,"group":"virginica"},{"score":1.8,"group":"virginica"},{"score":2.2,"group":"virginica"},{"score":2.1,"group":"virginica"},{"score":1.7,"group":"virginica"},{"score":1.8,"group":"virginica"},{"score":1.8,"group":"virginica"},{"score":2.5,"group":"virginica"},{"score":2.0,"group":"virginica"},{"score":1.9,"group":"virginica"}]"#,
        columns: &[("value", "score"), ("category", "group")],
    },
];

/// The example document for one recipe.
#[must_use]
pub fn example_for_recipe(recipe: &Recipe) -> Value {
    let Some(example) = RECIPE_EXAMPLES
        .iter()
        .find(|entry| entry.name == recipe.name)
    else {
        return Value::Null;
    };
    let rows: Value = serde_json::from_str(example.rows).expect("a recipe example is valid JSON");
    let columns: BTreeMap<&'static str, String> = example
        .columns
        .iter()
        .map(|(flag, column)| {
            let placeholder = recipe
                .inputs
                .iter()
                .find(|input| input.flag == *flag)
                .map_or(*flag, |input| input.placeholder);
            (placeholder, (*column).to_owned())
        })
        .collect();
    crate::recipes::expand(recipe, &columns, json!({ "values": rows })).unwrap_or(Value::Null)
}
