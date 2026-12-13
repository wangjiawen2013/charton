//! The CSS colour grammar Charton accepts.
//!
//! One function, [`parse`], and one documented list of forms:
//!
//! | Form | Example |
//! |---|---|
//! | Named colour | `"steelblue"` |
//! | Hex, 3/4/6/8 digits | `"#4c78a8"`, `"#4c78a880"` |
//! | `rgb()` / `rgba()` | `"rgb(76 120 168)"`, `"rgb(76 120 168 / 50%)"` |
//! | `hsl()` / `hsla()` | `"hsl(207 43% 48%)"`, `"hsla(207, 43%, 48%, .5)"` |
//! | `hwb()` | `"hwb(207 30% 34%)"` |
//! | `oklab()` / `oklch()` | `"oklch(0.63 0.11 246)"` |
//! | `none`, `transparent` | the absent colour |
//!
//! Anything else is refused with a [`ColorParseError`]: `lab()`, `lch()`,
//! `hsv()`, the relative-colour syntax, and a bare hex value without `#` are
//! not part of the grammar. A refusal is the point — until this module existed,
//! `"facade"` was a valid colour (six hex digits without a `#`), so a typo
//! became a pink mark instead of a diagnostic.
//!
//! The grammar is a subset of CSS Color Level 4
//! (<https://www.w3.org/TR/css-color-4/>). Percentage and number are
//! interchangeable where CSS says so, and a bare number in a percentage channel
//! counts as percentage points (`hsl(120 50 40)` is `hsl(120 50% 40%)`), which
//! is what the specification asks for.

use core::fmt;

use crate::Precision;
use crate::visual::named_colors::named_color;

/// Why a colour string was refused.
///
/// The variants are the *kinds* of mistake, not the offending text: the caller
/// already holds the input, and a bare error keeps this type `Copy` so that it
/// can be returned from a parse without allocating on the failure path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ColorErrorKind {
    /// The string is empty or only whitespace.
    Empty,
    /// Not a colour name, and not a form this grammar knows. Editor's note:
    /// a near-miss name is the common case, so an error should carry the
    /// nearest names it can suggest.
    Unknown,
    /// `#` followed by something other than 3, 4, 6 or 8 hex digits.
    HexDigits,
    /// A known function whose arguments do not match it.
    Arguments,
    /// A function name outside the grammar, e.g. `lab()` or `hsv()`.
    UnsupportedFunction,
}

impl ColorErrorKind {
    /// One sentence a person can act on, without the offending text.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Empty => "an empty string is not a colour",
            Self::Unknown => "expected a colour name, a `#hex` value, or a colour function",
            Self::HexDigits => "a hex colour needs 3, 4, 6 or 8 hex digits after `#`",
            Self::Arguments => "the arguments do not match this colour function",
            Self::UnsupportedFunction => {
                "supported functions are rgb(), hsl(), hwb(), oklab() and oklch()"
            }
        }
    }
}

/// A colour string that this grammar refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ColorParseError {
    kind: ColorErrorKind,
}

impl ColorParseError {
    /// The kind of mistake.
    #[must_use]
    pub const fn kind(self) -> ColorErrorKind {
        self.kind
    }

    const fn new(kind: ColorErrorKind) -> Self {
        Self { kind }
    }
}

impl fmt::Display for ColorParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.kind.message())
    }
}

impl core::error::Error for ColorParseError {}

/// Parse one colour string into normalized RGBA.
///
/// # Errors
///
/// Returns [`ColorParseError`] when the text is not part of the grammar
/// documented on this module.
pub(crate) fn parse(input: &str) -> Result<[Precision; 4], ColorParseError> {
    let text = input.trim();

    if text.is_empty() {
        return Err(ColorParseError::new(ColorErrorKind::Empty));
    }

    // `transparent` is CSS; `none` is Charton's spelling of "draw nothing" in
    // SVG. Both are the absent colour, and both are legal wherever a colour is.
    if text.eq_ignore_ascii_case("transparent") || text.eq_ignore_ascii_case("none") {
        return Ok([0.0; 4]);
    }

    if let Some(digits) = text.strip_prefix('#') {
        return parse_hex(digits);
    }

    if let Some(open) = text.find('(') {
        return parse_function(&text[..open], &text[open + 1..]);
    }

    match named_color(text) {
        Some([r, g, b]) => Ok([
            Precision::from(r) / 255.0,
            Precision::from(g) / 255.0,
            Precision::from(b) / 255.0,
            1.0,
        ]),
        None => Err(ColorParseError::new(ColorErrorKind::Unknown)),
    }
}

