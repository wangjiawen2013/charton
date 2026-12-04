//! The CLI, driven as a user drives it.
//!
//! These tests run the real binary and assert on what a script would see: the
//! exit code, stdout, stderr and the files on disk. The release checklist in the
//! plan depends on exactly these things, so they are tested here rather than
//! inferred from unit tests.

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
    let schema: serde_json::Value = serde_json::from_str(&stdout(&output)).expect("valid JSON");
    assert!(
        schema["$id"]
            .as_str()
            .is_some_and(|id| id.contains("charton-v0.schema.json")),
        "the schema must carry Charton's own URL"
    );
}

// ---------------------------------------------------------------------------
// plot
// ---------------------------------------------------------------------------

#[test]
fn plot_writes_an_svg() {
    let scratch = Scratch::new("plot");
    let input = sales(&scratch);

    let output = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "line",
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

/// `plot --mark bar/area` speaks Charton's mark semantics: repeated x cells are
/// summed. The document dialect refuses to infer that, so `plot` writes the sum
/// down explicitly and the emitted document replays to the same image.
#[test]
fn plot_bar_uses_charton_sum_semantics_and_writes_it_down() {
    let scratch = Scratch::new("bar-sum");
    let input = scratch.write("groups.csv", GROUPS);

    // The Nushell plugin's `charton bar` sums repeated x cells. The document
    // dialect refuses to infer that, so `plot` must say it explicitly; then the
    // emitted document renders the same chart it just drew.
    for mark in ["bar", "area"] {
        let spec = format!("{mark}.json");
        let plot = run(
            &scratch,
            &[
                "plot",
                input.to_str().unwrap(),
                "--mark",
                mark,
                "--x",
                "g",
                "--y",
                "v",
                "--emit-spec",
                &spec,
                "-o",
                &format!("plot-{mark}.svg"),
            ],
        );
        assert_eq!(code(&plot), 0, "stderr: {}", stderr(&plot));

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
            std::fs::read(scratch.join(&format!("plot-{mark}.svg"))).unwrap(),
            std::fs::read(scratch.join(&format!("render-{mark}.svg"))).unwrap(),
            "{mark}: render(emit-spec(plot)) must equal plot"
        );
    }
}

/// A ranged bar names both ends itself and is drawn per row in Vega-Lite and
/// Charton alike, so `plot` must not aggregate it and `render` must accept it.
#[test]
fn a_ranged_bar_is_not_aggregated() {
    let scratch = Scratch::new("ranged-bar");
    let input = scratch.write("groups.csv", GROUPS);

    let plot = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "bar",
            "--x",
            "g",
            "--y",
            "lo",
            "--y2",
            "hi",
            "--emit-spec",
            "range.json",
            "-o",
            "plot.svg",
        ],
    );
    assert_eq!(code(&plot), 0, "stderr: {}", stderr(&plot));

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
        std::fs::read(scratch.join("plot.svg")).unwrap(),
        std::fs::read(scratch.join("render.svg")).unwrap()
    );
}

/// A GeoJSON FeatureCollection is data: `plot` reads it, the `polygon` mark
/// draws it under geo coordinates, and the emitted document replays through the
/// same loader.
#[test]
fn plot_and_render_a_geo_document_roundtrip() {
    let scratch = Scratch::new("geo");
    let input = scratch.write("world.geojson", GEOJSON);

    let plot = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "polygon",
            "--coord",
            "geo",
            "--color",
            "value",
            "--emit-spec",
            "map.json",
            "-o",
            "plot.svg",
        ],
    );
    assert_eq!(code(&plot), 0, "stderr: {}", stderr(&plot));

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
        std::fs::read(scratch.join("plot.svg")).unwrap(),
        std::fs::read(scratch.join("render.svg")).unwrap()
    );
}

