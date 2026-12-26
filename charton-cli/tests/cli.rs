//! The CLI, driven as a user drives it.
//!
//! These tests run the real binary and assert on what a script would see: the
//! exit code, stdout, stderr and files on disk. These checks cover the real
//! command-line behavior rather than internal functions.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// A scratch directory that cleans itself up.
struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "charton-cli-{}-{}-{name}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.subsec_nanos())
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create scratch dir");
        Self { path }
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.path.join(name);
        std::fs::write(&path, text).expect("write fixture");
        path
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Run the binary with args, from the scratch directory.
fn run(scratch: &Scratch, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_charton"))
        .args(args)
        .current_dir(&scratch.path)
        .output()
        .expect("the binary runs")
}

/// Run the binary with extra environment variables.
fn run_with_env(scratch: &Scratch, args: &[&str], env: &[(&str, &str)]) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_charton"));
    command.args(args).current_dir(&scratch.path);
    for (key, value) in env {
        command.env(key, value);
    }
    command.output().expect("the binary runs")
}

/// Run the binary with stdin.
fn run_with_stdin(scratch: &Scratch, args: &[&str], stdin: &str) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_charton"))
        .args(args)
        .current_dir(&scratch.path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary starts");
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(stdin.as_bytes())
        .expect("write stdin");
    child.wait_with_output().expect("the binary finishes")
}

fn code(output: &std::process::Output) -> i32 {
    output.status.code().expect("the process exited normally")
}

fn stdout(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

const SALES: &str = "month,revenue\nJan,12.5\nFeb,15\nMar,9.5\n";

fn sales(scratch: &Scratch) -> PathBuf {
    scratch.write("sales.csv", SALES)
}

/// Repeated x values (a bar/area would have to combine them) and a ranged pair.
const GROUPS: &str = "g,v,lo,hi\na,1,0,2\nb,2,1,3\na,3,0,5\nb,4,2,6\na,5,1,7\n";

/// One row per observation: two numeric axes, a category, a measure, a range.
const POINTS: &str = "x,y,group,score,lo,hi
1,2,a,0.4,1.5,2.6
2,3,b,0.7,2.4,3.7
3,5,a,1.1,4.2,5.8
4,4,b,1.8,3.1,4.9
5,6,a,0.9,5.0,6.4
6,8,b,2.2,6.9,8.5
";

/// Three observations per category: enough for a density and a quantile box.
const DISTRIBUTION: &str = "category,score
a,1.0
a,2.0
a,3.0
b,2.0
b,3.0
b,4.0
";

/// A small scalar grid, for `rect`, `contour` and the 2-D density.
const HEAT: &str = "x,y,z
0,0,1
0,1,4
0,2,7
1,0,2
1,1,5
1,2,8
2,0,3
2,1,6
2,2,9
";

/// Two square features, enough to prove the GeoJSON path and geo coordinates.
const GEOJSON: &str = r#"{"type":"FeatureCollection","features":[
 {"type":"Feature","properties":{"name":"A","value":10},
  "geometry":{"type":"Polygon","coordinates":[[[0,0],[2,0],[2,2],[0,2],[0,0]]]}},
 {"type":"Feature","properties":{"name":"B","value":20},
  "geometry":{"type":"Polygon","coordinates":[[[3,0],[5,0],[5,2],[3,2],[3,0]]]}}
]}"#;

// ---------------------------------------------------------------------------
// schema
// ---------------------------------------------------------------------------

#[test]
fn schema_prints_a_json_document() {
    let scratch = Scratch::new("schema");
    let output = run(&scratch, &["schema"]);

    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let payload: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("valid JSON");
    assert_eq!(payload["tier"], "full");
    let schema = &payload["schema"];
    assert!(
        schema["$id"]
            .as_str()
            .is_some_and(|id| id.contains("charton-v0.schema.json")),
        "the schema must carry Charton's own URL"
    );
    assert!(
        payload["examples"]
            .as_array()
            .is_some_and(|e| !e.is_empty())
    );
}

#[test]
fn schema_core_is_smaller_and_mark_focuses() {
    let scratch = Scratch::new("schema-core");
    let full = run(&scratch, &["schema"]);
    let core = run(&scratch, &["schema", "--tier", "core"]);
    assert_eq!(code(&core), 0, "stderr: {}", stderr(&core));
    let core_payload: serde_json::Value = serde_json::from_str(&stdout(&core)).expect("valid JSON");
    assert_eq!(core_payload["tier"], "core");
    assert!(
        stdout(&core).len() < stdout(&full).len(),
        "core must be smaller than full"
    );

    let focused = run(&scratch, &["schema", "--tier", "core", "--mark", "line"]);
    assert_eq!(code(&focused), 0, "stderr: {}", stderr(&focused));
    let focused_payload: serde_json::Value =
        serde_json::from_str(&stdout(&focused)).expect("valid JSON");
    assert_eq!(focused_payload["mark"]["name"], "line");
    assert_eq!(
        focused_payload["mark"]["required"],
        serde_json::json!(["x", "y"])
    );

    let unknown = run(&scratch, &["schema", "--mark", "nope", "--json"]);
    assert_eq!(code(&unknown), 2);
    let envelope: serde_json::Value =
        serde_json::from_str(&stdout(&unknown)).expect("JSON envelope");
    assert_eq!(envelope["ok"], false);
    assert!(envelope["errors"][0]["expected"].is_array());
}

#[test]
fn describe_profiles_a_table_and_recommends_columns() {
    let scratch = Scratch::new("describe");
    let path = scratch.write("sales.csv", SALES);
    let output = run(
        &scratch,
        &["describe", path.to_str().expect("path"), "--json"],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let payload: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("JSON");
    assert_eq!(payload["ok"], true);
    assert_eq!(payload["rows"], 3);
    assert!(
        payload["sample"]
            .as_array()
            .is_some_and(|rows| rows.len() == 3)
    );
    let recommendations = &payload["recommendations"];
    assert!(
        recommendations["x"]
            .as_array()
            .is_some_and(|names| names.iter().any(|name| name == "month")),
        "{recommendations}"
    );
    assert!(
        recommendations["y"]
            .as_array()
            .is_some_and(|names| names.iter().any(|name| name == "revenue")),
        "{recommendations}"
    );

    // A missing file names candidates in the same directory.
    let missing = run(&scratch, &["describe", "missing-sales.csv", "--json"]);
    assert_eq!(code(&missing), 3);
    let envelope: serde_json::Value = serde_json::from_str(&stdout(&missing)).expect("JSON");
    assert_eq!(envelope["ok"], false);
    assert_eq!(envelope["errors"][0]["code"], "E_IO");
}

#[test]
fn recipe_list_json_carries_examples() {
    let scratch = Scratch::new("recipe-json");
    let output = run(&scratch, &["recipe", "list", "--json"]);
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let payload: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("JSON");
    assert_eq!(payload["ok"], true);
    let recipes = payload["recipes"].as_array().expect("recipes");
    assert_eq!(recipes.len(), 10);
    let candlestick = recipes
        .iter()
        .find(|recipe| recipe["name"] == "candlestick")
        .expect("candlestick");
    assert!(candlestick["example"]["data"]["values"].is_array());
}

#[test]
fn mcp_init_writes_and_merges_the_config() {
    let scratch = Scratch::new("mcp-init");
    let output = run(&scratch, &["mcp", "init", "--json"]);
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let payload: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("JSON");
    assert_eq!(payload["ok"], true);
    let target = scratch.path.join(".pi").join("mcp.json");
    let config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&target).expect("config")).expect("JSON");
    let entry = &config["mcpServers"]["charton"];
    assert!(entry["command"].as_str().is_some_and(|c| !c.is_empty()));
    let args = entry["args"].as_array().expect("args");
    assert_eq!(args[0], "mcp");
    assert_eq!(args[1], "--cwd");

    // Merging keeps another server and re-running is idempotent.
    let mut existing = config.clone();
    existing["mcpServers"]["other"] = serde_json::json!({"command": "other"});
    existing["theme"] = serde_json::json!("dark");
    std::fs::write(
        &target,
        serde_json::to_string_pretty(&existing).expect("json"),
    )
    .expect("write");
    let again = run(&scratch, &["mcp", "init", "--json"]);
    assert_eq!(code(&again), 0, "stderr: {}", stderr(&again));
    let merged: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&target).expect("config")).expect("JSON");
    assert_eq!(merged["mcpServers"]["other"]["command"], "other");
    assert_eq!(merged["theme"], "dark");
    assert_eq!(
        merged["mcpServers"]["charton"],
        config["mcpServers"]["charton"]
    );

    let printed = run(&scratch, &["mcp", "--print-config", "--client", "generic"]);
    assert_eq!(code(&printed), 0, "stderr: {}", stderr(&printed));
    let snippet: serde_json::Value = serde_json::from_str(&stdout(&printed)).expect("JSON");
    assert_eq!(snippet["mcpServers"]["charton"]["args"][0], "mcp");
}

#[test]
fn json_failure_envelope_covers_clap_errors() {
    let scratch = Scratch::new("json-clap");
    let output = run(&scratch, &["line", "--no-such-flag", "--json"]);
    assert_eq!(code(&output), 2);
    let envelope: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("JSON");
    assert_eq!(envelope["ok"], false);
    assert_eq!(envelope["errors"][0]["code"], "E_USAGE");
}

// ---------------------------------------------------------------------------
// Mark commands
// ---------------------------------------------------------------------------

#[test]
fn mark_writes_an_svg() {
    let scratch = Scratch::new("mark");
    let input = sales(&scratch);

    let output = run(
        &scratch,
        &[
            "line",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "-o",
            "chart.svg",
        ],
    );

    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let svg = std::fs::read_to_string(scratch.join("chart.svg")).expect("svg written");
    assert!(svg.contains("<svg"), "not an SVG");
    // Success is quiet: nothing to parse on stdout.
    assert!(stdout(&output).is_empty());
}

