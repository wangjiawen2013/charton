//! The spec's data model.
//!
//! Field names are Vega-Lite v5's and keep Vega-Lite's meaning; the only
//! additions sit behind the top-level `charton` key (see [`ChartonExt`]).
//!
//! Every struct denies unknown fields: a misspelled key is an error rather than
//! an ignored property, which is what makes a document reviewable.
use std::fmt;

use crate::core::data::SemanticType;
use crate::spec::color::CssColor;
use schemars::JsonSchema;
use serde::de::{self, Deserializer, Visitor};
use serde::{Deserialize, Serialize};

/// The schema URL this build writes into newly emitted specs.
///
/// Charton's own, not Vega-Lite's: a document that named the official schema
/// would be validated against the *full* language and then fail here. The
/// string also carries the spec version, which is decoupled from the crate
/// version.
///
/// A version token, not a download: nothing commits the schema or serves this
/// path. `charton schema` prints the schema this build reads.
pub const SPEC_SCHEMA_URL: &str = "https://charton.dev/schema/charton-v0.schema.json";

/// The spec version this build understands.
pub const SUPPORTED_SPEC_VERSION: &str = "v0";

/// A chart definition.
///
/// ```json
/// {
///   "data": { "url": "sales.csv" },
///   "mark": "line",
///   "encoding": { "x": { "field": "month" }, "y": { "field": "revenue" } }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Spec {
    /// Spec version carrier. Absent means "the version this build supports";
    /// present and unknown is an error, never a silent reinterpretation.
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,

    /// Where the rows come from.
    ///
    /// Required on the document root; layers inherit it and must not repeat it.
    /// Reading the rows is the caller's job — the core only ever sees an
    /// already-normalised dataset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Data>,

    /// What to draw, in Vega-Lite's vocabulary.
    ///
    /// Optional because Charton-only marks are written under
    /// [`ChartonExt::mark`] instead. Exactly one of the two must be present;
    /// writing both is an error rather than a precedence rule nobody remembers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<Mark>,

    /// Which field goes where. Omitted when empty, so a layer that inherits
    /// every channel stays one line.
    #[serde(default, skip_serializing_if = "Encoding::is_empty")]
    pub encoding: Encoding,

    /// Layers drawn on one set of axes.
    ///
    /// A document is either one mark or a list of layers, never both. Layers
    /// inherit `data`, `transform` and `encoding` from the root; a layer's own
    /// encoding wins channel by channel.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layer: Vec<Spec>,

    /// Split the chart into panels by a field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facet: Option<FacetDef>,

    /// Data transformations, applied in order before the mark draws.
    ///
    /// An array because order is meaning: filtering before aggregating is not
    /// the same chart as aggregating before filtering.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transform: Vec<Transform>,

    /// Charton extensions, always explicit and always namespaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charton: Option<ChartonExt>,

    /// Human-readable chart title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,

    /// Accessible description, also written into the SVG's `<desc>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,

    /// Built-in colour scheme.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<ThemeName>,

    /// Chart-wide appearance: palette, legend, grid, background, margins.
    ///
    /// Everything that changes how the *whole canvas* looks lives here, so a
    /// document is reproducible without the command line that wrote it. The
    /// canvas itself (pixel size, raster density, font scale) stays with the
    /// entry point: a document describes a chart, not a screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<Config>,
}

impl Spec {
    /// The mark this document asks for, when it asks for exactly one.
    ///
    /// `None` means the document is ambiguous (both or neither); [`crate::spec::validate`]
    /// reports that as `E_MARK_SOURCE`.
    #[must_use]
    pub fn resolved_mark(&self) -> Option<SpecMark> {
        match (
            self.mark.as_ref(),
            self.charton
                .as_ref()
                .and_then(|ext| ext.mark.as_ref())
                .map(ExtensionMarkSpec::mark),
        ) {
            (Some(Mark::Type(mark)), None) => Some(SpecMark::Vega(*mark)),
            (Some(Mark::Def(def)), None) => Some(SpecMark::Vega(def.mark_type)),
            (None, Some(mark)) => Some(SpecMark::Extension(mark)),
            _ => None,
        }
    }

    /// The extension scalar: the field named by `charton.z`.
    #[must_use]
    pub fn scalar_field(&self) -> Option<&str> {
        self.charton.as_ref()?.z.as_deref()
    }

    /// The fixed mark colour, from either spelling of `mark`.
    #[must_use]
    pub fn mark_color(&self) -> Option<&CssColor> {
        self.mark_def().and_then(|def| def.color.as_ref())
    }

    /// The object form of `mark`, when the document uses it.
    ///
    /// The shorthand `"mark": "line"` fixes nothing, so every style question
    /// about it answers `None` and the mark keeps its own defaults.
    #[must_use]
    pub fn mark_def(&self) -> Option<&MarkDef> {
        match self.mark.as_ref()? {
            Mark::Def(def) => Some(def),
            Mark::Type(_) => None,
        }
    }

    /// The object form of `charton.mark`, when the document uses it.
    #[must_use]
    pub fn extension_mark_def(&self) -> Option<&ExtensionMarkDef> {
        match self.charton.as_ref()?.mark.as_ref()? {
            ExtensionMarkSpec::Def(def) => Some(def),
            ExtensionMarkSpec::Type(_) => None,
        }
    }

    /// A mark-level parameter, wherever the document spells it.
    ///
    /// A Vega-Lite mark property (`stroke`, `size`, ...) is read from `mark`; a
    /// Charton-only knob (`layout`, `bandwidth`, ...) from `charton.params`.
    /// One question, one answer, from either spelling of the mark.
    #[must_use]
    pub fn mark_params(&self) -> Option<&MarkParams> {
        self.charton.as_ref()?.params.as_ref()
    }

    /// The chart-wide appearance, defaulted so callers never handle `None`.
    #[must_use]
    pub fn config(&self) -> Config {
        self.config.clone().unwrap_or_default()
    }

    /// The spec version named by `$schema`, or [`SUPPORTED_SPEC_VERSION`] when
    /// the document omits it.
    ///
    /// Returns the raw URL when it is not a recognised Charton schema URL; the
    /// caller turns that into a diagnostic with the supported range.
    #[must_use]
    pub fn declared_version(&self) -> Option<&str> {
        let schema = self.schema.as_deref()?;
        Some(schema.rsplit('/').next().unwrap_or(schema))
    }
}

/// The mark a document resolved to.
///
/// Exactly one of `mark` and `charton.mark` may be present, so a resolved mark
/// is unambiguous by construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecMark {
    /// A mark that shares Vega-Lite's name and meaning.
    Vega(MarkType),
    /// A mark that only Charton has.
    Extension(ExtensionMark),
}

impl SpecMark {
    /// The wire name, for diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Vega(mark) => mark.as_str(),
            Self::Extension(mark) => mark.as_str(),
        }
    }
}

/// The built-in themes.
///
/// A closed set, because a theme is a whole visual system rather than a pile of
/// colours; anything finer belongs in the Rust API's builder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ThemeName {
    /// Dark ink on a white page.
    Light,
    /// Light ink on a dark page.
    Dark,
}

impl ThemeName {
    /// Every theme a document may name.
    pub const ALL: &[Self] = &[Self::Light, Self::Dark];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// The core theme.
    #[must_use]
    pub fn to_core(self) -> crate::theme::Theme {
        match self {
            Self::Light => crate::theme::Theme::light(),
            Self::Dark => crate::theme::Theme::dark(),
        }
    }
}

/// How a chart is split into panels.
///
/// Two layouts, both from Vega-Lite: `field` wraps into a grid, `row` + `column`
/// makes an explicit matrix. Anything else is refused rather than approximated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FacetDef {
    /// Wrap panels by this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,

    /// Rows of the matrix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,

    /// Columns of the matrix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,

    /// Column count for the wrap layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<usize>,
}

/// How facet panels share their scales.
///
/// Vega-Lite expresses this with `resolve.scale`; Charton keeps the one knob a
/// chart needs and writes it under `charton`, where its own fields live.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum FacetStrategySpec {
    /// Every panel uses the same scales.
    Fixed,
    /// Each panel fits its own data on both axes.
    Free,
    /// Each panel fits its own x range; y is shared.
    FreeX,
    /// Each panel fits its own y range; x is shared.
    FreeY,
}

impl FacetStrategySpec {
    /// Every strategy a document may name.
    pub const ALL: &[Self] = &[Self::Fixed, Self::Free, Self::FreeX, Self::FreeY];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Free => "free",
            Self::FreeX => "free-x",
            Self::FreeY => "free-y",
        }
    }

    /// The core's strategy.
    #[must_use]
    pub const fn to_core(self) -> crate::facets::FacetStrategy {
        use crate::facets::FacetStrategy;

        match self {
            Self::Fixed => FacetStrategy::Fixed,
            Self::Free => FacetStrategy::Free,
            Self::FreeX => FacetStrategy::FreeX,
            Self::FreeY => FacetStrategy::FreeY,
        }
    }
}

/// A data reference.
///
/// Exactly one of `url` and `values` must be present. `url` is a *path*, not a
/// web address: arbitrary URLs are rejected, and a relative path resolves
/// against the spec file's directory, not the process's working directory. The
/// path may name a delimited table, NDJSON, or a GeoJSON FeatureCollection for
/// `charton.coord: geo`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Data {
    /// Path to a CSV, NDJSON or GeoJSON file, relative to the spec file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,

    /// Inline rows, size-limited. Flat scalar cells only — nesting is not a
    /// shape a chart can encode, and allowing it invites reading it as a
    /// program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<InlineRow>>,
}

