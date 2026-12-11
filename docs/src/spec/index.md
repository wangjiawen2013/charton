# Writing a chart document

A chart can be written as a JSON document instead of as code. The document names
its data, the mark to draw and which column goes where:

```json
{
  "data": { "url": "sales.csv" },
  "mark": "bar",
  "encoding": {
    "x": { "field": "region" },
    "y": { "field": "revenue", "aggregate": "sum" },
    "color": { "field": "segment" }
  },
  "title": "Revenue by region"
}
```

Render it with `charton render chart.json -o report.pdf`. The CLI (and so a
Nushell pipeline), the library and the MCP server all use this document format.

Documents exist for three reasons: they can be **saved** next to the data they
describe, **reviewed** like any other source file, and **generated** — by a
script, by a colleague, or by an agent — with a validator that says exactly what
is wrong before anything is drawn.

## What the parts mean

| Key | What it says |
|---|---|
| `data` | Where the rows come from: a local path, or inline rows. A `.geojson` path (or a `.json` FeatureCollection) is geometry for a `polygon` mark under `charton.coord: geo`. Only the root has data; layers inherit it. |
| `mark` | What to draw, in Vega-Lite's vocabulary. Charton-only marks (`violin`, `contour`, …) go under `charton.mark` instead. |
| `encoding` | Which column feeds which channel: `x`, `y`, `y2`, `color`, `size`, `shape`, `text`, `pathGroup`. |
| `transform` | Row operations, applied in order before the mark. Vega-Lite's five (`filter`, `fold`, `aggregate`, `bin`, `window`) and Charton's five `op`-tagged statistics (`density`, `density-2d`, `contour`, `band`, `quantile-box`) share one ordered array. |
| `layer` | Several marks on one set of axes. A layer may carry its own `transform`, so two layers can read different tables from one document. |
| `facet` | Split the chart into panels by one field, or by two; `charton.facetStrategy` decides whether they share scales. |
| `charton` | Charton-only capabilities: a `mark` (`violin`, …), `z` for contour, `params` for the knobs Vega-Lite has no property for, `coord`/`innerRadius`/`startAngle` for the coordinate system, `flip`, and `facetStrategy`. |
| `config` | Chart-wide appearance: `background`, `palette`, `colorMap`, `legend`, `grid`, `tickCount`, `labelAngle`, `margins`. |
| `title`, `description`, `theme` | Presentation and accessibility. |

Every field is checked. An unsupported key is an error, never a silent no-op.
The full per-field reference — what each field becomes in the engine, and where
it is refused — is [the field reference](lowering-map.md).

## Colours

Every colour in a document is one of these, and nothing else:

| Form | Example |
|---|---|
| A named colour | `"steelblue"` |
| Hex, 3, 4, 6 or 8 digits | `"#4c78a8"`, `"#4c78a880"` |
| `rgb()` / `rgba()` | `"rgb(76 120 168)"`, `"rgba(76, 120, 168, 0.5)"` |
| `hsl()` / `hsla()` | `"hsl(207 43% 48%)"` |
| `hwb()` | `"hwb(207 30% 34%)"` |
| `oklab()` / `oklch()` | `"oklch(0.63 0.11 246)"` |
| The absent colour | `"none"`, `"transparent"` |

A `#` is required: `"4c78a8"` is an error, not a colour. So are `lab()`,
`lch()`, `hsv()`, the relative-colour syntax (`rgb(from …)`), and mixing the
comma and slash spellings inside one function. A misspelling is `E_COLOR` and
comes with the nearest names; a valid CSS form this build does not read is
`E_UNSUPPORTED_FIELD`. Either way the pointer names the colour, so
`{"config": {"palette": ["#4c78a8", "facade"]}}` fails at `/config/palette/1`.

The document keeps the spelling it was given: a saved document round-trips to
the same bytes.

## How a document is processed

```text
read the data ──► apply `transform` ──► validate ──► build ──► render
```

Validation runs twice, in two tiers:

1. **The document alone** — is the shape right, is the mark one Charton knows,
   does the encoding fit that mark, is the facet spelled one way. Structural
   problems are reported one at a time, because nothing after a malformed field
   can be trusted. Everything else is reported all at once.
2. **With the data** — do the fields exist, can their values serve the channel,
   would the mark's own statistics draw something the document did not say. This
   tier runs only when rows are available.

