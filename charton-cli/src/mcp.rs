//! MCP stdio server for agents.
//!
//! `charton mcp [--cwd DIR]` serves chart tools over stdin/stdout.

mod protocol;
mod server;
mod tools;

pub use server::serve;
