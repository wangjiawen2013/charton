//! `charton render`: load a chart document, resolve its data and render it.

use charton::spec::from_json;

use crate::cli::RenderArgs;
use crate::commands;
use crate::errors::CliError;
use crate::input;

/// Run `charton render`.
///
/// # Errors
///
/// Fails on unreadable input (exit 3), an invalid spec (exit 4), a bad output
/// combination (exit 2), or a failed render (exit 5).
pub fn run(args: RenderArgs) -> Result<(), CliError> {
    let delivery = commands::Delivery::from_args(&args.delivery, false)?;

    let text = input::read_document(&args.spec)?;
    let spec = from_json(&text).map_err(|errors| CliError::spec(errors, false))?;
    let data = input::dataset_for(&spec, &args.spec)?;

    commands::finish(&spec, data, &delivery, None, args.delivery.force)
}