/// Mark commands for `bar` and `area` sum repeated x cells. The document format
/// does not infer that, so the command writes the sum explicitly and the emitted
/// document replays to the same image.
#[test]
fn mark_bar_uses_charton_sum_semantics_and_writes_it_down() {
    let scratch = Scratch::new("bar-sum");
    let input = scratch.write("groups.csv", GROUPS);

    // Charton's bar/area marks sum repeated x cells. The document dialect
    // does not infer that, so the command writes it explicitly; then the emitted
    // document renders the same chart it just drew.
    for mark in ["bar", "area"] {
        let spec = format!("{mark}.json");
        let result = run(
            &scratch,
            &[
                mark,
                input.to_str().unwrap(),
                "--x",
                "g",
                "--y",
                "v",
                "--emit-spec",
                &spec,
                "-o",
                &format!("mark-{mark}.svg"),
            ],
        );
        assert_eq!(code(&result), 0, "stderr: {}", stderr(&result));

        let document: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(scratch.join(&spec)).unwrap())
                .expect("valid JSON");
        assert_eq!(
            document["encoding"]["y"]["aggregate"], "sum",
            "{mark} must record Charton's implicit sum in the document"
        );

        let render = run(
            &scratch,
            &["render", &spec, "-o", &format!("render-{mark}.svg")],
        );
        assert_eq!(code(&render), 0, "stderr: {}", stderr(&render));
        assert_eq!(
            std::fs::read(scratch.join(&format!("mark-{mark}.svg"))).unwrap(),
            std::fs::read(scratch.join(&format!("render-{mark}.svg"))).unwrap(),
            "{mark}: render(emit-spec(mark)) must equal mark"
        );
    }
}

/// A ranged bar names both ends itself and is drawn per row, so the command must
/// not aggregate it and `render` must accept it.
#[test]
fn a_ranged_bar_is_not_aggregated() {
    let scratch = Scratch::new("ranged-bar");
    let input = scratch.write("groups.csv", GROUPS);

    let mark = run(
        &scratch,
        &[
            "bar",
            input.to_str().unwrap(),
            "--x",
            "g",
            "--y",
            "lo",
            "--y2",
            "hi",
            "--emit-spec",
            "range.json",
            "-o",
            "mark.svg",
        ],
    );
    assert_eq!(code(&mark), 0, "stderr: {}", stderr(&mark));

    let document: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(scratch.join("range.json")).unwrap())
            .expect("valid JSON");
    assert!(
        document["encoding"]["y"]["aggregate"].is_null(),
        "a ranged bar must stay per-row"
    );

    let render = run(&scratch, &["render", "range.json", "-o", "render.svg"]);
    assert_eq!(code(&render), 0, "stderr: {}", stderr(&render));
    assert_eq!(
        std::fs::read(scratch.join("mark.svg")).unwrap(),
        std::fs::read(scratch.join("render.svg")).unwrap()
    );
}

/// A GeoJSON FeatureCollection is data: the `polygon` mark draws it under geo
/// coordinates, and the emitted document replays through the same loader.
#[test]
fn mark_and_render_a_geo_document_roundtrip() {
    let scratch = Scratch::new("geo");
    let input = scratch.write("world.geojson", GEOJSON);

    let mark = run(
        &scratch,
        &[
            "polygon",
            input.to_str().unwrap(),
            "--coord",
            "geo",
            "--color",
            "value",
            "--emit-spec",
            "map.json",
            "-o",
            "mark.svg",
        ],
    );
    assert_eq!(code(&mark), 0, "stderr: {}", stderr(&mark));

    let document: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(scratch.join("map.json")).unwrap())
            .expect("valid JSON");
    assert_eq!(document["charton"]["mark"], "polygon");
    assert_eq!(document["charton"]["coord"], "geo");
    assert_eq!(document["encoding"]["color"]["field"], "value");
    assert!(
        document["encoding"]["x"].is_null(),
        "a geo polygon reads its coordinates from the GeoJSON loader"
    );
    assert!(
        document["data"]["url"]
            .as_str()
            .is_some_and(|url| url.ends_with("world.geojson")),
        "the document names the GeoJSON source"
    );

    let render = run(&scratch, &["render", "map.json", "-o", "render.svg"]);
    assert_eq!(code(&render), 0, "stderr: {}", stderr(&render));
    assert_eq!(
        std::fs::read(scratch.join("mark.svg")).unwrap(),
        std::fs::read(scratch.join("render.svg")).unwrap()
    );
}

/// A `.json` file is classified by content: a FeatureCollection is geometry,
/// an array of rows is a table.
#[test]
fn a_json_feature_collection_is_loaded_as_geometry() {
    let scratch = Scratch::new("geo-json-extension");
    let input = scratch.write("world.json", GEOJSON);

    let mark = run(
        &scratch,
        &[
            "polygon",
            input.to_str().unwrap(),
            "--coord",
            "geo",
            "--color",
            "value",
            "-o",
            "mark.svg",
        ],
    );
    assert_eq!(code(&mark), 0, "stderr: {}", stderr(&mark));
    assert!(scratch.join("mark.svg").exists());
}

/// A polar bar without `x` is a pie/donut; with `x` it is a rose chart.
#[test]
fn mark_and_render_polar_documents_roundtrip() {
    let scratch = Scratch::new("polar");
    let input = scratch.write("pie.csv", "g,v\na,10\nb,20\nc,30\n");

    let pie = run(
        &scratch,
        &[
            "bar",
            input.to_str().unwrap(),
            "--y",
            "v",
            "--color",
            "g",
            "--coord",
            "polar",
            "--inner-radius",
            "0.5",
            "--emit-spec",
            "pie.json",
            "-o",
            "pie.svg",
        ],
    );
    assert_eq!(code(&pie), 0, "stderr: {}", stderr(&pie));

    let document: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(scratch.join("pie.json")).unwrap())
            .expect("valid JSON");
    assert_eq!(document["charton"]["coord"], "polar");
    assert_eq!(document["charton"]["innerRadius"], 0.5);
    assert!(document["encoding"]["x"].is_null());
    assert_eq!(document["encoding"]["y"]["aggregate"], "sum");

    let render = run(&scratch, &["render", "pie.json", "-o", "pie-render.svg"]);
    assert_eq!(code(&render), 0, "stderr: {}", stderr(&render));
    assert_eq!(
        std::fs::read(scratch.join("pie.svg")).unwrap(),
        std::fs::read(scratch.join("pie-render.svg")).unwrap()
    );

    // A rose keeps x as the angle.
    let rose = run(
        &scratch,
        &[
            "bar",
            input.to_str().unwrap(),
            "--x",
            "g",
            "--y",
            "v",
            "--color",
            "g",
            "--coord",
            "polar",
            "-o",
            "rose.svg",
        ],
    );
    assert_eq!(code(&rose), 0, "stderr: {}", stderr(&rose));

    // Without polar, the same bar is ambiguous and stays a validation error.
    let cartesian = run(
        &scratch,
        &[
            "bar",
            input.to_str().unwrap(),
            "--y",
            "v",
            "--color",
            "g",
            "-o",
            "no.svg",
        ],
    );
    assert_eq!(code(&cartesian), 4);
    assert!(stderr(&cartesian).contains("/encoding"));
}

