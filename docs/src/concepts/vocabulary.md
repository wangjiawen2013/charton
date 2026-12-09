# One Vocabulary Across Surfaces

Charton has four surfaces over one dialect: the Rust API, the JSON document, the
`charton` command line, and the MCP server. The **document** is the authority. It
is what `charton schema` publishes, what `render` consumes, and what the MCP
server validates — so every name the other surfaces use comes from it.

The goal is not feature parity. The mark commands are *compiled* into documents,
not a second engine. The goal is that a name means one thing everywhere: `--size`
is the same channel, taking the same kind of value, in `charton point` and in
`encoding.size`. A habit learned in one place then composes in the others, and an
agent moving between MCP and a shell does not have to relearn the grammar.

## The rules

### 1. A channel flag names a column

`--x`, `--y`, `--y2`, `--color`, `--size`, `--shape`, `--text`, `--path-group`
and `--z` take a *column name*, exactly as `encoding.<channel>.field` does in a
document.

| Surface | The size channel |
|---|---|
| Document | `"encoding": {"size": {"field": "population"}}` |
| CLI | `charton point cities.csv --size population` |

### 2. A fixed value is not spelled with a channel's name

Bare names belong to the channels, so a constant lives one level up, at the
mark. In a document that is literally the `mark` object:

| Concept | Document | CLI |
|---|---|---|
| Colour | `"mark": {"color": "red"}` | `--mark-color red` |
| Size | `"mark": {"size": 8}` | `--mark-size 8` |
| Opacity | `"mark": {"opacity": 0.5}` | `--opacity 0.5` |
| Outline | `"mark": {"stroke": "black", "strokeWidth": 1.5}` | `--stroke black --stroke-width 1.5` |

A Charton-only mark keeps the same shape, one namespace deeper
(`charton.mark`), so a style question has one answer whichever mark it is about.
A knob Vega-Lite has no property for is a Charton *parameter* and lives in
`charton.params` — `--mark-width`, `--layout`, `--density-bandwidth`. A parameter
the chosen mark does not read is refused, not ignored.

### 3. Five short flags, the same five letters

`-x`, `-y`, `-c` (`--color`), `-o` (`--output`), `-t` (`--title`). Everything
else is long-only, in every command, so a short letter can be learned once and
never means two things. `charton-cli/src/cli.rs` has a test that fails on a
sixth.

### 4. A value is spelled the way the schema spells it

A *value* is data, and the schema is the only description of data that is
checked: `"mark": "density_2d"`, `"pathGroup"`, `"log"`. The mark subcommand is
the document's name (`charton density_2d`), so a person who has seen both
spellings is never trapped by the difference. The two flags with established
aliases (`--stack stacked`, `--aggregate avg`) are folded into the document's
spelling before it is built, so the document keeps one word per meaning.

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
| Named in the document | `x`, `y`, `color`, `size`, `shape`, `text`, `path-group`, `title`, `coord`, `inner-radius`, `stack`, `aggregate`, `bins`, `facet-wrap`, `x-label`, `x-min`, `x-scale`, `transform`, `layer`, `mark-color`, `mark-width` | Fills a document field, and a test drives the flag and reads the value back at that pointer |
| Belongs to the medium | `--emit-spec`, `--force`; `--raw`, `--png`, `--inline`; `--width`, `--height`, `--scale`, `--font-scale`, `--theme`, `--output` | Says where the chart goes or how big it is, not what it means; fills no document field |

The second row describes the *medium*, not the chart — writing to stdout, drawing
into a terminal, or emitting the document you just drew. Those flags cannot drift
from the document because they never write one.

## Where the rule is enforced

- `charton-cli/src/vocabulary/flags.rs` — the table: every flag, which marks read
  it, what kind of value it takes, and the document field it fills. One table is
  the source for the clap surface, the document writer, this page and the tests.
- `charton-cli/src/cli.rs` — one subcommand per mark, generated from the table
  and filtered by the mark's row claims; a test asserts each command's clap
  surface is exactly its rows.
