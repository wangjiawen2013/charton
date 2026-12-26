//! `charton schema`: print or save the JSON Schema envelope.

use charton_cli::diag::Failure;
use charton_cli::schema_tier::{self, Tier};

use crate::cli::SchemaArgs;
use crate::output;

/// Run `charton schema`.
///
/// # Errors
///
/// Fails on an unknown mark or tier (exit 2), when the output file exists
/// without `--force`, or cannot be written.
pub fn run(args: SchemaArgs) -> Result<(), Failure> {
    let tier = match args.tier.as_deref() {
        None | Some("full") => Tier::Full,
        Some(text) => Tier::parse(text)?,
    };
    let mut value = schema_tier::get_schema(tier, args.mark.as_deref())?;
    if args.json
        && let Some(object) = value.as_object_mut()
    {
        object.insert("ok".to_owned(), serde_json::Value::Bool(true));
    }
    let mut text = serde_json::to_string_pretty(&value)
        .map_err(|error| Failure::render(format!("cannot serialise the schema: {error}")))?;
    text.push('\n');
    output::write_text(&text, args.output.as_deref(), args.force)
}