// ---------------------------------------------------------------------------
// Hex
// ---------------------------------------------------------------------------

fn parse_hex(digits: &str) -> Result<[Precision; 4], ColorParseError> {
    let bytes = digits.as_bytes();
    let mut rgba = [0_u8; 4];

    match bytes.len() {
        3 | 4 => {
            for (slot, byte) in rgba.iter_mut().take(3).zip(bytes) {
                *slot = nibble(*byte)? * 17;
            }
            rgba[3] = match bytes.get(3) {
                Some(byte) => nibble(*byte)? * 17,
                None => 255,
            };
        }
        6 | 8 => {
            for (index, slot) in rgba.iter_mut().take(3).enumerate() {
                *slot = byte_at(bytes, 2 * index)?;
            }
            rgba[3] = if bytes.len() == 8 {
                byte_at(bytes, 6)?
            } else {
                255
            };
        }
        _ => return Err(ColorParseError::new(ColorErrorKind::HexDigits)),
    }

    Ok([
        Precision::from(rgba[0]) / 255.0,
        Precision::from(rgba[1]) / 255.0,
        Precision::from(rgba[2]) / 255.0,
        Precision::from(rgba[3]) / 255.0,
    ])
}

/// Two hex digits at `index`, as a byte.
fn byte_at(bytes: &[u8], index: usize) -> Result<u8, ColorParseError> {
    Ok(nibble(bytes[index])? * 16 + nibble(bytes[index + 1])?)
}

const fn nibble(byte: u8) -> Result<u8, ColorParseError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(ColorParseError::new(ColorErrorKind::HexDigits)),
    }
}

// ---------------------------------------------------------------------------
// Functions
// ---------------------------------------------------------------------------

/// One component of a colour function.
///
/// Angles are already degrees: the tokenizer owns the unit conversion, so no
/// caller has to remember whether `0.5turn` was written.
#[derive(Debug, Clone, Copy, Default)]
struct Component {
    number: Precision,
    /// The value carried a `%`.
    percent: bool,
}

/// The supported function names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Function {
    Rgb,
    Hsl,
    Hwb,
    Oklab,
    Oklch,
}

impl Function {
    const fn from_name(name: &str) -> Result<Self, ColorParseError> {
        // `rgba`/`hsla` are the legacy spellings of the same functions; CSS
        // keeps them as aliases and so do we.
        if name.eq_ignore_ascii_case("rgb") || name.eq_ignore_ascii_case("rgba") {
            Ok(Self::Rgb)
        } else if name.eq_ignore_ascii_case("hsl") || name.eq_ignore_ascii_case("hsla") {
            Ok(Self::Hsl)
        } else if name.eq_ignore_ascii_case("hwb") {
            Ok(Self::Hwb)
        } else if name.eq_ignore_ascii_case("oklab") {
            Ok(Self::Oklab)
        } else if name.eq_ignore_ascii_case("oklch") {
            Ok(Self::Oklch)
        } else {
            Err(ColorParseError::new(ColorErrorKind::UnsupportedFunction))
        }
    }
}