/// One inline row: column name to scalar cell.
pub type InlineRow = std::collections::BTreeMap<String, InlineValue>;

/// A scalar cell of inline data.
///
/// The three scalars JSON has, plus null. Anything structured is rejected with a
/// message that says so, rather than the "data did not match any variant" an
/// untagged enum produces.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum InlineValue {
    /// JSON `null`, i.e. a missing value.
    Null(()),
    /// A boolean.
    Bool(bool),
    /// A number.
    Number(f64),
    /// A string, including ISO dates.
    Text(String),
}

impl<'de> Deserialize<'de> for InlineValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct Cell;

        impl<'de> Visitor<'de> for Cell {
            type Value = InlineValue;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a number, a string, a boolean or null")
            }

            fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
                Ok(InlineValue::Bool(value))
            }

            fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
                Ok(InlineValue::Number(value as f64))
            }

            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
                Ok(InlineValue::Number(value as f64))
            }

            fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E> {
                Ok(InlineValue::Number(value))
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
                Ok(InlineValue::Text(value.to_owned()))
            }

            fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
                Ok(InlineValue::Text(value))
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(InlineValue::Null(()))
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(InlineValue::Null(()))
            }

            fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
            where
                D: Deserializer<'de>,
            {
                InlineValue::deserialize(deserializer)
            }

            fn visit_seq<A>(self, _values: A) -> Result<Self::Value, A::Error>
            where
                A: de::SeqAccess<'de>,
            {
                Err(de::Error::custom(
                    "a chart cell is a number, a string, a boolean or null, not a list",
                ))
            }

            fn visit_map<A>(self, _values: A) -> Result<Self::Value, A::Error>
            where
                A: de::MapAccess<'de>,
            {
                Err(de::Error::custom(
                    "a chart cell is a number, a string, a boolean or null, not an object",
                ))
            }
        }

        deserializer.deserialize_any(Cell)
    }
}

/// How a mark is written.
///
/// Both Vega-Lite spellings are accepted: the shorthand `"mark": "line"` and the
/// object form that can carry mark properties.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Mark {
    /// `"mark": "line"`
    Type(MarkType),
    /// `"mark": {"type": "line", "color": "#4c78a8"}`
    Def(MarkDef),
}

// Hand-written on purpose. A derived untagged enum reports
// "data did not match any variant of untagged enum Mark", which tells the
// reader nothing and tells an agent even less. Naming the rejected mark and
// listing what is valid is the whole point of the diagnostic.
impl<'de> Deserialize<'de> for Mark {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;

        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::String(name) => {
                MarkType::from_wire(&name).map(Mark::Type).ok_or_else(|| {
                    D::Error::custom(format!(
                        "unknown mark `{name}`; expected one of: {}",
                        candidate_list(MarkType::ALL.iter().map(|mark| mark.as_str()))
                    ))
                })
            }
            value @ serde_json::Value::Object(_) => {
                located(value).map(Mark::Def).map_err(D::Error::custom)
            }
            other => Err(D::Error::custom(format!(
                "`mark` must be a mark name or an object, found {}",
                json_type_name(&other)
            ))),
        }
    }
}

/// Read a nested object, keeping the path of the field that failed.
///
/// The outer deserialiser's path stops at the key it just read (`mark`), so a
/// statement about one property inside the object would lose its address. The
/// `at <path>: ` prefix is the contract `validate::messages` unwraps again.
fn located<T>(value: serde_json::Value) -> Result<T, String>
where
    T: serde::de::DeserializeOwned,
{
    serde_path_to_error::deserialize(value).map_err(|error| {
        let path = error.path().to_string();
        let message = error.inner().to_string();
        if path.is_empty() || path == "." {
            message
        } else {
            format!("at {path}: {message}")
        }
    })
}

/// Rendering helper shared by the hand-written deserializers.
fn candidate_list<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names.collect::<Vec<_>>().join(", ")
}

/// A human name for a JSON value's kind, for `expected X, found Y` messages.
const fn json_type_name(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "a boolean",
        serde_json::Value::Number(_) => "a number",
        serde_json::Value::String(_) => "a string",
        serde_json::Value::Array(_) => "an array",
        serde_json::Value::Object(_) => "an object",
    }
}

/// Marks that share Vega-Lite's name and meaning.
///
/// Charton-only marks are **not** listed here; they belong to
/// [`ChartonExt::mark`], so a name can never be read two ways.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum MarkType {
    /// A scatter-plot symbol.
    Point,
    /// A connected line through the rows in x order.
    Line,
    /// A bar from the baseline to the value.
    Bar,
    /// A filled area between the line and the baseline.
    Area,
    /// A rectangle covering a bin or a category cell.
    Rect,
    /// A single line segment, horizontal or vertical.
    Rule,
    /// A text label at the encoded position.
    Text,
    /// A short tick at the encoded position.
    Tick,
    /// A composite mark: quartile box plus whiskers.
    Boxplot,
    /// A composite mark: a point estimate with its interval.
    Errorbar,
}

impl MarkType {
    /// Every supported Vega-Lite mark name, in the order help text shows them.
    pub const ALL: &[Self] = &[
        Self::Point,
        Self::Line,
        Self::Bar,
        Self::Area,
        Self::Rect,
        Self::Rule,
        Self::Text,
        Self::Tick,
        Self::Boxplot,
        Self::Errorbar,
    ];

    /// The wire name, identical to Vega-Lite's.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Point => "point",
            Self::Line => "line",
            Self::Bar => "bar",
            Self::Area => "area",
            Self::Rect => "rect",
            Self::Rule => "rule",
            Self::Text => "text",
            Self::Tick => "tick",
            Self::Boxplot => "boxplot",
            Self::Errorbar => "errorbar",
        }
    }

    /// Parse a wire name, or `None` when it is not a supported mark.
    ///
    /// Charton-only marks deliberately do not resolve here: they belong to
    /// [`ChartonExt::mark`] and must not be readable as a Vega-Lite mark.
    #[must_use]
    pub fn from_wire(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|mark| mark.as_str() == name)
    }
}

/// The object form of a mark.
///
/// These are Vega-Lite v5's mark properties, with Vega-Lite's meaning. A knob
/// Vega-Lite has no name for is a Charton parameter and lives in
/// [`ChartonExt::params`], so a document never invents a property next to a
/// standard one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct MarkDef {
    /// Which mark to draw.
    #[serde(rename = "type")]
    pub mark_type: MarkType,

    /// Fixed fill/stroke colour, e.g. `"#4c78a8"` or `"steelblue"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<CssColor>,

    /// Fixed mark size: radius for points, width for bars, stroke width for lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,

    /// Fixed opacity in `0.0..=1.0`. A property here, not an encoding channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,

    /// Outline colour, for the marks that draw an outline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<CssColor>,

    /// Outline width in device pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_width: Option<f64>,

    /// Outline dash pattern: `[dash, gap]` in device pixels, `[]` for solid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_dash: Option<Vec<f64>>,

    /// Fixed symbol shape. A *fixed* shape is a property; which shape each row
    /// gets is the `shape` encoding channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<ShapeSpec>,

    /// How a line joins its points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interpolate: Option<InterpolateSpec>,
}

// ---------------------------------------------------------------------------
// The published transform catalogue
// ---------------------------------------------------------------------------

/// One row of the transform catalogue.
///
/// Written next to the entry types it describes, so an agent can ask "what can
/// `transform` hold?" without reading a schema it cannot navigate. A test keeps
/// this list and [`Transform::kind`] equal.
#[derive(Debug, Clone, Copy)]
pub struct TransformInfo {
    /// The wire name.
    pub name: &'static str,
    /// `"vega"` or `"charton"`.
    pub namespace: &'static str,
    /// Keys an entry must carry.
    pub required: &'static [&'static str],
    /// Keys an entry may carry.
    pub optional: &'static [&'static str],
    /// What it computes, in one sentence.
    pub description: &'static str,
}

/// Every transform a document may hold.
pub const TRANSFORM_CATALOGUE: &[TransformInfo] = &[
    TransformInfo {
        name: "filter",
        namespace: "vega",
        required: &["filter"],
        optional: &[],
        description: "Keep only the rows a predicate accepts (`field` plus `equal`, `range` or `oneOf`).",
    },
    TransformInfo {
        name: "fold",
        namespace: "vega",
        required: &["fold"],
        optional: &["as"],
        description: "Turn several columns into a `key`/`value` pair.",
    },
    TransformInfo {
        name: "aggregate",
        namespace: "vega",
        required: &["aggregate"],
        optional: &["groupby"],
        description: "Collapse rows into one per group, computing the listed measures.",
    },
    TransformInfo {
        name: "bin",
        namespace: "vega",
        required: &["bin", "field"],
        optional: &["as"],
        description: "Write the edges of each row's bin as two columns.",
    },
    TransformInfo {
        name: "window",
        namespace: "vega",
        required: &["window"],
        optional: &["groupby"],
        description: "Add a column from the row's position in its group (rank, cume_dist, cumulative_sum, row_number).",
    },
    TransformInfo {
        name: "density",
        namespace: "charton",
        required: &["op", "field"],
        optional: &[
            "as",
            "group-by",
            "bandwidth",
            "kernel",
            "cumulative",
            "counts",
            "trim",
        ],
        description: "A one-dimensional kernel density curve, one per group.",
    },
    TransformInfo {
        name: "density-2d",
        namespace: "charton",
        required: &["op", "x", "y"],
        optional: &["as", "grid-size", "bandwidth", "padding"],
        description: "A kernel density on a two-dimensional grid.",
    },
    TransformInfo {
        name: "contour",
        namespace: "charton",
        required: &["op", "x", "y", "z"],
        optional: &["as", "level-as", "levels"],
        description: "Iso-lines of an x/y/z surface.",
    },
    TransformInfo {
        name: "band",
        namespace: "charton",
        required: &["op", "value", "width"],
        optional: &[
            "as",
            "center",
            "group",
            "side",
            "scale",
            "band-width",
            "overlap",
            "span",
            "split",
            "position",
        ],
        description: "A ribbon of a given width around a curve: half a violin, a ridge.",
    },
    TransformInfo {
        name: "quantile-box",
        namespace: "charton",
        required: &["op", "value"],
        optional: &[
            "as",
            "category",
            "group",
            "width",
            "box-width",
            "span",
            "position",
        ],
        description: "The inter-quartile box outline of a distribution.",
    },
];

