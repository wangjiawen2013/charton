//! The part of `charton-cli` that is not the binary.
//!
//! Two modules live here rather than in `main.rs`, because both are tables with
//! more than one reader:
//!
//! - [`vocabulary`] — the flags `charton <mark>` declares. It has four callers
//!   and only one of them is a program: the generated clap surface, the document
//!   writer, the reference section in `docs/src/concepts/vocabulary.md`, and the
//!   integration test that drives every flag to the document field it names.
//! - [`recipes`] — the named charts, as document templates. The clap surface and
//!   the tests read the same rows, so a recipe is data rather than a code path.

pub mod recipes;
pub mod vocabulary;
