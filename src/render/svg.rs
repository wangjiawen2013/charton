//! Builds the complete SVG file around the drawing.
//!
//! The drawing backend only writes shapes and text. This module adds the outer
//! `<svg>` element, its size, the title and description for screen readers, the
//! shared `<defs>` block, and the id prefix that keeps several charts on one
//! HTML page from sharing the same ids.
//!
//! Visual style lives in [`Theme`](crate::theme::Theme); `SvgOptions` only
//! controls how the file is written.

use crate::core::semantic::A11y;
use crate::error::ChartonError;
use crate::render::backend::svg::{SvgBackend, write_escaped};
use std::fmt::Write;

/// Options for writing an SVG file.
///
/// ```
/// use charton::core::semantic::A11y;
/// use charton::render::svg::SvgOptions;
///
/// let options = SvgOptions::default()
///     .with_a11y(A11y::Document)
///     .with_id_prefix("sales")
///     .with_defs(r#"<pattern id="hatch" width="4" height="4">…</pattern>"#);
/// assert!(options.classes);
/// ```
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SvgOptions {
    /// Write role classes such as `charton-mark` and `charton-tick-label`.
    ///
    /// They do not change how the chart looks; they let page CSS target parts
    /// of the chart. Turn them off to make the file smaller.
    pub classes: bool,
    /// How much accessibility metadata to emit. Defaults to [`A11y::Image`].
    pub a11y: A11y,
    /// Prefix for every generated `id`.
    ///
    /// By default it comes from a hash of the drawing, so several charts in one
    /// page do not clash. Set it yourself when CSS or JavaScript needs to know
    /// the id, or when two identical charts share a page.
    pub id_prefix: Option<String>,
    /// Extra SVG fragments to add to the `<defs>` block, such as a pattern or
    /// gradient your stylesheet refers to.
    ///
    /// The text is inserted as given. When several charts share a page, give
    /// these ids your own prefix so they do not clash.
    pub custom_defs: Vec<String>,
}

impl Default for SvgOptions {
    fn default() -> Self {
        Self {
            classes: true,
            a11y: A11y::default(),
            id_prefix: None,
            custom_defs: Vec::new(),
        }
    }
}

impl SvgOptions {
    /// Default options: semantic classes, image-level accessibility, derived ids.
    pub fn new() -> Self {
        Self::default()
    }

    /// Turns semantic classes on or off.
    pub const fn with_classes(mut self, classes: bool) -> Self {
        self.classes = classes;
        self
    }

    /// Emits no semantic classes (smaller output, not stylable by role).
    pub const fn without_classes(self) -> Self {
        self.with_classes(false)
    }

    /// Sets the accessibility mode.
    pub const fn with_a11y(mut self, a11y: A11y) -> Self {
        self.a11y = a11y;
        self
    }

    /// Sets the namespace used for every generated `id`.
    pub fn with_id_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.id_prefix = Some(prefix.into());
        self
    }

    /// Appends a raw fragment to the document's `<defs>` block.
    pub fn with_defs(mut self, defs: impl Into<String>) -> Self {
        self.custom_defs.push(defs.into());
        self
    }
}

/// The page-level information for one SVG file.
pub(crate) struct SvgDocument<'a> {
    pub width: u32,
    pub height: u32,
    /// The chart title, used for `<title>` and as the accessible name.
    pub title: Option<&'a str>,
    /// The chart description, used for `<desc>`.
    pub description: Option<&'a str>,
    pub options: &'a SvgOptions,
}