/// The default canvas and typography every entry point starts from: 800x600 at
/// font scale 1.5. A pipe keeps the stable `chart.svg` default.
#[test]
fn mark_uses_the_shared_terminal_presentation_by_default() {
    let scratch = Scratch::new("presentation");
    let input = sales(&scratch);

    let output = run(
        &scratch,
        &[
            "line",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let svg = std::fs::read_to_string(scratch.join("chart.svg")).expect("default svg written");
    assert!(svg.contains("width=\"800\" height=\"600\""), "{svg:.200}");

    let explicit = run(
        &scratch,
        &[
            "line",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "--width",
            "800",
            "--height",
            "600",
            "--font-scale",
            "1.5",
            "-o",
            "explicit.svg",
        ],
    );
    assert_eq!(code(&explicit), 0, "stderr: {}", stderr(&explicit));
    assert_eq!(
        svg,
        std::fs::read_to_string(scratch.join("explicit.svg")).unwrap(),
        "the defaults must be the same values the flags spell"
    );

    let small_text = run(
        &scratch,
        &[
            "line",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "--font-scale",
            "1",
            "-o",
            "small.svg",
        ],
    );
    assert_eq!(code(&small_text), 0, "stderr: {}", stderr(&small_text));
    assert_ne!(
        svg,
        std::fs::read_to_string(scratch.join("small.svg")).unwrap(),
        "font scale 1.0 must differ from the 1.5 default"
    );
}

/// `--theme` has three values and one precedence: an explicit preset wins, a
/// document's own theme is kept when the flag is absent, and `auto` follows the
/// destination.
#[test]
fn theme_is_a_presentation_flag_on_both_commands() {
    let scratch = Scratch::new("theme");
    let input = sales(&scratch);

    let dark = run(
        &scratch,
        &[
            "line",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "--theme",
            "dark",
            "-o",
            "dark.svg",
        ],
    );
    assert_eq!(code(&dark), 0, "stderr: {}", stderr(&dark));
    let dark_svg = std::fs::read_to_string(scratch.join("dark.svg")).unwrap();
    // Opaque colours are written in the short hex spelling (`#rrggbb`), so the
    // assertion names the preset's own background, not a serialisation detail.
    assert!(
        dark_svg.to_ascii_lowercase().contains("fill=\"#1e1e2e\""),
        "dark must use the shared dark preset"
    );

    // The flag and the document's `theme` reach the same chart.
    let spec = run(
        &scratch,
        &[
            "line",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "--theme",
            "dark",
            "--emit-spec",
            "dark.json",
            "-o",
            "ignored.svg",
        ],
    );
    assert_eq!(code(&spec), 0, "stderr: {}", stderr(&spec));
    let document = scratch.join("dark.json");
    let text = std::fs::read_to_string(&document).unwrap();
    // The theme is presentation, not grammar, so the document does not record
    // it. Give the document the theme explicitly and it draws the same file.
    let mut document: serde_json::Value = serde_json::from_str(&text).unwrap();
    document["theme"] = serde_json::json!("dark");
    scratch.write(
        "dark.json",
        &serde_json::to_string_pretty(&document).unwrap(),
    );
    let rendered = run(&scratch, &["render", "dark.json", "-o", "rendered.svg"]);
    assert_eq!(code(&rendered), 0, "stderr: {}", stderr(&rendered));
    assert_eq!(
        dark_svg,
        std::fs::read_to_string(scratch.join("rendered.svg")).unwrap(),
        "the flag and the document theme must draw the same chart"
    );

    // An explicit flag beats a document that names another theme.
    scratch.write(
        "light.json",
        r#"{
  "data": { "url": "sales.csv" },
  "mark": "line",
  "encoding": { "x": { "field": "month" }, "y": { "field": "revenue" } },
  "theme": "light"
}
"#,
    );
    let override_dark = run(
        &scratch,
        &[
            "render",
            "light.json",
            "--theme",
            "dark",
            "-o",
            "override.svg",
        ],
    );
    assert_eq!(
        code(&override_dark),
        0,
        "stderr: {}",
        stderr(&override_dark)
    );
    assert!(
        std::fs::read_to_string(scratch.join("override.svg"))
            .unwrap()
            .to_ascii_lowercase()
            .contains("#1e1e2e")
    );
}

/// Document config overrides must survive the automatic destination theme:
/// `--background`, `--palette`, `--legend none` and related options must not be
/// reset by the fallback preset.
#[test]
fn document_config_survives_the_automatic_theme() {
    let scratch = Scratch::new("config-theme");
    let input = scratch.write("pie.csv", "g,v\na,10\nb,20\nc,30\n");

    let output = run(
        &scratch,
        &[
            "bar",
            input.to_str().unwrap(),
            "--y",
            "v",
            "--color",
            "g",
            "--coord",
            "polar",
            "--background",
            "black",
            "--legend",
            "none",
            "-o",
            "pie.svg",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let svg = std::fs::read_to_string(scratch.join("pie.svg")).expect("svg written");
    assert!(
        svg.to_ascii_lowercase().contains("fill=\"#000000\""),
        "the configured background must override the automatic preset"
    );
    assert!(
        !svg.contains("charton-legend"),
        "`--legend none` must hide the legend"
    );
}

#[test]
fn mark_refuses_to_overwrite_without_force() {
    let scratch = Scratch::new("force");
    let input = sales(&scratch);
    scratch.write("chart.svg", "existing");

    let args = [
        "point",
        input.to_str().unwrap(),
        "--x",
        "month",
        "--y",
        "revenue",
        "-o",
        "chart.svg",
    ];
    let output = run(&scratch, &args);
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("--force"));
    assert_eq!(
        std::fs::read_to_string(scratch.join("chart.svg")).unwrap(),
        "existing",
        "the existing file must be untouched"
    );

    let mut forced = args.to_vec();
    forced.push("--force");
    let output = run(&scratch, &forced);
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
}

#[test]
fn mark_reads_stdin_and_emits_the_chart_with_raw() {
    let scratch = Scratch::new("stdin");
    let output = run_with_stdin(
        &scratch,
        &["point", "-", "--x", "month", "--y", "revenue", "--raw"],
        SALES,
    );

    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert!(stdout(&output).starts_with("<svg"));
}

#[test]
fn raw_png_emits_png_bytes() {
    let scratch = Scratch::new("raw-png");
    let input = sales(&scratch);

    let output = run(
        &scratch,
        &[
            "bar",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "--raw",
            "--png",
        ],
    );

    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert!(
        output.stdout.starts_with(b"\x89PNG\r\n\x1a\n"),
        "--raw --png must write PNG bytes"
    );
}

#[test]
fn mark_draws_the_chart_in_the_terminal() {
    let scratch = Scratch::new("inline");
    let input = sales(&scratch);

    let output = run(
        &scratch,
        &[
            "line",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "--inline",
        ],
    );

    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let art = stdout(&output);
    // The text renderer draws with box-drawing rules and the labels' own
    // characters, not with per-cell blocks of a downsampled bitmap.
    assert!(art.contains('\u{2502}'), "box-drawing rules expected");
    assert!(art.contains("Jan"), "the tick labels are real characters");
    // A line without a colour channel is default ink: it must follow the
    // terminal's foreground rather than be painted as fixed black.
    assert!(
        !art.contains("\x1b[38;2;0;0;0m"),
        "default ink must not be black"
    );
    assert!(art.contains("\x1b[0m"), "ANSI framing expected");
    assert!(
        !scratch.join("chart.svg").exists(),
        "drawing inline must not also write the default file"
    );
}

/// A dense cluster of points or a steep line must stay braille, never collapse
/// into solid `█` cells: the block glyph belongs to filled rectangles and paths.
#[test]
fn text_render_never_turns_a_dense_mark_into_a_block() {
    let scratch = Scratch::new("inline-dense");
    let mut rows = String::from("x,y\n");
    for i in 0..80 {
        let x = i as f64 / 10.0;
        rows.push_str(&format!("{x:.1},{:.4}\n", (x * 2.0).sin()));
    }
    let input = scratch.write("dense.csv", &rows);

    for mark in ["line", "point"] {
        let output = run(
            &scratch,
            &[
                mark,
                input.to_str().unwrap(),
                "-x",
                "x",
                "-y",
                "y",
                "--inline",
                "text",
            ],
        );
        assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
        let art = stdout(&output);
        assert!(
            !art.contains('█'),
            "{mark}: a dense mark must not become solid block glyphs"
        );
        assert!(
            art.chars()
                .any(|ch| ('\u{2800}'..='\u{28ff}').contains(&ch)),
            "{mark}: the marks are still drawn with braille dots"
        );
    }
}

/// The text renderer draws the y-axis title horizontally above the chart because
/// a terminal cell cannot rotate text. Image renderers keep the rotated title.
#[test]
fn the_text_renderer_writes_the_y_title_horizontally() {
    let scratch = Scratch::new("inline-y-title");
    let input = sales(&scratch);

    let output = run(
        &scratch,
        &[
            "bar",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "--y-label",
            "value",
            "--inline",
        ],
    );

    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains("value"),
        "the y title must be one horizontal run"
    );
}

/// A bare `--inline` before the input still means "draw inline": only a known
/// renderer name after a space is consumed as its value.
#[test]
fn a_bare_inline_flag_may_precede_the_input() {
    let scratch = Scratch::new("inline-before-input");
    let input = sales(&scratch);

    let output = run(
        &scratch,
        &[
            "line",
            "--inline",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains('\u{2502}'),
        "a terminal chart is drawn"
    );
}

#[test]
fn inline_can_save_a_file_at_the_same_time() {
    let scratch = Scratch::new("inline-save");
    let input = sales(&scratch);

    let output = run(
        &scratch,
        &[
            "line",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "--inline",
            "-o",
            "revenue.png",
        ],
    );

    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains('\u{2502}'));
    let png = std::fs::read(scratch.join("revenue.png")).expect("png written");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
}

#[test]
fn saving_a_file_does_not_draw_unless_asked() {
    let scratch = Scratch::new("save-only");
    let input = sales(&scratch);

    let output = run(
        &scratch,
        &[
            "line",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "-o",
            "revenue.svg",
        ],
    );

    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert!(stdout(&output).is_empty(), "-o means the file, not a chart");
    assert!(scratch.join("revenue.svg").exists());
}

#[test]
fn the_environment_names_the_renderer() {
    let scratch = Scratch::new("inline-env");
    let input = sales(&scratch);

    let args = [
        "point",
        input.to_str().unwrap(),
        "--x",
        "month",
        "--y",
        "revenue",
        "--inline",
    ];
    let output = run_with_env(&scratch, &args, &[("CHARTON_INLINE_STYLE", "iterm2")]);
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains("\x1b]1337;File=inline=1"),
        "CHARTON_INLINE_STYLE must choose the iTerm2 protocol"
    );

    let output = run_with_env(&scratch, &args, &[("CHARTON_INLINE_STYLE", "nope")]);
    assert_eq!(code(&output), 2);
    assert!(
        stderr(&output).contains("expected text"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn inline_can_name_its_renderer_for_one_command() {
    let scratch = Scratch::new("inline-style");
    let input = sales(&scratch);
    let base = [
        "point",
        input.to_str().unwrap(),
        "--x",
        "month",
        "--y",
        "revenue",
    ];

    // The command line wins over the environment for this command.
    let mut args = base.to_vec();
    args.extend_from_slice(&["--inline", "iterm2"]);
    let output = run_with_env(&scratch, &args, &[("CHARTON_INLINE_STYLE", "text")]);
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains("\x1b]1337;File=inline=1"),
        "`--inline iterm2` must choose iTerm2"
    );

    // The renderer follows `--inline` with a space; the equals form is not a
    // second spelling.
    let mut args = base.to_vec();
    args.push("--inline=kitty");
    let output = run(&scratch, &args);
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("space"), "{}", stderr(&output));

    let mut args = base.to_vec();
    args.extend_from_slice(&["--inline", "nope"]);
    let output = run(&scratch, &args);
    assert_eq!(code(&output), 2);
    assert!(
        stderr(&output).contains("expected text"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn inline_refuses_a_contradiction() {
    let scratch = Scratch::new("inline-refusals");
    let input = sales(&scratch);
    let args = |extra: &[&str]| {
        let mut args = vec![
            "point",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
        ];
        args.extend_from_slice(extra);
        run(&scratch, &args)
    };

    // `-o -` is not a way to reach stdout: `--raw` owns it.
    let output = args(&["-o", "-"]);
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("--raw"));

    let output = args(&["--raw", "--inline"]);
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("--inline"));

    // `--emit-spec -` owns stdout, so nothing else may claim it.
    let output = args(&["--emit-spec", "-", "--inline"]);
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("stdout"), "{}", stderr(&output));

    // Without the explicit flag the document still gets stdout, and the chart
    // falls back to the default file.
    let output = args(&["--emit-spec", "-"]);
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains("\"mark\""),
        "the document owns stdout"
    );
    assert!(scratch.join("chart.svg").exists());
}

