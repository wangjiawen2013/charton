//! The part of `charton-cli` that is not the binary.
//!
//! One module lives here rather than in `main.rs`: [`vocabulary`], the list of
//! flags either front-end declares. It has three callers and only one of them
//! is a program — the generated reference section in
//! `docs/src/concepts/vocabulary.md`, the hint printed when someone types a
//! Nushell flag into `charton plot`, and the Nushell plugin's test that its own
//! signatures match. A library is the only way all three can read one table.

pub mod vocabulary;
