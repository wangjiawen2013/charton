# Agents (MCP)

`charton mcp` serves a local [Model Context Protocol](https://modelcontextprotocol.io)
server over stdio. Say "plot `D:/data/sales.csv` as monthly revenue by region and
save it to `D:/reports/revenue.png`" and the model can describe the table, draw
it and save the file without writing code.

## Set it up once

Any client that can run a stdio MCP server works: the command is `charton`, the
arguments are `["mcp", "--cwd", "<project dir>"]`. Most clients use an
`mcpServers` entry like this one (for a client with its own config shape, use
the same command and arguments):

```json
{
  "mcpServers": {
    "charton": {
      "command": "/usr/local/bin/charton",
      "args": ["mcp", "--cwd", "/home/you/project"]
    }
  }
}
```

`charton mcp init` can write that entry for some clients and prints it for the
rest:

```sh
charton mcp init                     # Pi: .pi/mcp.json for this project
charton mcp init --client claude     # Claude Code: .mcp.json
charton mcp init --scope user        # ~/.pi/agent/mcp.json or ~/.claude.json
charton mcp init --client generic    # prints the mcpServers entry (any client)
charton mcp --print-config           # prints without writing
```

`init` merges one `mcpServers.charton` entry into the existing file, keeping
other servers and keys, and records the project directory as `--cwd`. In Pi, the
project entry is read after project trust is granted. Running `init` again is
idempotent; a config file that is not valid JSON is reported and left untouched.

## The shortest path

```text
describe_data ──► render_chart ──► image + saved file + spec
```

1. `describe_data { "data": "D:/data/sales.csv" }` returns the columns, their
   types, missing counts, distinct counts, ranges or sample values, the first
   rows, and recommended columns for x, y, color and facet.
2. `render_chart { "data": "D:/data/sales.csv", "mark": "line",
   "x": "month", "y": "revenue", "color": "region",
   "output": "D:/reports/revenue.png" }` compiles the same document the CLI
   would (`charton line …`), writes the file (creating `D:/reports`), returns a
   PNG preview, the normalised document, and a `saved` report.

Complex charts either use a recipe (`list_recipes` → `render_chart` with
`recipe` and its column flags) or drop to a full document:
`get_schema` → write → `validate_spec` → `render_spec`. The returned `spec`
records an absolute `data.url`, so it replays from any directory.

## The nine tools

| Tool | In one line |
|---|---|
| `describe_data` | Columns, types, missing, distinct, range/values, sample, recommendations |
| `list_recipes` | Named chart templates, required columns, renderable example |
| `list_marks` | Every mark's channel rules, parameters and example |
| `list_transforms` | Every transform and its keys |
| `list_themes` | Built-in themes |
| `get_schema` | Document JSON Schema; `tier` = `core` (default) / `full`; `mark` focuses one |
| `validate_spec` | Every problem with `code`, `at`, `message`, `hint`, `expected` |
| `render_chart` | Data + mark or recipe + column flags (+ `output`) |
| `render_spec` | Full document → image |

`render_chart` takes the CLI flag names without `--` (`x`, `y`, `color`,
`title`, `bins`, `transform`, …) as JSON values. `output` is optional; its
extension decides `.svg`, `.png` or `.pdf`, missing parent directories are
created, and an existing file is replaced (`saved.overwritten` says which).
`preview` (default `true`) returns a PNG image content block; `preview: false`
returns only text. Presentation arguments (`width`, `height`, `scale`,
`font_scale`, `theme`) have the same defaults and precedence as the CLI.

## Paths, limits, audit

The server reads and writes the same paths the CLI can: absolute paths
anywhere, `~/...` expanded to the home directory, relative paths against
`--cwd`. A document's `data.url` resolves against the document file's
directory when `spec` is a path, and against `--cwd` when `spec` is an object. A
missing file names the closest files in the same directory; an unknown column
names the columns that exist.

Limits keep untrusted input bounded without restricting paths:

| Resource | Limit |
|---|---|
| Data file | 64 MiB |
| Document / inline JSON | 4 MiB (8 MiB per JSON-RPC message) |
| Inline table rows | 10,000 |
| Data points | 1,000,000 |
| Canvas side | 1–8192 pixels |
| Output file | 64 MiB |

Remote URLs are refused, documents are data and never code, and rendered SVG
carries no external links. The JSON-RPC line is length-checked before parsing.
Every read and write appends one JSON line to stderr
(`{"event":"mcp.io","tool":…,"op":"read|write","path":…,"bytes":…,"ok":…}`);
stdout carries protocol messages only.

## Error layers

- **Tool failures are in band.** The result has `isError: true`, a readable text
  block, and `structuredContent: { "ok": false, "errors": [ … ] }`. Each
  diagnostic keeps the shared shape: `code`, `at` (JSON Pointer), `message`,
  `hint`, `expected`. Spec problems reuse the validator's stable `E_*` codes;
  entry-point failures use `E_USAGE`, `E_IO`, `E_DATA`, `E_LIMIT`, `E_RENDER`.
- **JSON-RPC errors are protocol mistakes.** Unknown method (`-32601`), unknown
  tool or arguments that are not an object (`-32602`), malformed JSON
  (`-32700`), an oversized line or bad envelope (`-32600`).

## Schema tiers

`get_schema` defaults to `tier: "core"`: a trimmed view of the published schema
— the spine (`data`, `mark`, `encoding`, `transform`, `charton`, `theme`,
`title`) plus mark options and open objects where the full schema goes deeper,
under 20 KiB compact. `tier: "full"` is the complete schema with every field and
description. Passing `mark` attaches that mark's channel rules, parameters
(names, kinds, closed value lists) and a renderable example. The same object is
available from `charton schema`.

## Protocol

One JSON object per line, both directions. The server supports revisions
`2024-11-05`, `2025-03-26` and `2025-06-18`, advertises only the `tools`
capability, and serves requests even before `notifications/initialized`. Tool
listings carry titles, annotations (`readOnlyHint`, `destructiveHint`,
`idempotentHint`, `openWorldHint`) and `outputSchema`; results carry
`structuredContent` matching it on both success and failure. It deliberately
has no `resources`, no `prompts` and no sampling.

## CLI parity

Every CLI command accepts `--json`: failures print the same
`{ "ok": false, "errors": [...] }` envelope on stdout (clap errors included) and
keep exit codes 0–5. `describe`, `recipe list`, `schema` and `validate` also
print `{ "ok": true, ... }` on success; image commands keep their normal output.
Entry-point diagnostics use `E_USAGE`, `E_IO`, `E_DATA`, `E_LIMIT` and
`E_RENDER`; spec diagnostics keep the main crate's `E_*` codes.