#[test]
fn an_unknown_extension_is_a_usage_error() {
    let scratch = Scratch::new("ext");
    let input = sales(&scratch);

    let output = run(
        &scratch,
        &[
            "point",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "-o",
            "chart.txt",
        ],
    );

    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains(".svg"));
}

#[test]
fn a_missing_input_file_is_a_data_error() {
    let scratch = Scratch::new("missing");
    let output = run(&scratch, &["point", "nope.csv", "--x", "a", "--y", "b"]);

    assert_eq!(code(&output), 3);
    assert!(stderr(&output).contains("nope.csv"));
}

// ---------------------------------------------------------------------------
// The marks: the README's table, driven
// ---------------------------------------------------------------------------

/// One command per mark, with the channels the README says the mark needs.
///
/// The list covers the "Marks" table: a mark whose required
/// channels change, or one that stops drawing, fails here instead of in a
/// user's terminal. `quantile_box` is absent on purpose — the dialect has it and
/// this build refuses it, and a separate test covers that.
#[test]
fn every_mark_draws_with_the_channels_the_readme_lists() {
    let scratch = Scratch::new("marks");
    let points = scratch.write("points.csv", POINTS);
    let heat = scratch.write("heat.csv", HEAT);
    let groups = scratch.write("groups.csv", GROUPS);
    let map = scratch.write("world.geojson", GEOJSON);

    let cases: &[(&str, &std::path::Path, &[&str])] = &[
        ("point", &points, &["-x", "x", "-y", "y"]),
        ("point", &points, &["-x", "x", "-y", "y", "--size", "score"]),
        ("line", &points, &["-x", "x", "-y", "y", "-c", "group"]),
        ("area", &points, &["-x", "x", "-y", "y"]),
        ("bar", &groups, &["-x", "g", "-y", "v"]),
        (
            "bar",
            &groups,
            &["-x", "g", "-y", "v", "-c", "g", "--stack", "zero"],
        ),
        ("bar", &groups, &["-x", "g", "-y", "lo", "--y2", "hi"]),
        ("rect", &heat, &["-x", "x", "-y", "y", "-c", "z"]),
        ("rule", &points, &["-x", "group", "-y", "lo", "--y2", "hi"]),
        ("tick", &points, &["-x", "x", "-y", "y"]),
        ("text", &points, &["-x", "x", "-y", "y", "--text", "group"]),
        ("boxplot", &points, &["-x", "group", "-y", "score"]),
        ("errorbar", &points, &["-x", "x", "-y", "lo", "--y2", "hi"]),
        ("hist", &points, &["-x", "score", "--bins", "4"]),
        ("density", &points, &["-x", "score", "-c", "group"]),
        ("density_2d", &heat, &["-x", "x", "-y", "y"]),
        ("contour", &heat, &["-x", "x", "-y", "y", "--z", "z"]),
        ("violin", &points, &["-x", "group", "-y", "score"]),
        ("violin", &points, &["-y", "score"]),
        (
            "path",
            &points,
            &["-x", "x", "-y", "y", "--path-group", "group"],
        ),
        (
            "polygon",
            &points,
            &["-x", "x", "-y", "y", "--path-group", "group"],
        ),
        ("polygon", &map, &["--coord", "geo", "-c", "value"]),
        ("bar", &groups, &["-y", "v", "-c", "g", "--coord", "polar"]),
        ("bar", &groups, &["-x", "g", "-y", "v", "--coord", "polar"]),
        (
            "point",
            &points,
            &["-x", "x", "-y", "y", "--facet-wrap", "group"],
        ),
    ];

    for (index, (mark, input, args)) in cases.iter().enumerate() {
        let image = format!("{index}-{mark}.svg");
        let mut argv = vec![(*mark).to_owned(), input.to_str().unwrap().to_owned()];
        argv.extend(args.iter().map(|arg| (*arg).to_owned()));
        argv.extend(["-o".to_owned(), image.clone(), "--force".to_owned()]);

        let borrowed: Vec<&str> = argv.iter().map(String::as_str).collect();
        let output = run(&scratch, &borrowed);
        assert_eq!(
            code(&output),
            0,
            "`charton {mark} {}` failed: {}",
            args.join(" "),
            stderr(&output)
        );
        let svg = std::fs::read_to_string(scratch.join(&image)).expect("an SVG");
        assert!(svg.contains("<svg"), "`charton {mark}` drew no SVG");
    }
}

/// A missing channel is named, with what the mark needs — not "internal error".
#[test]
fn a_missing_channel_says_which_one() {
    let scratch = Scratch::new("missing-channel");
    let points = scratch.write("points.csv", POINTS);

    let output = run(&scratch, &["point", points.to_str().unwrap(), "-x", "x"]);
    assert_eq!(code(&output), 4);
    assert!(
        stderr(&output).contains("needs a `y` channel"),
        "stderr: {}",
        stderr(&output)
    );

    // A bar is drawn over a band, so a continuous x is reported as such.
    let output = run(
        &scratch,
        &["bar", points.to_str().unwrap(), "-x", "x", "-y", "y"],
    );
    assert_eq!(code(&output), 4);
    assert!(
        stderr(&output).contains("categorical"),
        "stderr: {}",
        stderr(&output)
    );
}

/// A GeoJSON input is geometry, not a table: without geo coordinates the error
/// says what to do instead of "polygon needs an x channel".
#[test]
fn a_geojson_input_outside_geo_coordinates_is_refused_with_a_hint() {
    let scratch = Scratch::new("geojson-misuse");
    let map = scratch.write("world.geojson", GEOJSON);

    let output = run(&scratch, &["polygon", map.to_str().unwrap()]);
    assert_eq!(code(&output), 2);
    assert!(
        stderr(&output).contains("polygon --coord geo"),
        "stderr: {}",
        stderr(&output)
    );
}

/// `render` and `validate` take a document on stdin, just as mark commands take
/// a table — so `-` means stdin in all three commands.
#[test]
fn render_and_validate_read_a_document_from_stdin() {
    let scratch = Scratch::new("stdin-spec");
    let input = scratch.write("groups.csv", GROUPS);

    let emitted = run(
        &scratch,
        &[
            "point",
            input.to_str().unwrap(),
            "-x",
            "v",
            "-y",
            "hi",
            "--emit-spec",
            "-",
        ],
    );
    let document = stdout(&emitted);
    assert!(document.starts_with('{'), "stdout: {document}");

    // The document names `groups.csv` relative to the working directory, which
    // is where `render` looks when the document itself came from a pipe.
    let rendered = run_with_stdin(
        &scratch,
        &["render", "-", "-o", "from-stdin.svg"],
        &document,
    );
    assert_eq!(code(&rendered), 0, "stderr: {}", stderr(&rendered));
    assert!(scratch.join("from-stdin.svg").exists());

    let validated = run_with_stdin(&scratch, &["validate", "-", "--json"], &document);
    assert_eq!(code(&validated), 0, "stderr: {}", stderr(&validated));
    let report: serde_json::Value = serde_json::from_str(&stdout(&validated)).expect("a report");
    assert_eq!(report["ok"], true);

    // An empty pipe is a data error (exit 3), not a JSON syntax error.
    let empty = run_with_stdin(&scratch, &["validate", "-"], "");
    assert_eq!(code(&empty), 3);
    assert!(stderr(&empty).contains("stdin contains no document"));
}

// ---------------------------------------------------------------------------
// The vocabulary: one name, one meaning, one surface
// ---------------------------------------------------------------------------

/// Every flag in the vocabulary table must, when given its sample value, write
/// that value at the document pointer the table names.
#[test]
fn every_flag_fills_the_document_field_the_table_names() {
    let scratch = Scratch::new("coverage");
    let input = scratch.write("groups.csv", GROUPS);
    let input = input.to_str().expect("a utf-8 path");
    // `--geojson` reads geometry, so its sample has to be a real file.
    let geometry = scratch.write("world.geojson", GEOJSON);
    let geometry = geometry.to_str().expect("a utf-8 path").to_owned();

    let mut checked = 0;
    for flag in charton_cli::vocabulary::flags() {
        let (Some(sample), false) = (flag.sample, flag.document.is_empty()) else {
            continue;
        };
        checked += 1;

        // The mark that reads the flag, or `point` when every mark reads it.
        let mark = flag.applies_to.first().copied().unwrap_or("point");
        let mut args: Vec<String> = vec![mark.to_owned()];
        // `--geojson` names the input; geometry is not a table.
        if flag.name != "geojson" {
            args.push(input.to_owned());
        }

        // `needs` is a flat list of flag names: each one is given a value that
        // satisfies it (the flag's own sample, or a usable default).
        for need in flag.needs {
            let need = *need;
            let needed = charton_cli::vocabulary::find(need).expect("a real flag");
            args.push(format!("--{need}"));
            args.push(match need {
                "facet-wrap" => "g".to_owned(),
                "coord" if flag.name == "geojson" => "geo".to_owned(),
                "coord" => "polar".to_owned(),
                "x-min" | "y-min" => "0".to_owned(),
                "x-max" | "y-max" => "10".to_owned(),
                other => needed.sample.unwrap_or(other).to_owned(),
            });
        }
        args.push(format!("--{}", flag.name));
        if !flag.kind.is_switch() {
            args.push(if flag.name == "geojson" {
                geometry.clone()
            } else {
                sample.to_owned()
            });
        }

        // Fill in whatever else the mark needs, so the emitted document is one
        // the validator accepts. The fixtures have `g`, `v` and geometry.
        fn has(args: &[String], name: &str) -> bool {
            args.iter().any(|arg| arg == name)
        }
        if flag.name != "geojson" && flag.name != "x" && !has(&args, "--x") {
            args.extend(["--x".to_owned(), "g".to_owned()]);
        }
        if flag.name != "geojson" && flag.name != "y" && !has(&args, "--y") {
            args.extend(["--y".to_owned(), "v".to_owned()]);
        }
        if mark == "contour" && flag.name != "geojson" && !has(&args, "--z") {
            args.extend(["--z".to_owned(), "v".to_owned()]);
        }
        if mark == "text" && flag.name != "text" && !has(&args, "--text") {
            args.extend(["--text".to_owned(), "g".to_owned()]);
        }
        if mark == "rect" && flag.name != "color" && !has(&args, "-c") && !has(&args, "--color") {
            args.extend(["-c".to_owned(), "v".to_owned()]);
        }
        // A facet grid is two fields; a scale strategy needs a facet.
        match flag.name {
            "facet-row" => args.extend(["--facet-col".to_owned(), "v".to_owned()]),
            "facet-col" => args.extend(["--facet-row".to_owned(), "g".to_owned()]),
            "facet-strategy" => args.extend(["--facet-wrap".to_owned(), "g".to_owned()]),
            _ => {}
        }
        // A legend title needs its channel.
        match flag.name {
            "color-label" => args.extend(["-c".to_owned(), "g".to_owned()]),
            "size-label" => args.extend(["--size".to_owned(), "v".to_owned()]),
            "shape-label" => args.extend(["--shape".to_owned(), "g".to_owned()]),
            _ => {}
        }
        if flag.name == "geojson" && !has(&args, "-c") {
            args.extend(["-c".to_owned(), "g".to_owned()]);
        }
        args.extend([
            "--force".to_owned(),
            "--emit-spec".to_owned(),
            "-".to_owned(),
        ]);

        let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = run(&scratch, &borrowed);
        let document: serde_json::Value =
            serde_json::from_str(&stdout(&output)).unwrap_or_else(|error| {
                panic!(
                    "`--{} {sample}` emitted no document ({error})\nstderr: {}",
                    flag.name,
                    stderr(&output)
                )
            });

        let found = document.pointer(flag.document).unwrap_or_else(|| {
            panic!(
                "`--{} {sample}` did not fill {}; the document is {document}",
                flag.name, flag.document
            )
        });
        let expected = if flag.kind.is_switch() {
            serde_json::Value::Bool(flag.writes)
        } else if flag.name == "geojson" {
            serde_json::Value::String(geometry.clone())
        } else {
            expected_value(flag, sample)
        };
        assert_eq!(
            found, &expected,
            "`--{} {sample}` filled {} with {found}, but the table says {expected}",
            flag.name, flag.document
        );
    }

    assert!(
        checked >= 40,
        "the table only exercised {checked} flags; is the sample set complete?"
    );
}

