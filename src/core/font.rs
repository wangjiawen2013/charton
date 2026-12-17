//! Font resolution shared by the raster (PNG) and PDF backends.
//!
//! A `font_family` value is a CSS-like stack, for example
//! `"Inter, 'Segoe UI', sans-serif"`. Names are tried left to right and the
//! generic CSS names map onto [`fontdb`]'s generic families, mirroring how a
//! browser resolves `font-family`. The bundled Inter face backs the
//! `sans-serif` generic and is the last-resort fallback.
//!
//! Resolution produces an ordered *candidate chain*: the faces the caller asked
//! for, then the coverage families in [`FALLBACK_FONT_STACK`], then the bundled
//! face. Renderers walk that chain per character, so a glyph missing from the
//! requested face is served by the next face that has it instead of becoming a
//! `.notdef` box.
//!
//! Both backends resolve through this module, so they always agree on which
//! face a stack selects.
//!
//! It also owns **text metrics**. Every backend receives an *em* size
//! (`font_size` means what CSS `font-size` and PDF `Tf` mean), so [`em_scale`]
//! converts that size into the unit `ab_glyph` expects and [`shape`] turns a
//! string into positioned glyphs. Raster and PDF both draw through these, which
//! is what keeps their text the same size and spacing.

/// Default CSS-like font stack for the theme and for new text marks.
///
/// This is the user-facing default: it decides which face text is *primarily*
/// drawn with, so it is Latin-first and ends in the generic fallback.
pub(crate) const DEFAULT_FONT_STACK: &str = "Inter, -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, Helvetica, Arial, 'PingFang SC', 'Microsoft YaHei', Ubuntu, Cantarell, 'Noto Sans', sans-serif";

/// Families tried, in order, for glyphs the requested stack cannot draw.
///
/// This is a *coverage* list, not a visual preference: its faces never become
/// the primary face, they only fill in characters such as CJK ideographs that
/// the requested language's fonts usually lack. It is separate from
/// [`DEFAULT_FONT_STACK`] so that adding a coverage face (for example a Linux
/// CJK family) cannot change how the default chart looks.
///
/// The order follows how widely the families are installed across the supported
/// operating systems.
#[cfg(any(feature = "png", feature = "pdf"))]
pub(crate) const FALLBACK_FONT_STACK: &str = "'PingFang SC', 'Hiragino Sans GB', 'Heiti SC', 'Songti SC', 'Microsoft YaHei', SimHei, 'Noto Sans CJK SC', 'Noto Sans SC', 'Source Han Sans SC', 'Noto Sans CJK JP', 'Noto Sans CJK KR', 'WenQuanYi Zen Hei', 'Droid Sans Fallback', 'Arial Unicode MS', 'Segoe UI', 'DejaVu Sans', 'Liberation Sans', Arial";

// =============================== Resolution =====================================

#[cfg(any(feature = "png", feature = "pdf"))]
use std::sync::OnceLock;

#[cfg(any(feature = "png", feature = "pdf"))]
use crate::error::ChartonError;
#[cfg(any(feature = "png", feature = "pdf"))]
use ab_glyph::{Font, FontArc, FontVec, GlyphId, PxScale, ScaleFont};
#[cfg(any(feature = "png", feature = "pdf"))]
use fontdb::{Database, Family, ID, Query, Stretch, Style, Weight};
#[cfg(any(feature = "png", feature = "pdf"))]
use std::collections::HashMap;

/// Process-wide font database: every system font plus the bundled Inter face.
///
/// Building it is expensive (it scans the OS font directories), so it is done
/// once on first use.
#[cfg(any(feature = "png", feature = "pdf"))]
fn db() -> &'static Database {
    static DB: OnceLock<Database> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = Database::new();
        db.load_system_fonts();
        // The bundled face keeps output readable on machines that have none of
        // the requested families, and gives the `sans-serif` generic a target.
        db.load_font_data(include_bytes!("../../assets/fonts/Inter-Regular.ttf").to_vec());
        db.set_sans_serif_family("Inter");
        db
    })
}