Both tiers happen before a chart is built. That is why every diagnostic can
point at the exact place in the document that needs changing.

## When it is wrong

`charton validate chart.json --data sales.csv --json` prints:

```json
{
  "ok": false,
  "errors": [
    {
      "code": "E_UNKNOWN_MARK",
      "at": "/mark",
      "message": "Unknown mark `linee`",
      "hint": "Did you mean `line`?",
      "expected": ["point", "line", "bar", "area"]
    }
  ]
}
```

- `code` is stable; scripts and agents branch on it.
- `at` is a JSON Pointer into this document.
- `hint` and `expected` say what to try next.

The families mean different things on purpose. `E_UNKNOWN_*` means the word is
wrong and the candidates are listed. `E_UNSUPPORTED_*` means the word is valid
Vega-Lite that Charton does not implement. `E_DATA_*` means the document is fine
and the data is not. See the [command line guide](../getting_started/cli.md) for
the exit codes.

| Code | Meaning |
|---|---|
| `E_JSON_SYNTAX`, `E_SPEC_VERSION` | Not JSON, or a `$schema` this build does not read. |
| `E_UNKNOWN_FIELD`, `E_UNKNOWN_MARK`, `E_UNKNOWN_CHANNEL`, `E_UNKNOWN_AGGREGATE`, `E_UNKNOWN_SCALE`, `E_UNKNOWN_OPERATOR` | A name that does not exist; `expected` lists the candidates. |
| `E_MISSING_FIELD`, `E_MARK_SOURCE`, `E_TYPE_MISMATCH` | A required key is absent, two marks compete, or a value has the wrong JSON type. |
| `E_MARK_CHANNEL` | A mark is paired with a channel it cannot draw. |
| `E_UNSUPPORTED_FIELD`, `E_UNSUPPORTED_EXPRESSION` | Valid Vega-Lite (or a request for code) that Charton deliberately does not do. |
| `E_DATA_SOURCE`, `E_DATA_FIELD`, `E_DATA_TYPE`, `E_DATA_SHAPE` | `--data` found a missing file, unknown column, unusable type, or rows the mark would misrepresent. |
| `E_NAME_CLASH` | A transform output would overwrite an existing column. |
| `E_INTERNAL` | A bug in Charton. Every occurrence gets a new check and a test. |

## Versioning

`$schema` is a version gate, not a download: it names the version this build
reads (`v0`) and is refused when it names another one, Vega-Lite's included.
Optional — a document without it is read as the current version. Run
`charton schema` for the schema itself; nothing is committed or published, so
the file can never be older than the binary that printed it.

Charton implements a **subset** of Vega-Lite v5 and says so. Fields outside the
subset are refused, so a document that validates is a document that renders. The
spec version (`v0`) moves independently of the crate version.

## Charton extensions

A polar chart and a map are both ordinary documents with a `charton` key:

```json
{
  "data": { "url": "sales.csv" },
  "mark": "bar",
  "encoding": { "y": { "field": "revenue" }, "color": { "field": "region" } },
  "charton": { "coord": "polar", "innerRadius": 0.5 }
}
```

```json
{
  "data": { "url": "world.geojson" },
  "charton": { "mark": "polygon", "coord": "geo" },
  "encoding": { "color": { "field": "POP_EST" } }
}
```

A polar `bar` without `x` is a pie/donut; with `x` it is a rose chart. A map
reuses the `polygon` mark under `charton.coord: "geo"`: the GeoJSON loader
supplies longitude, latitude and polygon grouping, so the document only chooses
the colour field. These capabilities live under `charton` on purpose: they are
not Vega-Lite, and no other tool should silently read them.

## What a document is not

It is data, not a program. There are no expression strings, no `calculate`, no
closures, and no file or network access from a document. When a chart needs a
derived value, compute it upstream and put the column in the data.

## Elsewhere

- [Field reference](lowering-map.md) — every field, and what it becomes.
- [The command line](../getting_started/cli.md) — `charton <mark>`, `recipe`, `render`, `validate`,
  `schema`, and `--emit-spec`.
- [Agents (MCP)](../getting_started/mcp.md) — the same checks, served as tools.
- [The command line](../getting_started/cli.md#nushell) — `charton render`, and a Nushell pipeline
  draws the same document inside a pipeline.
