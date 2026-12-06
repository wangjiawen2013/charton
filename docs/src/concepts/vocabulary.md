# One Vocabulary Across Surfaces

Charton has four surfaces over one dialect: the Rust API, the JSON document, the
`charton` command line, and the Nushell plugin. The **document** is the
authority. It is what `charton schema` publishes, what `render` consumes, and
what the MCP server validates — so every name the other surfaces use comes from
it.

The goal is not feature parity. `plot` is deliberately smaller than a document,
and the plugin is deliberately larger than `plot`. The goal is that a name means
one thing everywhere: `--size` is the same channel, taking the same kind of
value, in `charton plot`, in `charton point`, and in `encoding.size`. A habit
learned in one place then composes in the others, and an agent moving between
MCP and a shell does not have to relearn the grammar.

## The rules

### 1. A channel flag names a column

`--x`, `--y`, `--y2`, `--color`, `--size`, `--shape`, `--text`, `--path-group`
and `--z` take a *column name* in both front-ends, exactly as
`encoding.<channel>.field` does in a document.

| Surface | The size channel |
|---|---|
| Document | `"encoding": {"size": {"field": "population"}}` |
| CLI | `charton plot cities.csv --size population` |
| Nushell | `open cities.csv \| charton point --size population` |

### 2. A fixed value is not spelled with a channel's name

Bare names belong to the channels, so a constant moves to the `mark` level —
which in the document is literally the `mark` object, and on the command line is
literally the `--mark-` prefix:

| Concept | Flag | Document | Layer record |
|---|---|---|---|
| Colour | `--mark-color red` | `"mark": {"color": "red"}` | `style: {color: red}` |
| Size | `--mark-size 8` | `"mark": {"size": 8}` | `style: {size: 8}` |
| Opacity | `--opacity 0.5` | `"mark": {"opacity": 0.5}` | `style: {opacity: 0.5}` |
| Band width | `--mark-width 0.6` | — | `style: {mark-width: 0.6}` |

A constant that no channel wants keeps its own name: `--opacity`, `--stroke`,
`--stroke-width`. Those are plugin-only, because `plot` stays on the channels and
the presentation, and leaves per-mark styling to the document. A `--layer` record
has the same two levels as the document — bare keys are channels, `style` holds
the constants — so moving a chart between the three surfaces is a matter of
re-indenting, not of translating.

### 3. Five short flags, the same five letters everywhere

`-x`, `-y`, `-c` (`--color`), `-o` (`--output`), `-t` (`--title`). Everything
else is long-only, in both front-ends and in every command, so a short letter can
be learned once and never means two things. `charton-cli/src/cli.rs` has a test
that fails on a sixth.

### 4. A value is spelled the way the schema spells it

Command names are hyphenated because that is the shell's spelling
(`charton density-2d`). A *value* is spelled the way the document spells it —
`"mark": "density_2d"`, `"pathGroup"`, `"log"` — because a value is data, and
the schema is the only description of data that is checked. `--mark` also accepts
the hyphenated form as a hidden alias, so a person who has seen both spellings is
never trapped by the difference.

### 5. A value is parsed where both shells can reach it

Names are not enough: `--stack stacked` and `--stack zero` are one request, and a
front-end that parsed them separately could make them two. The spellings
therefore live next to the types they name (`StackKind::from_wire`,
`AggregateSpec::from_wire`), both front-ends call them, and they return the value
the document prints. An unknown mode is an error that lists the whole
vocabulary, not a silent default.

## The three tiers

A name present on one surface and absent on another is fine. Drift is only when
one concept has two names, or two meanings.

| Tier | Examples | Rule |
|---|---|---|
| Shared | `x`, `y`, `color`, `size`, `shape`, `text`, `path-group`, `title`, `output`, `coord`, `inner-radius`, `stack`, `aggregate`, `bins`, `facet-wrap`, `x-label`, `x-min`, `x-scale` | Same name, same kind of value, in both front-ends — the row proves it |
| Plugin-only | `transform`, `layer`, KDE bandwidth, point layout, per-mark styling, … | Composition or styling: a chart that needs one is written as a document, or drawn with the plugin |
| Host-only | `--mark` (a subcommand in Nushell), `--emit-spec`, `--force`; `--raw`, `--png`, `--inline`; `--width`, `--height`, `--scale`, `--font-scale`, `--theme` | Belongs to the medium or to presentation, not to the grammar |