/// Maps a CSS generic family name onto `fontdb`'s generic families; any other
/// name is treated as a concrete family name.
#[cfg(any(feature = "png", feature = "pdf"))]
const fn family(name: &str) -> Family<'_> {
    if name.eq_ignore_ascii_case("sans-serif") {
        Family::SansSerif
    } else if name.eq_ignore_ascii_case("serif") {
        Family::Serif
    } else if name.eq_ignore_ascii_case("monospace") {
        Family::Monospace
    } else if name.eq_ignore_ascii_case("cursive") {
        Family::Cursive
    } else if name.eq_ignore_ascii_case("fantasy") {
        Family::Fantasy
    } else {
        Family::Name(name)
    }
}

/// The non-empty names of a CSS-like family stack, trimmed and unquoted.
#[cfg(any(feature = "png", feature = "pdf"))]
fn family_names(stack: &str) -> impl Iterator<Item = &str> {
    stack
        .split(',')
        .map(|raw| raw.trim().trim_matches(['\'', '"']).trim())
        .filter(|name| !name.is_empty())
}

/// Face properties a text run asks for beyond the family stack.
///
/// `fontdb` matches these against the installed faces, so `"bold"` or
/// `"italic"` text picks the bold/italic member of a family when one exists and
/// the closest available variant otherwise. There is no public stretch knob yet,
/// so `stretch` is always normal; it stays in the request to keep the query
/// complete.
#[cfg(any(feature = "png", feature = "pdf"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FontRequest {
    pub(crate) weight: Weight,
    pub(crate) stretch: Stretch,
    pub(crate) style: Style,
}

#[cfg(any(feature = "png", feature = "pdf"))]
impl FontRequest {
    pub(crate) const NORMAL: FontRequest = FontRequest {
        weight: Weight::NORMAL,
        stretch: Stretch::Normal,
        style: Style::Normal,
    };

    /// Parses the CSS `font-weight` and `font-style` strings carried by a
    /// [`TextConfig`](crate::core::layer::TextConfig). Unrecognised values fall
    /// back to normal, matching CSS.
    pub(crate) fn from_css(weight: &str, style: &str) -> Self {
        FontRequest {
            weight: match weight.trim().to_ascii_lowercase().as_str() {
                "bold" => Weight::BOLD,
                "normal" | "" => Weight::NORMAL,
                other => other.parse::<u16>().map(Weight).unwrap_or(Weight::NORMAL),
            },
            style: match style.trim().to_ascii_lowercase().as_str() {
                "italic" => Style::Italic,
                "oblique" => Style::Oblique,
                _ => Style::Normal,
            },
            ..FontRequest::NORMAL
        }
    }
}

