//! MCP stdio server for agents.
//!
//! `charton mcp [--root DIR] [--allow-write]` serves chart tools over
//! stdin/stdout.

mod protocol;
mod server;
mod tools;

pub use server::serve;
