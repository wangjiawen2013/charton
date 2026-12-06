//! The table itself: every flag `charton plot` declares.
//!
//! One row per flag; the doc comments on [`super::Flag`] explain each field, and
//! `super::coverage_section` prints these same rows for the published page. The
//! rows are grouped the way the command reads: the channels and the grammar
//! first, then the axis and presentation facts, then delivery.

use super::{Flag, Kind};

/// Every flag `charton plot` declares, in the order the published table prints.
///
/// A row with a `document` is checked: a test drives the flag and reads the
/// value back at that pointer.
pub const FLAGS: &[Flag] = &[
    // ----- Channels and grammar: one name, one meaning, one document field. -----
    Flag {
        name: "x",
        short: Some('x'),
        kind: Kind::Column,
        document: "/encoding/x/field",
        sample: Some("g"),
        ..Flag::BARE
    },
    Flag {
        name: "y",
        short: Some('y'),
        kind: Kind::Column,
        document: "/encoding/y/field",
        sample: Some("v"),
        ..Flag::BARE
    },
    Flag {
        name: "y2",
        kind: Kind::Column,
        document: "/encoding/y2/field",
        sample: Some("hi"),
        note: "the far end of a span; per row, never aggregated",
        ..Flag::BARE
    },
    Flag {
        name: "color",
        short: Some('c'),
        kind: Kind::Column,
        document: "/encoding/color/field",
        sample: Some("g"),
        ..Flag::BARE
    },
    Flag {
        name: "size",
        kind: Kind::Column,
        document: "/encoding/size/field",
        sample: Some("v"),
        note: "a column; a constant size is `mark.size` in a document",
        ..Flag::BARE
    },
    Flag {
        name: "shape",
        kind: Kind::Column,
        document: "/encoding/shape/field",
        sample: Some("g"),
        note: "a column; a constant shape is `mark.shape` in a document",
        ..Flag::BARE
    },
    Flag {
        name: "text",
        kind: Kind::Column,
        document: "/encoding/text/field",
        sample: Some("g"),
        ..Flag::BARE
    },
    Flag {
        name: "path-group",
        kind: Kind::Column,
        document: "/encoding/pathGroup/field",
        sample: Some("g"),
        ..Flag::BARE
    },
    Flag {
        name: "z",
        kind: Kind::Column,
        document: "/charton/z",
        sample: Some("v"),
        note: "the scalar field `contour` draws",
        ..Flag::BARE
    },
    Flag {
        name: "coord",
        kind: Kind::Value,
        document: "/charton/coord",
        sample: Some("polar"),
        ..Flag::BARE
    },
    Flag {
        name: "inner-radius",
        kind: Kind::Value,
        document: "/charton/innerRadius",
        sample: Some("0.5"),
        note: "turns a pie into a donut",
        ..Flag::BARE
    },
    Flag {
        name: "stack",
        kind: Kind::Value,
        document: "/encoding/y/stack",
        sample: Some("stacked"),
        expected: Some("zero"),
        note: "`stacked` and `zero` are the same request; the document says `zero`",
        ..Flag::BARE
    },
    Flag {
        name: "aggregate",
        kind: Kind::Value,
        document: "/encoding/y/aggregate",
        sample: Some("mean"),
        note: "bar and area already sum; this asks for another operator",
        ..Flag::BARE
    },
    Flag {
        name: "bins",
        kind: Kind::Value,
        document: "/encoding/x/bin/maxbins",
        sample: Some("20"),
        note: "bin count (`hist`, `rect`); an alias for `grid-size` on `density-2d` and `levels` on `contour`",
        ..Flag::BARE
    },
    Flag {
        name: "facet-wrap",
        kind: Kind::Column,
        document: "/facet/field",
        sample: Some("g"),
        ..Flag::BARE
    },
    Flag {
        name: "facet-columns",
        kind: Kind::Value,
        document: "/facet/columns",
        sample: Some("2"),
        needs: &["facet-wrap", "g"],
        ..Flag::BARE
    },
    Flag {
        name: "title",
        short: Some('t'),
        kind: Kind::Value,
        document: "/title",
        sample: Some("Revenue"),
        note: "the chart title, not an axis label",
        ..Flag::BARE
    },
    Flag {
        name: "description",
        kind: Kind::Value,
        document: "/description",
        sample: Some("Revenue by region"),
        ..Flag::BARE
    },
    Flag {
        name: "mark",
        kind: Kind::Value,
        document: "/mark",
        sample: Some("bar"),
        note: "the mark to draw, as a document spells it under `mark`",
        ..Flag::BARE
    },
    Flag {
        name: "emit-spec",
        kind: Kind::Value,
        note: "write the document these flags describe",
        ..Flag::BARE
    },
    Flag {
        name: "x-label",
        kind: Kind::Value,
        document: "/encoding/x/title",
        sample: Some("Horizontal"),
        ..Flag::BARE
    },
    Flag {
        name: "y-label",
        kind: Kind::Value,
        document: "/encoding/y/title",
        sample: Some("Vertical"),
        ..Flag::BARE
    },
    Flag {
        name: "color-label",
        kind: Kind::Value,
        document: "/encoding/color/title",
        sample: Some("Series"),
        needs: &["color", "g"],
        ..Flag::BARE
    },
    Flag {
        name: "size-label",
        kind: Kind::Value,
        document: "/encoding/size/title",
        sample: Some("Magnitude"),
        needs: &["size", "v"],
        ..Flag::BARE
    },
    Flag {
        name: "shape-label",
        kind: Kind::Value,
        document: "/encoding/shape/title",
        sample: Some("Kind"),
        needs: &["shape", "g"],
        ..Flag::BARE
    },
    Flag {
        name: "x-min",
        kind: Kind::Value,
        document: "/encoding/x/scale/domain",
        sample: Some("0"),
        expected: Some("[0.0,10.0]"),
        needs: &["x-max", "10"],
        note: "pairs with `x-max`; the document holds both bounds as one array",
        ..Flag::BARE
    },
    Flag {
        name: "x-max",
        kind: Kind::Value,
        document: "/encoding/x/scale/domain",
        sample: Some("10"),
        expected: Some("[0.0,10.0]"),
        needs: &["x-min", "0"],
        note: "pairs with `x-min`; the document holds both bounds as one array",
        ..Flag::BARE
    },
    Flag {
        name: "y-min",
        kind: Kind::Value,
        document: "/encoding/y/scale/domain",
        sample: Some("0"),
        expected: Some("[0.0,10.0]"),
        needs: &["y-max", "10"],
        note: "pairs with `y-max`; the document holds both bounds as one array",
        ..Flag::BARE
    },
    Flag {
        name: "y-max",
        kind: Kind::Value,
        document: "/encoding/y/scale/domain",
        sample: Some("10"),
        expected: Some("[0.0,10.0]"),
        needs: &["y-min", "0"],
        note: "pairs with `y-min`; the document holds both bounds as one array",
        ..Flag::BARE
    },
    Flag {
        name: "x-scale",
        kind: Kind::Value,
        document: "/encoding/x/scale/type",
        sample: Some("log"),
        ..Flag::BARE
    },
    Flag {
        name: "y-scale",
        kind: Kind::Value,
        document: "/encoding/y/scale/type",
        sample: Some("linear"),
        ..Flag::BARE
    },
    Flag {
        name: "theme",
        kind: Kind::Value,
        note: "`auto` follows the destination; an explicit `light` or `dark` overrides a document's own `theme`, and a document keeps its theme when this is absent",
        ..Flag::BARE
    },
    Flag {
        name: "grid-size",
        kind: Kind::Value,
        document: "/charton/gridSize",
        sample: Some("40"),
        note: "cells per axis; `bins` is accepted as an alias",
        ..Flag::BARE
    },
    Flag {
        name: "levels",
        kind: Kind::Value,
        document: "/charton/levels",
        sample: Some("12"),
        note: "iso-lines; `bins` is accepted as an alias",
        ..Flag::BARE
    },
    Flag {
        name: "output",
        short: Some('o'),
        kind: Kind::Value,
        note: "the image file; `.svg`, `.png` or `.pdf`",
        ..Flag::BARE
    },
    Flag {
        name: "width",
        kind: Kind::Value,
        ..Flag::BARE
    },
    Flag {
        name: "height",
        kind: Kind::Value,
        ..Flag::BARE
    },
    Flag {
        name: "scale",
        kind: Kind::Value,
        note: "raster density",
        ..Flag::BARE
    },
    Flag {
        name: "font-scale",
        kind: Kind::Value,
        ..Flag::BARE
    },
    Flag {
        name: "inline",
        kind: Kind::Switch,
        note: "draw in the terminal as well; `--inline STYLE` chooses text, halfblock, kitty, iterm2 or sixel for one command, otherwise `CHARTON_INLINE_STYLE` / `inline_style` decides",
        ..Flag::BARE
    },
    Flag {
        name: "raw",
        kind: Kind::Switch,
        note: "the chart is written to stdout instead of drawn",
        ..Flag::BARE
    },
    Flag {
        name: "png",
        kind: Kind::Switch,
        note: "when writing to stdout, PNG bytes instead of SVG text",
        ..Flag::BARE
    },
    Flag {
        name: "force",
        kind: Kind::Switch,
        note: "overwrite an existing output file",
        ..Flag::BARE
    },
];
