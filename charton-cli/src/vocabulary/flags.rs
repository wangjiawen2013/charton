//! The table itself: every flag either front-end declares.
//!
//! One row per flag; the doc comments on [`super::Flag`] explain each
//! field, and `super::coverage_section` prints these same rows for the
//! published page. The rows are grouped by what they have in common:
//! shared grammar, the two shapes a host forces, `plot`-only, plugin-only
//! (with and without a document field), per-mark tuning, delivery.

use super::{Flag, Kind};

const POINT: &[&str] = &["point"];
const LINE: &[&str] = &["line"];
const TEXT_MARK: &[&str] = &["text"];
const BOXPLOT: &[&str] = &["boxplot"];
const ERRORBAR: &[&str] = &["errorbar"];
const DENSITY: &[&str] = &["density"];
const DENSITY_2D: &[&str] = &["density_2d"];
const CONTOUR: &[&str] = &["contour"];
const POLYGON: &[&str] = &["polygon"];
const Y2_MARKS: &[&str] = &["bar", "errorbar", "rule"];
const BIN_MARKS: &[&str] = &["hist", "density_2d", "contour"];
const MARK_SIZE_MARKS: &[&str] = &["point", "text", "tick"];
const MARK_WIDTH_MARKS: &[&str] = &["point", "bar", "boxplot", "errorbar"];

