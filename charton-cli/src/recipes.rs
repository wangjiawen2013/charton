//! Named chart recipes.
//!
//! A recipe is a JSON document template plus the input columns it needs.
//! Expanding a recipe fills the placeholders and produces a normal chart
//! document, validated and rendered by the shared path.

use std::collections::BTreeMap;

/// One column a recipe needs, and the flag that names it.
#[derive(Debug, Clone, Copy)]
pub struct Input {
    /// The long flag, without `--`.
    pub flag: &'static str,
    /// The placeholder in the template, without braces.
    pub placeholder: &'static str,
    /// One line of help.
    pub help: &'static str,
}

impl Input {
    /// A required column.
    #[must_use]
    pub const fn new(flag: &'static str, placeholder: &'static str, help: &'static str) -> Self {
        Self {
            flag,
            placeholder,
            help,
        }
    }
}

/// A named chart, as a document template.
#[derive(Debug, Clone, Copy)]
pub struct Recipe {
    /// The name after `charton recipe`.
    pub name: &'static str,
    /// What it draws, in one sentence.
    pub summary: &'static str,
    /// The columns it needs.
    pub inputs: &'static [Input],
    /// The document, as JSON, with `{{placeholder}}` strings for the columns.
    ///
    /// It is a *fragment*: `data` is filled from the input, and the rest is the
    /// document the flags would have produced if the chart had a name.
    pub template: &'static str,
}