/// How a Charton-only mark is written.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum ExtensionMarkSpec {
    /// `"charton": {"mark": "density"}`
    Type(ExtensionMark),
    /// `"charton": {"mark": {"type": "density", "opacity": 0.5}}`
    Def(ExtensionMarkDef),
}

impl ExtensionMarkSpec {
    /// The mark this names.
    #[must_use]
    pub const fn mark(&self) -> ExtensionMark {
        match self {
            Self::Type(mark) => *mark,
            Self::Def(def) => def.mark_type,
        }
    }
}

// Hand-written for the same reason as `Mark`: "data did not match any variant"
// tells a reader nothing, and names the wrong place (the key is `charton.mark`).
impl<'de> Deserialize<'de> for ExtensionMarkSpec {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;

        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::String(name) => ExtensionMark::from_wire(&name)
                .map(Self::Type)
                .ok_or_else(|| {
                    D::Error::custom(format!(
                        "unknown Charton mark `{name}`; expected one of: {}",
                        candidate_list(ExtensionMark::ALL.iter().map(|mark| mark.as_str()))
                    ))
                }),
            value @ serde_json::Value::Object(_) => {
                located(value).map(Self::Def).map_err(D::Error::custom)
            }
            other => Err(D::Error::custom(format!(
                "`charton.mark` must be a mark name or an object, found {}",
                json_type_name(&other)
            ))),
        }
    }
}

/// The object form of a Charton-only mark.
///
/// The same properties as [`MarkDef`], because a fixed colour is a fixed colour
/// whichever namespace the mark lives in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ExtensionMarkDef {
    /// Which mark to draw.
    #[serde(rename = "type")]
    pub mark_type: ExtensionMark,

    /// Fixed fill/stroke colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<CssColor>,

    /// Fixed mark size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,

    /// Fixed opacity in `0.0..=1.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,

    /// Outline colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<CssColor>,

    /// Outline width in device pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_width: Option<f64>,

    /// Outline dash pattern.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_dash: Option<Vec<f64>>,

    /// Fixed symbol shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<ShapeSpec>,

    /// How a line joins its points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interpolate: Option<InterpolateSpec>,
}

/// A fixed symbol shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ShapeSpec {
    /// A circle.
    Circle,
    /// A square.
    Square,
    /// A triangle.
    Triangle,
    /// A five-pointed star.
    Star,
    /// A diamond.
    Diamond,
    /// A pentagon.
    Pentagon,
    /// A hexagon.
    Hexagon,
    /// An octagon.
    Octagon,
}

impl ShapeSpec {
    /// Every shape a mark may fix.
    pub const ALL: &[Self] = &[
        Self::Circle,
        Self::Square,
        Self::Triangle,
        Self::Star,
        Self::Diamond,
        Self::Pentagon,
        Self::Hexagon,
        Self::Octagon,
    ];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Circle => "circle",
            Self::Square => "square",
            Self::Triangle => "triangle",
            Self::Star => "star",
            Self::Diamond => "diamond",
            Self::Pentagon => "pentagon",
            Self::Hexagon => "hexagon",
            Self::Octagon => "octagon",
        }
    }
}

/// How a line joins its points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum InterpolateSpec {
    /// Straight segments, the default.
    Linear,
    /// Hold each value until the next point (an ECDF).
    #[serde(rename = "step")]
    Step,
    /// Jump to the next value before it is reached.
    #[serde(rename = "step-before")]
    StepBefore,
}

impl InterpolateSpec {
    /// Every interpolation a line may name.
    pub const ALL: &[Self] = &[Self::Linear, Self::Step, Self::StepBefore];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Step => "step",
            Self::StepBefore => "step-before",
        }
    }
}

/// Charton-only capabilities, in their own namespace.
///
/// A document with a `charton` key is deliberately **not** valid Vega-Lite, so
/// no other tool will silently misread it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ChartonExt {
    /// A mark that Vega-Lite has no name for, in either spelling.
    ///
    /// `"density"` names the mark; `{"type": "density", "color": ...}` carries
    /// its style, exactly like the Vega-Lite `mark` object. Two namespaces, one
    /// shape, so a style question has one answer whichever mark it is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<ExtensionMarkSpec>,

    /// The scalar field a mark needs but no encoding channel carries.
    ///
    /// Only `contour` uses it: iso-lines need a height, and `x`/`y` are already
    /// the two grid axes. Required for `contour`, refused everywhere else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z: Option<String>,

    /// Mark-level knobs Vega-Lite has no name for.
    ///
    /// One typed record rather than a dozen top-level keys, so the document says
    /// "this is a Charton-only parameter" once. A parameter the chosen mark does
    /// not use is refused, exactly like `z`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<MarkParams>,

    /// Swap the horizontal and vertical axes.
    ///
    /// A flip is a property of the whole chart, not of one layer: every layer,
    /// axis and domain turns with it. A horizontal bar chart, a dumbbell or a
    /// horizontal violin is the same document with `flip: true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flip: Option<bool>,

    /// Coordinate system. Omitted means Cartesian.
    ///
    /// `polar` turns the same rows into a rose chart (`x` is the angle) or,
    /// with `x` omitted and a `bar` mark, a pie/donut (`y` is the slice size).
    /// `geo` projects a `polygon` mark whose data came from a GeoJSON source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coord: Option<CoordSpec>,

    /// Inner radius ratio for polar coordinates, `0.0..=1.0`.
    ///
    /// `0.0` draws a pie; a larger value opens the centre into a donut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner_radius: Option<f64>,

    /// Angle the first polar slice starts at, in degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_angle: Option<f64>,

    /// Angle the polar sweep ends at, in degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_angle: Option<f64>,

    /// How facet panels share their scales.
    ///
    /// Omitted means every panel shares one scale per axis (`fixed`). A free
    /// strategy is refused without a `facet`, because it would describe
    /// nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facet_strategy: Option<FacetStrategySpec>,
}

/// Mark-level knobs that Vega-Lite has no property for.
///
/// Every field is optional and every mark reads only the ones it draws with:
/// `layout` places symbols, `bandwidth` smooths a density, `capLength` sizes an
/// error bar's caps. [`crate::spec::validate`] refuses a parameter on a mark
/// that would ignore it, so a typo in `params` can never be silently accepted.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct MarkParams {
    /// Where symbols go when they would overlap: `standard`, `jitter`,
    /// `beeswarm` or `quasirandom`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<PointLayoutSpec>,
    /// How a quasirandom layout pairs rows: `tukey` or `pseudorandom`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quasirandom: Option<String>,
    /// Band width as a fraction of the available slot, `0.0..=1.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark_width: Option<f64>,
    /// Heatmap cell padding in device pixels; negative opens a gap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell_padding: Option<f64>,
    /// Turn counts into proportions before drawing.
    ///
    /// Read by `bar` and `hist`: a histogram normalises its counts so the bars
    /// sum to one; a bar chart normalises each x cell across its colour series.
    /// Stacking is a separate request (`encoding.y.stack`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize: Option<bool>,
    /// Error bar cap length in device pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap_length: Option<f64>,
    /// Draw the error bar's centre mark.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center: Option<bool>,
    /// Draw a boxplot's outlier points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outliers: Option<bool>,
    /// Outlier point colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outlier_color: Option<CssColor>,
    /// Outlier point size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outlier_size: Option<f64>,
    /// Text anchor: `start`, `middle` or `end`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    /// Text weight: `normal`, `bold`, or `100`..`900`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<String>,
    /// Italic text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    /// Smooth a line with LOESS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loess: Option<bool>,
    /// LOESS bandwidth, `0.0..=1.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loess_bandwidth: Option<f64>,
    /// Kernel bandwidth in data units, for `density` and `violin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bandwidth: Option<f64>,
    /// Kernel: `normal`, `epanechnikov` or `uniform`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kernel: Option<KernelSpec>,
    /// Cumulative density instead of a density.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cumulative: Option<bool>,
    /// Smoothed counts instead of a density.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts: Option<bool>,
    /// Trim the curve to the observed range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<bool>,
    /// Cells per axis for `density_2d`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid_size: Option<usize>,
    /// Iso-lines for `contour`: a count, or explicit values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels: Option<LevelsSpec>,
    /// Which half of a violin to draw: `left`, `right` or `both`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<BandSideSpec>,
    /// How a violin's width is scaled: `global` or `per-group`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<BandScaleSpec>,
    /// How far neighbouring violins may overlap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlap: Option<f64>,
    /// Fraction of the slot a violin occupies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<f64>,
    /// Split a violin into two halves, one per colour group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split: Option<bool>,
    /// Extra space between side-by-side marks, in device pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing: Option<f64>,
    /// Tick length in device pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band_size: Option<f64>,
}