/// What a flag's sample becomes in the document, given its kind.
fn expected_value(flag: &charton_cli::vocabulary::Flag, sample: &str) -> serde_json::Value {
    use charton_cli::vocabulary::Kind;

    match flag.kind {
        Kind::Number => serde_json::json!(sample.parse::<f64>().expect("a number sample")),
        Kind::Int => serde_json::json!(sample.parse::<u64>().expect("an integer sample")),
        Kind::Expand => {
            let numbers: Vec<f64> = sample
                .split(',')
                .map(|part| part.trim().parse::<f64>().expect("numbers"))
                .collect();
            if numbers.len() == 1 {
                serde_json::json!(numbers[0])
            } else {
                serde_json::json!(numbers)
            }
        }
        Kind::Numbers => serde_json::json!(
            sample
                .split(',')
                .map(|part| part.trim().parse::<f64>().expect("numbers"))
                .collect::<Vec<f64>>()
        ),
        // The two list-valued flags write an array. `--layer` appends to a list
        // whose first element is the primary mark.
        Kind::Json => {
            let record: serde_json::Value = serde_json::from_str(sample).expect("JSON sample");
            if flag.name == "layer" {
                serde_json::json!([{ "mark": "point" }, record])
            } else {
                serde_json::json!([record])
            }
        }
        Kind::Format => serde_json::from_str(sample).expect("JSON sample"),
        _ => serde_json::Value::String(sample.to_owned()),
    }
}

/// A histogram or bar can turn counts into proportions. The request lives on
/// the y channel because that is the value it changes, and only the two marks
/// whose statistics count read it.
#[test]
fn normalize_is_a_bar_and_hist_knob() {
    let scratch = Scratch::new("normalize");
    let input = scratch.write("groups.csv", GROUPS);

    let hist = run(
        &scratch,
        &[
            "hist",
            input.to_str().unwrap(),
            "-x",
            "v",
            "--normalize",
            "--force",
            "--emit-spec",
            "-",
        ],
    );
    assert_eq!(code(&hist), 0, "stderr: {}", stderr(&hist));
    let document: serde_json::Value = serde_json::from_str(&stdout(&hist)).expect("JSON");
    assert_eq!(document["charton"]["params"]["normalize"], true);

    let line = run(
        &scratch,
        &[
            "line",
            input.to_str().unwrap(),
            "-x",
            "g",
            "-y",
            "v",
            "--normalize",
        ],
    );
    assert_eq!(code(&line), 2, "a line has no counts to normalise");
}

/// Each stacking mode is written to `encoding.y.stack` unchanged.
#[test]
fn stacking_modes_reach_the_document() {
    let scratch = Scratch::new("stack-modes");
    let input = scratch.write("groups.csv", GROUPS);

    for mode in ["none", "zero", "normalize", "center"] {
        let output = run(
            &scratch,
            &[
                "bar",
                input.to_str().unwrap(),
                "--x",
                "g",
                "--y",
                "v",
                "-c",
                "g",
                "--stack",
                mode,
                "--emit-spec",
                "-",
            ],
        );
        let document: serde_json::Value =
            serde_json::from_str(&stdout(&output)).expect("a document");
        assert_eq!(document["encoding"]["y"]["stack"], mode, "--stack {mode}");
    }
}

/// `--aggregate` takes the document's words, and overrides the sum that `bar`
/// writes down by default.
#[test]
fn aggregate_overrides_the_default_bar_sum() {
    let scratch = Scratch::new("aggregate");
    let input = scratch.write("groups.csv", GROUPS);

    for (written, expected) in [
        ("mean", "mean"),
        ("average", "mean"),
        ("median", "median"),
        ("count", "count"),
    ] {
        let output = run(
            &scratch,
            &[
                "bar",
                input.to_str().unwrap(),
                "--x",
                "g",
                "--y",
                "v",
                "--aggregate",
                written,
                "--emit-spec",
                "-",
            ],
        );
        let document: serde_json::Value =
            serde_json::from_str(&stdout(&output)).expect("a document");
        assert_eq!(
            document["encoding"]["y"]["aggregate"], expected,
            "--aggregate {written}"
        );
    }
}

/// Each mark writes its own count field: `grid-size` for `density_2d` and
/// `levels` for `contour`.
#[test]
fn each_mark_names_its_own_count() {
    let scratch = Scratch::new("counts");
    let points = scratch.write("points.csv", POINTS);
    let heat = scratch.write("heat.csv", HEAT);

    let density = run(
        &scratch,
        &[
            "density_2d",
            points.to_str().unwrap(),
            "-x",
            "x",
            "-y",
            "y",
            "--grid-size",
            "20",
            "--emit-spec",
            "-",
            "-o",
            "density.svg",
        ],
    );
    assert_eq!(code(&density), 0, "stderr: {}", stderr(&density));
    let document: serde_json::Value = serde_json::from_str(&stdout(&density)).unwrap();
    assert_eq!(document["charton"]["params"]["gridSize"], 20);
    assert_eq!(document["encoding"]["x"].get("bin"), None);

    let contour = run(
        &scratch,
        &[
            "contour",
            heat.to_str().unwrap(),
            "-x",
            "x",
            "-y",
            "y",
            "--z",
            "z",
            "--levels",
            "12",
            "--emit-spec",
            "-",
            "-o",
            "contour.svg",
        ],
    );
    assert_eq!(code(&contour), 0, "stderr: {}", stderr(&contour));
    let document: serde_json::Value = serde_json::from_str(&stdout(&contour)).unwrap();
    assert_eq!(document["charton"]["params"]["levels"], 12);
    assert_eq!(document["encoding"]["x"].get("bin"), None);
}

/// `--bins` bins the x channel, and the chart it describes renders.
#[test]
fn bins_round_trips_through_the_document() {
    let scratch = Scratch::new("bins");
    let input = scratch.write("groups.csv", GROUPS);

    let mark = run(
        &scratch,
        &[
            "hist",
            input.to_str().unwrap(),
            "--x",
            "v",
            "--bins",
            "5",
            "--emit-spec",
            "hist.json",
            "-o",
            "hist.svg",
        ],
    );
    assert_eq!(code(&mark), 0, "stderr: {}", stderr(&mark));
    let document: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(scratch.join("hist.json")).unwrap())
            .expect("valid JSON");
    assert_eq!(document["encoding"]["x"]["bin"]["maxbins"], 5);

    let render = run(&scratch, &["render", "hist.json", "-o", "render.svg"]);
    assert_eq!(code(&render), 0, "stderr: {}", stderr(&render));
    assert_eq!(
        std::fs::read(scratch.join("hist.svg")).unwrap(),
        std::fs::read(scratch.join("render.svg")).unwrap(),
        "render(emit-spec(mark)) must equal mark"
    );
}

/// A facet wraps the same chart into panels, and replays from its document.
/// Padding is one field with two shapes: a fraction, or a low/high pair in
/// data units. Both reach `scale.padding` unchanged.
#[test]
fn expand_accepts_a_fraction_or_a_span() {
    let scratch = Scratch::new("expand");
    let input = scratch.write("groups.csv", GROUPS);

    for (flag, axis, sample, expected) in [
        ("--x-expand", "x", "0.1", serde_json::json!(0.1)),
        ("--x-expand", "x", "0,5", serde_json::json!([0.0, 5.0])),
        ("--y-expand", "y", "-1,6", serde_json::json!([-1.0, 6.0])),
    ] {
        let output = run(
            &scratch,
            &[
                "point",
                input.to_str().unwrap(),
                "-x",
                "g",
                "-y",
                "v",
                flag,
                sample,
                "--force",
                "--emit-spec",
                "-",
            ],
        );
        assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
        let document: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("JSON");
        assert_eq!(
            document["encoding"][axis]["scale"]["padding"], expected,
            "{flag} {sample} did not fill scale.padding"
        );
    }
}