fn parse_function(name: &str, body: &str) -> Result<[Precision; 4], ColorParseError> {
    let arguments = body
        .strip_suffix(')')
        .ok_or(ColorParseError::new(ColorErrorKind::Arguments))?;

    let function = Function::from_name(name.trim())?;
    let (channels, alpha) = split_arguments(arguments)?;

    let rgba = match function {
        Function::Rgb => {
            let [r, g, b] = channels.map(rgb_channel);
            [r, g, b, alpha]
        }
        Function::Hsl => {
            let hue = hue_degrees(channels[0]);
            let saturation = percentage(channels[1]);
            let lightness = percentage(channels[2]);
            let [r, g, b] = hsl_to_srgb(hue, saturation, lightness);
            [r, g, b, alpha]
        }
        Function::Hwb => {
            let hue = hue_degrees(channels[0]);
            let whiteness = percentage(channels[1]);
            let blackness = percentage(channels[2]);
            let [r, g, b] = hwb_to_srgb(hue, whiteness, blackness);
            [r, g, b, alpha]
        }
        Function::Oklab => {
            let [r, g, b] = oklab_to_srgb(
                oklab_lightness(channels[0]),
                oklab_axis(channels[1]),
                oklab_axis(channels[2]),
            );
            [r, g, b, alpha]
        }
        Function::Oklch => {
            // Chroma and hue are the polar spelling of the two a/b axes.
            let chroma = oklab_axis(channels[1]);
            let hue = hue_degrees(channels[2]).to_radians();
            let [r, g, b] = oklab_to_srgb(
                oklab_lightness(channels[0]),
                chroma * hue.cos(),
                chroma * hue.sin(),
            );
            [r, g, b, alpha]
        }
    };

    // Out-of-gamut colours are clipped channel by channel, as CSS prescribes
    // for display. `oklch(0.7 0.4 30)` is therefore the most saturated red this
    // screen has, not an error.

    Ok([
        rgba[0].clamp(0.0, 1.0),
        rgba[1].clamp(0.0, 1.0),
        rgba[2].clamp(0.0, 1.0),
        rgba[3].clamp(0.0, 1.0),
    ])
}

/// An sRGB channel: a number is 0..255, a percentage is 0..1.
fn rgb_channel(component: Component) -> Precision {
    if component.percent {
        component.number / 100.0
    } else {
        component.number / 255.0
    }
}

/// An Oklab lightness: a percentage is 0..1, a number is as written.
fn oklab_lightness(component: Component) -> Precision {
    if component.percent {
        component.number / 100.0
    } else {
        component.number
    }
}

/// A percentage channel, where a bare number counts as percentage points.
fn percentage(component: Component) -> Precision {
    (component.number / 100.0).clamp(0.0, 1.0)
}

/// An Oklab a/b axis: percentage points map onto ±0.4, numbers are as written.
fn oklab_axis(component: Component) -> Precision {
    if component.percent {
        component.number * 0.004
    } else {
        component.number
    }
}

fn hue_degrees(component: Component) -> Precision {
    component.number.rem_euclid(360.0)
}

/// Split `1 2 3 / 50%` (or `1, 2, 3, 0.5`) into three channels and an alpha.
///
/// Both spellings are legal CSS, and mixing the two is not: a comma form has no
/// slash, and a space form has no comma.
fn split_arguments(text: &str) -> Result<([Component; 3], Precision), ColorParseError> {
    let (values, alpha_text) = match text.split_once('/') {
        Some((values, alpha)) => (values, Some(alpha)),
        None => (text, None),
    };
    if alpha_text.is_some_and(|alpha| alpha.contains('/')) {
        return Err(ColorParseError::new(ColorErrorKind::Arguments));
    }

    if values.contains(',') {
        // `c, c, c` and `c, c, c, alpha`, comma-separated throughout.
        if alpha_text.is_some() {
            return Err(ColorParseError::new(ColorErrorKind::Arguments));
        }
        let mut parts = values.split(',');
        let channels = three(&mut parts)?;
        let alpha = match parts.next() {
            Some(text) => alpha_of(Some(text))?,
            None => 1.0,
        };
        if parts.next().is_some() {
            return Err(ColorParseError::new(ColorErrorKind::Arguments));
        }
        Ok((channels, alpha))
    } else {
        // `c c c` and `c c c / alpha`, separated by whitespace.
        let mut parts = values.split_whitespace();
        let channels = three(&mut parts)?;
        if parts.next().is_some() {
            return Err(ColorParseError::new(ColorErrorKind::Arguments));
        }
        Ok((channels, alpha_of(alpha_text)?))
    }
}

