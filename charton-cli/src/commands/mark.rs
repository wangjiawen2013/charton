//! `charton <mark>`: turn flag values into a chart document and run it.
//!
//! The document is built by [`charton_cli::compile::mark_spec`], the same
//! compiler the MCP `render_chart` tool calls. This module only loads the rows
//! and hands the result to the shared command tail.

use std::path::Path;

use charton_cli::compile;
use charton_cli::diag::Failure;
use charton_cli::load;

use crate::cli::MarkArgs;
use crate::commands::{self, Delivery};

/// Run one mark command.
///
/// # Errors
///
/// Fails on unreadable data (exit 3), an inconsistent combination of flags or a
/// bad delivery plan (exit 2), a document that does not validate (exit 4), or a
/// failed render (exit 5).
pub fn run(args: MarkArgs) -> Result<(), Failure> {
    // `--emit-spec -` owns stdout; the terminal renderer must not write escape
    // sequences over the document.
    let stdout_reserved = args.emit_spec() == Some(Path::new("-"));
    let delivery = Delivery::from_args(args.delivery(), stdout_reserved)?;

    let loaded = load_mark_input(&args)?;
    let spec = compile::mark_spec(args.mark(), args.flags(), loaded.data, loaded.geojson)?;

    commands::finish(&spec, loaded.dataset, &delivery, args.emit_spec())
}

/// Where the rows come from.
///
/// `--geojson` names geometry rather than a table, so it *is* the input; giving
/// both would be two sources for one document.
fn load_mark_input(args: &MarkArgs) -> Result<load::Loaded, Failure> {
    let geojson = args.flags().text("geojson");
    match (geojson, args.input()) {
        (Some(path), None) => load::load(Some(Path::new(path))),
        (Some(_), Some(_)) => Err(Failure::usage(
            "`--geojson` names the file to draw, so it cannot be combined with an input table",
        )),
        (None, input) => load::load(input),
    }
}