/// Panels share one scale by default; a strategy lets each fit its own.
#[test]
fn facet_strategy_round_trips_through_the_document() {
    let scratch = Scratch::new("facet-strategy");
    let input = scratch.write("groups.csv", GROUPS);

    for strategy in ["fixed", "free", "free-x", "free-y"] {
        let output = run(
            &scratch,
            &[
                "point",
                input.to_str().unwrap(),
                "-x",
                "g",
                "-y",
                "v",
                "--facet-wrap",
                "g",
                "--facet-strategy",
                strategy,
                "--force",
                "--emit-spec",
                "facet.json",
                "-o",
                "facet.svg",
            ],
        );
        assert_eq!(
            code(&output),
            0,
            "`--facet-strategy {strategy}` failed: {}",
            stderr(&output)
        );
        let document: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(scratch.join("facet.json")).unwrap())
                .expect("valid JSON");
        assert_eq!(document["charton"]["facetStrategy"], strategy);
    }

    let output = run(
        &scratch,
        &[
            "point",
            input.to_str().unwrap(),
            "-x",
            "g",
            "-y",
            "v",
            "--facet-strategy",
            "free",
        ],
    );
    assert_ne!(code(&output), 0, "a strategy without a facet is a mistake");
}

/// The 2-D density is a heatmap of cells, so it shares `rect`'s seam control.
#[test]
fn density_2d_reads_cell_padding() {
    let scratch = Scratch::new("cell-padding");
    let input = scratch.write("heat.csv", HEAT);

    let output = run(
        &scratch,
        &[
            "density_2d",
            input.to_str().unwrap(),
            "-x",
            "x",
            "-y",
            "y",
            "--cell-padding",
            "-1",
            "-o",
            "density.svg",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
}

/// The parameter flags added for the remaining main-crate knobs reach their
/// document fields and draw: tick width/length, palette, density trim, and the
/// violin side/scale/overlap/split controls.
#[test]
fn the_remaining_mark_parameters_round_trip() {
    let scratch = Scratch::new("params");
    let points = scratch.write("points.csv", POINTS);
    let dist = scratch.write("dist.csv", DISTRIBUTION);

    let tick = run(
        &scratch,
        &[
            "tick",
            points.to_str().unwrap(),
            "-x",
            "x",
            "-y",
            "y",
            "--mark-width",
            "0.5",
            "--band-size",
            "8",
            "--emit-spec",
            "-",
            "--force",
            "-o",
            "tick.svg",
        ],
    );
    assert_eq!(code(&tick), 0, "stderr: {}", stderr(&tick));
    let document: serde_json::Value = serde_json::from_str(&stdout(&tick)).unwrap();
    assert_eq!(document["charton"]["params"]["markWidth"], 0.5);
    assert_eq!(document["charton"]["params"]["bandSize"], 8.0);

    let density = run(
        &scratch,
        &[
            "density",
            dist.to_str().unwrap(),
            "-x",
            "score",
            "--trim",
            "--palette",
            "set2",
            "--emit-spec",
            "-",
            "--force",
            "-o",
            "density.svg",
        ],
    );
    assert_eq!(code(&density), 0, "stderr: {}", stderr(&density));
    let document: serde_json::Value = serde_json::from_str(&stdout(&density)).unwrap();
    assert_eq!(document["charton"]["params"]["trim"], true);
    assert_eq!(document["config"]["palette"], "set2");

    let violin = run(
        &scratch,
        &[
            "violin",
            dist.to_str().unwrap(),
            "-x",
            "category",
            "-y",
            "score",
            "--side",
            "right",
            "--violin-scale",
            "per-group",
            "--overlap",
            "1.2",
            "--span",
            "0.8",
            "--split",
            "--emit-spec",
            "-",
            "--force",
            "-o",
            "violin.svg",
        ],
    );
    assert_eq!(code(&violin), 0, "stderr: {}", stderr(&violin));
    let document: serde_json::Value = serde_json::from_str(&stdout(&violin)).unwrap();
    assert_eq!(document["charton"]["params"]["side"], "right");
    assert_eq!(document["charton"]["params"]["scale"], "per-group");
    assert_eq!(document["charton"]["params"]["overlap"], 1.2);
    assert_eq!(document["charton"]["params"]["span"], 0.8);
    assert_eq!(document["charton"]["params"]["split"], true);
}

#[test]
fn facet_wrap_round_trips_through_the_document() {
    let scratch = Scratch::new("facet");
    let input = scratch.write("groups.csv", GROUPS);

    let mark = run(
        &scratch,
        &[
            "point",
            input.to_str().unwrap(),
            "--x",
            "v",
            "--y",
            "hi",
            "--facet-wrap",
            "g",
            "--facet-columns",
            "2",
            "--emit-spec",
            "facet.json",
            "-o",
            "facet.svg",
        ],
    );
    assert_eq!(code(&mark), 0, "stderr: {}", stderr(&mark));
    let document: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(scratch.join("facet.json")).unwrap())
            .expect("valid JSON");
    assert_eq!(document["facet"]["field"], "g");
    assert_eq!(document["facet"]["columns"], 2);

    let render = run(&scratch, &["render", "facet.json", "-o", "render.svg"]);
    assert_eq!(code(&render), 0, "stderr: {}", stderr(&render));
    assert_eq!(
        std::fs::read(scratch.join("facet.svg")).unwrap(),
        std::fs::read(scratch.join("render.svg")).unwrap(),
        "render(emit-spec(mark)) must equal mark"
    );
}

/// `--facet-columns` without a field is a usage error that names the flag that
/// makes it meaningful, not a silently ignored number.
#[test]
fn facet_columns_without_a_facet_is_a_usage_error() {
    let scratch = Scratch::new("facet-columns");
    let input = scratch.write("groups.csv", GROUPS);

    let output = run(
        &scratch,
        &[
            "point",
            input.to_str().unwrap(),
            "--x",
            "v",
            "--y",
            "hi",
            "--facet-columns",
            "2",
        ],
    );

    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("--facet-wrap"));
}

/// A flag this command does not declare is refused by name, with the exit code
/// a script branches on. There is one front end, so there is no other spelling
/// to point at: clap's message and `charton <mark> --help` are the answer.
#[test]
fn an_undeclared_flag_is_refused_without_a_hint() {
    let scratch = Scratch::new("undeclared");
    let input = sales(&scratch);

    for flag in [
        "--cell-padding",
        "--cap-length",
        "--outlier-color",
        "--interpolation",
    ] {
        let output = run(
            &scratch,
            &[
                "point",
                input.to_str().unwrap(),
                "-x",
                "month",
                "-y",
                "revenue",
                flag,
                "x",
            ],
        );
        assert_eq!(code(&output), 2, "{flag} must be a usage error");
        let message = stderr(&output);
        assert!(
            message.contains(flag),
            "{flag} must be named in the error: {message}"
        );
        assert!(
            !message.contains("hint:"),
            "{flag} must not come with a hint: {message}"
        );
    }
}

/// A mode the vocabulary does not have is named, with the set that does.
#[test]
fn an_unknown_mode_lists_the_vocabulary() {
    let scratch = Scratch::new("bad-mode");
    let input = scratch.write("groups.csv", GROUPS);

    let output = run(
        &scratch,
        &[
            "bar",
            input.to_str().unwrap(),
            "--x",
            "g",
            "--y",
            "v",
            "--stack",
            "wobble",
        ],
    );
    assert_eq!(code(&output), 2);
    let message = stderr(&output);
    assert!(message.contains("wobble"), "stderr: {message}");
    assert!(message.contains("zero"), "stderr: {message}");

    let output = run(
        &scratch,
        &[
            "bar",
            input.to_str().unwrap(),
            "--x",
            "g",
            "--y",
            "v",
            "--aggregate",
            "regression",
        ],
    );
    assert_eq!(code(&output), 2);
    assert!(
        stderr(&output).contains("median"),
        "stderr: {}",
        stderr(&output)
    );
}

// ---------------------------------------------------------------------------
// Emitted documents must render to the same image
// ---------------------------------------------------------------------------

#[test]
fn an_emitted_spec_renders_to_the_same_image() {
    let scratch = Scratch::new("roundtrip");
    let input = sales(&scratch);

    let mark = run(
        &scratch,
        &[
            "bar",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "--title",
            "Revenue",
            "--emit-spec",
            "chart.json",
            "-o",
            "a.svg",
        ],
    );
    assert_eq!(code(&mark), 0, "stderr: {}", stderr(&mark));

    let render = run(&scratch, &["render", "chart.json", "-o", "b.svg"]);
    assert_eq!(code(&render), 0, "stderr: {}", stderr(&render));

    let plotted = std::fs::read(scratch.join("a.svg")).expect("a.svg");
    let rendered = std::fs::read(scratch.join("b.svg")).expect("b.svg");
    assert_eq!(
        plotted, rendered,
        "render(emit-spec(mark)) must equal mark — there is a second build path somewhere"
    );
}

#[test]
fn a_spec_emitted_from_stdin_replays_through_stdin() {
    let scratch = Scratch::new("stdin-replay");

    let emitted = run_with_stdin(
        &scratch,
        &[
            "point",
            "-",
            "--x",
            "month",
            "--y",
            "revenue",
            "--emit-spec",
            "-",
            "-o",
            "a.svg",
        ],
        SALES,
    );
    assert_eq!(code(&emitted), 0, "stderr: {}", stderr(&emitted));

    let spec: serde_json::Value = serde_json::from_str(&stdout(&emitted)).expect("valid JSON");
    assert_eq!(
        spec["data"]["url"], "-",
        "a spec read from stdin records stdin as its source"
    );

    let spec_path = scratch.write("chart.json", &stdout(&emitted));
    let rendered = run_with_stdin(
        &scratch,
        &["render", spec_path.to_str().unwrap(), "--raw"],
        SALES,
    );
    assert_eq!(code(&rendered), 0, "stderr: {}", stderr(&rendered));
    assert!(stdout(&rendered).starts_with("<svg"));
}

// ---------------------------------------------------------------------------
// validate
// ---------------------------------------------------------------------------

