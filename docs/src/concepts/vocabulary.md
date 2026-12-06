# One Vocabulary Across Surfaces

Charton has four surfaces over one dialect: the Rust API, the JSON document, the
`charton` command line, and the MCP server. The **document** is the authority. It
is what `charton schema` publishes, what `render` consumes, and what the MCP
server validates — so every name the other surfaces use comes from it.

The goal is not feature parity. `plot` is deliberately smaller than a document.
The goal is that a name means one thing everywhere: `--size` is the same channel,
taking the same kind of value, in `charton plot` and in `encoding.size`. A habit
learned in one place then composes in the others, and an agent moving between
MCP and a shell does not have to relearn the grammar.

## The rules

### 1. A channel flag names a column

`--x`, `--y`, `--y2`, `--color`, `--size`, `--shape`, `--text`, `--path-group`
and `--z` take a *column name*, exactly as `encoding.<channel>.field` does in a
document.

| Surface | The size channel |
|---|---|
| Document | `"encoding": {"size": {"field": "population"}}` |
| CLI | `charton plot cities.csv --size population` |

### 2. A fixed value is not spelled with a channel's name

Bare names belong to the channels, so a constant lives one level up, at the
mark. In a document that is literally the `mark` object:

| Concept | Document |
|---|---|
| Colour | `"mark": {"color": "red"}` |
| Size | `"mark": {"size": 8}` |
| Opacity | `"mark": {"opacity": 0.5}` |

`plot` has no flag for those, on purpose: it stays on the channels and on
presentation, and a chart that needs styling is written as a document and
`render`ed. That is a decision about the size of the flag surface, not a gap —
`plot --emit-spec` is the bridge, and the document it writes can be edited from
there.

### 3. Five short flags, the same five letters

`-x`, `-y`, `-c` (`--color`), `-o` (`--output`), `-t` (`--title`). Everything
else is long-only, in every command, so a short letter can be learned once and
never means two things. `charton-cli/src/cli.rs` has a test that fails on a
sixth.

### 4. A value is spelled the way the schema spells it

Command names are hyphenated because that is the shell's spelling
(`charton density-2d`). A *value* is spelled the way the document spells it —
`"mark": "density_2d"`, `"pathGroup"`, `"log"` — because a value is data, and
the schema is the only description of data that is checked. `--mark` also accepts
the hyphenated form as a hidden alias, so a person who has seen both spellings is
never trapped by the difference.

### 5. A value is parsed once

Names are not enough: `--stack stacked` and `--stack zero` are one request, and a
command line that parsed them separately from the document could make them two.
The spellings therefore live next to the types they name
(`StackKind::from_wire`, `AggregateSpec::from_wire`), both the flag and the
document call them, and they return the value the document prints. An unknown
mode is an error that lists the whole vocabulary, not a silent default.

## Two kinds of flag

| Kind | Examples | Rule |
|---|---|---|
| Named in the document | `x`, `y`, `color`, `size`, `shape`, `text`, `path-group`, `title`, `coord`, `inner-radius`, `stack`, `aggregate`, `bins`, `facet-wrap`, `x-label`, `x-min`, `x-scale` | Fills a document field, and a test drives the flag and reads the value back at that pointer |
| Belongs to the medium | `--mark`, `--emit-spec`, `--force`; `--raw`, `--png`, `--inline`; `--width`, `--height`, `--scale`, `--font-scale`, `--theme`, `--output` | Says where the chart goes or how big it is, not what it means; fills no document field |

The second row describes the *medium*, not the chart — writing to stdout, drawing
into a terminal, or emitting the document you just drew. Those flags cannot drift
from the document because they never write one.

## Where the rule is enforced

- `charton-cli/src/vocabulary.rs` — the table (`FLAGS`): every flag `plot`
  declares, what kind of value it takes, and the document field it fills. It is a
  library so that three callers can read one copy: this page's table, `plot`'s
  own assertion, and the integration test.
- `charton-cli/src/cli.rs` — the five-short-flag test, and a test that `plot`'s
  clap surface is exactly the table — no flag without a row, no row without a
  flag.
- `charton-cli/tests/cli.rs` — for each row that claims a document field, the
  sample value must appear at the pointer the row names.
- `charton-cli/src/vocabulary.rs` again — the table at the end of this page is
  generated from it, and a test fails when the two disagree.
