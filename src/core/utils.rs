//! Small shared helpers: text measurement for layout, and GeoJSON ingestion.

/// Estimates the pixel width of `text` drawn at `font_size` em.
///
/// Layout needs a text width before a backend is chosen (title and legend
/// rectangles, tick spacing, label rotation), and the SVG backend cannot
/// measure text at all, so this has to be a font-independent estimate. It is
/// deliberately an over-estimate for wide scripts: a CJK ideograph advances one
/// em, and under-estimating a label clips it, while over-estimating only leaves
/// a little padding.
pub(crate) fn estimate_text_width(text: &str, font_size: f64) -> f64 {
    let mut wide_chars = 0;
    let mut narrow_chars = 0;
    let mut uppercase_chars = 0;
    let mut other_chars = 0;

    for c in text.chars() {
        if is_wide(c) {
            wide_chars += 1;
        } else if matches!(
            c,
            '.' | ',' | ':' | ';' | '!' | 'i' | 'j' | 'l' | '-' | '|' | '1' | 't' | 'f' | 'r'
        ) {
            narrow_chars += 1;
        } else if c.is_ascii_uppercase() {
            uppercase_chars += 1;
        } else {
            other_chars += 1;
        }
    }

    (wide_chars as f64
        + narrow_chars as f64 * 0.3
        + uppercase_chars as f64 * 0.65
        + other_chars as f64 * 0.55)
        * font_size
}

/// Estimates the visible glyph height of `text` drawn at `font_size` em.
///
/// This is the *ink* height, not the line box: it is what decides whether two
/// parallel, rotated labels touch. Wide scripts fill their em, while Latin
/// labels without descenders only reach the cap height. A label with a
/// descender (`g`, `y`, parentheses, ...) keeps the extra room those glyphs
/// need; everything else uses a cap-height estimate. The number is deliberately
/// conservative: it is used for collision checks, not for reserving an axis
/// band, which still uses the full em line box.
pub(crate) fn estimate_text_height(text: &str, font_size: f64) -> f64 {
    if text.chars().any(is_wide) {
        font_size
    } else if text.chars().any(is_descending) {
        font_size * 0.95
    } else {
        font_size * 0.75
    }
}

const fn is_descending(c: char) -> bool {
    matches!(
        c,
        'g' | 'j'
            | 'p'
            | 'q'
            | 'y'
            | 'Q'
            | ','
            | ';'
            | '('
            | ')'
            | '['
            | ']'
            | '{'
            | '}'
            | '/'
            | '\\'
            | '_'
    )
}

/// Whether `c` is East Asian Wide or Fullwidth, i.e. advances about one em in
/// the fonts that contain it.
///
/// Ranges follow the Unicode East Asian Width property for the blocks that chart
/// text actually uses. Halfwidth katakana (`U+FF61..=U+FFDC`) is intentionally
/// not included; it is narrow and falls into the generic bucket.
const fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F      // Hangul Jamo
        | 0x2E80..=0x303E    // CJK radicals, Kangxi, CJK symbols and punctuation
        | 0x3041..=0x33FF    // Kana, Bopomofo, Hangul compatibility, CJK compatibility
        | 0x3400..=0x4DBF    // CJK Unified Ideographs Extension A
        | 0x4E00..=0x9FFF    // CJK Unified Ideographs
        | 0xA000..=0xA4CF    // Yi
        | 0xAC00..=0xD7A3    // Hangul syllables
        | 0xF900..=0xFAFF    // CJK compatibility ideographs
        | 0xFE10..=0xFE19    // Vertical forms
        | 0xFE30..=0xFE4F    // CJK compatibility forms
        | 0xFF01..=0xFF60    // Fullwidth forms
        | 0xFFE0..=0xFFE6    // Fullwidth signs
        | 0x1F300..=0x1F9FF  // Emoji
        | 0x20000..=0x3FFFD  // CJK Extensions B and beyond
    )
}

/// How many cells `c` occupies in a monospaced character grid.
///
/// The same table that estimates a text's width also decides the cell grid, so
/// a wide label reserves two columns everywhere it is laid out.
#[cfg(feature = "terminal")]
pub(crate) const fn cell_width(c: char) -> usize {
    if is_wide(c) { 2 } else { 1 }
}

#[cfg(feature = "geo")]
use crate::core::data::Dataset;
#[cfg(feature = "geo")]
use crate::error::ChartonError;

#[cfg(feature = "geo")]
/// Convert a GeoJSON FeatureCollection into a Charton Dataset.
///
/// This utility is intended for generic GeoJSON ingestion where the property
/// columns are not fixed in advance. It supports:
///
/// - arbitrary property keys per feature
/// - mixed column orders across features
/// - automatic column type inference for numeric, boolean, and string values
/// - vertex-level duplication of feature properties for polygon/multipolygon data
/// - automatic generation of helper columns: `_lon`, `_lat`, `_geometry_type`, `_part_id`, `_ring_id`, `_vertex_order`, and `_path_id`
///
/// The returned Dataset is ready to be consumed by Charton charts, including
/// `mark_polygon()` with `alt::path_group("_path_id")` and
/// `CoordSystem::Geo`.
///
/// # Errors
///
/// Returns a `ChartonError::Data` if the input string is not valid GeoJSON or if
/// the feature collection cannot be converted.
pub fn geojson_to_dataset(geojson_str: &str) -> Result<Dataset, ChartonError> {
    crate::core::geojson::to_dataset(geojson_str)
}

#[cfg(test)]
mod tests {
    use super::{estimate_text_height, estimate_text_width};

    /// Wide scripts advance about one em per character, so a CJK label must be
    /// measured at least that wide; under-estimating it is what clipped Chinese
    /// legend entries and titles.
    #[test]
    fn wide_characters_are_measured_at_one_em() {
        let size = 10.0;
        assert!((estimate_text_width("销售额趋势", size) - 5.0 * size).abs() < 1e-9);
        // Two fullwidth parentheses at 1em, plus two Latin-ish glyphs at 0.55em.
        assert!((estimate_text_width("（m²）", size) - 3.1 * size).abs() < 1e-9);
        // Latin keeps its narrower estimate.
        assert!(estimate_text_width("WWWW", size) < 4.0 * size);
    }

    /// Ink height follows the glyphs that are actually on the line: plain
    /// dates stay at cap height, descenders add their tail, and wide scripts
    /// fill the em.
    #[test]
    fn tall_glyphs_are_measured_by_their_ink() {
        let size = 10.0;
        assert!((estimate_text_height("07-01", size) - 7.5).abs() < 1e-9);
        assert!((estimate_text_height("category", size) - 9.5).abs() < 1e-9);
        assert!((estimate_text_height("销售额", size) - 10.0).abs() < 1e-9);
        assert!(estimate_text_height("JULY", size) < estimate_text_height("July", size));
    }
}