impl SvgDocument<'_> {
    /// Draws the body with `draw`, then wraps it in the outer SVG element.
    ///
    /// The body is written first so the collected `<defs>` can go before it and
    /// the default id prefix can be computed from the finished drawing.
    /// `primitives` is only a size hint for the body buffer.
    pub(crate) fn render<F>(self, primitives: usize, draw: F) -> Result<String, ChartonError>
    where
        F: FnOnce(&mut SvgBackend<'_>) -> Result<(), ChartonError>,
    {
        // Ids use a temporary marker until the final prefix is known.
        let generated = self.options.id_prefix.is_none();
        let prefix = match self.options.id_prefix.as_deref() {
            Some(prefix) => sanitize_id(prefix),
            None => ID_PLACEHOLDER.to_string(),
        };

        let mut body = String::with_capacity(body_capacity(primitives));
        let (defs, uses_prefix) = {
            let mut backend =
                SvgBackend::new(&mut body, &prefix, self.options.classes, self.options.a11y);
            draw(&mut backend)?;
            let uses_prefix = backend.uses_prefix();
            (backend.into_defs(), uses_prefix)
        };

        // A drawing that has no ids of its own needs no namespace, so the
        // finished body does not have to be hashed or scanned to name one.
        // Accessible metadata adds ids only when it is enabled and has text.
        let names_document =
            self.options.a11y.is_enabled() && (self.title.is_some() || self.description.is_some());
        let needs_prefix = uses_prefix || names_document;

        // Identical drawings get the same prefix, and different drawings get
        // different prefixes, so ids are stable and do not clash on one page.
        let prefix = if generated && needs_prefix {
            format!(
                "charton-{:08x}",
                (drawing_hash(body.as_bytes()) ^ drawing_hash(defs.as_bytes())) as u32
            )
        } else if generated {
            String::new()
        } else {
            prefix
        };

        // Replace the marker while copying the body into the final document,
        // so the body is never rewritten in place.
        let substitute = uses_prefix.then_some(prefix.as_str());
        self.assemble(&prefix, substitute, &defs, &body)
    }

    /// Writes the root element, the accessibility metadata, the single `<defs>`
    /// block and the body.
    fn assemble(
        self,
        prefix: &str,
        substitute: Option<&str>,
        defs: &str,
        body: &str,
    ) -> Result<String, ChartonError> {
        let mut svg = String::with_capacity(body.len() + defs.len() + 4096);
        let _ = write!(
            svg,
            r#"<svg width="{}" height="{}" viewBox="0 0 {} {}" xmlns="http://www.w3.org/2000/svg""#,
            self.width, self.height, self.width, self.height
        );
        if self.options.classes {
            let _ = svg.write_str(r#" class="charton""#);
        }

        // The accessible name. `role="img"` without a name is worse than no role
        // at all (the graphic becomes an unlabelled node), so it is only emitted
        // when there is something to announce.
        let described = self.accessible_ids(prefix);
        if let Some((name_id, description_id)) = &described {
            let role = match self.options.a11y {
                A11y::Document => "graphics-document",
                _ => "img",
            };
            let _ = write!(
                svg,
                r#" role="{role}" aria-roledescription="chart" aria-labelledby="{name_id}""#
            );
            if let Some(description_id) = description_id {
                let _ = write!(svg, r#" aria-describedby="{description_id}""#);
            }
        }
        svg.push_str(">\n");

        if described.is_some() {
            if let Some(title) = self.title {
                let _ = write!(svg, r#"<title id="{prefix}-title">"#);
                write_escaped(&mut svg, title);
                svg.push_str("</title>\n");
            }
            if let Some(description) = self.description {
                let _ = write!(svg, r#"<desc id="{prefix}-desc">"#);
                write_escaped(&mut svg, description);
                svg.push_str("</desc>\n");
            }
        }

        if !defs.is_empty() || !self.options.custom_defs.is_empty() {
            svg.push_str("<defs>");
            for custom in &self.options.custom_defs {
                svg.push_str(custom);
            }
            push_replacing(&mut svg, defs, substitute);
            svg.push_str("</defs>\n");
        }

        push_replacing(&mut svg, body, substitute);
        svg.push_str("</svg>");
        Ok(svg)
    }

    /// The ids used as the accessible name and description.
    ///
    /// SVG maps `<title>` to the *name* and `<desc>` to the *description*; the
    /// ARIA attributes repeat that mapping explicitly because support for the
    /// native mapping of inline SVG is uneven. They must stay separate: listing
    /// both in `aria-labelledby` would fold the description into the name and
    /// leave the graphic without one.
    ///
    /// When there is a description but no title, the description becomes the
    /// name — an unnamed `role="img"` would be worse than no role at all.
    fn accessible_ids(&self, prefix: &str) -> Option<(String, Option<String>)> {
        if !self.options.a11y.is_enabled() {
            return None;
        }
        match (self.title.is_some(), self.description.is_some()) {
            (true, has_description) => Some((
                format!("{prefix}-title"),
                has_description.then(|| format!("{prefix}-desc")),
            )),
            (false, true) => Some((format!("{prefix}-desc"), None)),
            (false, false) => None,
        }
    }
}

/// Placeholder written in place of the generated id namespace.
///
/// The `\u{1}` character cannot occur in an id, in text content or in an
/// attribute value, so the substitution performed after rendering cannot
/// rewrite real content by accident. One byte rather than a longer marker lets
/// the substitution scan with a single-character search, which is much faster
/// over a large drawing.
const ID_PLACEHOLDER: &str = "\u{1}";

/// Makes a caller-supplied id prefix safe to use in `id="…"` and `url(#…)`.
fn sanitize_id(prefix: &str) -> String {
    let mut out = String::with_capacity(prefix.len());
    for ch in prefix.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            out.push(ch);
        } else {
            out.push('-');
        }
    }
    // An id must start with a letter or '_'.
    if out
        .chars()
        .next()
        .is_none_or(|first| !(first.is_ascii_alphabetic() || first == '_'))
    {
        out.insert_str(0, "charton-");
    }
    out
}

/// A stable hash of the drawing, used to make its id prefix.
///
/// The same drawing must always produce the same hash, or cached output and
/// saved test files would change on every run. It reads eight bytes at a time
/// because a large drawing has many bytes.
fn drawing_hash(bytes: &[u8]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    const PRIME2: u64 = 0x9e37_79b1_85eb_ca87;
    const PRIME3: u64 = 0xc2b2_ae3d_27d4_eb4f;
    const PRIME4: u64 = 0x1656_67b1_9e37_79f9;

    // Four independent lanes read 32 bytes per step, so a large body is
    // limited by memory bandwidth rather than by one dependent multiply chain.
    let mut h0 = OFFSET;
    let mut h1 = OFFSET ^ PRIME2;
    let mut h2 = OFFSET ^ PRIME3;
    let mut h3 = OFFSET ^ PRIME4;
    let (chunks, rest) = bytes.as_chunks::<32>();
    for chunk in chunks {
        let w0 = u64::from_le_bytes(chunk[0..8].try_into().unwrap());
        let w1 = u64::from_le_bytes(chunk[8..16].try_into().unwrap());
        let w2 = u64::from_le_bytes(chunk[16..24].try_into().unwrap());
        let w3 = u64::from_le_bytes(chunk[24..32].try_into().unwrap());
        h0 = (h0 ^ w0).wrapping_mul(PRIME);
        h1 = (h1 ^ w1).wrapping_mul(PRIME2);
        h2 = (h2 ^ w2).wrapping_mul(PRIME3);
        h3 = (h3 ^ w3).wrapping_mul(PRIME4);
    }
    let (words, tail) = rest.as_chunks::<8>();
    for chunk in words {
        let word = u64::from_le_bytes(*chunk);
        h0 = (h0 ^ word).wrapping_mul(PRIME).rotate_left(7);
    }
    for byte in tail {
        h1 = (h1 ^ u64::from(*byte)).wrapping_mul(PRIME);
    }
    let mut hash = h0
        .wrapping_add(h1.rotate_left(13))
        .wrapping_add(h2.rotate_left(29))
        .wrapping_add(h3.rotate_left(47));
    // Mix the bits so similar drawings still get different low bits.
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash ^ (hash >> 33)
}

/// How many bytes to reserve for a body of `primitives` elements.
///
/// One filled marker takes about 45 to 90 bytes. Reserving up front avoids
/// growing and copying a large string while writing a big chart.
pub(crate) const fn body_capacity(primitives: usize) -> usize {
    primitives.saturating_mul(96).saturating_add(4096)
}

/// Copies `source` into `out`, substituting the id placeholder when there is
/// one to substitute.
fn push_replacing(out: &mut String, source: &str, substitute: Option<&str>) {
    let Some(prefix) = substitute else {
        out.push_str(source);
        return;
    };
    let mut rest = source;
    while let Some(index) = rest.find(ID_PLACEHOLDER) {
        out.push_str(&rest[..index]);
        out.push_str(prefix);
        rest = &rest[index + ID_PLACEHOLDER.len()..];
    }
    out.push_str(rest);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coordinate::Rect;
    use crate::core::layer::RenderBackend;
    use crate::core::semantic::{Group, Role};

    fn render(options: &SvgOptions, title: Option<&str>, desc: Option<&str>) -> String {
        SvgDocument {
            width: 100,
            height: 50,
            title,
            description: desc,
            options,
        }
        .render(4, |backend| {
            backend.begin_group(&Group::new(Role::Plot).clip(Rect::new(0.0, 0.0, 10.0, 10.0)));
            backend.end_group();
            Ok(())
        })
        .expect("rendering an empty document cannot fail")
    }

    #[test]
    fn root_is_always_well_formed() {
        let svg = render(&SvgOptions::default(), None, None);
        assert!(svg.starts_with("<svg width=\"100\" height=\"50\""));
        assert!(svg.contains(r#"xmlns="http://www.w3.org/2000/svg""#));
        assert!(svg.ends_with("</svg>"));
    }

    #[test]
    fn definitions_come_before_the_body() {
        let svg = render(&SvgOptions::default(), None, None);
        let defs = svg.find("<defs>").expect("clip path goes into <defs>");
        let body = svg.find("<g").expect("the group is drawn");
        assert!(defs < body, "definitions must precede their use");
        assert_eq!(svg.matches("<defs>").count(), 1, "only one defs block");
    }

    #[test]
    fn custom_defs_are_emitted_in_the_same_block() {
        let options = SvgOptions::default().with_defs("<pattern id=\"hatch\" />");
        let svg = render(&options, None, None);
        assert_eq!(svg.matches("<defs>").count(), 1);
        assert!(svg.contains(r#"<pattern id="hatch" />"#));
        assert!(svg.contains("clipPath"));
    }

    #[test]
    fn a_title_becomes_an_accessible_name() {
        let svg = render(&SvgOptions::default(), Some("Revenue"), None);
        assert!(svg.contains(r#"role="img""#));
        assert!(svg.contains(r#"aria-roledescription="chart""#));
        assert!(svg.contains("<title id=\"charton-"), "{svg}");
        assert!(svg.contains(">Revenue</title>"));
        // `role="img"` needs a name; without a title the role must be omitted.
        let unnamed = render(&SvgOptions::default(), None, None);
        assert!(!unnamed.contains("role="));
        assert!(!unnamed.contains("<title"));
    }

    /// Pulls the value of one quoted attribute out of a document.
    fn attr_of<'a>(svg: &'a str, name: &str) -> Option<&'a str> {
        svg.split(&format!("{name}=\""))
            .nth(1)
            .and_then(|rest| rest.split('"').next())
    }

    #[test]
    fn the_name_and_the_description_stay_separate() {
        let svg = render(&SvgOptions::default(), Some("T"), Some("D"));

        // The name is the title; the description is announced separately. Listing
        // both in `aria-labelledby` would merge them into one long name.
        let name = attr_of(&svg, "aria-labelledby").expect("aria-labelledby");
        let description = attr_of(&svg, "aria-describedby").expect("aria-describedby");
        assert!(name.ends_with("-title"), "{name}");
        assert!(description.ends_with("-desc"), "{description}");
        assert_ne!(name, description);
        assert!(!svg.contains("aria-hidden"));
        assert!(svg.contains("<desc"));
    }

    #[test]
    fn a_description_without_a_title_becomes_the_name() {
        let svg = render(&SvgOptions::default(), None, Some("Only a description"));
        // `role="img"` must have a name, so the description fills both roles: it
        // is the name, and there is nothing left to describe.
        assert!(svg.contains(r#"role="img""#));
        let name = attr_of(&svg, "aria-labelledby").expect("aria-labelledby");
        assert!(name.ends_with("-desc"), "{name}");
        assert!(!svg.contains("aria-describedby"));
    }

    #[test]
    fn document_mode_hides_decorative_groups() {
        let options = SvgOptions::default().with_a11y(A11y::Document);
        let svg = SvgDocument {
            width: 10,
            height: 10,
            title: Some("T"),
            description: None,
            options: &options,
        }
        .render(4, |backend| {
            backend.begin_group(&Group::new(Role::Grid));
            backend.end_group();
            Ok(())
        })
        .expect("render");
        assert!(svg.contains(r#"role="graphics-document""#));
        assert!(svg.contains(r#"class="charton-grid""#));
        assert!(svg.contains(r#"aria-hidden="true""#));
    }

    #[test]
    fn a11y_off_emits_no_metadata() {
        let options = SvgOptions::default().with_a11y(A11y::Off);
        let svg = render(&options, Some("T"), Some("D"));
        assert!(!svg.contains("role="));
        assert!(!svg.contains("aria-"));
        assert!(!svg.contains("<title"));
        assert!(!svg.contains("<desc"));
    }

    #[test]
    fn ids_are_namespaced_and_deterministic() {
        let first = render(&SvgOptions::default(), Some("A"), None);
        let second = render(&SvgOptions::default(), Some("A"), None);
        assert_eq!(first, second, "same chart, same document");
        let id = first
            .split("clipPath id=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .expect("clip id");
        assert!(
            id.starts_with("charton-") && id.ends_with("-clip-0"),
            "{id}"
        );
    }

    #[test]
    fn explicit_prefix_wins_and_is_sanitized() {
        let options = SvgOptions::default().with_id_prefix("my chart#1");
        let svg = render(&options, None, None);
        assert!(svg.contains(r#"id="my-chart-1-clip-0""#), "{svg}");
        let numeric = SvgOptions::default().with_id_prefix("42");
        let svg = render(&numeric, None, None);
        assert!(svg.contains(r#"id="charton-42-clip-0""#));
    }
}
