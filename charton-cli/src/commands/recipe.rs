//! `charton recipe <name>` and `charton recipe list`.

use std::path::Path;

use charton_cli::compile;
use charton_cli::diag::Failure;
use charton_cli::load;

use crate::cli::RecipeArgs;
use crate::commands::{self, Delivery};
use crate::output;

/// Run one recipe.
///
/// # Errors
///
/// Fails on unreadable data (exit 3), a document that does not validate (exit 4),
/// or a failed render (exit 5).
pub fn run(args: RecipeArgs) -> Result<(), Failure> {
    let stdout_reserved = args.emit_spec() == Some(Path::new("-"));
    let delivery = Delivery::from_args(args.delivery(), stdout_reserved)?;

    let loaded = load::load(args.input())?;
    let spec = compile::recipe_spec(args.recipe(), args.columns(), loaded.data)?;

    commands::finish(&spec, loaded.dataset, &delivery, args.emit_spec())
}

/// Print the catalogue: every recipe, and the columns it reads.
///
/// # Errors
///
/// Fails when stdout cannot be written.
pub fn list(json: bool) -> Result<(), Failure> {
    if json {
        let value = serde_json::json!({
            "ok": true,
            "recipes": charton_cli::catalog::recipes(),
        });
        let text = serde_json::to_string_pretty(&value)
            .map_err(|error| Failure::render(format!("cannot serialise the catalogue: {error}")))?;
        return output::write_stdout(format!("{text}\n").as_bytes());
    }
    let mut text = String::new();
    for recipe in charton_cli::recipes::RECIPES {
        text.push_str(&format!("{}\n  {}\n", recipe.name, recipe.summary));
        for input in recipe.inputs {
            text.push_str(&format!("    --{:<10} {}\n", input.flag, input.help));
        }
    }
    text.push_str(
        "\n`charton recipe <name> <INPUT> --<column> …` draws one; \
         `--emit-spec` prints the document it expands to.\n",
    );
    output::write_stdout(text.as_bytes())
}