The full table — every flag, its mark scope and the document field it fills — is
[the last section of this page](#the-surface-flag-by-flag), generated from
`charton-cli/src/vocabulary.rs`.

The middle row is a decision, not a gap: `plot` exists so the common chart is one
line, and a flag for every capability would turn it into a second, worse
document. What it does keep is the flags that change the chart *type* or the
number it shows — `--stack`, `--aggregate`, `--bins`, `--facet-wrap` — and the
axis facts a reader cannot guess from a document (`--x-label`, `--x-min`,
`--x-max`, `--x-scale` and their y counterparts), because those are the ones a
person reaches for while reading the chart.

The third row is the same idea from the other side — writing to stdout,
drawing into a terminal, or emitting the document you just drew describes the
*medium*, not the chart. Where both front-ends can do one of those things they
use the same name and the same `charton::terminal` encoders (and the same
`Presentation` defaults), and where one cannot the flag simply does not exist
there.

## Where the rule is enforced

- `charton-cli/src/vocabulary.rs` — the table (`FLAGS`): every flag either shell
  declares, what kind of value it takes, the document field `plot` fills, and how
  a concept that cannot be a flag on one side is spelled on the other. It is a
  library so that three callers can read one copy: this page's table, the
  unknown-flag hint, and the plugin's tests.
- `charton-cli/src/cli.rs` — the five-short-flag test, and a test that `plot`'s
  clap surface is exactly the table's `plot` column — no flag without a row, no
  row without a flag.
- `nu_plugin_charton/src/command.rs` — the same check against every mark
  signature, including the short letters and the per-mark scope; plus the
  `--size`/`--mark-size` and `--shape`/`--mark-shape` rules.
- `charton-cli/tests/cli.rs` — for each row that claims a document field, the
  sample value must appear at the pointer the row names.
- `charton-cli/src/vocabulary.rs` again — the section at the end of this page is
  generated from the table, and a test fails when the two disagree.
- The document itself: the schema is generated from the Rust types and compared
  against the committed file, so a channel cannot be renamed in one place only.

## The surface, flag by flag

The rules above are a promise; this section is the evidence. Every flag either
front-end declares, what it takes, and the document field it fills — generated
from the table the tests enforce, so a flag cannot exist in either shell and be
missing here.

A name in the **Document** column is checked: `charton plot` writes that field,
and a test drives the flag and reads the value back. A name in *italics* is the
field that carries the same fact for a plugin-only flag; only the plugin can set
it, so it is the field to write when moving that chart into a document, not a
value a test can read back.

<!-- BEGIN FRONTEND-COVERAGE (generated by charton-cli/src/vocabulary.rs) -->

### Shared: one name, one meaning

Both front-ends declare these, with the same letter where they have one, and `charton plot` writes the document field in the last column. A command line moves between the shells unchanged except for `--mark`.

| Flag | Takes | `plot` | plugin | Document | Marks | Notes |
|---|---|---|---|---|---|---|
| `-x`, `--x` | column | yes | yes | `/encoding/x/field` | all |  |
| `-y`, `--y` | column | yes | yes | `/encoding/y/field` | all |  |
| `--y2` | column | yes | yes | `/encoding/y2/field` | `bar` `errorbar` `rule` | The far end of a span; per row, never aggregated |
| `-c`, `--color` | column | yes | yes | `/encoding/color/field` | all |  |
| `--size` | column | yes | yes | `/encoding/size/field` | `point` | A column; a fixed size is `mark-size` |
| `--shape` | column | yes | yes | `/encoding/shape/field` | `point` | A column; a fixed shape is `mark-shape` |
| `--text` | column | yes | yes | `/encoding/text/field` | `text` |  |
| `--path-group` | column | yes | yes | `/encoding/pathGroup/field` | all |  |
| `--z` | column | yes | yes | `/charton/z` | `contour` | The scalar field `contour` draws |
| `--coord` | value | yes | yes | `/charton/coord` | all |  |
| `--inner-radius` | value | yes | yes | `/charton/innerRadius` | all | Turns a pie into a donut |
| `--stack` | value | yes | yes | `/encoding/y/stack` | all | `stacked` and `zero` are the same request; the document says `zero` |
| `--aggregate` | value | yes | yes | `/encoding/y/aggregate` | all | Bar and area already sum; this asks for another operator |
| `--bins` | value | yes | yes | `/encoding/x/bin/maxbins` | `hist` `density_2d` `contour` | Bin count (`hist`, `rect`); an alias for `grid-size` on `density-2d` and `levels` on `contour` |
| `--facet-wrap` | column | yes | yes | `/facet/field` | all |  |
| `--facet-columns` | value | yes | yes | `/facet/columns` | all |  |
| `-t`, `--title` | value | yes | yes | `/title` | all | The chart title, not an axis label |
| `--description` | value | yes | yes | `/description` | all |  |
| `--x-label` | value | yes | yes | `/encoding/x/title` | all |  |
| `--y-label` | value | yes | yes | `/encoding/y/title` | all |  |
| `--color-label` | value | yes | yes | `/encoding/color/title` | all |  |
| `--size-label` | value | yes | yes | `/encoding/size/title` | `point` |  |
| `--shape-label` | value | yes | yes | `/encoding/shape/title` | `point` |  |
| `--x-min` | value | yes | yes | `/encoding/x/scale/domain` | all | Pairs with `x-max`; the document holds both bounds as one array |
| `--x-max` | value | yes | yes | `/encoding/x/scale/domain` | all | Pairs with `x-min`; the document holds both bounds as one array |
| `--y-min` | value | yes | yes | `/encoding/y/scale/domain` | all | Pairs with `y-max`; the document holds both bounds as one array |
| `--y-max` | value | yes | yes | `/encoding/y/scale/domain` | all | Pairs with `y-min`; the document holds both bounds as one array |
| `--x-scale` | value | yes | yes | `/encoding/x/scale/type` | all |  |
| `--y-scale` | value | yes | yes | `/encoding/y/scale/type` | all |  |
| `--grid-size` | value | yes | yes | `/charton/gridSize` | `density_2d` | Cells per axis; `bins` is accepted as an alias |
| `--levels` | value | yes | yes | `/charton/levels` | `contour` | Iso-lines; `bins` is accepted as an alias |

### Same concept, two shapes

The only places where one concept has two spellings. Each is forced by the host: Nushell has no positional file for `plot` to read, and a shell has no pipeline value to return an image into.

| Flag | Takes | `plot` | plugin | Document | Marks | Notes |
|---|---|---|---|---|---|---|
| `--mark` | value | yes | — | `/mark` | — | **Other spelling:** the subcommand (`charton bar`). A mark is a value here and a verb in Nushell, whose help and completion are per command |
| `--geojson` | value | — | yes | *`/data/url`* | `polygon` | **Other spelling:** `INPUT`, the `.geojson` file. Geometry is the data, so the CLI reads it where it reads any table |

### `plot` only

`plot` declares these; the plugin has no equivalent, because it is not a process with its own stdout.

| Flag | Takes | `plot` | plugin | Document | Marks | Notes |
|---|---|---|---|---|---|---|
| `--emit-spec` | value | yes | — | — | — | Write the document these flags describe |
| `--force` | switch | yes | — | — | — | The plugin always overwrites |

### Plugin only, expressible in the document

`plot` does not offer these: they are styling, axes or composition, and a chart that needs one is written as a document. The **Document** column names the field that document writes — *in italics*, because only the plugin can set it, so no test can read the value back. It is the field to write when moving the chart into a document.

| Flag | Takes | `plot` | plugin | Document | Marks | Notes |
|---|---|---|---|---|---|---|
| `--layer` | value | — | yes | *`/layer`* | all |  |
| `--mark-color` | value | — | yes | *`/mark/color`* | all |  |
| `--mark-size` | value | — | yes | *`/mark/size`* | `point` `text` `tick` |  |
| `--opacity` | value | — | yes | *`/mark/opacity`* | all |  |
| `--facet-row` | column | — | yes | *`/facet/row`* | all | A facet grid needs `facet-col` too |
| `--facet-col` | column | — | yes | *`/facet/column`* | all |  |

### Plugin only, no document field

Not expressible in a document in this build. A chart that needs one of these is drawn with the plugin, or the dialect grows a field.

| Flag | Takes | `plot` | plugin | Document | Marks | Notes |
|---|---|---|---|---|---|---|
| `--facet-strategy` | value | — | yes | — | all | The document has one facet scale policy |
| `--transform` | value | — | yes | — | all | Charton's transform chain; overlaps the document's `transform` only at `window` |
| `--flip` | switch | — | yes | — | all | Swaps x and y; the document says it by swapping the encodings |
| `--start-angle` | value | — | yes | — | all |  |
| `--end-angle` | value | — | yes | — | all |  |
| `--normalize` | switch | — | yes | — | all | Proportions for `hist`/`bar`; not the same knob as `stack normalize` |
| `--x-expand` | value | — | yes | — | all |  |
| `--y-expand` | value | — | yes | — | all |  |
| `--x-ticks` | value | — | yes | — | all |  |
| `--y-ticks` | value | — | yes | — | all |  |
| `--tick-count` | value | — | yes | — | all |  |
| `--margins` | value | — | yes | — | all |  |
| `--grid` | switch | — | yes | — | all |  |
| `--no-grid` | switch | — | yes | — | all |  |
| `--legend` | value | — | yes | — | all |  |
| `--x-angle` | value | — | yes | — | all |  |
| `--stroke` | value | — | yes | — | all |  |
| `--stroke-width` | value | — | yes | — | all |  |
| `--color-map` | value | — | yes | — | all |  |
| `--x-format` | value | — | yes | — | all |  |
| `--y-format` | value | — | yes | — | all |  |
| `--legend-format` | value | — | yes | — | all |  |
| `--background` | value | — | yes | — | all |  |
| `--mark-shape` | value | — | yes | — | `point` |  |
| `--layout` | value | — | yes | — | `point` |  |
| `--quasirandom-method` | value | — | yes | — | `point` |  |
| `--mark-width` | value | — | yes | — | `point` `bar` `boxplot` `errorbar` |  |
| `--interpolation` | value | — | yes | — | `line` |  |
| `--dash` | value | — | yes | — | `line` |  |
| `--loess` | switch | — | yes | — | `line` |  |
| `--loess-bandwidth` | value | — | yes | — | `line` |  |
| `--no-outliers` | switch | — | yes | — | `boxplot` |  |
| `--outlier-size` | value | — | yes | — | `boxplot` |  |
| `--outlier-color` | value | — | yes | — | `boxplot` |  |
| `--cap-length` | value | — | yes | — | `errorbar` |  |
| `--no-center` | switch | — | yes | — | `errorbar` |  |
| `--density-bandwidth` | value | — | yes | — | `density` |  |
| `--density-kernel` | value | — | yes | — | `density` |  |
| `--cumulative` | switch | — | yes | — | `density` |  |
| `--counts` | switch | — | yes | — | `density` |  |
| `--cell-padding` | value | — | yes | — | `density_2d` `rect` |  |
| `--anchor` | value | — | yes | — | `text` |  |
| `--weight` | value | — | yes | — | `text` |  |
| `--italic` | switch | — | yes | — | `text` |  |

### Delivery: both front-ends, same name

The medium, not the grammar: canvas, density, and how the terminal shows the result. Both shells resolve these the same way.

| Flag | Takes | `plot` | plugin | Document | Marks | Notes |
|---|---|---|---|---|---|---|
| `--theme` | value | yes | yes | — | all | `auto` follows the destination; an explicit `light` or `dark` overrides a document's own `theme`, and a document keeps its theme when this is absent |
| `-o`, `--output` | value | yes | yes | — | all | The image file; `.svg`, `.png` or `.pdf` |
| `--width` | value | yes | yes | — | all |  |
| `--height` | value | yes | yes | — | all |  |
| `--scale` | value | yes | yes | — | all | Raster density |
| `--font-scale` | value | yes | yes | — | all |  |
| `--inline` | switch | yes | yes | — | all | Draw in the terminal as well; `--inline STYLE` chooses text, halfblock, kitty, iterm2 or sixel for one command, otherwise `CHARTON_INLINE_STYLE` / `inline_style` decides |
| `--raw` | switch | yes | yes | — | all | The chart is written to stdout instead of drawn |
| `--png` | switch | yes | yes | — | all | With `--raw`, PNG bytes instead of SVG text |
<!-- END FRONTEND-COVERAGE -->
