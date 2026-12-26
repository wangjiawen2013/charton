//! `charton describe`: profile a table — the same implementation the MCP
//! `describe_data` tool uses.

use charton_cli::describe;
use charton_cli::diag::Failure;
use charton_cli::load;

use crate::cli::DescribeArgs;
use crate::output;

/// Run `charton describe`.
///
/// # Errors
///
/// Fails on unreadable data (exit 3) or a bad sample count (exit 2).
pub fn run(args: DescribeArgs) -> Result<(), Failure> {
    let loaded = load::load(Some(&args.data))?;
    let profile = describe::profile(&loaded.dataset, args.sample_rows.unwrap_or(5));

    if args.json {
        let mut value = profile;
        if let Some(object) = value.as_object_mut() {
            object.insert("ok".to_owned(), serde_json::Value::Bool(true));
        }
        let text = serde_json::to_string_pretty(&value)
            .map_err(|error| Failure::render(format!("cannot serialise the profile: {error}")))?;
        return output::write_stdout(format!("{text}\n").as_bytes());
    }

    let rows = profile["rows"].as_u64().unwrap_or(0);
    let columns = profile["columns"].as_array().cloned().unwrap_or_default();
    let mut text = format!("{rows} rows, {} columns\n", columns.len());
    for column in &columns {
        let name = column["name"].as_str().unwrap_or("");
        let kind = column["type"].as_str().unwrap_or("");
        let missing = column["missing"].as_u64().unwrap_or(0);
        let distinct = column["distinct"].as_u64().unwrap_or(0);
        text.push_str(&format!(
            "  {name:<16} {kind:<11} {distinct} distinct, {missing} missing\n"
        ));
    }
    if let Some(recommendations) = profile["recommendations"].as_object() {
        text.push_str("recommended:\n");
        for (channel, names) in recommendations {
            let names: Vec<&str> = names
                .as_array()
                .map(|items| items.iter().filter_map(|item| item.as_str()).collect())
                .unwrap_or_default();
            if !names.is_empty() {
                text.push_str(&format!("  {channel:<6} {}\n", names.join(", ")));
            }
        }
    }
    output::write_stdout(text.as_bytes())
}