/// Where overlapping symbols are placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PointLayoutSpec {
    /// No displacement: the rows sit where the data says.
    Standard,
    /// A small deterministic offset, so overlapping symbols stay countable.
    Jitter,
    /// Displace along one axis until the symbol finds empty space.
    Beeswarm,
    /// A space-filling arrangement for dense clouds.
    Quasirandom,
}

impl PointLayoutSpec {
    /// Every layout a point mark may name.
    pub const ALL: &[Self] = &[
        Self::Standard,
        Self::Jitter,
        Self::Beeswarm,
        Self::Quasirandom,
    ];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Jitter => "jitter",
            Self::Beeswarm => "beeswarm",
            Self::Quasirandom => "quasirandom",
        }
    }
}

/// Which half of a symmetric mark to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum BandSideSpec {
    /// Both halves, mirrored.
    Both,
    /// The left half only.
    Left,
    /// The right half only.
    Right,
}

impl BandSideSpec {
    /// Every side a band may name.
    pub const ALL: &[Self] = &[Self::Both, Self::Left, Self::Right];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// How a symmetric mark's width is scaled across groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum BandScaleSpec {
    /// One scale for every group, so widths compare.
    Global,
    /// Each group fills its own slot.
    PerGroup,
}

impl BandScaleSpec {
    /// Every scale a band may name.
    pub const ALL: &[Self] = &[Self::Global, Self::PerGroup];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::PerGroup => "per-group",
        }
    }
}

/// A kernel for kernel-density estimation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum KernelSpec {
    /// The Gaussian kernel.
    Normal,
    /// The Epanechnikov kernel.
    Epanechnikov,
    /// A box kernel.
    Uniform,
}

impl KernelSpec {
    /// Every kernel a density may name.
    pub const ALL: &[Self] = &[Self::Normal, Self::Epanechnikov, Self::Uniform];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Epanechnikov => "epanechnikov",
            Self::Uniform => "uniform",
        }
    }
}

/// A contour's iso-lines: how many, or which ones.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum LevelsSpec {
    /// A count; the levels are chosen from the data.
    Count(usize),
    /// Explicit level values.
    Values(Vec<f64>),
}

/// A coordinate system a document may name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CoordSpec {
    /// Ordinary x/y axes.
    Cartesian,
    /// Radius and angle.
    Polar,
    /// Longitude/latitude with a map projection, for GeoJSON-backed polygons.
    Geo,
}

impl CoordSpec {
    /// Every coordinate system the dialect accepts.
    pub const ALL: &[Self] = &[Self::Cartesian, Self::Polar, Self::Geo];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cartesian => "cartesian",
            Self::Polar => "polar",
            Self::Geo => "geo",
        }
    }
}

/// Marks that exist only in Charton.
///
/// A mark is a *visual primitive*, not a chart recipe: `beeswarm` is
/// `point` under a placement strategy ([`MarkParams::layout`]) and a quantile box
/// is a `polygon` under the `quantile-box` transform, so neither is a mark.
/// Everything a reader would call a chart type is a composition of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum ExtensionMark {
    /// An arbitrary closed polygon from encoded vertices.
    #[serde(rename = "polygon")]
    Polygon,
    /// An open path from encoded vertices.
    #[serde(rename = "path")]
    Path,
    /// A kernel density estimate plus its mirrored band.
    #[serde(rename = "violin")]
    Violin,
    /// A one-dimensional kernel density estimate.
    #[serde(rename = "density")]
    Density,
    /// A two-dimensional density field.
    #[serde(rename = "density_2d")]
    Density2d,
    /// Iso-lines of a two-dimensional density field.
    #[serde(rename = "contour")]
    Contour,
    /// A histogram on a continuous position.
    #[serde(rename = "hist")]
    Hist,
}

impl ExtensionMark {
    /// Every supported extension mark name.
    pub const ALL: &[Self] = &[
        Self::Polygon,
        Self::Path,
        Self::Violin,
        Self::Density,
        Self::Density2d,
        Self::Contour,
        Self::Hist,
    ];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Polygon => "polygon",
            Self::Path => "path",
            Self::Violin => "violin",
            Self::Density => "density",
            Self::Density2d => "density_2d",
            Self::Contour => "contour",
            Self::Hist => "hist",
        }
    }

    /// Parse a wire name, or `None` when it is not an extension mark.
    #[must_use]
    pub fn from_wire(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|mark| mark.as_str() == name)
    }
}

/// Channels a mark cannot render, however plausible they look.
///
/// `text` on a point draws nothing; `shape` only means something for symbols;
/// `y2` is a span only area, bar, rule and errorbar can draw; `pathGroup` is how
/// a line knows which rows form one path.
///
/// A layer **inherits only what it can draw**: the primary's `y2` does not leak
/// into a point layer, which is what makes a rule-plus-points dumbbell one
/// document instead of a hand-split one.
#[must_use]
pub fn forbidden_channels(mark: SpecMark) -> Vec<&'static str> {
    use ExtensionMark as E;
    use MarkType as V;

    let mut forbidden = Vec::new();
    if !matches!(mark, SpecMark::Vega(V::Text)) {
        forbidden.push("text");
    }
    if !matches!(mark, SpecMark::Vega(V::Point)) {
        forbidden.push("shape");
    }
    if !matches!(
        mark,
        SpecMark::Vega(V::Area | V::Bar | V::Rule | V::Errorbar)
    ) {
        forbidden.push("y2");
    }
    if !matches!(
        mark,
        SpecMark::Vega(V::Line) | SpecMark::Extension(E::Path | E::Polygon)
    ) {
        forbidden.push("pathGroup");
    }
    forbidden
}

/// The encoding block: which data field feeds which visual channel.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Encoding {
    /// Horizontal position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<FieldDef>,
    /// Vertical position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<FieldDef>,
    /// The far end of a vertical span (`area`, `rule`, `errorbar`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y2: Option<FieldDef>,
    /// Colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<FieldDef>,
    /// Symbol area.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<FieldDef>,
    /// Symbol shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<FieldDef>,
    /// Label content, for the `text` mark.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<FieldDef>,
    /// Which line a row belongs to, when one line renderer draws many.
    ///
    /// A Charton extension channel: Vega-Lite expresses the same thing through
    /// `detail`/`order`, which this subset does not implement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_group: Option<FieldDef>,
}

impl Encoding {
    /// Fills empty channels from a parent encoding.
    ///
    /// A layer states only what differs from its parent; everything it leaves
    /// out is inherited. The child always wins where both set a channel, so
    /// there is no precedence rule to remember beyond that.
    pub(crate) fn inherit(&mut self, parent: &Self) {
        macro_rules! fill {
            ($($field:ident),+ $(,)?) => {
                $(
                    if self.$field.is_none() {
                        self.$field = parent.$field.clone();
                    }
                )+
            };
        }
        fill!(x, y, y2, color, size, shape, text, path_group);
    }

    /// Removes the channels `mark` cannot draw.
    ///
    /// Applied to an *inherited* encoding only: a channel the layer states for
    /// itself is a mistake and stays, so validation can report it.
    pub(crate) fn drop_forbidden(&mut self, mark: SpecMark) {
        for channel in forbidden_channels(mark) {
            match channel {
                "text" => self.text = None,
                "shape" => self.shape = None,
                "y2" => self.y2 = None,
                "pathGroup" => self.path_group = None,
                _ => {}
            }
        }
    }

    /// Whether no channel is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.present().next().is_none()
    }

    /// Iterate over every channel that is present, with its JSON key.
    pub fn present(&self) -> impl Iterator<Item = (&'static str, &FieldDef)> {
        [
            ("x", self.x.as_ref()),
            ("y", self.y.as_ref()),
            ("y2", self.y2.as_ref()),
            ("color", self.color.as_ref()),
            ("size", self.size.as_ref()),
            ("shape", self.shape.as_ref()),
            ("text", self.text.as_ref()),
            ("pathGroup", self.path_group.as_ref()),
        ]
        .into_iter()
        .filter_map(|(name, def)| def.map(|def| (name, def)))
    }
}

/// One channel's field reference.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FieldDef {
    /// Column name in the dataset.
    pub field: String,

    /// Optional declared type.
    ///
    /// Not required — Charton infers the type from the data, as Vega-Lite does.
    /// When written, it is enforced: a mismatch between the declaration and the
    /// data is an `E_DATA_TYPE`. That way a spec can be pinned when it has to
    /// be reproducible against data that may later change.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub data_type: Option<DataType>,

    /// Summarise the field before encoding it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aggregate: Option<AggregateSpec>,

    /// Bin the field before encoding it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bin: Option<BinSpec>,

    /// Stack this channel across the colour dimension.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack: Option<StackSpec>,

    /// Scale configuration for this channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<ScaleDef>,

    /// Axis appearance, for a channel that has an axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<AxisDef>,

    /// Charton-only channel behaviour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charton: Option<ChannelExt>,
}