#[test]
fn validate_reports_problems_as_json_and_exits_4() {
    let scratch = Scratch::new("validate");
    let spec = scratch.write(
        "bad.json",
        r#"{"data":{"url":"sales.csv"},"mark":"linee","encoding":{"x":{"field":"month"}}}"#,
    );

    let output = run(&scratch, &["validate", spec.to_str().unwrap(), "--json"]);
    assert_eq!(code(&output), 4);

    let report: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("valid JSON");
    assert_eq!(report["ok"], false);
    assert_eq!(report["errors"][0]["code"], "E_UNKNOWN_MARK");
    assert_eq!(report["errors"][0]["at"], "/mark");
    // The human text stays on stderr in JSON mode.
    assert!(stderr(&output).is_empty());
}

#[test]
fn validate_explains_problems_in_text() {
    let scratch = Scratch::new("validate-text");
    let spec = scratch.write(
        "bad.json",
        r#"{"data":{"url":"sales.csv"},"mark":"linee","encoding":{"x":{"field":"month"}}}"#,
    );

    let output = run(&scratch, &["validate", spec.to_str().unwrap()]);
    assert_eq!(code(&output), 4);

    let text = stderr(&output);
    assert!(text.contains("E_UNKNOWN_MARK"));
    assert!(text.contains("/mark"));
    assert!(text.contains("Did you mean `line`?"));
}

#[test]
fn validate_checks_the_data_when_asked() {
    let scratch = Scratch::new("validate-data");
    sales(&scratch);
    let spec = scratch.write(
        "chart.json",
        r#"{"data":{"url":"sales.csv"},"mark":"line","encoding":{"x":{"field":"month"},"y":{"field":"revenue"}}}"#,
    );

    let output = run(
        &scratch,
        &[
            "validate",
            spec.to_str().unwrap(),
            "--data",
            "sales.csv",
            "--json",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));

    let wrong = scratch.write(
        "wrong.json",
        r#"{"data":{"url":"sales.csv"},"mark":"line","encoding":{"x":{"field":"month"},"y":{"field":"profit"}}}"#,
    );
    let output = run(
        &scratch,
        &[
            "validate",
            wrong.to_str().unwrap(),
            "--data",
            "sales.csv",
            "--json",
        ],
    );
    assert_eq!(code(&output), 4);
    let report: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("valid JSON");
    assert_eq!(report["errors"][0]["code"], "E_DATA_FIELD");
    assert_eq!(report["errors"][0]["at"], "/encoding/y/field");
}

