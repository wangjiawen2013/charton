//! Engine behind the `charton` command line and its MCP server: tables,
//! documents, diagnostics, paths and limits.
//!
//! - [`vocabulary`]: flags accepted by each mark command.
//! - [`recipes`]: named chart templates and their column inputs.
//! - [`compile`]: flag values (command line strings or JSON) + data → document.
//! - [`load`]: CSV / TSV / JSON / NDJSON / GeoJSON tables, inline rows, specs.
//! - [`render`]: presentation → validate → lower → rendered bytes.
//! - [`describe`]: table profile and channel recommendations.
//! - [`paths`]: path resolution, atomic writes and audit lines.
//! - [`limits`]: entry-point resource limits.
//! - [`catalog`]: marks, recipes, transforms, themes and their examples.
//! - [`schema_tier`]: the core / full JSON Schema views.
//! - [`diag`]: the shared diagnostic shape.

pub mod catalog;
pub mod compile;
pub mod describe;
pub mod diag;
pub mod limits;
pub mod load;
pub mod paths;
pub mod recipes;
mod relaxed_json;
pub mod render;
pub mod schema_tier;
pub mod vocabulary;