/// Channel behaviour Vega-Lite has no field for.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ChannelExt {
    /// Draw a continuous position on a categorical axis.
    ///
    /// A violin's outline, a quantile box and a ridge all place a *continuous*
    /// coordinate (a lane inside a band) on an axis whose ticks are categories.
    /// Naming the category column here keeps the axis discrete, labels it with
    /// the real categories, and lets such a layer share the axis with raw points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category_field: Option<String>,
}

impl FieldDef {
    /// A channel bound to `field`, with every option left to the data.
    #[must_use]
    pub fn new(field: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            data_type: None,
            aggregate: None,
            bin: None,
            stack: None,
            scale: None,
            axis: None,
            charton: None,
        }
    }

    /// The axis title, which is what a `--x-label` flag fills.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.axis.as_ref()?.title.as_deref()
    }
}

/// How one axis looks.
///
/// Vega-Lite's per-channel `axis` object, reduced to what this build draws. The
/// title lives here rather than next to `field`, because that is where Vega-Lite
/// puts it and an axis title is a property of the axis.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AxisDef {
    /// Axis title, when it differs from the field name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Tick label format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<FormatSpec>,
    /// Explicit tick positions, instead of the automatic fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<f64>>,
}

/// A tick label format.
///
/// A plain value, not a closure: a document describes a chart, and a formatter is
/// a function. The three shorthands (`compact`, `percent`, `thousands`) cover the
/// common requests; the fields cover the rest.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FormatSpec {
    /// Text before the number, e.g. `"$"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// Text after the number, e.g. `"%"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suffix: Option<String>,
    /// Fixed number of decimal places.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precision: Option<usize>,
    /// Shorten large magnitudes (`2M`, `3k`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact: Option<bool>,
    /// Insert this character every three digits, e.g. `","`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thousands: Option<String>,
    /// Multiply before formatting, converting a data unit into a display unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiplier: Option<f64>,
}

/// Vega-Lite's declared field types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DataType {
    /// Continuous numeric.
    Quantitative,
    /// Unordered categorical.
    Nominal,
    /// Ordered categorical.
    Ordinal,
    /// Point in time.
    Temporal,
}

/// Aggregate operators this subset implements.
///
/// Vega-Lite's `average` is accepted as an alias of `mean` because both are
/// common in existing documents; the rest of Vega-Lite's operators are rejected
/// as unsupported rather than guessed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum AggregateSpec {
    /// Number of rows in the group.
    Count,
    /// Arithmetic mean.
    Mean,
    /// Alias of [`AggregateSpec::Mean`], as used by Vega-Lite.
    Average,
    /// Sum over the group.
    Sum,
    /// Middle value.
    Median,
    /// Smallest value.
    Min,
    /// Largest value.
    Max,
}

impl AggregateSpec {
    /// Every accepted name.
    pub const ALL: &[Self] = &[
        Self::Count,
        Self::Mean,
        Self::Average,
        Self::Sum,
        Self::Median,
        Self::Min,
        Self::Max,
    ];

    /// The core operation.
    #[must_use]
    pub(crate) const fn to_core(self) -> crate::core::data::AggregateOp {
        use crate::core::data::AggregateOp;

        match self {
            Self::Count => AggregateOp::Count,
            Self::Mean | Self::Average => AggregateOp::Mean,
            Self::Sum => AggregateOp::Sum,
            Self::Median => AggregateOp::Median,
            Self::Min => AggregateOp::Min,
            Self::Max => AggregateOp::Max,
        }
    }

    /// Read an operator from any spelling a front-end has accepted.
    ///
    /// `avg` and `average` ask for `mean`; the three spellings are one
    /// operation, and a chart never shows which one wrote it. Returns `None`
    /// for an unknown word, so the caller owns the error text.
    #[must_use]
    pub fn from_wire(text: &str) -> Option<Self> {
        Some(match text.trim().to_ascii_lowercase().as_str() {
            "sum" => Self::Sum,
            "mean" | "avg" | "average" => Self::Mean,
            "median" => Self::Median,
            "min" => Self::Min,
            "max" => Self::Max,
            "count" | "n" => Self::Count,
            _ => return None,
        })
    }

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Count => "count",
            Self::Mean => "mean",
            Self::Average => "average",
            Self::Sum => "sum",
            Self::Median => "median",
            Self::Min => "min",
            Self::Max => "max",
        }
    }

    /// The operation itself, for a caller that draws without a document.
    ///
    /// The front-ends use this so an aggregate never travels as a string: the
    /// flag, the document field and the encoder then cannot disagree.
    #[must_use]
    pub const fn operation(self) -> crate::core::data::AggregateOp {
        self.to_core()
    }
}

/// `bin: true` or `bin: {"maxbins": 20}`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum BinSpec {
    /// Bin with the default resolution.
    Enabled(bool),
    /// Bin with explicit parameters.
    Params(BinParams),
}

/// Bin resolution.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct BinParams {
    /// Upper bound on the number of bins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maxbins: Option<usize>,
    /// Fixed bin width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
}

/// `stack: "zero" | "normalize" | "center" | "none" | true | false`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum StackSpec {
    /// `true` is `"zero"`, `false` is `"none"`, as in Vega-Lite.
    Flag(bool),
    /// The named modes.
    Mode(StackKind),
}

/// Named stacking modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum StackKind {
    /// Stack from zero (the Vega-Lite default for bar and area).
    Zero,
    /// Scale each slice to sum to one.
    Normalize,
    /// Centre the stack around the baseline.
    Center,
    /// Do not stack.
    None,
}

impl StackKind {
    /// Every mode, in the order help text lists them.
    pub const ALL: &[Self] = &[Self::None, Self::Zero, Self::Normalize, Self::Center];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::Normalize => "normalize",
            Self::Center => "center",
            Self::None => "none",
        }
    }

    /// Read a mode from any spelling a front-end has accepted.
    ///
    /// `stacked` is what the Rust API and older scripts say for `zero`;
    /// `percent`, `stream` and `grouped` are the words people reach for. One
    /// mode, one value. Returns `None` for an unknown word.
    #[must_use]
    pub fn from_wire(text: &str) -> Option<Self> {
        Some(match text.trim().to_ascii_lowercase().as_str() {
            "none" | "grouped" | "identity" | "false" => Self::None,
            "zero" | "stacked" | "stack" | "true" => Self::Zero,
            "normalize" | "normalized" | "percent" => Self::Normalize,
            "center" | "stream" | "streamgraph" => Self::Center,
            _ => return None,
        })
    }

    /// The encoder's spelling of this mode.
    ///
    /// This is the one place the document's vocabulary is translated into the
    /// drawing engine's, so [`crate::spec::lower`] and a front-end that builds
    /// a chart directly cannot disagree about what `zero` means.
    #[must_use]
    pub const fn stack_mode(self) -> crate::encode::y::StackMode {
        use crate::encode::y::StackMode;

        match self {
            Self::Zero => StackMode::Stacked,
            Self::Normalize => StackMode::Normalize,
            Self::Center => StackMode::Center,
            Self::None => StackMode::None,
        }
    }
}

/// Scale configuration for one channel.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ScaleDef {
    /// Which scale family to use.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub scale_type: Option<ScaleTypeSpec>,
    /// Explicit domain, as two numbers or a list of categories.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<DomainSpec>,
    /// Force the domain to include zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zero: Option<bool>,
    /// Flip the axis direction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reverse: Option<bool>,
    /// Padding beyond the data range: a fraction of the range, or explicit
    /// `[low, high]` in data units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding: Option<ExpandSpec>,
}

/// Extra room around a scale's data range.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ExpandSpec {
    /// A fraction of the data range, applied to both ends.
    Fraction(f64),
    /// Explicit room in data units, `[low, high]`.
    Span([f64; 2]),
}

/// Scale types this subset implements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ScaleTypeSpec {
    /// Continuous, linear.
    Linear,
    /// Continuous, logarithmic.
    Log,
    /// Categorical, one band per category.
    Band,
    /// Categorical, one point per category.
    Point,
    /// Ordered categorical.
    Ordinal,
    /// Time, in the local zone.
    Time,
    /// Time, in UTC.
    Utc,
}

impl ScaleTypeSpec {
    /// Every accepted name.
    pub const ALL: &[Self] = &[
        Self::Linear,
        Self::Log,
        Self::Band,
        Self::Point,
        Self::Ordinal,
        Self::Time,
        Self::Utc,
    ];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Log => "log",
            Self::Band => "band",
            Self::Point => "point",
            Self::Ordinal => "ordinal",
            Self::Time => "time",
            Self::Utc => "utc",
        }
    }
}

/// An explicit domain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum DomainSpec {
    /// `[min, max]`
    Continuous([f64; 2]),
    /// A category list, in tick order.
    Discrete(Vec<String>),
}

/// Chart-wide appearance.
///
/// Vega-Lite's `config` object, reduced to the settings this build draws. Every
/// field is optional; a document that omits `config` keeps Charton's defaults.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Config {
    /// Canvas background colour. Overrides the theme's background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<CssColor>,
    /// Discrete colour palette, by name or as an explicit list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<PaletteSpec>,
    /// Continuous colour map, for a quantitative colour channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_map: Option<ColorMapSpec>,
    /// Where the legend goes, or `"none"` to hide it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legend: Option<LegendSpec>,
    /// Draw grid lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<bool>,
    /// Aim for about this many ticks on each axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick_count: Option<usize>,
    /// Rotate x tick labels by this many degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_angle: Option<f64>,
    /// Canvas margins as `[top, right, bottom, left]`, as fractions of the
    /// canvas width/height (the same units as the theme's own margins).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margins: Option<[f64; 4]>,
}

