//! Catalogue examples validate and render; schema tiers wrap the main crate's
//! views.

use charton::spec::{from_value, inline_dataset_of, validate_with_data};
use charton::terminal::Presentation;
use charton_cli::catalog;
use charton_cli::render;
use charton_cli::schema_tier::{self, Tier};
use serde_json::Value;

fn render_check(label: &str, document: &Value, problems: &mut Vec<String>) {
    let spec = match from_value(document) {
        Ok(spec) => spec,
        Err(errors) => {
            problems.push(format!(
                "{label}: parse failed: {}",
                serde_json::to_string(&errors).unwrap_or_default()
            ));
            return;
        }
    };
    let dataset = match inline_dataset_of(&spec) {
        Ok(Some(dataset)) => dataset,
        Ok(None) => {
            problems.push(format!("{label}: example has no inline data"));
            return;
        }
        Err(error) => {
            problems.push(format!("{label}: inline data failed: {error}"));
            return;
        }
    };
    let errors = validate_with_data(&spec, &dataset);
    if !errors.is_empty() {
        problems.push(format!(
            "{label}: validation failed: {}",
            serde_json::to_string(&errors).unwrap_or_default()
        ));
        return;
    }
    match render::build_chart(
        &spec,
        dataset,
        &Presentation::default(),
        charton::terminal::theme_mode_from_environment(),
    ) {
        Ok(chart) => match chart.to_svg() {
            Ok(svg) => {
                if svg.contains("href=\"http") || svg.contains("xlink:href") {
                    problems.push(format!("{label}: rendered SVG carries an external link"));
                }
            }
            Err(error) => problems.push(format!("{label}: SVG failed: {error}")),
        },
        Err(error) => problems.push(format!("{label}: build failed: {error:?}")),
    }
}

#[test]
fn every_mark_example_validates_and_renders() {
    let mut problems = Vec::new();
    for mark in catalog::marks() {
        let name = mark["name"].as_str().expect("name");
        render_check(&format!("mark {name}"), &mark["example"], &mut problems);
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_recipe_example_validates_and_renders() {
    let mut problems = Vec::new();
    for recipe in catalog::recipes() {
        let name = recipe["name"].as_str().expect("name");
        render_check(&format!("recipe {name}"), &recipe["example"], &mut problems);
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_recipe_has_an_example() {
    for recipe in catalog::recipes() {
        assert!(
            recipe["example"].is_object(),
            "recipe {} has no example",
            recipe["name"]
        );
    }
}

#[test]
fn mark_catalogue_matches_the_dialect() {
    let marks = catalog::marks();
    assert_eq!(marks.len(), 17);
    for mark in &marks {
        assert_eq!(mark["supported"], true, "{mark}");
        assert!(mark["required"].is_array());
        assert!(mark["params"].is_array());
        assert!(mark["example"].is_object());
    }
}

#[test]
fn core_schema_is_a_small_view_of_full() {
    let core = schema_tier::schema_value(Tier::Core);
    let full = schema_tier::schema_value(Tier::Full);
    assert_eq!(core, charton::spec::schema_core());
    assert_eq!(full, charton::spec::schema());

    let compact_core = serde_json::to_string(&core).expect("serialise").len();
    let compact_full = serde_json::to_string(&full).expect("serialise").len();
    assert!(
        compact_core <= 20 * 1024,
        "core schema is {compact_core} bytes; budget is 20 KiB"
    );
    assert!(
        compact_core * 3 < compact_full,
        "core ({compact_core}) should be much smaller than full ({compact_full})"
    );
}

#[test]
fn get_schema_attaches_mark_focus() {
    let value = schema_tier::get_schema(Tier::Core, Some("line")).expect("line exists");
    assert_eq!(value["tier"], "core");
    assert_eq!(value["mark"]["name"], "line");
    assert_eq!(value["mark"]["required"], serde_json::json!(["x", "y"]));
    let examples = value["examples"].as_array().expect("examples");
    assert_eq!(examples.len(), 1);
    let mut problems = Vec::new();
    render_check("get_schema(line)", &examples[0], &mut problems);
    assert!(problems.is_empty(), "{}", problems.join("\n"));

    assert!(schema_tier::get_schema(Tier::Core, Some("nope")).is_err());
}