/// Every flag either front-end declares, and every concept the shells spell
/// differently.
///
/// Order is the order the published table prints: grammar first (shared, then
/// `plot`-only, then plugin-only, most-used first), delivery last.
pub const FLAGS: &[Flag] = &[
    // ----- Shared grammar: one name, one meaning, one document field. -----
    Flag {
        name: "x",
        short: Some('x'),
        kind: Kind::Column,
        plot: true,
        plugin: true,
        document: "/encoding/x/field",
        sample: Some("g"),
        ..Flag::BARE
    },
    Flag {
        name: "y",
        short: Some('y'),
        kind: Kind::Column,
        plot: true,
        plugin: true,
        document: "/encoding/y/field",
        sample: Some("v"),
        ..Flag::BARE
    },
    Flag {
        name: "y2",
        kind: Kind::Column,
        plot: true,
        plugin: true,
        document: "/encoding/y2/field",
        sample: Some("hi"),
        marks: Some(Y2_MARKS),
        note: "the far end of a span; per row, never aggregated",
        ..Flag::BARE
    },
    Flag {
        name: "color",
        short: Some('c'),
        kind: Kind::Column,
        plot: true,
        plugin: true,
        document: "/encoding/color/field",
        sample: Some("g"),
        ..Flag::BARE
    },
    Flag {
        name: "size",
        kind: Kind::Column,
        plot: true,
        plugin: true,
        document: "/encoding/size/field",
        sample: Some("v"),
        marks: Some(POINT),
        note: "a column; a fixed size is `mark-size`",
        ..Flag::BARE
    },
    Flag {
        name: "shape",
        kind: Kind::Column,
        plot: true,
        plugin: true,
        document: "/encoding/shape/field",
        sample: Some("g"),
        marks: Some(POINT),
        note: "a column; a fixed shape is `mark-shape`",
        ..Flag::BARE
    },
    Flag {
        name: "text",
        kind: Kind::Column,
        plot: true,
        plugin: true,
        document: "/encoding/text/field",
        sample: Some("g"),
        marks: Some(TEXT_MARK),
        ..Flag::BARE
    },
    Flag {
        name: "path-group",
        kind: Kind::Column,
        plot: true,
        plugin: true,
        document: "/encoding/pathGroup/field",
        sample: Some("g"),
        ..Flag::BARE
    },
    Flag {
        name: "z",
        kind: Kind::Column,
        plot: true,
        plugin: true,
        document: "/charton/z",
        sample: Some("v"),
        marks: Some(CONTOUR),
        note: "the scalar field `contour` draws",
        ..Flag::BARE
    },
    Flag {
        name: "coord",
        kind: Kind::Value,
        plot: true,
        plugin: true,
        document: "/charton/coord",
        sample: Some("polar"),
        ..Flag::BARE
    },
    Flag {
        name: "inner-radius",
        kind: Kind::Value,
        plot: true,
        plugin: true,
        document: "/charton/innerRadius",
        sample: Some("0.5"),
        note: "turns a pie into a donut",
        ..Flag::BARE
    },
    Flag {
        name: "stack",
        kind: Kind::Value,
        plot: true,
        plugin: true,
        document: "/encoding/y/stack",
        sample: Some("stacked"),
        expected: Some("zero"),
        note: "`stacked` and `zero` are the same request; the document says `zero`",
        ..Flag::BARE
    },
    Flag {
        name: "aggregate",
        kind: Kind::Value,
        plot: true,
        plugin: true,
        document: "/encoding/y/aggregate",
        sample: Some("mean"),
        note: "bar and area already sum; this asks for another operator",
        ..Flag::BARE
    },
    Flag {
        name: "bins",
        kind: Kind::Value,
        plot: true,
        plugin: true,
        document: "/encoding/x/bin/maxbins",
        sample: Some("20"),
        marks: Some(BIN_MARKS),
        note: "bin count (`hist`, `rect`); `density-2d` grid size is `grid-size` and `contour` levels is `levels`",
        ..Flag::BARE
    },
    Flag {
        name: "facet-wrap",
        kind: Kind::Column,
        plot: true,
        plugin: true,
        document: "/facet/field",
        sample: Some("g"),
        ..Flag::BARE
    },
    Flag {
        name: "facet-columns",
        kind: Kind::Value,
        plot: true,
        plugin: true,
        document: "/facet/columns",
        sample: Some("2"),
        needs: &["facet-wrap", "g"],
        ..Flag::BARE
    },
    Flag {
        name: "title",
        short: Some('t'),
        kind: Kind::Value,
        plot: true,
        plugin: true,
        document: "/title",
        sample: Some("Revenue"),
        note: "the chart title, not an axis label",
        ..Flag::BARE
    },
    Flag {
        name: "description",
        kind: Kind::Value,
        plot: true,
        plugin: true,
        document: "/description",
        sample: Some("Revenue by region"),
        ..Flag::BARE
    },
    // ----- Same concept, two shapes: impossible to spell with a flag on one
    // side, so the table names the other spelling instead of hiding it. -----
    Flag {
        name: "mark",
        kind: Kind::Value,
        plot: true,
        document: "/mark",
        sample: Some("bar"),
        spelled_as: "the subcommand (`charton bar`)",
        note: "a mark is a value here and a verb in Nushell, whose help and completion are per command",
        ..Flag::BARE
    },
    Flag {
        name: "geojson",
        kind: Kind::Value,
        plugin: true,
        document_hint: "/data/url",
        sample: Some("world.geojson"),
        marks: Some(POLYGON),
        spelled_as: "`INPUT`, the `.geojson` file",
        note: "geometry is the data, so the CLI reads it where it reads any table",
        ..Flag::BARE
    },
    Flag {
        name: "raw",
        kind: Kind::Switch,
        plugin: true,
        spelled_as: "`-o -` (write the image to stdout)",
        note: "a pipeline value in Nushell, a stream in a shell",
        ..Flag::BARE
    },
    Flag {
        name: "png",
        kind: Kind::Switch,
        plugin: true,
        spelled_as: "the `-o` file extension",
        note: "with `--raw`; a file name says the format in a shell",
        ..Flag::BARE
    },
    // ----- `plot` only. -----
    Flag {
        name: "emit-spec",
        kind: Kind::Value,
        plot: true,
        note: "write the document these flags describe",
        ..Flag::BARE
    },
    // ----- Plugin grammar the document can express; `plot` stays small. -----
    Flag {
        name: "layer",
        kind: Kind::Value,
        plugin: true,
        document_hint: "/layer",
        ..Flag::BARE
    },
    Flag {
        name: "x-label",
        kind: Kind::Value,
        plugin: true,
        document_hint: "/encoding/x/title",
        ..Flag::BARE
    },
    Flag {
        name: "y-label",
        kind: Kind::Value,
        plugin: true,
        document_hint: "/encoding/y/title",
        ..Flag::BARE
    },
    Flag {
        name: "color-label",
        kind: Kind::Value,
        plugin: true,
        document_hint: "/encoding/color/title",
        ..Flag::BARE
    },
    Flag {
        name: "size-label",
        kind: Kind::Value,
        plugin: true,
        marks: Some(POINT),
        document_hint: "/encoding/size/title",
        ..Flag::BARE
    },
    Flag {
        name: "shape-label",
        kind: Kind::Value,
        plugin: true,
        marks: Some(POINT),
        document_hint: "/encoding/shape/title",
        ..Flag::BARE
    },
    Flag {
        name: "x-min",
        kind: Kind::Value,
        plugin: true,
        document_hint: "/encoding/x/scale/domain",
        note: "pair with `x-max`",
        ..Flag::BARE
    },
    Flag {
        name: "x-max",
        kind: Kind::Value,
        plugin: true,
        document_hint: "/encoding/x/scale/domain",
        note: "pair with `x-min`",
        ..Flag::BARE
    },
    Flag {
        name: "y-min",
        kind: Kind::Value,
        plugin: true,
        document_hint: "/encoding/y/scale/domain",
        note: "pair with `y-max`",
        ..Flag::BARE
    },
    Flag {
        name: "y-max",
        kind: Kind::Value,
        plugin: true,
        document_hint: "/encoding/y/scale/domain",
        note: "pair with `y-min`",
        ..Flag::BARE
    },
    Flag {
        name: "x-scale",
        kind: Kind::Value,
        plugin: true,
        document_hint: "/encoding/x/scale/type",
        ..Flag::BARE
    },
    Flag {
        name: "y-scale",
        kind: Kind::Value,
        plugin: true,
        document_hint: "/encoding/y/scale/type",
        ..Flag::BARE
    },
    Flag {
        name: "theme",
        kind: Kind::Value,
        plugin: true,
        document_hint: "/theme",
        note: "`auto` is the plugin's default, not a document value",
        ..Flag::BARE
    },
    Flag {
        name: "mark-color",
        kind: Kind::Value,
        plugin: true,
        document_hint: "/mark/color",
        ..Flag::BARE
    },
    Flag {
        name: "mark-size",
        kind: Kind::Value,
        plugin: true,
        marks: Some(MARK_SIZE_MARKS),
        document_hint: "/mark/size",
        ..Flag::BARE
    },
    Flag {
        name: "opacity",
        kind: Kind::Value,
        plugin: true,
        document_hint: "/mark/opacity",
        ..Flag::BARE
    },
    Flag {
        name: "facet-row",
        kind: Kind::Column,
        plugin: true,
        document_hint: "/facet/row",
        note: "a facet grid needs `facet-col` too",
        ..Flag::BARE
    },
    Flag {
        name: "facet-col",
        kind: Kind::Column,
        plugin: true,
        document_hint: "/facet/column",
        ..Flag::BARE
    },
    Flag {
        name: "facet-strategy",
        kind: Kind::Value,
        plugin: true,
        note: "the document has one facet scale policy",
        ..Flag::BARE
    },
    // ----- Plugin grammar with no document field (yet). -----
    Flag {
        name: "transform",
        kind: Kind::Value,
        plugin: true,
        note: "Charton's transform chain; overlaps the document's `transform` only at `window`",
        ..Flag::BARE
    },
    Flag {
        name: "flip",
        kind: Kind::Switch,
        plugin: true,
        note: "swaps x and y; the document says it by swapping the encodings",
        ..Flag::BARE
    },
    Flag {
        name: "start-angle",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "end-angle",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "normalize",
        kind: Kind::Switch,
        plugin: true,
        note: "proportions for `hist`/`bar`; not the same knob as `stack normalize`",
        ..Flag::BARE
    },
    Flag {
        name: "x-expand",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "y-expand",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "x-ticks",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "y-ticks",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "tick-count",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "margins",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "grid",
        kind: Kind::Switch,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "no-grid",
        kind: Kind::Switch,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "legend",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "x-angle",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "stroke",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "stroke-width",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "color-map",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "x-format",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "y-format",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "legend-format",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "background",
        kind: Kind::Value,
        plugin: true,
        ..Flag::BARE
    },
    // ----- Per-mark tuning. -----
    Flag {
        name: "mark-shape",
        kind: Kind::Value,
        plugin: true,
        marks: Some(POINT),
        ..Flag::BARE
    },
    Flag {
        name: "layout",
        kind: Kind::Value,
        plugin: true,
        marks: Some(POINT),
        ..Flag::BARE
    },
    Flag {
        name: "quasirandom-method",
        kind: Kind::Value,
        plugin: true,
        marks: Some(POINT),
        ..Flag::BARE
    },
    Flag {
        name: "mark-width",
        kind: Kind::Value,
        plugin: true,
        marks: Some(MARK_WIDTH_MARKS),
        ..Flag::BARE
    },
    Flag {
        name: "interpolation",
        kind: Kind::Value,
        plugin: true,
        marks: Some(LINE),
        ..Flag::BARE
    },
    Flag {
        name: "dash",
        kind: Kind::Value,
        plugin: true,
        marks: Some(LINE),
        ..Flag::BARE
    },
    Flag {
        name: "loess",
        kind: Kind::Switch,
        plugin: true,
        marks: Some(LINE),
        ..Flag::BARE
    },
    Flag {
        name: "loess-bandwidth",
        kind: Kind::Value,
        plugin: true,
        marks: Some(LINE),
        ..Flag::BARE
    },
    Flag {
        name: "no-outliers",
        kind: Kind::Switch,
        plugin: true,
        marks: Some(BOXPLOT),
        ..Flag::BARE
    },
    Flag {
        name: "outlier-size",
        kind: Kind::Value,
        plugin: true,
        marks: Some(BOXPLOT),
        ..Flag::BARE
    },
    Flag {
        name: "outlier-color",
        kind: Kind::Value,
        plugin: true,
        marks: Some(BOXPLOT),
        ..Flag::BARE
    },
    Flag {
        name: "cap-length",
        kind: Kind::Value,
        plugin: true,
        marks: Some(ERRORBAR),
        ..Flag::BARE
    },
    Flag {
        name: "no-center",
        kind: Kind::Switch,
        plugin: true,
        marks: Some(ERRORBAR),
        ..Flag::BARE
    },
    Flag {
        name: "density-bandwidth",
        kind: Kind::Value,
        plugin: true,
        marks: Some(DENSITY),
        ..Flag::BARE
    },
    Flag {
        name: "density-kernel",
        kind: Kind::Value,
        plugin: true,
        marks: Some(DENSITY),
        ..Flag::BARE
    },
    Flag {
        name: "cumulative",
        kind: Kind::Switch,
        plugin: true,
        marks: Some(DENSITY),
        ..Flag::BARE
    },
    Flag {
        name: "counts",
        kind: Kind::Switch,
        plugin: true,
        marks: Some(DENSITY),
        ..Flag::BARE
    },
    Flag {
        name: "grid-size",
        kind: Kind::Value,
        plugin: true,
        marks: Some(DENSITY_2D),
        note: "cells per axis; `bins` is accepted as an alias",
        ..Flag::BARE
    },
    Flag {
        name: "cell-padding",
        kind: Kind::Value,
        plugin: true,
        marks: Some(&["density_2d", "rect"]),
        ..Flag::BARE
    },
    Flag {
        name: "levels",
        kind: Kind::Value,
        plugin: true,
        marks: Some(CONTOUR),
        note: "iso-lines; `bins` is accepted as an alias",
        ..Flag::BARE
    },
    Flag {
        name: "anchor",
        kind: Kind::Value,
        plugin: true,
        marks: Some(TEXT_MARK),
        ..Flag::BARE
    },
    Flag {
        name: "weight",
        kind: Kind::Value,
        plugin: true,
        marks: Some(TEXT_MARK),
        ..Flag::BARE
    },
    Flag {
        name: "italic",
        kind: Kind::Switch,
        plugin: true,
        marks: Some(TEXT_MARK),
        ..Flag::BARE
    },
    // ----- Delivery: the medium, not the grammar. -----
    Flag {
        name: "output",
        short: Some('o'),
        kind: Kind::Value,
        plot: true,
        plugin: true,
        note: "the image file; `.svg`, `.png` or `.pdf`",
        ..Flag::BARE
    },
    Flag {
        name: "width",
        kind: Kind::Value,
        plot: true,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "height",
        kind: Kind::Value,
        plot: true,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "scale",
        kind: Kind::Value,
        plot: true,
        plugin: true,
        note: "raster density",
        ..Flag::BARE
    },
    Flag {
        name: "font-scale",
        kind: Kind::Value,
        plot: true,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "no-inline",
        kind: Kind::Switch,
        plot: true,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "inline-style",
        kind: Kind::Value,
        plot: true,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "force-inline",
        kind: Kind::Switch,
        plot: true,
        plugin: true,
        ..Flag::BARE
    },
    Flag {
        name: "inline",
        kind: Kind::Switch,
        plot: true,
        note: "the plugin draws inline unless `--no-inline` is given",
        ..Flag::BARE
    },
    Flag {
        name: "force",
        kind: Kind::Switch,
        plot: true,
        note: "the plugin always overwrites",
        ..Flag::BARE
    },
];