/// Which palette a chart draws its categories with.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum PaletteSpec {
    /// A built-in palette name.
    Named(PaletteName),
    /// Explicit colours, in order.
    Colors(Vec<CssColor>),
}

// Hand-written for the same reason as `Mark`: `untagged` buffers the value and
// then reports "data did not match any variant", naming the palette instead of
// the colour inside it. One entry per colour is worth the visitor.
impl<'de> Deserialize<'de> for PaletteSpec {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::value::SeqAccessDeserializer;
        use serde::de::{SeqAccess, Visitor};

        struct PaletteVisitor;

        impl<'de> Visitor<'de> for PaletteVisitor {
            type Value = PaletteSpec;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a palette name or a list of colours")
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                PaletteName::ALL
                    .iter()
                    .copied()
                    .find(|name| name.as_str() == value)
                    .map(PaletteSpec::Named)
                    .ok_or_else(|| {
                        E::custom(format!(
                            "unknown variant `{value}`, expected one of {}",
                            candidate_list(PaletteName::ALL.iter().map(|name| name.as_str()))
                        ))
                    })
            }

            fn visit_seq<A>(self, sequence: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                Vec::<CssColor>::deserialize(SeqAccessDeserializer::new(sequence))
                    .map(PaletteSpec::Colors)
            }
        }

        deserializer.deserialize_any(PaletteVisitor)
    }
}

/// The built-in categorical palettes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PaletteName {
    /// Ten colour-blind-friendly hues.
    Tab10,
    /// Twenty hues.
    Tab20,
    /// Strong qualitative colours.
    Set1,
    /// Muted qualitative colours.
    Set2,
    /// Pastel qualitative colours.
    Set3,
    /// Light pastels.
    Pastel1,
    /// Darker pastels.
    Pastel2,
    /// Dark qualitative colours.
    Dark2,
    /// Accent colours.
    Accent,
}

impl PaletteName {
    /// Every palette a document may name.
    pub const ALL: &[Self] = &[
        Self::Tab10,
        Self::Tab20,
        Self::Set1,
        Self::Set2,
        Self::Set3,
        Self::Pastel1,
        Self::Pastel2,
        Self::Dark2,
        Self::Accent,
    ];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tab10 => "tab10",
            Self::Tab20 => "tab20",
            Self::Set1 => "set1",
            Self::Set2 => "set2",
            Self::Set3 => "set3",
            Self::Pastel1 => "pastel1",
            Self::Pastel2 => "pastel2",
            Self::Dark2 => "dark2",
            Self::Accent => "accent",
        }
    }

    /// The core palette.
    #[must_use]
    pub const fn to_core(self) -> crate::visual::color::ColorPalette {
        use crate::visual::color::ColorPalette;

        match self {
            Self::Tab10 => ColorPalette::Tab10,
            Self::Tab20 => ColorPalette::Tab20,
            Self::Set1 => ColorPalette::Set1,
            Self::Set2 => ColorPalette::Set2,
            Self::Set3 => ColorPalette::Set3,
            Self::Pastel1 => ColorPalette::Pastel1,
            Self::Pastel2 => ColorPalette::Pastel2,
            Self::Dark2 => ColorPalette::Dark2,
            Self::Accent => ColorPalette::Accent,
        }
    }
}

/// A continuous colour map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ColorMapSpec {
    /// Perceptually uniform, colour-blind safe.
    Viridis,
    /// Perceptually uniform, dark to bright.
    Inferno,
    /// Perceptually uniform, black through purple.
    Magma,
    /// Perceptually uniform, purple to yellow.
    Plasma,
    /// Perceptually uniform, colour-blind friendly.
    Cividis,
    /// Sequential blue.
    Blues,
    /// Sequential green.
    Greens,
    /// Sequential grey.
    Greys,
    /// Sequential orange.
    Oranges,
    /// Sequential purple.
    Purples,
    /// Sequential red.
    Reds,
    /// Blue to green.
    Bugn,
    /// Blue to purple.
    Bupu,
    /// Green to blue.
    Gnbu,
    /// Orange to red.
    Orrd,
    /// Purple through blue to green.
    Pubugn,
    /// Purple to blue.
    Pubu,
    /// Purple to red.
    Pured,
    /// Red to purple.
    Rdpu,
    /// Yellow through green to blue.
    Ylgnbu,
    /// Yellow to green.
    Ylgn,
    /// Yellow through orange to brown.
    Ylorbr,
    /// Yellow through orange to red.
    Ylorrd,
    /// A full-spectrum map.
    Rainbow,
    /// The classic jet map.
    Jet,
    /// Black through red to yellow.
    Hot,
    /// Cyan to magenta.
    Cool,
}

impl ColorMapSpec {
    /// Every colour map a document may name.
    pub const ALL: &[Self] = &[
        Self::Viridis,
        Self::Inferno,
        Self::Magma,
        Self::Plasma,
        Self::Cividis,
        Self::Blues,
        Self::Greens,
        Self::Greys,
        Self::Oranges,
        Self::Purples,
        Self::Reds,
        Self::Bugn,
        Self::Bupu,
        Self::Gnbu,
        Self::Orrd,
        Self::Pubugn,
        Self::Pubu,
        Self::Pured,
        Self::Rdpu,
        Self::Ylgnbu,
        Self::Ylgn,
        Self::Ylorbr,
        Self::Ylorrd,
        Self::Rainbow,
        Self::Jet,
        Self::Hot,
        Self::Cool,
    ];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Viridis => "viridis",
            Self::Inferno => "inferno",
            Self::Magma => "magma",
            Self::Plasma => "plasma",
            Self::Cividis => "cividis",
            Self::Blues => "blues",
            Self::Greens => "greens",
            Self::Greys => "greys",
            Self::Oranges => "oranges",
            Self::Purples => "purples",
            Self::Reds => "reds",
            Self::Bugn => "bugn",
            Self::Bupu => "bupu",
            Self::Gnbu => "gnbu",
            Self::Orrd => "orrd",
            Self::Pubugn => "pubugn",
            Self::Pubu => "pubu",
            Self::Pured => "pured",
            Self::Rdpu => "rdpu",
            Self::Ylgnbu => "ylgnbu",
            Self::Ylgn => "ylgn",
            Self::Ylorbr => "ylorbr",
            Self::Ylorrd => "ylorrd",
            Self::Rainbow => "rainbow",
            Self::Jet => "jet",
            Self::Hot => "hot",
            Self::Cool => "cool",
        }
    }

    /// The core map.
    #[must_use]
    pub const fn to_core(self) -> crate::visual::color::ColorMap {
        use crate::visual::color::ColorMap;

        match self {
            Self::Viridis => ColorMap::Viridis,
            Self::Inferno => ColorMap::Inferno,
            Self::Magma => ColorMap::Magma,
            Self::Plasma => ColorMap::Plasma,
            Self::Cividis => ColorMap::Cividis,
            Self::Blues => ColorMap::Blues,
            Self::Greens => ColorMap::Greens,
            Self::Greys => ColorMap::Greys,
            Self::Oranges => ColorMap::Oranges,
            Self::Purples => ColorMap::Purples,
            Self::Reds => ColorMap::Reds,
            Self::Bugn => ColorMap::BuGn,
            Self::Bupu => ColorMap::BuPu,
            Self::Gnbu => ColorMap::GnBu,
            Self::Orrd => ColorMap::OrRd,
            Self::Pubugn => ColorMap::PuBuGn,
            Self::Pubu => ColorMap::PuBu,
            Self::Pured => ColorMap::PuRd,
            Self::Rdpu => ColorMap::RdPu,
            Self::Ylgnbu => ColorMap::YlGnBu,
            Self::Ylgn => ColorMap::YlGn,
            Self::Ylorbr => ColorMap::YlOrBr,
            Self::Ylorrd => ColorMap::YlOrRd,
            Self::Rainbow => ColorMap::Rainbow,
            Self::Jet => ColorMap::Jet,
            Self::Hot => ColorMap::Hot,
            Self::Cool => ColorMap::Cool,
        }
    }
}

/// Where the legend goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum LegendSpec {
    /// `"left" | "right" | "top" | "bottom" | "none"`.
    Position(LegendPositionSpec),
    /// A record, when the legend's labels need their own format.
    Def(LegendDef),
}

impl LegendSpec {
    /// The position this spec asks for.
    #[must_use]
    pub fn position(&self) -> LegendPositionSpec {
        match self {
            Self::Position(position) => *position,
            Self::Def(def) => def.position.unwrap_or_default(),
        }
    }

    /// The legend label format, when one is written.
    #[must_use]
    pub const fn format(&self) -> Option<&FormatSpec> {
        match self {
            Self::Position(_) => None,
            Self::Def(def) => def.format.as_ref(),
        }
    }
}

/// A legend position.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LegendPositionSpec {
    /// Above the panels.
    Top,
    /// Below the panels.
    Bottom,
    /// Left of the panels.
    Left,
    /// Right of the panels, the default.
    #[default]
    Right,
    /// No legend at all.
    None,
}

impl LegendPositionSpec {
    /// Every position a document may name.
    pub const ALL: &[Self] = &[Self::Top, Self::Bottom, Self::Left, Self::Right, Self::None];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::Right => "right",
            Self::None => "none",
        }
    }
}

/// A legend with its own label format.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LegendDef {
    /// Where it goes; the default is `right`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<LegendPositionSpec>,
    /// How the entries' values are written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<FormatSpec>,
}

