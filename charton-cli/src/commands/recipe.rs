//! `charton recipe <name>` and `charton recipe list`.
//!
//! Expands a recipe template with the supplied columns and renders it through
//! the shared command path.

use std::path::Path;

use charton::spec::from_value;

use crate::cli::RecipeArgs;
use crate::commands::{self, Delivery};
use crate::errors::CliError;
use crate::input;
use crate::output;

/// Run one recipe.
///
/// # Errors
///
/// Fails on unreadable data (exit 3), a document that does not validate (exit 4),
/// or a failed render (exit 5).
pub fn run(args: RecipeArgs) -> Result<(), CliError> {
    let stdout_reserved = args.emit_spec() == Some(Path::new("-"));
    let delivery = Delivery::from_args(args.delivery(), stdout_reserved)?;

    let loaded = input::load(args.input())?;
    let data = serde_json::to_value(&loaded.data)
        .map_err(|error| CliError::render(format!("cannot write the data block: {error}")))?;

    let document = charton_cli::recipes::expand(args.recipe(), args.columns(), data).map_err(
        |placeholder| CliError::usage(format!("the recipe needs the column `{placeholder}`")),
    )?;
    let spec = from_value(&document).map_err(|errors| CliError::spec(errors, false))?;

    commands::finish(
        &spec,
        loaded.dataset,
        &delivery,
        args.emit_spec(),
        args.delivery().force,
    )
}

/// Print the catalogue: every recipe, and the columns it reads.
///
/// # Errors
///
/// Fails when stdout cannot be written.
pub fn list() -> Result<(), CliError> {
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
