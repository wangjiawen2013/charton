//! Table profiling: columns, sample rows and channel recommendations.

use charton::core::data::{Dataset, SemanticType};
use serde_json::{Value, json};

/// The largest number of sample rows a caller may ask for.
pub const MAX_SAMPLE_ROWS: usize = 50;
/// Distinct values listed per column before truncation.
pub const MAX_VALUES: usize = 20;

/// Profile a dataset: columns, a sample, and column recommendations.
#[must_use]
pub fn profile(dataset: &Dataset, sample_rows: usize) -> Value {
    let rows = dataset.height();
    let names = dataset.get_column_names();
    let sample_rows = sample_rows.min(MAX_SAMPLE_ROWS);

    let mut columns = Vec::with_capacity(names.len());
    for name in &names {
        let Ok(column) = dataset.column(name) else {
            continue;
        };
        let missing = (0..rows).filter(|&row| column.is_null(row)).count();
        let distinct = column.n_unique();
        let mut entry = json!({
            "name": name,
            "type": semantic_name(column.semantic_type()),
            "missing": missing,
            "distinct": distinct,
        });
        match column.semantic_type() {
            SemanticType::Continuous if missing < rows => {
                let (min, max) = column.min_max();
                entry["min"] = json!(min);
                entry["max"] = json!(max);
            }
            _ => {
                let mut values = column.unique_values();
                values.truncate(MAX_VALUES);
                entry["values"] = json!(values);
            }
        }
        columns.push(entry);
    }

    let sample: Vec<Value> = (0..rows.min(sample_rows))
        .map(|row| {
            let mut object = serde_json::Map::new();
            for name in &names {
                let cell = if dataset.is_null(name, row) {
                    Value::Null
                } else {
                    let value = dataset.get(name, row);
                    match value.to_f64() {
                        Some(number) => json!(number),
                        None => json!(value.to_string().unwrap_or_default()),
                    }
                };
                object.insert(name.clone(), cell);
            }
            Value::Object(object)
        })
        .collect();

    let recommendations = recommendations(dataset, &names, rows);

    json!({
        "rows": rows,
        "columns": columns,
        "sample": sample,
        "recommendations": recommendations,
    })
}

fn semantic_name(semantic: SemanticType) -> &'static str {
    match semantic {
        SemanticType::Continuous => "continuous",
        SemanticType::Discrete => "categorical",
        SemanticType::Temporal => "temporal",
    }
}

/// Channel recommendations from semantic type, cardinality and missing count.
fn recommendations(dataset: &Dataset, names: &[String], rows: usize) -> Value {
    struct Column<'a> {
        name: &'a str,
        semantic: SemanticType,
        distinct: usize,
        missing: usize,
    }

    let columns: Vec<Column<'_>> = names
        .iter()
        .filter_map(|name| {
            let column = dataset.column(name).ok()?;
            let missing = (0..rows).filter(|&row| column.is_null(row)).count();
            Some(Column {
                name,
                semantic: column.semantic_type(),
                distinct: column.n_unique(),
                missing,
            })
        })
        .collect();
    let usable = |column: &Column<'_>| rows > 0 && column.missing * 2 < rows;

    let mut x: Vec<&Column<'_>> = columns
        .iter()
        .filter(|column| {
            usable(column)
                && column.distinct >= 2
                && match column.semantic {
                    SemanticType::Temporal => true,
                    SemanticType::Continuous => true,
                    SemanticType::Discrete => column.distinct <= 50,
                }
        })
        .collect();
    x.sort_by_key(|column| {
        (
            match column.semantic {
                SemanticType::Temporal => 0,
                SemanticType::Discrete => 1,
                SemanticType::Continuous => 2,
            },
            std::cmp::Reverse(column.distinct),
            column.name,
        )
    });
    let x_names: Vec<&str> = x.iter().take(3).map(|column| column.name).collect();

    let mut y: Vec<&Column<'_>> = columns
        .iter()
        .filter(|column| {
            usable(column) && column.semantic == SemanticType::Continuous && column.distinct >= 2
        })
        .collect();
    y.sort_by_key(|column| (column.distinct, column.name));
    let y_names: Vec<&str> = y.iter().take(3).map(|column| column.name).collect();

    let mut color: Vec<&Column<'_>> = columns
        .iter()
        .filter(|column| {
            usable(column)
                && column.distinct >= 2
                && match column.semantic {
                    SemanticType::Discrete => column.distinct <= 20,
                    SemanticType::Temporal => column.distinct <= 12,
                    SemanticType::Continuous => false,
                }
        })
        .collect();
    color.sort_by_key(|column| {
        (
            if column.distinct <= 12 { 0 } else { 1 },
            column.distinct,
            column.name,
        )
    });
    let color_names: Vec<&str> = color.iter().take(3).map(|column| column.name).collect();

    let mut facet: Vec<&Column<'_>> = columns
        .iter()
        .filter(|column| {
            usable(column)
                && (2..=12).contains(&column.distinct)
                && column.semantic != SemanticType::Continuous
                && !x_names.contains(&column.name)
        })
        .collect();
    facet.sort_by_key(|column| (column.distinct, column.name));
    let facet_names: Vec<&str> = facet.iter().take(2).map(|column| column.name).collect();

    json!({
        "x": x_names,
        "y": y_names,
        "color": color_names,
        "facet": facet_names,
    })
}