/// A polar bar without `x` is a pie/donut; with `x` it is a rose chart.
#[test]
fn plot_and_render_polar_documents_roundtrip() {
    let scratch = Scratch::new("polar");
    let input = scratch.write("pie.csv", "g,v\na,10\nb,20\nc,30\n");

    let pie = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "bar",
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
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "bar",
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
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "bar",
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

/// The CLI uses the same terminal canvas and typography as the Nushell plugin:
/// 800x600 at font scale 1.5. A pipe keeps the stable `chart.svg` default.
#[test]
fn plot_uses_the_shared_terminal_presentation_by_default() {
    let scratch = Scratch::new("presentation");
    let input = sales(&scratch);

    let output = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "line",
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
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "line",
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
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "line",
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

#[test]
fn plot_refuses_to_overwrite_without_force() {
    let scratch = Scratch::new("force");
    let input = sales(&scratch);
    scratch.write("chart.svg", "existing");

    let args = [
        "plot",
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
fn plot_reads_stdin_and_writes_stdout() {
    let scratch = Scratch::new("stdin");
    let output = run_with_stdin(
        &scratch,
        &["plot", "-", "--x", "month", "--y", "revenue", "-o", "-"],
        SALES,
    );

    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert!(stdout(&output).starts_with("<svg"));
}

#[test]
fn plot_draws_the_chart_in_the_terminal() {
    let scratch = Scratch::new("inline");
    let input = sales(&scratch);

    let output = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "line",
            "--x",
            "month",
            "--y",
            "revenue",
            "--inline",
            "--force-inline",
        ],
    );

    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    let art = stdout(&output);
    assert!(art.contains('\u{2580}'), "half-block art expected");
    assert!(art.contains("\x1b[38;2;"), "truecolor expected");
    assert!(
        !scratch.join("chart.svg").exists(),
        "--inline must not also write the default file"
    );
}

#[test]
fn inline_can_save_a_file_at_the_same_time() {
    let scratch = Scratch::new("inline-save");
    let input = sales(&scratch);

    let output = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "line",
            "--x",
            "month",
            "--y",
            "revenue",
            "--inline",
            "--force-inline",
            "-o",
            "revenue.png",
        ],
    );

    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains('\u{2580}'));
    let png = std::fs::read(scratch.join("revenue.png")).expect("png written");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
}

#[test]
fn an_inline_style_selects_the_protocol_and_implies_inline() {
    let scratch = Scratch::new("inline-style");
    let spec = scratch.write(
        "chart.json",
        r#"{"data":{"values":[{"month":"Jan","revenue":12.5},{"month":"Feb","revenue":15},{"month":"Mar","revenue":9.5}]},"mark":"line","encoding":{"x":{"field":"month"},"y":{"field":"revenue"}}}"#,
    );

    let output = run(
        &scratch,
        &[
            "render",
            spec.to_str().unwrap(),
            "--inline-style",
            "iterm2",
            "--force-inline",
        ],
    );

    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains("\x1b]1337;File=inline=1"),
        "--inline-style must choose the iTerm2 protocol"
    );
    assert!(
        !scratch.join("chart.svg").exists(),
        "a style alone still means inline, not the default file"
    );
}

#[test]
fn inline_refuses_a_non_terminal_and_a_stdout_document() {
    let scratch = Scratch::new("inline-refusals");
    let input = sales(&scratch);

    // The test harness pipes stdout, so this is the non-terminal path.
    let output = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "--inline",
        ],
    );
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("--force-inline"));

    let output = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "--inline",
            "--force-inline",
            "-o",
            "-",
        ],
    );
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("-o -"));

    let output = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "--inline-style",
            "nope",
            "--force-inline",
        ],
    );
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("halfblock"));

    // `--emit-spec -` owns stdout just as `-o -` does.
    let output = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "--emit-spec",
            "-",
            "--inline",
            "--force-inline",
        ],
    );
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("emit-spec"));

    let output = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--x",
            "month",
            "--y",
            "revenue",
            "--no-inline",
            "--inline",
            "--force-inline",
        ],
    );
    assert_eq!(code(&output), 2);
    assert!(stderr(&output).contains("--no-inline"));
}

#[test]
fn an_unknown_extension_is_a_usage_error() {
    let scratch = Scratch::new("ext");
    let input = sales(&scratch);

    let output = run(
        &scratch,
        &[
            "plot",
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
    let output = run(&scratch, &["plot", "nope.csv", "--x", "a", "--y", "b"]);

    assert_eq!(code(&output), 3);
    assert!(stderr(&output).contains("nope.csv"));
}

// ---------------------------------------------------------------------------
// The invariant: a spec is the chart, not a description of one
// ---------------------------------------------------------------------------

#[test]
fn an_emitted_spec_renders_to_the_same_image() {
    let scratch = Scratch::new("roundtrip");
    let input = sales(&scratch);

    let plot = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "bar",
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
    assert_eq!(code(&plot), 0, "stderr: {}", stderr(&plot));

    let render = run(&scratch, &["render", "chart.json", "-o", "b.svg"]);
    assert_eq!(code(&render), 0, "stderr: {}", stderr(&render));

    let plotted = std::fs::read(scratch.join("a.svg")).expect("a.svg");
    let rendered = std::fs::read(scratch.join("b.svg")).expect("b.svg");
    assert_eq!(
        plotted, rendered,
        "render(emit-spec(plot)) must equal plot — there is a second build path somewhere"
    );
}

#[test]
fn a_spec_emitted_from_stdin_replays_through_stdin() {
    let scratch = Scratch::new("stdin-replay");

    let emitted = run_with_stdin(
        &scratch,
        &[
            "plot",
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
        &["render", spec_path.to_str().unwrap(), "-o", "-"],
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

    let output = run(&scratch, &["render", spec.to_str().unwrap(), "-o", "-"]);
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
