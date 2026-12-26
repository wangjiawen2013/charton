//! The published schema and its compact `core` view.
//!
//! `schema_core()` is derived from `schema()`: it may list fewer fields, but
//! every path it lists must exist in the full schema, it must carry no dangling
//! references, and it must stay small enough for an agent's tool context.

use charton::spec::{MarkType, schema, schema_core};
use serde_json::Value;

fn deref<'a>(root: &'a Value, mut value: &'a Value) -> &'a Value {
    while let Some(reference) = value.get("$ref").and_then(Value::as_str) {
        let name = reference.rsplit('/').next().unwrap_or("");
        match root.get("$defs").and_then(|defs| defs.get(name)) {
            Some(target) => value = target,
            None => break,
        }
    }
    value
}

fn object_branch<'a>(root: &'a Value, value: &'a Value) -> Option<&'a Value> {
    let value = deref(root, value);
    if value.get("properties").is_some() {
        return Some(value);
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(branches) = value.get(key).and_then(Value::as_array) {
            for branch in branches {
                if branch.is_object()
                    && branch.get("type") != Some(&Value::String("null".to_owned()))
                {
                    let branch = deref(root, branch);
                    if branch.get("properties").is_some() {
                        return Some(branch);
                    }
                }
            }
        }
    }
    None
}

fn check_paths(core: &Value, full: &Value, root: &Value, path: &str, problems: &mut Vec<String>) {
    let core = deref(root, core);
    let Some(core_object) = core.as_object() else {
        return;
    };
    if let Some(properties) = core_object.get("properties").and_then(Value::as_object) {
        let full = object_branch(root, full).unwrap_or(full);
        let full_properties = full.get("properties").and_then(Value::as_object);
        for (name, child) in properties {
            let child_path = format!("{path}/{name}");
            let Some(full_child) = full_properties.and_then(|map| map.get(name)) else {
                problems.push(format!("core path {child_path} is missing from full"));
                continue;
            };
            check_paths(child, full_child, root, &child_path, problems);
        }
    }
    if let Some(any_of) = core_object.get("anyOf").and_then(Value::as_array) {
        for branch in any_of {
            if branch.get("properties").is_some() {
                check_paths(branch, full, root, path, problems);
            }
        }
    }
    if let Some(items) = core_object.get("items")
        && let Some(full_items) = full.get("items")
        && items.is_object()
        && full_items.is_object()
    {
        check_paths(items, full_items, root, &format!("{path}/*"), problems);
    }
}

#[test]
fn core_lists_the_spine_a_chart_needs() {
    let core = schema_core();
    let properties = core["properties"].as_object().expect("core properties");
    for key in [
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
    ] {
        assert!(properties.contains_key(key), "core misses `{key}`");
    }
    assert_eq!(core["additionalProperties"], true);
    assert_eq!(core["$id"], schema()["$id"]);

    // `mark` keeps every Vega-Lite mark name as an enum member somewhere in
    // its union, and Channel fields keep `field` required.
    let mark_text = serde_json::to_string(&core["properties"]["mark"]).expect("json");
    for mark in MarkType::ALL {
        assert!(
            mark_text.contains(&format!("\"{}\"", mark.as_str())),
            "core mark union misses `{}`",
            mark.as_str()
        );
    }
    let charton_text = serde_json::to_string(&core["properties"]["charton"]).expect("json");
    for choice in ["cartesian", "polar", "geo"] {
        assert!(
            charton_text.contains(&format!("\"{choice}\"")),
            "core charton union misses coord `{choice}`"
        );
    }
    let x = &core["properties"]["encoding"]["properties"]["x"];
    let x_text = serde_json::to_string(x).expect("json");
    assert!(
        x_text.contains("\"field\""),
        "core encoding channel misses `field`: {x_text}"
    );
}

#[test]
fn core_has_no_references_and_every_path_exists_in_full() {
    let core = schema_core();
    let full = schema();
    let text = serde_json::to_string(&core).expect("json");
    assert!(
        !text.contains("\"$ref\""),
        "core must inline its references"
    );

    let mut problems = Vec::new();
    check_paths(&core, &full, &full, "", &mut problems);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn core_stays_within_the_agent_budget() {
    let compact = serde_json::to_string(&schema_core()).expect("json").len();
    let full = serde_json::to_string(&schema()).expect("json").len();
    assert!(
        compact <= 20 * 1024,
        "core schema is {compact} bytes; the budget is 20 KiB"
    );
    assert!(
        compact * 3 < full,
        "core ({compact}) should be much smaller than full ({full})"
    );
}

#[test]
fn mark_notes_explain_the_validator_relaxations() {
    let bar = charton::spec::mark_note(charton::spec::SpecMark::Vega(MarkType::Bar));
    assert!(bar.contains("pie"), "{bar}");
    let polygon = charton::spec::mark_note(charton::spec::SpecMark::Extension(
        charton::spec::ExtensionMark::Polygon,
    ));
    assert!(polygon.contains("GeoJSON"), "{polygon}");
    let contour = charton::spec::mark_note(charton::spec::SpecMark::Extension(
        charton::spec::ExtensionMark::Contour,
    ));
    assert!(contour.contains("charton.z"), "{contour}");
    let line = charton::spec::mark_note(charton::spec::SpecMark::Vega(MarkType::Line));
    assert!(line.is_empty(), "line needs no note, got: {line}");
}
