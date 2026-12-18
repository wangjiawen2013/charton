//! `charton mcp`: start the MCP stdio server inside a sandbox directory.

use crate::cli::McpArgs;
use crate::errors::CliError;
use crate::mcp;
use crate::sandbox::Sandbox;

/// Run `charton mcp`.
///
/// The sandbox is created before the server loop starts.
///
/// # Errors
///
/// Fails when the root is not a directory or the transport fails.
pub fn run(args: McpArgs) -> Result<(), CliError> {
    let sandbox = Sandbox::new(&args.root, args.allow_write)?;
    mcp::serve(sandbox)
}