/// The three channels every colour function starts with.
fn three<'a>(parts: &mut impl Iterator<Item = &'a str>) -> Result<[Component; 3], ColorParseError> {
    Ok([
        component(parts.next())?,
        component(parts.next())?,
        component(parts.next())?,
    ])
}

/// One whole component; the text must be consumed completely, so `3 / 50%` is
/// not a component.
fn component(text: Option<&str>) -> Result<Component, ColorParseError> {
    let (component, consumed) = token(text)?;
    let text = text.unwrap_or_default().trim();
    if consumed != text.len() {
        return Err(ColorParseError::new(ColorErrorKind::Arguments));
    }
    Ok(component)
}

/// The alpha channel, normalized. Absent means opaque.
fn alpha_of(text: Option<&str>) -> Result<Precision, ColorParseError> {
    let Some(text) = text else {
        return Ok(1.0);
    };
    let component = component(Some(text))?;
    Ok(if component.percent {
        component.number / 100.0
    } else {
        component.number
    })
}

/// Read one component from the front of `text`, answering what it was and how
/// many bytes it used.
fn token(text: Option<&str>) -> Result<(Component, usize), ColorParseError> {
    let text = text.unwrap_or_default().trim();
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return Err(ColorParseError::new(ColorErrorKind::Arguments));
    }

    // `none`, CSS's absent component, is zero for our purposes.
    if text.len() >= 4 && text[..4].eq_ignore_ascii_case("none") {
        let tail = &text[4..];
        if tail.is_empty() || !is_value_byte(tail.as_bytes()[0]) {
            return Ok((Component::default(), 4));
        }
    }

    let mut end = 0;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        end = 1;
    }
    let mut digits = false;
    while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
        digits |= bytes[end].is_ascii_digit();
        end += 1;
    }
    if !digits {
        return Err(ColorParseError::new(ColorErrorKind::Arguments));
    }
    // Scientific notation, as CSS allows: `1e3`, `2.5e-2`.
    if end < bytes.len() && (bytes[end] == b'e' || bytes[end] == b'E') {
        let mut exponent = end + 1;
        if exponent < bytes.len() && matches!(bytes[exponent], b'+' | b'-') {
            exponent += 1;
        }
        let start = exponent;
        while exponent < bytes.len() && bytes[exponent].is_ascii_digit() {
            exponent += 1;
        }
        if exponent > start {
            end = exponent;
        }
    }

    let number = text[..end]
        .parse::<Precision>()
        .map_err(|_| ColorParseError::new(ColorErrorKind::Arguments))?;

    let tail = &text[end..];
    let (number, percent, unit) = if tail.starts_with('%') {
        (number, true, 1)
    } else if tail.len() >= 4 && tail[..4].eq_ignore_ascii_case("grad") {
        (number * 0.9, false, 4)
    } else if tail.len() >= 3 && tail[..3].eq_ignore_ascii_case("deg") {
        (number, false, 3)
    } else if tail.len() >= 3 && tail[..3].eq_ignore_ascii_case("rad") {
        (number.to_degrees(), false, 3)
    } else if tail.len() >= 4 && tail[..4].eq_ignore_ascii_case("turn") {
        (number * 360.0, false, 4)
    } else {
        (number, false, 0)
    };

    // A unit may not run into another word: `2degrees` is not `2deg`.
    if unit > 0
        && tail
            .as_bytes()
            .get(unit)
            .is_some_and(|byte| is_value_byte(*byte))
    {
        return Err(ColorParseError::new(ColorErrorKind::Arguments));
    }

    Ok((Component { number, percent }, end + unit))
}

/// Whether a byte continues a value token, so `1px` and `none-ish` are refused.
const fn is_value_byte(byte: u8) -> bool {
    !(byte.is_ascii_whitespace() || byte == b',' || byte == b'/' || byte == b')')
}