/// Every recipe, in the order `charton recipe list` prints them.
pub const RECIPES: &[Recipe] = &[
    Recipe {
        name: "dumbbell",
        summary: "A rule from one value to another, with a dot at each end.",
        inputs: &[
            Input::new("category", "category", "The categorical column"),
            Input::new("start", "start", "The column the rule starts at"),
            Input::new("end", "end", "The column the rule ends at"),
        ],
        template: r#"{
            "encoding": { "x": { "field": "{{category}}" } },
            "charton": { "flip": true },
            "layer": [
                { "mark": "rule",
                  "encoding": { "y": { "field": "{{start}}" },
                                "y2": { "field": "{{end}}" } } },
                { "mark": "point", "encoding": { "y": { "field": "{{start}}" } } },
                { "mark": "point", "encoding": { "y": { "field": "{{end}}" } } }
            ]
        }"#,
    },
    Recipe {
        name: "candlestick",
        summary: "A low-high wick under a floating open-close body.",
        inputs: &[
            Input::new("date", "date", "The time axis"),
            Input::new("low", "low", "The lowest price"),
            Input::new("high", "high", "The highest price"),
            Input::new("open", "open", "The opening price"),
            Input::new("close", "close", "The closing price"),
            Input::new("color", "color", "The column that says up or down"),
        ],
        template: r#"{
            "encoding": {
                "x": { "field": "{{date}}" },
                "color": { "field": "{{color}}" }
            },
            "layer": [
                { "mark": "rule",
                  "encoding": { "y": { "field": "{{low}}" },
                                "y2": { "field": "{{high}}" } } },
                { "mark": "bar",
                  "encoding": { "y": { "field": "{{open}}" },
                                "y2": { "field": "{{close}}" } } }
            ]
        }"#,
    },
    Recipe {
        name: "range",
        summary: "One horizontal rule per category, from low to high.",
        inputs: &[
            Input::new("category", "category", "The categorical column"),
            Input::new("low", "low", "The lower bound"),
            Input::new("high", "high", "The upper bound"),
        ],
        template: r#"{
            "charton": { "flip": true },
            "mark": "rule",
            "encoding": {
                "x": { "field": "{{category}}" },
                "y": { "field": "{{low}}" },
                "y2": { "field": "{{high}}" }
            }
        }"#,
    },
    Recipe {
        name: "lollipop",
        summary: "A stem from zero to each value, with a dot at the end.",
        inputs: &[
            Input::new("category", "category", "The categorical column"),
            Input::new("value", "value", "The value column"),
        ],
        template: r#"{
            "encoding": { "x": { "field": "{{category}}" } },
            "charton": { "flip": true },
            "layer": [
                { "mark": "rule", "encoding": { "y": { "field": "{{value}}" } } },
                { "mark": "point", "encoding": { "y": { "field": "{{value}}" } } }
            ]
        }"#,
    },
    Recipe {
        name: "slope",
        summary: "A line through two periods, with a dot at each end.",
        inputs: &[
            Input::new("x", "x", "The period column"),
            Input::new("y", "y", "The value column"),
            Input::new("series", "series", "The column that names each line"),
        ],
        template: r#"{
            "encoding": {
                "x": { "field": "{{x}}" },
                "y": { "field": "{{y}}" },
                "color": { "field": "{{series}}" }
            },
            "layer": [ { "mark": "line" }, { "mark": "point" } ]
        }"#,
    },
    Recipe {
        name: "ecdf",
        summary: "The empirical distribution of a value, as a step line.",
        inputs: &[
            Input::new("value", "value", "The measurement"),
            Input::new("group", "group", "The column that names each curve"),
        ],
        template: r#"{
            "transform": [
                { "window": [ { "op": "cume_dist", "field": "{{value}}", "as": "ecdf" } ],
                  "groupby": [ "{{group}}" ] }
            ],
            "mark": { "type": "line", "interpolate": "step" },
            "encoding": {
                "x": { "field": "{{value}}" },
                "y": { "field": "ecdf" },
                "color": { "field": "{{group}}" }
            }
        }"#,
    },
    Recipe {
        name: "bump",
        summary: "Each series' rank over time, drawn as a line with its points.",
        inputs: &[
            Input::new("x", "x", "The period column"),
            Input::new("y", "y", "The value the rank is computed from"),
            Input::new("series", "series", "The column that names each series"),
        ],
        template: r#"{
            "transform": [
                { "window": [ { "op": "rank", "field": "{{y}}", "as": "rank" } ],
                  "groupby": [ "{{x}}" ] }
            ],
            "encoding": {
                "x": { "field": "{{x}}" },
                "y": { "field": "rank" },
                "color": { "field": "{{series}}" }
            },
            "layer": [ { "mark": "line" }, { "mark": "point" } ]
        }"#,
    },
    Recipe {
        name: "ridgeline",
        summary: "A density per category, half a violin, overlapping upward.",
        inputs: &[
            Input::new("value", "value", "The measurement to estimate"),
            Input::new("category", "category", "The category each curve sits on"),
        ],
        template: r#"{
            "transform": [
                { "op": "density", "field": "{{value}}", "as": ["value", "density"],
                  "group-by": ["{{category}}"] },
                { "op": "band", "value": "value", "width": "density",
                  "center": "{{category}}", "side": "right", "scale": "per-group",
                  "overlap": 2.5, "band-width": 1.0,
                  "as": ["x", "y", "path_group"] }
            ],
            "charton": { "mark": "polygon", "flip": true },
            "encoding": {
                "x": { "field": "x", "charton": { "categoryField": "{{category}}" } },
                "y": { "field": "y" },
                "pathGroup": { "field": "path_group" },
                "color": { "field": "{{category}}" }
            }
        }"#,
    },
    Recipe {
        name: "violin-box",
        summary: "A violin outline with its inter-quartile box inside.",
        inputs: &[
            Input::new("value", "value", "The measurement"),
            Input::new("category", "category", "The category each violin sits on"),
        ],
        template: r#"{
            "encoding": { "x": { "field": "{{category}}" } },
            "layer": [
                { "charton": { "mark": "violin" },
                  "encoding": { "y": { "field": "{{value}}" } } },
                { "charton": { "mark": "polygon" },
                  "transform": [ { "op": "quantile-box", "value": "{{value}}",
                                   "category": "{{category}}",
                                   "as": ["qx", "qy", "qpg"] } ],
                  "encoding": {
                      "x": { "field": "qx",
                             "charton": { "categoryField": "{{category}}" } },
                      "y": { "field": "qy" },
                      "pathGroup": { "field": "qpg" }
                  } }
            ]
        }"#,
    },
    Recipe {
        name: "raincloud",
        summary: "A violin, its box, and the raw observations beside it.",
        inputs: &[
            Input::new("value", "value", "The measurement"),
            Input::new("category", "category", "The category each cloud sits on"),
        ],
        template: r#"{
            "encoding": { "x": { "field": "{{category}}" } },
            "layer": [
                { "charton": { "mark": "violin" },
                  "encoding": { "y": { "field": "{{value}}" } } },
                { "charton": { "mark": "polygon" },
                  "transform": [ { "op": "quantile-box", "value": "{{value}}",
                                   "category": "{{category}}",
                                   "as": ["qx", "qy", "qpg"] } ],
                  "encoding": {
                      "x": { "field": "qx",
                             "charton": { "categoryField": "{{category}}" } },
                      "y": { "field": "qy" },
                      "pathGroup": { "field": "qpg" }
                  } },
                { "mark": "point",
                  "encoding": { "y": { "field": "{{value}}" } },
                  "charton": { "params": { "layout": "jitter" } } }
            ]
        }"#,
    },
];