- The document itself: the schema is generated from the Rust types and compared
  against the committed file, so a channel cannot be renamed in one place only.

## The flags, one by one

The rules above are a promise; this section is the evidence. Every flag `plot`
declares, what it takes, and the document field it fills — generated from the
table the tests enforce, so a flag cannot exist in the command and be missing
here.

A name in the **Document** column is checked: `charton plot` writes that field,
and a test drives the flag and reads the value back. A dash means the flag
describes the medium and fills no field.

<!-- BEGIN FLAG-TABLE (generated by charton-cli/src/vocabulary.rs) -->

| Flag | Takes | Document | Notes |
|---|---|---|---|
| `-x`, `--x` | column | `/encoding/x/field` |  |
| `-y`, `--y` | column | `/encoding/y/field` |  |
| `--y2` | column | `/encoding/y2/field` | The far end of a span; per row, never aggregated |
| `-c`, `--color` | column | `/encoding/color/field` |  |
| `--size` | column | `/encoding/size/field` | A column; a constant size is `mark.size` in a document |
| `--shape` | column | `/encoding/shape/field` | A column; a constant shape is `mark.shape` in a document |
| `--text` | column | `/encoding/text/field` |  |
| `--path-group` | column | `/encoding/pathGroup/field` |  |
| `--z` | column | `/charton/z` | The scalar field `contour` draws |
| `--coord` | value | `/charton/coord` |  |
| `--inner-radius` | value | `/charton/innerRadius` | Turns a pie into a donut |
| `--stack` | value | `/encoding/y/stack` | `stacked` and `zero` are the same request; the document says `zero` |
| `--aggregate` | value | `/encoding/y/aggregate` | Bar and area already sum; this asks for another operator |
| `--bins` | value | `/encoding/x/bin/maxbins` | Bin count (`hist`, `rect`); an alias for `grid-size` on `density-2d` and `levels` on `contour` |
| `--facet-wrap` | column | `/facet/field` |  |
| `--facet-columns` | value | `/facet/columns` |  |
| `-t`, `--title` | value | `/title` | The chart title, not an axis label |
| `--description` | value | `/description` |  |
| `--mark` | value | `/mark` | The mark to draw, as a document spells it under `mark` |
| `--emit-spec` | value | — | Write the document these flags describe |
| `--x-label` | value | `/encoding/x/title` |  |
| `--y-label` | value | `/encoding/y/title` |  |
| `--color-label` | value | `/encoding/color/title` |  |
| `--size-label` | value | `/encoding/size/title` |  |
| `--shape-label` | value | `/encoding/shape/title` |  |
| `--x-min` | value | `/encoding/x/scale/domain` | Pairs with `x-max`; the document holds both bounds as one array |
| `--x-max` | value | `/encoding/x/scale/domain` | Pairs with `x-min`; the document holds both bounds as one array |
| `--y-min` | value | `/encoding/y/scale/domain` | Pairs with `y-max`; the document holds both bounds as one array |
| `--y-max` | value | `/encoding/y/scale/domain` | Pairs with `y-min`; the document holds both bounds as one array |
| `--x-scale` | value | `/encoding/x/scale/type` |  |
| `--y-scale` | value | `/encoding/y/scale/type` |  |
| `--theme` | value | — | `auto` follows the destination; an explicit `light` or `dark` overrides a document's own `theme`, and a document keeps its theme when this is absent |
| `--grid-size` | value | `/charton/gridSize` | Cells per axis; `bins` is accepted as an alias |
| `--levels` | value | `/charton/levels` | Iso-lines; `bins` is accepted as an alias |
| `-o`, `--output` | value | — | The image file; `.svg`, `.png` or `.pdf` |
| `--width` | value | — |  |
| `--height` | value | — |  |
| `--scale` | value | — | Raster density |
| `--font-scale` | value | — |  |
| `--inline` | switch | — | Draw in the terminal as well; `--inline STYLE` chooses text, halfblock, kitty, iterm2 or sixel for one command, otherwise `CHARTON_INLINE_STYLE` / `inline_style` decides |
| `--raw` | switch | — | The chart is written to stdout instead of drawn |
| `--png` | switch | — | When writing to stdout, PNG bytes instead of SVG text |
| `--force` | switch | — | Overwrite an existing output file |
<!-- END FLAG-TABLE -->
