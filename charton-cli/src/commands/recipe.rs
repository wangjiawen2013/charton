//! `charton recipe <name>` — a named chart, expanded into a document.
//!
//! A recipe is a document template ([`charton_cli::recipes`]), so this module
//! does three things and nothing else: read the rows, fill the template's
//! placeholders from the flags, and hand the document to the shared build path.
//! There is no rendering code here, which is why a new recipe is a row in a table.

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