// ---------------------------------------------------------------------------
// Transforms
// ---------------------------------------------------------------------------

/// One entry of the `transform` array.
///
/// Two spellings, one array, one order:
///
/// - the **Vega-Lite** five keep Vega-Lite's shape (`{"filter": {...}}`);
/// - the **Charton** five carry an `op` tag (`{"op": "density", ...}`), because
///   Vega-Lite has no name for them and a document that uses one is deliberately
///   not a Vega-Lite document.
///
/// Order is meaning either way: a density before a band is a ridge, a band
/// before a density renders nothing useful.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Transform {
    /// Keep only the rows a predicate accepts.
    Filter(FilterEntry),
    /// Turn columns into a name/value pair.
    Fold(FoldEntry),
    /// Collapse rows into one per group.
    Aggregate(AggregateEntry),
    /// Write the edges of each row's bin as two columns.
    Bin(BinEntry),
    /// Add a column computed from each row's position in its group.
    Window(WindowEntry),
    /// Estimate a one-dimensional density.
    Density(DensityEntry),
    /// Estimate a density on a two-dimensional grid.
    Density2d(Density2dEntry),
    /// Trace iso-lines of a gridded surface.
    Contour(ContourEntry),
    /// Turn a curve into a ribbon of a given width.
    Band(BandEntry),
    /// Draw the inter-quartile box of a distribution.
    QuantileBox(QuantileBoxEntry),
}

impl Transform {
    /// The transform's name, for diagnostics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Filter(_) => "filter",
            Self::Fold(_) => "fold",
            Self::Aggregate(_) => "aggregate",
            Self::Bin(_) => "bin",
            Self::Window(_) => "window",
            Self::Density(_) => "density",
            Self::Density2d(_) => "density-2d",
            Self::Contour(_) => "contour",
            Self::Band(_) => "band",
            Self::QuantileBox(_) => "quantile-box",
        }
    }

    /// Whether this is a Charton transform (`op`-tagged) or a Vega-Lite one.
    #[must_use]
    pub const fn is_charton(&self) -> bool {
        matches!(
            self,
            Self::Density(_)
                | Self::Density2d(_)
                | Self::Contour(_)
                | Self::Band(_)
                | Self::QuantileBox(_)
        )
    }
}

/// `{"filter": {...}}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FilterEntry {
    /// The predicate.
    pub filter: FilterExpr,
}

/// `{"fold": ["a", "b"], "as": ["key", "value"]}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FoldEntry {
    /// Columns to fold, in output order.
    pub fold: Vec<String>,
    /// Names for the two output columns. Defaults to `["key", "value"]`.
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_names: Option<[String; 2]>,
}

/// `{"aggregate": [...], "groupby": [...]}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AggregateEntry {
    /// The measures to compute.
    pub aggregate: Vec<AggregateFieldSpec>,
    /// Columns that define a group. Empty means "one group for the whole table".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groupby: Vec<String>,
}

/// One measure inside an `aggregate` entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AggregateFieldSpec {
    /// The operation.
    pub op: AggregateSpec,
    /// The column to read. Omitted only for `count`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// Output column name.
    #[serde(rename = "as")]
    pub as_name: String,
}

/// `{"bin": true, "field": "x", "as": ["bin_x", "bin_x_end"]}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct BinEntry {
    /// Bin resolution: `true` for the default, or `{"maxbins": n}`.
    pub bin: BinSpec,
    /// The column to bin.
    pub field: String,
    /// Names for the two output columns. Default to `bin_<field>` and
    /// `bin_<field>_end`.
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_names: Option<[String; 2]>,
}

/// `{"window": [...], "groupby": [...]}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct WindowEntry {
    /// The window functions to add, applied in order.
    pub window: Vec<WindowFieldSpec>,
    /// Columns that define a window. Empty means "one window for the whole table".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groupby: Vec<String>,
}

/// One window function inside a `window` entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct WindowFieldSpec {
    /// The operation.
    pub op: WindowOpSpec,
    /// The column the operation reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// Output column name.
    #[serde(rename = "as")]
    pub as_name: String,
}

/// Window operations.
///
/// The set mirrors the core's. Operations the core knows but has not implemented
/// are listed so a document using one gets "recognised, not implemented" rather
/// than "unknown operation".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum WindowOpSpec {
    /// Position in the group, ties share a rank and the next rank skips.
    #[serde(rename = "rank")]
    Rank,
    /// One counter per row, in group order.
    #[serde(rename = "row_number")]
    RowNumber,
    /// Cumulative distribution: the ECDF step.
    #[serde(rename = "cume_dist")]
    CumeDist,
    /// Running total, accumulated in row order.
    #[serde(rename = "cumulative_sum")]
    CumulativeSum,
    /// Recognised; the core does not implement it yet.
    #[serde(rename = "dense_rank")]
    DenseRank,
    /// Recognised; the core does not implement it yet.
    #[serde(rename = "percent_rank")]
    PercentRank,
    /// Recognised; the core does not implement it yet.
    #[serde(rename = "first_value")]
    FirstValue,
    /// Recognised; the core does not implement it yet.
    #[serde(rename = "last_value")]
    LastValue,
}

impl WindowOpSpec {
    /// Operations this build can actually run.
    pub const IMPLEMENTED: &[Self] = &[
        Self::Rank,
        Self::RowNumber,
        Self::CumeDist,
        Self::CumulativeSum,
    ];

    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rank => "rank",
            Self::RowNumber => "row_number",
            Self::CumeDist => "cume_dist",
            Self::CumulativeSum => "cumulative_sum",
            Self::DenseRank => "dense_rank",
            Self::PercentRank => "percent_rank",
            Self::FirstValue => "first_value",
            Self::LastValue => "last_value",
        }
    }

    /// Whether this build can run it.
    #[must_use]
    pub fn is_implemented(self) -> bool {
        Self::IMPLEMENTED.contains(&self)
    }

    /// The core operation.
    #[must_use]
    pub(crate) const fn to_core(self) -> crate::transform::window_transform::WindowOnlyOp {
        use crate::transform::window_transform::WindowOnlyOp;

        match self {
            Self::Rank => WindowOnlyOp::Rank,
            Self::RowNumber => WindowOnlyOp::RowNumber,
            Self::CumeDist => WindowOnlyOp::CumeDist,
            Self::CumulativeSum => WindowOnlyOp::CumulativeSum,
            Self::DenseRank => WindowOnlyOp::DenseRank,
            Self::PercentRank => WindowOnlyOp::PercentRank,
            Self::FirstValue => WindowOnlyOp::FirstValue,
            Self::LastValue => WindowOnlyOp::LastValue,
        }
    }
}

impl<'de> Deserialize<'de> for Transform {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;

        let value = serde_json::Value::deserialize(deserializer)?;
        let object = value
            .as_object()
            .ok_or_else(|| D::Error::custom("each transform must be an object with one key"))?;

        // The red line first: a document must never be able to run code.
        if object.contains_key("calculate") {
            return Err(D::Error::custom(
                "expression transform `calculate` is not supported: a spec is data, not a program",
            ));
        }

        // Charton's own transforms carry an `op` tag, so one array can hold both
        // dialects in one order. A Vega-Lite entry never has an `op` key.
        if let Some(op) = object.get("op") {
            return charton_entry::<D>(op, object);
        }

        let keys: Vec<&str> = object.keys().map(String::as_str).collect();
        const KINDS: &[&str] = &["filter", "fold", "aggregate", "bin", "window"];
        const UNSUPPORTED: &[&str] = &["joinaggregate", "stack"];

        if let Some(other) = keys.iter().find(|key| UNSUPPORTED.contains(key)) {
            return Err(D::Error::custom(format!(
                "unsupported transform `{other}`: recognised, not implemented yet"
            )));
        }

        let kinds: Vec<&str> = keys
            .iter()
            .copied()
            .filter(|key| KINDS.contains(key))
            .collect();

        match kinds.as_slice() {
            [] => {
                if keys.contains(&"as") {
                    return Err(D::Error::custom(
                        "misplaced `as`: it names the columns `fold` creates, and nothing is being folded",
                    ));
                }
                let other = keys.first().copied().unwrap_or("(empty)");
                Err(D::Error::custom(format!(
                    "unknown transform `{other}`; expected one of: filter, fold, aggregate, bin, window, \
                     or a Charton `op` (density, density-2d, contour, band, quantile-box)"
                )))
            }
            [kind] => {
                let entry = serde_json::Value::Object(object.clone());

                match *kind {
                    "filter" => {
                        if entry["filter"].is_string() {
                            return Err(D::Error::custom(
                                "expression filter strings are not supported; write {field, equal|range|oneOf}",
                            ));
                        }
                        parse_entry::<FilterEntry>(entry)
                            .map(Transform::Filter)
                            .map_err(D::Error::custom)
                    }
                    "fold" => parse_entry::<FoldEntry>(entry)
                        .map(Transform::Fold)
                        .map_err(D::Error::custom),
                    "aggregate" => parse_entry::<AggregateEntry>(entry)
                        .map(Transform::Aggregate)
                        .map_err(D::Error::custom),
                    "bin" => parse_entry::<BinEntry>(entry)
                        .map(Transform::Bin)
                        .map_err(D::Error::custom),
                    _ => {
                        // A sort or frame on a window would be silently ignored
                        // by the core, so it is refused instead.
                        if let Some(option) =
                            keys.iter().find(|key| matches!(**key, "sort" | "frame"))
                        {
                            return Err(D::Error::custom(format!(
                                "unsupported window option `{option}`: these window functions read their own order and frame"
                            )));
                        }
                        parse_entry::<WindowEntry>(entry)
                            .map(Transform::Window)
                            .map_err(D::Error::custom)
                    }
                }
            }
            _ => Err(D::Error::custom(
                "one transform per entry: an object cannot be two transforms at once",
            )),
        }
    }
}