/// Runs a single-family `fontdb` query with the requested face properties.
#[cfg(any(feature = "png", feature = "pdf"))]
fn query(families: &[Family<'_>], request: FontRequest) -> Option<ID> {
    db().query(&Query {
        families,
        weight: request.weight,
        stretch: request.stretch,
        style: request.style,
    })
}

/// The bundled Inter face, always available as the final fallback.
#[cfg(any(feature = "png", feature = "pdf"))]
fn fallback() -> ID {
    query(&[Family::SansSerif], FontRequest::NORMAL).expect("bundled Inter font must be present")
}

#[cfg(any(feature = "png", feature = "pdf"))]
fn push_unique(ids: &mut Vec<ID>, id: ID) {
    if !ids.contains(&id) {
        ids.push(id);
    }
}

/// Resolves a CSS-like family stack to an ordered candidate chain.
///
/// The first element is the primary face (the one whose metrics and baseline
/// the renderer uses). Later elements exist to supply glyphs the earlier faces
/// are missing: a font such as `Inter` covers Latin but not CJK, and CJK fonts
/// sometimes lack symbols like `²`.
///
/// # Errors
/// Returns [`ChartonError::Font`] when none of the named families exist. A
/// stack is allowed to mix available and unavailable names (that is normal CSS
/// behaviour), but if *nothing* the caller asked for can be found, silently
/// using a different font would hide the user's intent, so it is an error.
/// Generic names such as `sans-serif` always resolve through the bundled face.
#[cfg(any(feature = "png", feature = "pdf"))]
pub(crate) fn resolve_candidates(
    stack: &str,
    request: FontRequest,
) -> Result<Vec<ID>, ChartonError> {
    let mut ids = Vec::new();

    // 1. Faces the caller explicitly asked for, in order. The first match becomes
    //    the primary face.
    for name in family_names(stack) {
        if let Some(id) = query(&[family(name)], request) {
            push_unique(&mut ids, id);
        }
    }
    if ids.is_empty() {
        return Err(ChartonError::Font(format!(
            "no font matched the family stack {stack:?}; install one of the named fonts \
             or use a generic family such as \"sans-serif\""
        )));
    }

    // 2. Coverage families, so scripts the requested stack does not cover still
    //    render instead of becoming `.notdef` boxes. They never become the
    //    primary face; see `FALLBACK_FONT_STACK`.
    for name in family_names(FALLBACK_FONT_STACK) {
        if let Some(id) = query(&[family(name)], request) {
            push_unique(&mut ids, id);
        }
    }

    // 3. The bundled face is always available.
    push_unique(&mut ids, fallback());
    Ok(ids)
}

// =============================== Text metrics ===================================

/// Converts an em size in pixels into `ab_glyph`'s [`PxScale`] for one face.
///
/// `font_size` is an **em size**, exactly what CSS `font-size` and PDF `Tf`
/// mean, and it is what every backend receives. `ab_glyph`'s `PxScale` is *not*
/// an em size: its `y` is the pixel height of the line box (`ascent - descent`),
/// and the ratio between the two differs per face — 1.0 for many CJK fonts,
/// ~1.21 for Inter, ~1.4 for PingFang SC. The conversion therefore has to be
/// done **per face**: a single `PxScale` shared by a whole chain would draw a
/// fallback glyph at a different em than the primary face's glyphs on the same
/// line.
#[cfg(any(feature = "png", feature = "pdf"))]
pub(crate) fn em_scale(face: &FontArc, font_size: f32) -> PxScale {
    let units_per_em = face.units_per_em().unwrap_or(1000.0).max(1.0);
    PxScale::from(font_size * face.height_unscaled() / units_per_em)
}

/// One character of a laid-out run, with all lengths in pixels.
#[cfg(any(feature = "png", feature = "pdf"))]
pub(crate) struct ShapedGlyph {
    /// Index into the candidate chain of the face that draws this character.
    pub(crate) face: usize,
    pub(crate) glyph: GlyphId,
    /// Kerning between the previous glyph of the same face and this one. It
    /// shortens the previous glyph's advance.
    pub(crate) kern: f32,
    /// Horizontal advance at the em size the run was shaped with.
    pub(crate) advance: f32,
}

/// The vertical metrics of a line, in pixels.
#[cfg(any(feature = "png", feature = "pdf"))]
pub(crate) struct LineMetrics {
    pub(crate) ascent: f32,
    pub(crate) descent: f32,
}

/// The line metrics defined by the primary face at `font_size` em pixels.
#[cfg(any(feature = "png", feature = "pdf"))]
pub(crate) fn line_metrics(primary: &FontArc, font_size: f32) -> LineMetrics {
    let scaled = primary.as_scaled(em_scale(primary, font_size));
    LineMetrics {
        ascent: scaled.ascent(),
        descent: scaled.descent(),
    }
}

/// Walks the candidate chain per character and returns the run's glyphs.
///
/// The first face that contains a character draws it; if none does, the primary
/// face draws `.notdef`. Kerning only applies between two glyphs of the same
/// face, so it is dropped wherever the face changes.
#[cfg(any(feature = "png", feature = "pdf"))]
pub(crate) fn shape(faces: &[FontArc], text: &str, font_size: f32) -> Vec<ShapedGlyph> {
    let mut placements = Vec::with_capacity(text.chars().count());
    if faces.is_empty() {
        return placements;
    }

    let mut previous: Option<(usize, GlyphId)> = None;

    for c in text.chars() {
        let face = faces
            .iter()
            .position(|f| f.glyph_id(c) != GlyphId(0))
            .unwrap_or(0);
        let font = &faces[face];
        let glyph = font.glyph_id(c);
        let scaled = font.as_scaled(em_scale(font, font_size));

        let kern = match previous {
            Some((prev_face, prev_glyph)) if prev_face == face => scaled.kern(prev_glyph, glyph),
            _ => 0.0,
        };

        placements.push(ShapedGlyph {
            face,
            glyph,
            kern,
            advance: scaled.h_advance(glyph),
        });
        previous = Some((face, glyph));
    }

    placements
}

/// The advance width of a shaped run, in pixels.
#[cfg(any(feature = "png", feature = "pdf"))]
pub(crate) fn run_width(placements: &[ShapedGlyph]) -> f32 {
    placements.iter().map(|g| g.kern + g.advance).sum()
}

// =============================== Raster (PNG) ===================================

/// A resolved raster font chain. `faces[0]` is the primary face; the rest are
/// fallbacks for characters the earlier faces cannot draw.
#[cfg(feature = "png")]
pub(crate) struct RasterFontStack {
    /// Process-wide identity, stable even if two threads race to build the
    /// same stack; glyph caches key on it instead of on an Arc address.
    id: u64,
    faces: Vec<FontArc>,
}

#[cfg(feature = "png")]
impl RasterFontStack {
    /// The candidate chain, primary face first.
    pub(crate) fn faces(&self) -> &[FontArc] {
        &self.faces
    }

    /// A process-wide identity for this resolved stack.
    pub(crate) const fn id(&self) -> u64 {
        self.id
    }
}

#[cfg(feature = "png")]
static NEXT_RASTER_STACK_ID: AtomicU64 = AtomicU64::new(1);

#[cfg(feature = "png")]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(any(feature = "png", feature = "pdf"))]
use std::sync::{Arc, RwLock};

/// Resolved chains keyed by family stack and then face request, so a stack is
/// only parsed, queried and loaded once per weight/style combination.
#[cfg(feature = "png")]
type RasterStacks = HashMap<String, HashMap<FontRequest, Arc<RasterFontStack>>>;

#[cfg(feature = "png")]
static RASTER_STACKS: OnceLock<RwLock<RasterStacks>> = OnceLock::new();

#[cfg(feature = "png")]
fn raster_stacks() -> &'static RwLock<RasterStacks> {
    RASTER_STACKS.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Loads one face as an `ab_glyph` font, honouring the face index inside a
/// font collection (`.ttc`).
#[cfg(feature = "png")]
fn load_raster_font(id: ID) -> Option<FontArc> {
    db().with_face_data(id, |data, index| {
        FontVec::try_from_vec_and_index(data.to_vec(), index)
            .ok()
            .map(FontArc::new)
    })
    .flatten()
}

/// Resolves a family stack and face request to a cached raster font chain.
///
/// # Errors
/// Propagates the [`ChartonError::Font`] from [`resolve_candidates`], or reports
/// one if the matched faces could not be loaded.
#[cfg(feature = "png")]
pub(crate) fn get_raster_fonts(
    stack: &str,
    request: FontRequest,
) -> Result<Arc<RasterFontStack>, ChartonError> {
    if let Some(by_request) = raster_stacks().read().unwrap().get(stack)
        && let Some(fonts) = by_request.get(&request)
    {
        return Ok(fonts.clone());
    }

    let faces: Vec<FontArc> = resolve_candidates(stack, request)?
        .into_iter()
        .filter_map(load_raster_font)
        .collect();
    if faces.is_empty() {
        return Err(ChartonError::Font(format!(
            "matched fonts for the family stack {stack:?} could not be loaded"
        )));
    }

    let fonts = Arc::new(RasterFontStack {
        id: NEXT_RASTER_STACK_ID.fetch_add(1, Ordering::Relaxed),
        faces,
    });
    raster_stacks()
        .write()
        .unwrap()
        .entry(stack.to_string())
        .or_default()
        .insert(request, fonts.clone());
    Ok(fonts)
}

// =============================== PDF ============================================

/// Builds the krilla and `ab_glyph` handles for one font face.
#[cfg(feature = "pdf")]
fn build_pdf_font(data: Vec<u8>, index: u32) -> Option<(krilla::text::Font, FontArc)> {
    let pdf_font = krilla::text::Font::new(data.clone().into(), index)?;
    let metrics_font = FontArc::new(FontVec::try_from_vec_and_index(data, index).ok()?);
    Some((pdf_font, metrics_font))
}

#[cfg(feature = "pdf")]
fn load_pdf_font(id: ID) -> Option<(krilla::text::Font, FontArc)> {
    db().with_face_data(id, |data, index| build_pdf_font(data.to_vec(), index))
        .flatten()
}

/// Resolves a family stack to an ordered chain of PDF font pairs: a krilla font
/// for embedding text and an `ab_glyph` font for measuring it. The first pair is
/// the primary face; the rest supply missing glyphs.
///
/// # Errors
/// Propagates the [`ChartonError::Font`] from [`resolve_candidates`], or reports
/// one if the matched faces could not be loaded.
#[cfg(feature = "pdf")]
pub(crate) fn resolve_pdf_fonts(
    stack: &str,
    request: FontRequest,
) -> Result<Arc<Vec<(krilla::text::Font, FontArc)>>, ChartonError> {
    if let Some(by_request) = pdf_stacks().read().unwrap().get(stack)
        && let Some(fonts) = by_request.get(&request)
    {
        return Ok(fonts.clone());
    }

    let fonts: Vec<(krilla::text::Font, FontArc)> = resolve_candidates(stack, request)?
        .into_iter()
        .filter_map(load_pdf_font)
        .collect();
    if fonts.is_empty() {
        return Err(ChartonError::Font(format!(
            "matched fonts for the family stack {stack:?} could not be loaded"
        )));
    }

    let fonts = Arc::new(fonts);
    pdf_stacks()
        .write()
        .unwrap()
        .entry(stack.to_string())
        .or_default()
        .insert(request, fonts.clone());
    Ok(fonts)
}

/// Resolved PDF chains keyed by family stack and face request. Parsing the
/// fallback chain is expensive and the parsed handles are document-independent,
/// so they are shared across documents; each document still subsets and embeds
/// only the glyphs it uses.
#[cfg(feature = "pdf")]
type PdfStacks = HashMap<String, HashMap<FontRequest, Arc<Vec<(krilla::text::Font, FontArc)>>>>;

#[cfg(feature = "pdf")]
static PDF_STACKS: OnceLock<RwLock<PdfStacks>> = OnceLock::new();

#[cfg(feature = "pdf")]
fn pdf_stacks() -> &'static RwLock<PdfStacks> {
    PDF_STACKS.get_or_init(|| RwLock::new(HashMap::new()))
}