// ---------------------------------------------------------------------------
// Colour space conversions
// ---------------------------------------------------------------------------

/// HSL to sRGB, all channels normalized.
fn hsl_to_srgb(hue: Precision, saturation: Precision, lightness: Precision) -> [Precision; 3] {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let sector = hue / 60.0;
    let second = chroma * (1.0 - (sector % 2.0 - 1.0).abs());
    let (r, g, b) = match sector.floor() as i32 {
        0 | 6 => (chroma, second, 0.0),
        1 => (second, chroma, 0.0),
        2 => (0.0, chroma, second),
        3 => (0.0, second, chroma),
        4 => (second, 0.0, chroma),
        _ => (chroma, 0.0, second),
    };
    let floor = lightness - chroma / 2.0;
    [r + floor, g + floor, b + floor]
}

/// HWB to sRGB: a hue, whitened and blackened.
fn hwb_to_srgb(hue: Precision, whiteness: Precision, blackness: Precision) -> [Precision; 3] {
    if whiteness + blackness >= 1.0 {
        let grey = whiteness / (whiteness + blackness);
        return [grey; 3];
    }
    let pure = hsl_to_srgb(hue, 1.0, 0.5);
    let scale = 1.0 - whiteness - blackness;
    pure.map(|channel| channel * scale + whiteness)
}

/// Oklab to sRGB, per Björn Ottosson's published matrices.
fn oklab_to_srgb(lightness: Precision, a: Precision, b: Precision) -> [Precision; 3] {
    let l = lightness + 0.396_337_8 * a + 0.215_803_76 * b;
    let m = lightness - 0.105_561_346 * a - 0.063_854_17 * b;
    let s = lightness - 0.089_484_18 * a - 1.291_485_5 * b;

    let (l, m, s) = (l * l * l, m * m * m, s * s * s);

    [
        encode_srgb(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s),
        encode_srgb(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s),
        encode_srgb(-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s),
    ]
}