#[test]
fn a_spec_with_problems_is_reported_before_the_file_is_touched() {
    let scratch = Scratch::new("validate-nodata");
    let spec = scratch.write("chart.json", r#"{"mark":"line"}"#);

    let output = run(&scratch, &["validate", spec.to_str().unwrap()]);
    assert_eq!(code(&output), 4);
    assert!(
        stderr(&output).contains("/data"),
        "stderr: {}",
        stderr(&output)
    );
}

// ---------------------------------------------------------------------------
// render
// ---------------------------------------------------------------------------

#[test]
fn render_reports_a_missing_data_file_with_the_paths_it_tried() {
    let scratch = Scratch::new("render-missing-data");
    let spec = scratch.write(
        "chart.json",
        r#"{"data":{"url":"gone.csv"},"mark":"line","encoding":{"x":{"field":"a"},"y":{"field":"b"}}}"#,
    );

    let output = run(&scratch, &["render", spec.to_str().unwrap(), "-o", "a.svg"]);
    assert_eq!(code(&output), 3);
    let text = stderr(&output);
    assert!(text.contains("gone.csv"), "stderr: {text}");
}

#[test]
fn help_and_version_are_available() {
    let scratch = Scratch::new("help");
    for flag in ["--help", "--version"] {
        let output = run(&scratch, &[flag]);
        assert_eq!(code(&output), 0, "`{flag}` must succeed");
        assert!(!stdout(&output).is_empty());
    }
}

// ---------------------------------------------------------------------------
// Compose marks, transforms and recipes
// ---------------------------------------------------------------------------

/// `--layer` stacks a second mark on the same axes. The document it emits is
/// the layered document `render` reads, with the primary mark as the first
/// layer.
#[test]
fn a_layer_flag_stacks_a_mark() {
    let scratch = Scratch::new("layer");
    let input = scratch.write("points.csv", POINTS);

    let output = run(
        &scratch,
        &[
            "line",
            input.to_str().unwrap(),
            "-x",
            "x",
            "-y",
            "y",
            "--layer",
            "point",
            "--emit-spec",
            "-",
            "-o",
            "line.svg",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let document: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();

    let layers = document["layer"].as_array().expect("layers");
    assert_eq!(layers.len(), 2);
    assert_eq!(layers[0]["mark"], "line");
    assert_eq!(layers[1]["mark"], "point");
    // The channels are shared, so the second layer only names its mark.
    assert_eq!(document["encoding"]["x"]["field"], "x");
    assert!(layers[1].get("encoding").is_none());
}

/// A layer record may be written the way a person thinks: `y` on one line. The
/// emitted document is the long form.
#[test]
fn a_layer_record_may_name_channels_directly() {
    let scratch = Scratch::new("layer-record");
    let input = scratch.write("dumbbell.csv", "country,y2011,y2021\na,1,3\nb,2,4\n");

    let output = run(
        &scratch,
        &[
            "rule",
            input.to_str().unwrap(),
            "-x",
            "country",
            "-y",
            "y2011",
            "--y2",
            "y2021",
            "--flip",
            "--layer",
            r#"{"mark":"point","y":"y2011"}"#,
            "--emit-spec",
            "-",
            "-o",
            "dumbbell.svg",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let document: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
    assert_eq!(
        document["layer"][1]["encoding"]["y"]["field"], "y2011",
        "a layer's shorthand becomes the channel it names"
    );
    // The rule's `y2` is not inherited by the point layer.
    assert!(document["layer"][1]["encoding"].get("y2").is_none());
}

/// A record may be written without quotes around its keys and values; the
/// emitted document is the same record.
#[test]
fn a_layer_record_accepts_unquoted_keys_and_values() {
    let scratch = Scratch::new("layer-unquoted");
    let input = scratch.write("dumbbell.csv", "country,y2011,y2021\na,1,3\nb,2,4\n");

    let output = run(
        &scratch,
        &[
            "rule",
            input.to_str().unwrap(),
            "-x",
            "country",
            "-y",
            "y2011",
            "--y2",
            "y2021",
            "--flip",
            "--layer",
            "{mark:point,y:y2011}",
            "--emit-spec",
            "-",
            "-o",
            "dumbbell.svg",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let document: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
    assert_eq!(document["layer"][1]["mark"], "point");
    assert_eq!(document["layer"][1]["encoding"]["y"]["field"], "y2011");
}

/// Nested records and arrays keep their structure when unquoted.
#[test]
fn a_nested_layer_record_keeps_its_transform_when_unquoted() {
    let scratch = Scratch::new("layer-unquoted-nested");
    let input = scratch.write(
        "dist.csv",
        "category,score\na,1\na,2\na,3\na,4\na,5\nb,2\nb,3\nb,4\n",
    );

    let output = run(
        &scratch,
        &[
            "violin",
            input.to_str().unwrap(),
            "-x",
            "category",
            "-y",
            "score",
            "--layer",
            "{charton:{mark:polygon},x:qx,y:qy,path-group:qpg,category-field:category,\
             transform:[{op:quantile-box,value:score,category:category,as:[qx,qy,qpg]}]}",
            "-o",
            "violin-box.svg",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
}

/// A record can live in a file, named with `@`, which avoids shell quoting.
#[test]
fn a_layer_record_can_be_read_from_a_file() {
    let scratch = Scratch::new("layer-file");
    let input = scratch.write("dumbbell.csv", "country,y2011,y2021\na,1,3\nb,2,4\n");
    let layer = scratch.write("layer.json", r#"{"mark":"point","y":"y2011"}"#);
    let layer_arg = format!("@{}", layer.display());

    let output = run(
        &scratch,
        &[
            "rule",
            input.to_str().unwrap(),
            "-x",
            "country",
            "-y",
            "y2011",
            "--y2",
            "y2021",
            "--flip",
            "--layer",
            &layer_arg,
            "--emit-spec",
            "-",
            "-o",
            "dumbbell.svg",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let document: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
    assert_eq!(document["layer"][1]["mark"], "point");
    assert_eq!(document["layer"][1]["encoding"]["y"]["field"], "y2011");
}

/// A UTF-8 BOM is an encoding marker, not part of the record.
#[test]
fn a_record_file_may_start_with_a_utf8_bom() {
    let scratch = Scratch::new("layer-file-bom");
    let input = scratch.write("dumbbell.csv", "country,y2011,y2021\na,1,3\nb,2,4\n");
    let layer = scratch.write("layer.json", "\u{feff}{\"mark\":\"point\",\"y\":\"y2011\"}");
    let layer_arg = format!("@{}", layer.display());

    let output = run(
        &scratch,
        &[
            "rule",
            input.to_str().unwrap(),
            "-x",
            "country",
            "-y",
            "y2011",
            "--y2",
            "y2021",
            "--flip",
            "--layer",
            &layer_arg,
            "-o",
            "dumbbell.svg",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
}

/// A malformed record file is a command-line error.
#[test]
fn a_malformed_layer_file_is_a_usage_error() {
    let scratch = Scratch::new("bad-layer-file");
    let input = scratch.write("dumbbell.csv", "country,y2011,y2021\na,1,3\nb,2,4\n");
    let layer = scratch.write("layer.json", "{not a record");
    let layer_arg = format!("@{}", layer.display());

    let output = run(
        &scratch,
        &["rule", input.to_str().unwrap(), "--layer", &layer_arg],
    );
    assert_eq!(code(&output), 2, "stderr: {}", stderr(&output));
    let message = stderr(&output);
    assert!(
        message.contains("A layer is a mark name or a JSON record"),
        "stderr: {message}"
    );
}

/// A UTF-8 BOM is an encoding marker, not part of a document or table.
#[test]
fn a_utf8_bom_before_a_document_or_a_table_is_ignored() {
    let scratch = Scratch::new("bom");
    let document = scratch.write(
        "chart.json",
        "\u{feff}{\"data\":{\"values\":[{\"x\":\"a\",\"y\":1}]},\"mark\":\"point\",\"encoding\":{\"x\":{\"field\":\"x\"},\"y\":{\"field\":\"y\"}}}",
    );
    let rendered = run(
        &scratch,
        &["render", document.to_str().unwrap(), "-o", "chart.svg"],
    );
    assert_eq!(code(&rendered), 0, "stderr: {}", stderr(&rendered));

    let table = scratch.write("rows.csv", "\u{feff}x,y\na,1\nb,2\n");
    let plotted = run(
        &scratch,
        &[
            "point",
            table.to_str().unwrap(),
            "-x",
            "x",
            "-y",
            "y",
            "-o",
            "points.svg",
        ],
    );
    assert_eq!(code(&plotted), 0, "stderr: {}", stderr(&plotted));
}

/// `--transform @file` uses the same record reader as `--layer @file`.
#[test]
fn a_transform_record_can_be_read_from_a_file() {
    let scratch = Scratch::new("transform-file");
    let input = scratch.write("dist.csv", DISTRIBUTION);
    let transform = scratch.write(
        "transform.json",
        r#"{"op":"density","field":"score","as":["value","density"]}"#,
    );
    let transform_arg = format!("@{}", transform.display());

    let output = run(
        &scratch,
        &[
            "area",
            input.to_str().unwrap(),
            "-x",
            "value",
            "-y",
            "density",
            "--transform",
            &transform_arg,
            "--emit-spec",
            "-",
            "-o",
            "chart.svg",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let document: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
    assert_eq!(document["transform"][0]["op"], "density");
}

/// `--transform` rewrites the table before the mark draws, and the emitted
/// document replays to the same image.
#[test]
fn a_transform_flag_is_the_document_it_emits() {
    let scratch = Scratch::new("transform");
    let input = scratch.write("dist.csv", DISTRIBUTION);

    let output = run(
        &scratch,
        &[
            "area",
            input.to_str().unwrap(),
            "-x",
            "value",
            "-y",
            "density",
            "--transform",
            r#"{"op":"density","field":"score","as":["value","density"]}"#,
            "--emit-spec",
            "chart.json",
            "-o",
            "density.svg",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));

    let document: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(scratch.join("chart.json")).unwrap())
            .unwrap();
    assert_eq!(document["transform"][0]["op"], "density");

    let replayed = run(&scratch, &["render", "chart.json", "-o", "replayed.svg"]);
    assert_eq!(code(&replayed), 0, "stderr: {}", stderr(&replayed));
    assert_eq!(
        std::fs::read_to_string(scratch.join("density.svg")).unwrap(),
        std::fs::read_to_string(scratch.join("replayed.svg")).unwrap(),
        "the emitted document is the chart, byte for byte"
    );
}

/// The array spelling is what a document holds, so it is accepted too.
#[test]
fn a_transform_flag_accepts_an_array() {
    let scratch = Scratch::new("transform-array");
    let input = scratch.write("dist.csv", DISTRIBUTION);

    let output = run(
        &scratch,
        &[
            "area",
            input.to_str().unwrap(),
            "-x",
            "value",
            "-y",
            "density",
            "--transform",
            r#"[{"op":"density","field":"score","as":["value","density"]}]"#,
            "--emit-spec",
            "-",
            "-o",
            "chart.svg",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let document: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
    assert_eq!(document["transform"][0]["op"], "density");
}

/// A transform record may be written without quotes around its keys and values.
#[test]
fn a_transform_record_accepts_unquoted_keys_and_values() {
    let scratch = Scratch::new("transform-unquoted");
    let input = scratch.write("dist.csv", DISTRIBUTION);

    let output = run(
        &scratch,
        &[
            "area",
            input.to_str().unwrap(),
            "-x",
            "value",
            "-y",
            "density",
            "--transform",
            "{op:density,field:score,as:[value,density]}",
            "--emit-spec",
            "-",
            "-o",
            "chart.svg",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let document: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
    assert_eq!(document["transform"][0]["op"], "density");
    assert_eq!(document["transform"][0]["field"], "score");
}

/// A violin with an inner box can be built as a layer: the outline is a
/// `violin` mark and the box is a `quantile-box` transform on a polygon layer.
#[test]
fn a_violin_with_an_inner_box_is_a_recipe_not_a_command() {
    let scratch = Scratch::new("violin-box");
    let input = scratch.write("dist.csv", DISTRIBUTION);

    let output = run(
        &scratch,
        &[
            "violin",
            input.to_str().unwrap(),
            "-x",
            "category",
            "-y",
            "score",
            "--layer",
            r#"{"charton":{"mark":"polygon"},"x":"qx","y":"qy","path-group":"qpg","category-field":"category","transform":[{"op":"quantile-box","value":"score","category":"category","as":["qx","qy","qpg"]}]}"#,
            "-o",
            "violin-box.svg",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert!(
        std::fs::read_to_string(scratch.join("violin-box.svg"))
            .unwrap()
            .contains("<svg")
    );
}

/// A typo in a transform is a usage error, not a render failure.
#[test]
fn an_unknown_transform_is_a_usage_error() {
    let scratch = Scratch::new("bad-transform");
    let input = scratch.write("points.csv", POINTS);

    let output = run(
        &scratch,
        &[
            "point",
            input.to_str().unwrap(),
            "-x",
            "x",
            "-y",
            "y",
            "--transform",
            r#"{"op":"densitiy","field":"v"}"#,
        ],
    );
    assert_eq!(code(&output), 2);
    assert!(
        stderr(&output).contains("densitiy"),
        "stderr: {}",
        stderr(&output)
    );
}

// ---------------------------------------------------------------------------
// Recipes: the named charts
// ---------------------------------------------------------------------------

/// One table that carries every column any recipe asks for.
const RECIPE_TABLE: &str = "category,start,end,date,low,high,open,close,color,value,series,x,y
a,1,3,d1,1,3,1,2,up,1.0,s1,1,1
a,2,4,d2,2,4,2,3,down,2.0,s1,2,3
a,3,5,d3,3,5,3,4,up,3.0,s1,1,2
a,4,6,d4,4,6,4,5,down,4.0,s1,2,4
b,2,5,d1,2,5,2,4,up,2.5,s2,1,3
b,3,6,d2,3,6,3,5,down,3.5,s2,2,2
b,4,7,d3,4,7,4,6,up,4.5,s2,1,4
b,5,8,d4,5,8,5,7,down,5.5,s2,2,5
";

/// The column each recipe placeholder reads from [`RECIPE_TABLE`].
fn recipe_column(placeholder: &str) -> &'static str {
    match placeholder {
        "group" => "category",
        "category" => "category",
        "start" => "start",
        "end" => "end",
        "date" => "date",
        "low" => "low",
        "high" => "high",
        "open" => "open",
        "close" => "close",
        "color" => "color",
        "value" => "value",
        "series" => "series",
        "x" => "x",
        "y" => "y",
        // A recipe that adds an input gets a real column here, not a guess.
        unknown => panic!("the test has no column for `{unknown}`"),
    }
}

/// Every recipe draws, and the document it emits replays to the same image.
///
/// The loop is the catalogue, so a recipe that is added without a test fails
/// here rather than shipping unverified.
#[test]
fn every_recipe_draws_and_replays() {
    let scratch = Scratch::new("recipes");
    let input = scratch.write("recipes.csv", RECIPE_TABLE);

    for recipe in charton_cli::recipes::RECIPES {
        let mut args: Vec<String> = vec![
            "recipe".to_owned(),
            recipe.name.to_owned(),
            input.to_str().unwrap().to_owned(),
        ];
        for column in recipe.inputs {
            args.push(format!("--{}", column.flag));
            args.push(recipe_column(column.placeholder).to_owned());
        }
        let spec = format!("{}.json", recipe.name);
        args.extend(["--emit-spec".to_owned(), spec.clone()]);
        args.extend(["-o".to_owned(), format!("{}.svg", recipe.name)]);

        let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = run(&scratch, &borrowed);
        assert_eq!(
            code(&output),
            0,
            "recipe `{}`: {}",
            recipe.name,
            stderr(&output)
        );

        // The document the recipe expanded to is a document like any other.
        let replayed = run(
            &scratch,
            &[
                "render",
                &spec,
                "-o",
                &format!("{}-replayed.svg", recipe.name),
            ],
        );
        assert_eq!(
            code(&replayed),
            0,
            "recipe `{}` replays: {}",
            recipe.name,
            stderr(&replayed)
        );
        let drawn = scratch.join(&format!("{}.svg", recipe.name));
        let replayed_svg = scratch.join(&format!("{}-replayed.svg", recipe.name));
        assert_eq!(
            std::fs::read_to_string(&drawn).unwrap(),
            std::fs::read_to_string(&replayed_svg).unwrap(),
            "recipe `{}`: the emitted document is the chart",
            recipe.name
        );
    }
}

#[test]
fn recipe_list_names_every_recipe_and_its_columns() {
    let scratch = Scratch::new("recipe-list");
    let output = run(&scratch, &["recipe", "list"]);
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let text = stdout(&output);
    for recipe in charton_cli::recipes::RECIPES {
        assert!(text.contains(recipe.name), "`{}` is listed", recipe.name);
        for input in recipe.inputs {
            assert!(
                text.contains(&format!("--{}", input.flag)),
                "`{}` lists `--{}`",
                recipe.name,
                input.flag
            );
        }
    }
}

#[test]
fn a_recipe_requires_its_columns() {
    let scratch = Scratch::new("recipe-missing");
    let input = scratch.write("recipes.csv", RECIPE_TABLE);

    let output = run(
        &scratch,
        &[
            "recipe",
            "dumbbell",
            input.to_str().unwrap(),
            "--category",
            "category",
        ],
    );
    assert_eq!(code(&output), 2);
    assert!(
        stderr(&output).contains("--start"),
        "stderr: {}",
        stderr(&output)
    );
}