- `charton-cli/tests/cli.rs` — for each row that claims a document field, the
  sample value must appear at the pointer the row names.
- `charton-cli/src/vocabulary.rs` — the table at the end of this page is
  generated from the rows, and a test fails when the two disagree.
- The document itself: the schema is generated from the Rust types and compared
  against the committed file, so a channel cannot be renamed in one place only.

## The flags, one by one

The rules above are a promise; this section is the evidence. Every flag, the
marks that read it, what it takes, and the document field it fills — generated
from the table the tests enforce, so a flag cannot exist in the command and be
missing here.

A name in the **Document** column is checked: `charton <mark>` writes that field,
and a test drives the flag and reads the value back. A dash means the flag
describes the medium and fills no field.

<!-- BEGIN FLAG-TABLE (generated by charton-cli/src/vocabulary.rs) -->

| Flag | Marks | Takes | Document | Notes |
|---|---|---|---|---|
| `-x`, `--x` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | column | `/encoding/x/field` |  |
| `-y`, `--y` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | column | `/encoding/y/field` |  |
| `--y2` | `area`, `bar`, `rule`, `errorbar` | column | `/encoding/y2/field` |  |
| `-c`, `--color` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | column | `/encoding/color/field` |  |
| `--size` | `point` | column | `/encoding/size/field` |  |
| `--shape` | `point` | column | `/encoding/shape/field` |  |
| `--text` | `text` | column | `/encoding/text/field` |  |
| `--path-group` | `line`, `path`, `polygon` | column | `/encoding/pathGroup/field` |  |
| `--z` | `contour` | column | `/charton/z` |  |
| `--category-field` | `polygon`, `violin`, `boxplot`, `rule` | column | `/encoding/x/charton/categoryField` |  |
| `--transform` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | JSON | `/transform` | One entry per flag; order is the order given |
| `--layer` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | JSON | `/layer` |  |
| `--stack` | `bar`, `area` | text | `/encoding/y/stack` |  |
| `--aggregate` | `bar`, `area`, `line`, `point` | text | `/encoding/y/aggregate` |  |
| `--normalize` | `bar`, `hist` | switch | `/charton/params/normalize` | Not the same knob as --stack normalize |
| `--bins` | `hist`, `rect` | integer | `/encoding/x/bin/maxbins` |  |
| `--y-bins` | `rect` | integer | `/encoding/y/bin/maxbins` |  |
| `--grid-size` | `density_2d` | integer | `/charton/params/gridSize` | --bins is another spelling |
| `--levels` | `contour` | integer | `/charton/params/levels` | --bins is another spelling |
| `--density-bandwidth` | `density`, `violin` | number | `/charton/params/bandwidth` |  |
| `--density-kernel` | `density` | text | `/charton/params/kernel` |  |
| `--cumulative` | `density` | switch | `/charton/params/cumulative` |  |
| `--counts` | `density` | switch | `/charton/params/counts` |  |
| `--loess` | `line` | switch | `/charton/params/loess` |  |
| `--loess-bandwidth` | `line` | number | `/charton/params/loessBandwidth` |  |
| `--cell-padding` | `rect`, `density_2d` | number | `/charton/params/cellPadding` |  |
| `--mark-width` | `bar`, `point`, `boxplot`, `errorbar`, `violin` | number | `/charton/params/markWidth` |  |
| `--cap-length` | `errorbar` | number | `/charton/params/capLength` |  |
| `--no-center` | `errorbar` | switch | `/charton/params/center` |  |
| `--no-outliers` | `boxplot` | switch | `/charton/params/outliers` |  |
| `--outlier-color` | `boxplot` | text | `/charton/params/outlierColor` |  |
| `--outlier-size` | `boxplot` | number | `/charton/params/outlierSize` |  |
| `--layout` | `point` | text | `/charton/params/layout` |  |
| `--quasirandom-method` | `point` | text | `/charton/params/quasirandom` |  |
| `--anchor` | `text` | text | `/charton/params/anchor` |  |
| `--weight` | `text` | text | `/charton/params/weight` |  |
| `--italic` | `text` | switch | `/charton/params/italic` |  |
| `--x-scale` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/encoding/x/scale/type` |  |
| `--y-scale` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/encoding/y/scale/type` |  |
| `--x-min` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | number | `/encoding/x/scale/domain/0` |  |
| `--x-max` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | number | `/encoding/x/scale/domain/1` |  |
| `--y-min` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | number | `/encoding/y/scale/domain/0` |  |
| `--y-max` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | number | `/encoding/y/scale/domain/1` |  |
| `--x-expand` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | fraction or LOW,HIGH | `/encoding/x/scale/padding` |  |
| `--y-expand` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | fraction or LOW,HIGH | `/encoding/y/scale/padding` |  |
| `--x-ticks` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | numbers | `/encoding/x/axis/values` |  |
| `--y-ticks` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | numbers | `/encoding/y/axis/values` |  |
| `--x-format` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | format | `/encoding/x/axis/format` |  |
| `--y-format` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | format | `/encoding/y/axis/format` |  |
| `--x-label` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/encoding/x/axis/title` |  |
| `--y-label` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/encoding/y/axis/title` |  |
| `--color-label` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/encoding/color/axis/title` |  |
| `--size-label` | `point` | text | `/encoding/size/axis/title` |  |
| `--shape-label` | `point` | text | `/encoding/shape/axis/title` |  |
| `--flip` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | switch | `/charton/flip` |  |
| `--facet-wrap` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/facet/field` |  |
| `--facet-columns` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | integer | `/facet/columns` |  |
| `--facet-row` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/facet/row` |  |
| `--facet-col` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/facet/column` |  |
| `--facet-strategy` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/charton/facetStrategy` | Only meaningful with a facet |
| `--coord` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/charton/coord` |  |
| `--inner-radius` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | number | `/charton/innerRadius` |  |
| `--start-angle` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | number | `/charton/startAngle` |  |
| `--end-angle` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | number | `/charton/endAngle` |  |
| `--geojson` | `polygon` | text | `/data/url` |  |
| `--tick-count` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | integer | `/config/tickCount` |  |
| `--x-angle` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | number | `/config/labelAngle` |  |
| `--legend` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/config/legend` |  |
| `--legend-format` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | format | `/config/legend/format` |  |
| `--grid` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | true/false | `/config/grid` |  |
| `--no-grid` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | switch | `/config/grid` |  |
| `--background` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/config/background` | A named colour, #hex, or rgb()/hsl()/hwb()/oklab()/oklch() |
| `--color-map` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/config/colorMap` |  |
| `--margins` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | numbers | `/config/margins` | Four comma-separated fractions |
| `--mark-color` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/mark/color` | A named colour, #hex, or rgb()/hsl()/hwb()/oklab()/oklch(); a fixed value, unlike the -c column |
| `--opacity` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | number | `/mark/opacity` |  |
| `--mark-size` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | number | `/mark/size` |  |
| `--stroke` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/mark/stroke` |  |
| `--stroke-width` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | number | `/mark/strokeWidth` |  |
| `--dash` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | numbers | `/mark/strokeDash` |  |
| `--mark-shape` | `point` | text | `/mark/shape` |  |
| `--interpolation` | `line` | text | `/mark/interpolate` |  |
| `-t`, `--title` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/title` |  |
| `--description` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | text | `/description` |  |
| `-o`, `--output` | all | text | — | The file extension picks the format |
| `--force` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | switch | — |  |
| `--raw` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | switch | — |  |
| `--png` | `point`, `line`, `bar`, `area`, `rect`, `rule`, `text`, `tick`, `boxplot`, `errorbar`, `polygon`, `path`, `violin`, `density`, `density_2d`, `contour`, `hist` | switch | — |  |
| `--inline` | all | text | — |  |
| `--width` | all | text | — |  |
| `--height` | all | text | — |  |
| `--scale` | all | text | — |  |
| `--font-scale` | all | text | — |  |
| `--theme` | all | text | — |  |
| `--emit-spec` | all | text | — |  |
<!-- END FLAG-TABLE -->