/// Linear sRGB to gamma-encoded sRGB.
fn encode_srgb(channel: Precision) -> Precision {
    if channel <= 0.003_130_8 {
        12.92 * channel
    } else {
        1.055 * channel.powf(1.0 / 2.4) - 0.055
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The grammar as published in the module table: text in, 8-bit RGBA out.
    ///
    /// The expected values are the ones a browser computes, rounded to the
    /// nearest byte. Each row is also the answer to "is this form accepted",
    /// which is why the list holds no row for `lab()` or `hsv()`.
    const CASES: &[(&str, [u8; 4])] = &[
        // Named colours, case-insensitively.
        ("red", [255, 0, 0, 255]),
        ("SteelBlue", [70, 130, 180, 255]),
        ("REBECCAPURPLE", [102, 51, 153, 255]),
        ("grey", [128, 128, 128, 255]),
        ("none", [0, 0, 0, 0]),
        ("transparent", [0, 0, 0, 0]),
        // Hex, all four lengths.
        ("#f00", [255, 0, 0, 255]),
        ("#f008", [255, 0, 0, 136]),
        ("#4c78a8", [76, 120, 168, 255]),
        ("#4c78a880", [76, 120, 168, 128]),
        ("#4C78A8", [76, 120, 168, 255]),
        // rgb() in both separators, with numbers and with percentages.
        ("rgb(76, 120, 168)", [76, 120, 168, 255]),
        ("rgb(76 120 168)", [76, 120, 168, 255]),
        ("rgba(76, 120, 168, 0.5)", [76, 120, 168, 128]),
        ("rgb(76 120 168 / 50%)", [76, 120, 168, 128]),
        ("rgb(100%, 0%, 0%)", [255, 0, 0, 255]),
        ("RGB(0 0 255)", [0, 0, 255, 255]),
        // hsl(), the legacy and the modern spelling, and angles.
        ("hsl(120, 50%, 40%)", [51, 153, 51, 255]),
        ("hsl(120 50% 40%)", [51, 153, 51, 255]),
        ("hsl(120 50 40)", [51, 153, 51, 255]),
        ("hsl(120deg 100% 50%)", [0, 255, 0, 255]),
        ("hsl(0.5turn 100% 50%)", [0, 255, 255, 255]),
        ("hsl(-120 100% 50%)", [0, 0, 255, 255]),
        // hwb().
        ("hwb(0 0% 0%)", [255, 0, 0, 255]),
        ("hwb(0 50% 50%)", [128, 128, 128, 255]),
        ("hwb(120 20% 20%)", [51, 204, 51, 255]),
        // oklab()/oklch(): the same colour, polar and rectangular.
        ("oklab(0.627955 0.224863 0.125846)", [255, 0, 0, 255]),
        ("oklch(0.627955 0.257683 29.2339)", [255, 0, 0, 255]),
        ("oklab(1 0 0)", [255, 255, 255, 255]),
        ("oklch(0 0 0)", [0, 0, 0, 255]),
        // Clamping, both ends.
        ("rgb(300, -20, 0)", [255, 0, 0, 255]),
        ("rgb(0 0 0 / 200%)", [0, 0, 0, 255]),
    ];

    fn rgba8(color: [Precision; 4]) -> [u8; 4] {
        color.map(|channel| (channel * 255.0).round() as u8)
    }

    #[test]
    fn the_published_forms_parse_to_the_browser_values() {
        let mut failures = Vec::new();
        for (text, expected) in CASES {
            match parse(text) {
                Ok(color) => {
                    let produced = rgba8(color);
                    if produced != *expected {
                        failures.push(format!("{text:?}: {produced:?}, expected {expected:?}"));
                    }
                }
                Err(error) => failures.push(format!("{text:?}: {error}")),
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn everything_outside_the_grammar_is_refused() {
        // A bare hex value used to parse: `facade` was a pink. It is the reason
        // this module exists, so it leads the list.
        for text in [
            "",
            "   ",
            "facade",
            "bada55",
            "ff0000",
            "##ff0000",
            "#ff",
            "#ff00000",
            "#ggg",
            "rebecca purple",
            "grey50",
            "lab(50 20 30)",
            "lch(50 30 20)",
            "hsv(0, 100%, 100%)",
            "color(display-p3 1 0 0)",
            "rgb(from red r g b)",
            "rgb(1, 2, 3 / 50%)",
            "rgb(1 2)",
            "rgb(1 2 3 4)",
            "rgb(1, 2, 3,)",
            "rgb(1px 2 3)",
            "rgb(1 2 3",
            "rgb()",
            "rgb(1 2 3 / )",
        ] {
            assert!(parse(text).is_err(), "{text:?} should not parse");
        }
    }

    #[test]
    fn the_error_says_what_kind_of_mistake_it_is() {
        assert_eq!(
            parse("").unwrap_err().kind(),
            ColorErrorKind::Empty,
            "an empty string is its own mistake"
        );
        assert_eq!(
            parse("facade").unwrap_err().kind(),
            ColorErrorKind::Unknown,
            "a near-miss name is a name, not a hex value"
        );
        assert_eq!(parse("#ff").unwrap_err().kind(), ColorErrorKind::HexDigits);
        assert_eq!(
            parse("hsv(0 100% 100%)").unwrap_err().kind(),
            ColorErrorKind::UnsupportedFunction
        );
        assert_eq!(
            parse("rgb(1 2)").unwrap_err().kind(),
            ColorErrorKind::Arguments
        );
    }

    #[test]
    fn every_message_reads_as_a_sentence() {
        for kind in [
            ColorErrorKind::Empty,
            ColorErrorKind::Unknown,
            ColorErrorKind::HexDigits,
            ColorErrorKind::Arguments,
            ColorErrorKind::UnsupportedFunction,
        ] {
            let message = kind.message();
            assert!(!message.is_empty());
            assert!(
                !message.ends_with('.'),
                "a message is a phrase, the caller ends the sentence: {message}"
            );
        }
    }
}
