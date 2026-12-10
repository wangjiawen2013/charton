//! Penguins dataset from <https://www.kaggle.com/datasets/jaeyunju/penguins>.
//!
//! The 344 rows live in `penguins.tsv`: one tab-separated row each, an empty
//! field for a missing value. As Rust literals this was 2,400 lines of
//! `Some("MALE"),` — data belongs in data.

use crate::core::data::Dataset;
use crate::error::ChartonError;

/// One row per line: species, island, bill length (mm), bill depth (mm),
/// flipper length (mm), body mass (g), sex.
const ROWS: &str = include_str!("penguins.tsv");

/// The built-in penguins table, 344 rows × 7 columns.
///
/// # Errors
///
/// Fails only if a column cannot be attached to the dataset.
pub fn get_data() -> Result<Dataset, ChartonError> {
    let mut species: Vec<&str> = Vec::new();
    let mut island: Vec<&str> = Vec::new();
    let mut bill_length: Vec<Option<f64>> = Vec::new();
    let mut bill_depth: Vec<Option<f64>> = Vec::new();
    let mut flipper_length: Vec<Option<u32>> = Vec::new();
    let mut body_mass: Vec<Option<u32>> = Vec::new();
    let mut sex: Vec<Option<&str>> = Vec::new();

    for line in ROWS.lines().filter(|line| !line.trim().is_empty()) {
        let mut fields = line.split('\t');
        let mut field = || fields.next().unwrap_or("");
        species.push(field());
        island.push(field());
        bill_length.push(field().parse().ok());
        bill_depth.push(field().parse().ok());
        flipper_length.push(field().parse().ok());
        body_mass.push(field().parse().ok());
        sex.push(Some(field()).filter(|value| !value.is_empty()));
    }

    Dataset::new()
        .with_column("Species", species)?
        .with_column("Island", island)?
        .with_column("Bill Length (mm)", bill_length)?
        .with_column("Bill Depth (mm)", bill_depth)?
        .with_column("Flipper Length (mm)", flipper_length)?
        .with_column("Body Mass (g)", body_mass)?
        .with_column("Sex", sex)
}
