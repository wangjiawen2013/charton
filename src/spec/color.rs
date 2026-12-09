//! A colour written in a document, checked when the document is read.
//!
//! Every colour in the spec is a [`CssColor`] rather than a `String`, which is
//! the whole point: a document that names a colour Charton cannot parse does
//! not reach validation, let alone lowering. Before this type existed,
//! `"color": "facade"` was six hex digits without a `#`, so the typo became a
//! pink mark instead of a diagnostic.
//!
//! The type stores the text the author wrote, not the parsed channels: a
//! document round-trips to the same bytes, so `"steelblue"` does not come back
//! as `"rgba(70,130,180,1.000)"`. Parsing happens once on the way in and once
//! when the mark is built.

use core::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use crate::visual::color::SingleColor;
use crate::visual::css_color::{ColorErrorKind, ColorParseError};

/// A colour in a document, checked when the document is read.
///
/// Any of: a named colour (`"steelblue"`), a hex value (`"#4c78a8"`,
/// `"#4c78a880"`), or an `rgb()`, `hsl()`, `hwb()`, `oklab()` or `oklch()`
/// function, with `none` and `transparent` for the absent colour. Anything else
/// — a bare hex value without `#`, `lab()`, `hsv()` — is refused where it is
/// written, so a typo becomes a diagnostic instead of a wrong colour.
///
/// The text the author wrote is what is kept: a document round-trips to the
/// same bytes, so `"steelblue"` does not come back as
/// `"rgba(70,130,180,1.000)"`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, JsonSchema)]
#[serde(transparent)]
// Published JSON is a colour string, so the schema is a string. Asking for
// `String`'s schema directly keeps the committed schema free of a `$ref` that
// says nothing an editor can use.
#[schemars(inline)]
pub struct CssColor(String);

impl CssColor {
    /// Check `text` and keep it.
    ///
    /// # Errors
    ///
    /// Returns [`ColorParseError`] when `text` is not a colour this crate reads.
    pub fn new(text: impl Into<String>) -> Result<Self, ColorParseError> {
        let text = text.into();
        // The parse answers the question; the channels it returns are a
        // by-product, since the winner is the text the author wrote.
        SingleColor::new(&text)?;
        Ok(Self(text))
    }

    /// The colour as the document spelled it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The channels to draw with.
    #[must_use]
    pub fn to_single_color(&self) -> SingleColor {
        SingleColor::new(&self.0).unwrap_or_else(|error| {
            // Unreachable: the only constructors parse first. A `CssColor`
            // that stopped parsing means a `CssColor` was built without going
            // through `new`, which no code can do.
            debug_assert!(false, "a `CssColor` that no longer parses: {error}");
            SingleColor::none()
        })
    }
}

impl fmt::Display for CssColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for CssColor {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<&CssColor> for SingleColor {
    fn from(color: &CssColor) -> Self {
        color.to_single_color()
    }
}

impl TryFrom<&str> for CssColor {
    type Error = ColorParseError;

    fn try_from(text: &str) -> Result<Self, Self::Error> {
        Self::new(text)
    }
}

impl core::str::FromStr for CssColor {
    type Err = ColorParseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::new(text)
    }
}

impl<'de> Deserialize<'de> for CssColor {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        Self::new(&text).map_err(|error| {
            // The prefix and the quoting are a contract with
            // `validate::messages`, which turns them into `E_COLOR` (a
            // misspelling) or `E_UNSUPPORTED_FIELD` (valid CSS, not ours) at
            // the pointer the deserialiser is currently at.
            let verdict = match error.kind() {
                ColorErrorKind::UnsupportedFunction => "unsupported",
                _ => "invalid",
            };
            serde::de::Error::custom(format!("{verdict} colour `{text}`: {error}"))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visual::css_color::ColorErrorKind;

    #[test]
    fn a_colour_round_trips_as_the_text_that_was_written() {
        let color = CssColor::new("SteelBlue").expect("a named colour");
        assert_eq!(color.as_str(), "SteelBlue");
        assert_eq!(
            serde_json::to_string(&color).expect("serialises"),
            "\"SteelBlue\"",
            "the author's spelling survives a round trip"
        );
        assert_eq!(
            color.to_single_color(),
            SingleColor::literal("steelblue"),
            "case is ignored when drawing"
        );
    }

    #[test]
    fn an_unreadable_colour_cannot_be_constructed() {
        let error = CssColor::new("facade").expect_err("six hex digits without `#`");
        assert_eq!(error.kind(), ColorErrorKind::Unknown);
        assert!("facade".parse::<CssColor>().is_err());
        assert!(CssColor::try_from("#4c78a8").is_ok());
    }

    #[test]
    fn deserialising_reports_the_bad_text_and_the_reason() {
        let error = serde_json::from_str::<CssColor>("\"facade\"").expect_err("must refuse");
        let message = error.to_string();
        assert!(message.contains("invalid colour `facade`"), "{message}");
        assert!(message.contains("expected a colour name"), "{message}");
    }

    #[test]
    fn a_non_string_is_a_type_error_not_a_colour_error() {
        let error = serde_json::from_str::<CssColor>("12").expect_err("must refuse");
        assert!(error.to_string().contains("invalid type"), "{error}");
    }
}
