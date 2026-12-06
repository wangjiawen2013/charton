//! The part of `charton-cli` that is not the binary.
//!
//! One module lives here rather than in `main.rs`: [`vocabulary`], the list of
//! flags `charton plot` declares. It has three callers and only one of them is a
//! program — the generated reference section in
//! `docs/src/concepts/vocabulary.md`, `plot`'s own assertion that its clap
//! surface is the table, and the integration test that drives every flag to the
//! document field the table names. A library is the only way all three can read
//! one table.

pub mod vocabulary;