#[cfg(all(test, any(feature = "png", feature = "pdf")))]
mod tests {
    use super::*;

    /// A stack whose first name is missing falls through to the next name rather
    /// than failing as a whole, keeping CSS semantics: an unavailable preference
    /// is skipped, not treated as an error.
    #[test]
    fn stack_falls_through_to_its_next_name() {
        let ids = resolve_candidates("NoSuchFontXYZ123, sans-serif", FontRequest::NORMAL).unwrap();
        assert_eq!(ids.first().copied(), Some(fallback()));
    }

    /// A stack that names nothing available is an error, not a silent fallback.
    #[test]
    fn unknown_family_is_an_error() {
        let err = resolve_candidates("NoSuchFontXYZ123", FontRequest::NORMAL).unwrap_err();
        let message = err.to_string();
        assert!(message.contains("NoSuchFontXYZ123"), "unhelpful: {message}");
    }

    #[test]
    fn quotes_and_whitespace_are_trimmed() {
        let ids = resolve_candidates("  'sans-serif'  ", FontRequest::NORMAL).unwrap();
        assert_eq!(ids.first().copied(), Some(fallback()));
    }

    #[test]
    fn font_request_parses_css_values() {
        let bold_italic = FontRequest::from_css("Bold", "Italic");
        assert_eq!(bold_italic.weight, Weight::BOLD);
        assert_eq!(bold_italic.style, Style::Italic);

        let numeric = FontRequest::from_css("600", "");
        assert_eq!(numeric.weight, Weight(600));
        assert_eq!(numeric.style, Style::Normal);

        // Unrecognised values fall back to normal rather than erroring.
        assert_eq!(FontRequest::from_css("", ""), FontRequest::NORMAL);
        assert_eq!(
            FontRequest::from_css("nonsense", "slanted"),
            FontRequest::NORMAL
        );
    }

    #[cfg(feature = "pdf")]
    #[test]
    fn pdf_font_chains_are_cached() {
        let first = resolve_pdf_fonts(DEFAULT_FONT_STACK, FontRequest::NORMAL).unwrap();
        let second = resolve_pdf_fonts(DEFAULT_FONT_STACK, FontRequest::NORMAL).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
    }

    /// The chain starts on the bundled face when nothing else is requested, and
    /// never lists the same face twice.
    #[test]
    fn default_stack_prefers_bundled_inter_without_duplicates() {
        let ids = resolve_candidates(DEFAULT_FONT_STACK, FontRequest::NORMAL).unwrap();
        assert_eq!(ids.first().copied(), Some(fallback()));
        assert_eq!(ids.iter().filter(|&&id| id == fallback()).count(), 1);
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len(), "candidate chain has duplicates");
    }
}