/// The recipe called `name`, if there is one.
#[must_use]
pub fn find(name: &str) -> Option<&'static Recipe> {
    RECIPES.iter().find(|recipe| recipe.name == name)
}

/// Expand a recipe into the document it describes.
///
/// `columns` is keyed by placeholder (not by flag). `data` is the document's
/// data block.
///
/// # Errors
///
/// Returns an error naming a missing column placeholder.
pub fn expand(
    recipe: &Recipe,
    columns: &BTreeMap<&'static str, String>,
    data: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let mut document: serde_json::Value =
        serde_json::from_str(recipe.template).expect("a recipe template is valid JSON");

    if let Some(object) = document.as_object_mut() {
        object.insert("data".to_owned(), data);
    }
    fill(&mut document, columns)?;
    Ok(document)
}

fn fill(
    node: &mut serde_json::Value,
    columns: &BTreeMap<&'static str, String>,
) -> Result<(), String> {
    match node {
        serde_json::Value::String(text) => {
            if let Some(placeholder) = text.strip_prefix("{{").and_then(|t| t.strip_suffix("}}")) {
                let Some(value) = columns.get(placeholder) else {
                    return Err(placeholder.to_owned());
                };
                *text = value.clone();
            }
            Ok(())
        }
        serde_json::Value::Array(items) => {
            for item in items {
                fill(item, columns)?;
            }
            Ok(())
        }
        serde_json::Value::Object(object) => {
            for value in object.values_mut() {
                fill(value, columns)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_templates_are_json() {
        let mut seen = std::collections::BTreeSet::new();
        for recipe in RECIPES {
            assert!(seen.insert(recipe.name), "`{}` appears twice", recipe.name);
            assert_eq!(find(recipe.name).map(|found| found.name), Some(recipe.name));
            assert!(!recipe.summary.is_empty());
            assert!(!recipe.inputs.is_empty());
            serde_json::from_str::<serde_json::Value>(recipe.template)
                .unwrap_or_else(|error| panic!("`{}` is not JSON: {error}", recipe.name));
        }
    }

    /// Every placeholder a template uses is a column the recipe declares, and
    /// every declared column is used — a typo in either direction would ship a
    /// recipe that cannot be filled.
    #[test]
    fn placeholders_and_inputs_agree() {
        for recipe in RECIPES {
            let mut used = Vec::new();
            collect(recipe.template, &mut used);
            for placeholder in &used {
                assert!(
                    recipe
                        .inputs
                        .iter()
                        .any(|input| input.placeholder == placeholder.as_str()),
                    "`{}` uses {{{{{placeholder}}}}}, which it does not declare",
                    recipe.name
                );
            }
            for input in recipe.inputs {
                assert!(
                    used.iter().any(|name| name == input.placeholder),
                    "`{}` declares `{}` but never uses it",
                    recipe.name,
                    input.placeholder
                );
            }
        }
    }

    /// Every recipe template expands to a document the schema accepts.
    #[test]
    fn every_recipe_expands_to_a_valid_document() {
        for recipe in RECIPES {
            let columns: BTreeMap<&'static str, String> = recipe
                .inputs
                .iter()
                .map(|input| (input.placeholder, format!("col_{}", input.placeholder)))
                .collect();
            let document =
                expand(recipe, &columns, serde_json::json!({ "url": "data.csv" })).expect(
                    "a template only uses placeholders it declares",
                );
            if let Err(errors) = charton::spec::from_value(&document) {
                panic!(
                    "recipe `{}` expanded to an invalid document: {:?}",
                    recipe.name, errors
                );
            }
        }
    }

    fn collect(text: &str, used: &mut Vec<String>) {
        let value: serde_json::Value = serde_json::from_str(text).expect("JSON");
        walk(&value, used);
    }

    fn walk(node: &serde_json::Value, used: &mut Vec<String>) {
        match node {
            serde_json::Value::String(text) => {
                if let Some(name) = text.strip_prefix("{{").and_then(|t| t.strip_suffix("}}")) {
                    used.push(name.to_owned());
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    walk(item, used);
                }
            }
            serde_json::Value::Object(object) => {
                for value in object.values() {
                    walk(value, used);
                }
            }
            _ => {}
        }
    }
}