/// Deserialise one transform entry, keeping the path to the failing field.
///
/// The outer deserialiser only knows the path down to the entry; without this,
/// an unknown operator would be reported at `/transform/0` instead of at
/// `/transform/0/aggregate/0/op`. The inner path is prefixed onto the message and
/// turned into a pointer by the error mapper.
fn parse_entry<T: serde::de::DeserializeOwned>(entry: serde_json::Value) -> Result<T, String> {
    serde_path_to_error::deserialize::<_, T>(entry).map_err(|error| {
        let path = error.path().to_string();
        format!("at {path}: {}", error.into_inner())
    })
}

/// The canonical spelling of a Charton op, accepting the aliases people reach for.
fn canonical_op(name: &str) -> Option<&'static str> {
    let normalised = name.trim().to_ascii_lowercase().replace(['_', ' '], "-");
    Some(match normalised.as_str() {
        "density" | "kde" => "density",
        "density-2d" | "density2d" | "density-2-d" => "density-2d",
        "contour" | "isoline" | "iso-line" => "contour",
        "band" => "band",
        "quantile-box" | "quantilebox" | "box" => "quantile-box",
        _ => return None,
    })
}

/// Deserialise an `op`-tagged entry.
///
/// The tag is read first so a typo (`{"op": "densitiy"}`) is reported as an
/// unknown op with the list of real ones, rather than as a shape mismatch. The
/// tag is then rewritten to its canonical spelling, so an alias never survives
/// into a serialised document.
fn charton_entry<'de, D>(
    op: &serde_json::Value,
    object: &serde_json::Map<String, serde_json::Value>,
) -> Result<Transform, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error as _;
    let written = op
        .as_str()
        .ok_or_else(|| D::Error::custom("`op` must be a string, e.g. `\"density\"`"))?;
    let Some(canonical) = canonical_op(written) else {
        return Err(D::Error::custom(format!(
            "unknown transform `{written}`; Charton transforms are density, density-2d, \
             contour, band and quantile-box (`window` is written in Vega-Lite's spelling)"
        )));
    };

    let mut object = object.clone();
    object.insert("op".into(), serde_json::Value::String(canonical.to_owned()));
    let entry = serde_json::Value::Object(object);

    let parsed = match canonical {
        "density" => parse_entry::<DensityEntry>(entry).map(Transform::Density),
        "density-2d" => parse_entry::<Density2dEntry>(entry).map(Transform::Density2d),
        "contour" => parse_entry::<ContourEntry>(entry).map(Transform::Contour),
        "band" => parse_entry::<BandEntry>(entry).map(Transform::Band),
        _ => parse_entry::<QuantileBoxEntry>(entry).map(Transform::QuantileBox),
    };
    parsed.map_err(D::Error::custom)
}

// ---------------------------------------------------------------------------
// Charton transforms
// ---------------------------------------------------------------------------

/// The `op` tag a Charton transform carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ChartonOp {
    /// A one-dimensional kernel density.
    Density,
    /// A two-dimensional kernel density.
    #[serde(rename = "density-2d")]
    Density2d,
    /// Iso-lines of a gridded surface.
    Contour,
    /// A ribbon of a given width around a curve.
    Band,
    /// The inter-quartile box of a distribution.
    QuantileBox,
}

impl ChartonOp {
    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Density => "density",
            Self::Density2d => "density-2d",
            Self::Contour => "contour",
            Self::Band => "band",
            Self::QuantileBox => "quantile-box",
        }
    }
}

/// `{"op": "density", "field": "score"}`
///
/// Reads one continuous column and writes `<field>` and `density`. `group-by`
/// estimates one curve per group, which is what makes a ridgeline or a violin a
/// single transform rather than a loop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct DensityEntry {
    /// The tag. Always `density`.
    pub op: ChartonOp,
    /// The continuous column to estimate.
    pub field: String,
    /// Names for the two output columns. Defaults to `[field, "density"]`.
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_names: Option<[String; 2]>,
    /// Estimate one curve per combination of these columns.
    #[serde(rename = "group-by", default, skip_serializing_if = "Vec::is_empty")]
    pub groupby: Vec<String>,
    /// Kernel bandwidth in data units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bandwidth: Option<f64>,
    /// The kernel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kernel: Option<KernelSpec>,
    /// Write the cumulative density instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cumulative: Option<bool>,
    /// Write smoothed counts instead of a density.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts: Option<bool>,
    /// Trim the curve to the observed range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<bool>,
}

/// `{"op": "density-2d", "x": "a", "y": "b"}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Density2dEntry {
    /// The tag. Always `density-2d`.
    pub op: ChartonOp,
    /// The horizontal column.
    pub x: String,
    /// The vertical column.
    pub y: String,
    /// Names for the three output columns: `[x, y, density]`.
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_names: Option<[String; 3]>,
    /// Cells per axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid_size: Option<usize>,
    /// Kernel bandwidth in data units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bandwidth: Option<f64>,
    /// Room added around the data range, as a fraction of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding: Option<f64>,
}

/// `{"op": "contour", "x": "x", "y": "y", "z": "z"}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct ContourEntry {
    /// The tag. Always `contour`.
    pub op: ChartonOp,
    /// The horizontal column.
    pub x: String,
    /// The vertical column.
    pub y: String,
    /// The height column.
    pub z: String,
    /// Names for the three output columns: `[x, y, path_group]`.
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_names: Option<[String; 3]>,
    /// Name for the level column, when the mark colours by level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_as: Option<String>,
    /// How many iso-lines, or which ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels: Option<LevelsSpec>,
}

/// `{"op": "band", "value": "value", "width": "density"}`
///
/// Half a violin, a ridge, a confidence ribbon: a curve plus a width becomes a
/// closed outline. `center` names the category the band sits on, which is what
/// lets a hand-written violin share a discrete axis with raw points.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct BandEntry {
    /// The tag. Always `band`.
    pub op: ChartonOp,
    /// The column holding the position along the curve.
    pub value: String,
    /// The column holding the half-width.
    pub width: String,
    /// Names for the three output columns: `[x, y, path_group]`.
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_names: Option<[String; 3]>,
    /// The categorical column the band is centred on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center: Option<String>,
    /// Draw one band per value of this column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Which half to draw.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<BandSideSpec>,
    /// Whether widths are comparable across groups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<BandScaleSpec>,
    /// Width of the band as a fraction of its slot.
    #[serde(
        default,
        rename = "band-width",
        skip_serializing_if = "Option::is_none"
    )]
    pub band_width: Option<f64>,
    /// How far neighbouring bands may overlap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlap: Option<f64>,
    /// Fraction of the slot the band occupies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<f64>,
    /// Split the band into two halves, one per colour group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split: Option<bool>,
    /// Offset groups side by side instead of overprinting them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<PositionSpec>,
}

/// `{"op": "quantile-box", "value": "score"}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct QuantileBoxEntry {
    /// The tag. Always `quantile-box`.
    pub op: ChartonOp,
    /// The continuous column whose quartiles are drawn.
    pub value: String,
    /// Names for the three output columns: `[x, y, path_group]`.
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_names: Option<[String; 3]>,
    /// The categorical column the box sits on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Draw one box per value of this column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Box width as a fraction of its slot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// Width of the drawn box, before the slot is considered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub box_width: Option<f64>,
    /// Fraction of the slot the box occupies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<f64>,
    /// Offset groups side by side instead of overprinting them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<PositionSpec>,
}

/// Group placement for overlapping marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PositionSpec {
    /// Side by side, one slot per group.
    Dodge,
}

/// The predicate form of a `filter` transform.
///
/// Exactly one of `equal`, `range` and `oneOf` must be present. Kept as flat
/// optional fields rather than a tagged enum so the JSON stays exactly as
/// Vega-Lite writes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FilterExpr {
    /// Column to test.
    pub field: String,

    /// Keep rows whose cell equals this value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equal: Option<FilterValue>,

    /// Keep rows whose cell falls inside `[min, max]`, inclusive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<[FilterValue; 2]>,

    /// Keep rows whose cell equals any of these values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub one_of: Option<Vec<FilterValue>>,
}

/// A scalar a filter compares against: a number or a string.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum FilterValue {
    /// A number.
    Number(f64),
    /// Text.
    Text(String),
}

impl FilterValue {
    /// The value as a number, if it is one.
    #[must_use]
    pub const fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            Self::Text(_) => None,
        }
    }
}

pub(crate) const fn semantic_name(semantic: SemanticType) -> &'static str {
    match semantic {
        SemanticType::Continuous => "continuous",
        SemanticType::Discrete => "categorical",
        SemanticType::Temporal => "temporal",
    }
}

pub(crate) const fn declared_name(data_type: DataType) -> &'static str {
    match data_type {
        DataType::Quantitative => "quantitative",
        DataType::Nominal => "nominal",
        DataType::Ordinal => "ordinal",
        DataType::Temporal => "temporal",
    }
}

// ---------------------------------------------------------------------------
// Path and message helpers
// ---------------------------------------------------------------------------
