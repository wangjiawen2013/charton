//! `charton render`: load a chart document, resolve its data and render it.

use charton::spec::from_json;
use charton_cli::diag::Failure;
use charton_cli::load;

use crate::cli::RenderArgs;
use crate::commands::{self, Delivery};

/// Run `charton render`.
///
/// # Errors
///
/// Fails on unreadable input (exit 3), an invalid spec (exit 4), a bad output
/// combination (exit 2), or a failed render (exit 5).
pub fn run(args: RenderArgs) -> Result<(), Failure> {
    let delivery = Delivery::from_args(&args.delivery, false)?;

    let text = load::read_document(&args.spec)?;
    let spec = from_json(&text).map_err(Failure::spec)?;
    let data = load::dataset_for(&spec, &args.spec)?;

    commands::finish(&spec, data, &delivery, None)
}
