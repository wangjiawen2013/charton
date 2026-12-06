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

/// `--theme` is the CLI's spelling of the plugin flag, with the same values and
/// the same precedence: an explicit preset wins, a document's own theme is kept
/// when the flag is absent, and `auto` follows the destination.
#[test]
fn theme_is_a_presentation_flag_on_both_commands() {
    let scratch = Scratch::new("theme");
    let input = sales(&scratch);

    let dark = run(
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
            "--theme",
            "dark",
            "-o",
            "dark.svg",
        ],
    );
    assert_eq!(code(&dark), 0, "stderr: {}", stderr(&dark));
    let dark_svg = std::fs::read_to_string(scratch.join("dark.svg")).unwrap();
    assert!(
        dark_svg.contains("fill=\"rgba(30,30,46,1.000)\""),
        "dark must use the shared dark preset"
    );

    // The flag and the document's `theme` reach the same chart.
    let spec = run(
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
            .contains("rgba(30,30,46,1.000)")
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
fn plot_reads_stdin_and_emits_the_chart_with_raw() {
    let scratch = Scratch::new("stdin");
    let output = run_with_stdin(
        &scratch,
        &["plot", "-", "--x", "month", "--y", "revenue", "--raw"],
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
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "bar",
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

/// A terminal cell cannot rotate a glyph, so the text renderer's one deliberate
/// divergence from the image backends is a horizontal y-axis title above the
/// plot. Every image renderer keeps the rotated title.
#[test]
fn the_text_renderer_writes_the_y_title_horizontally() {
    let scratch = Scratch::new("inline-y-title");
    let input = sales(&scratch);

    let output = run(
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
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "line",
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
        "plot",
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
        "plot",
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
            "plot",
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
// The marks: the README's table, driven
// ---------------------------------------------------------------------------

/// One command per mark, with the channels the README says the mark needs.
///
/// The list is the contract behind the "Marks" table: a mark whose required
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
        ("beeswarm", &points, &["-x", "group", "-y", "score"]),
        ("line", &points, &["-x", "x", "-y", "y", "-c", "group"]),
        ("area", &points, &["-x", "x", "-y", "y"]),
        ("bar", &groups, &["-x", "g", "-y", "v"]),
        (
            "bar",
            &groups,
            &["-x", "g", "-y", "v", "-c", "g", "--stack", "stacked"],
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
        let mut argv = vec![
            "plot".to_owned(),
            input.to_str().unwrap().to_owned(),
            "--mark".to_owned(),
            (*mark).to_owned(),
        ];
        argv.extend(args.iter().map(|arg| (*arg).to_owned()));
        argv.extend(["-o".to_owned(), image.clone(), "--force".to_owned()]);

        let borrowed: Vec<&str> = argv.iter().map(String::as_str).collect();
        let output = run(&scratch, &borrowed);
        assert_eq!(
            code(&output),
            0,
            "`--mark {mark} {}` failed: {}",
            args.join(" "),
            stderr(&output)
        );
        let svg = std::fs::read_to_string(scratch.join(&image)).expect("an SVG");
        assert!(svg.contains("<svg"), "`--mark {mark}` drew no SVG");
    }
}

/// `--mark` takes the hyphenated spelling the Nushell plugin uses as a
/// subcommand: `charton density-2d` is `--mark density-2d` here.
#[test]
fn mark_names_accept_the_hyphenated_spelling() {
    let scratch = Scratch::new("mark-alias");
    let heat = scratch.write("heat.csv", HEAT);

    let output = run(
        &scratch,
        &[
            "plot",
            heat.to_str().unwrap(),
            "--mark",
            "density-2d",
            "-x",
            "x",
            "-y",
            "y",
            "-o",
            "density.svg",
        ],
    );
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
}

/// A missing channel is named, with what the mark needs — not "internal error".
#[test]
fn a_missing_channel_says_which_one() {
    let scratch = Scratch::new("missing-channel");
    let points = scratch.write("points.csv", POINTS);

    let output = run(
        &scratch,
        &[
            "plot",
            points.to_str().unwrap(),
            "--mark",
            "point",
            "-x",
            "x",
        ],
    );
    assert_eq!(code(&output), 4);
    assert!(
        stderr(&output).contains("needs a `y` channel"),
        "stderr: {}",
        stderr(&output)
    );

    // A bar is drawn over a band, so a continuous x is reported as such.
    let output = run(
        &scratch,
        &[
            "plot",
            points.to_str().unwrap(),
            "--mark",
            "bar",
            "-x",
            "x",
            "-y",
            "y",
        ],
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

    let output = run(
        &scratch,
        &["plot", map.to_str().unwrap(), "--mark", "polygon"],
    );
    assert_eq!(code(&output), 2);
    assert!(
        stderr(&output).contains("--mark polygon --coord geo"),
        "stderr: {}",
        stderr(&output)
    );
}

/// `render` and `validate` take a document on stdin, the way `plot` takes a
/// table — so `-` means stdin in all three commands.
#[test]
fn render_and_validate_read_a_document_from_stdin() {
    let scratch = Scratch::new("stdin-spec");
    let input = scratch.write("groups.csv", GROUPS);

    let emitted = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "point",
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
// The vocabulary: one name, one meaning, both front-ends
// ---------------------------------------------------------------------------

/// Every flag the shared coverage table says `plot` lowers into the document
/// must, when given its sample value, put that value where the table says.
///
/// The table lives in `charton_cli::vocabulary`; the Nushell plugin checks its
/// own signatures against the same rows. This is the half of the contract a
/// shell can prove on its own: the flag is not decorative, and the document
/// field it claims is the one it writes.
#[test]
fn plot_fills_the_document_field_the_coverage_table_names() {
    let scratch = Scratch::new("coverage");
    let input = scratch.write("groups.csv", GROUPS);
    let input = input.to_str().expect("a utf-8 path");

    let mut checked = 0;
    for flag in charton_cli::vocabulary::plot_flags() {
        let (Some(sample), false) = (flag.sample, flag.document.is_empty()) else {
            continue;
        };
        checked += 1;

        let mut args: Vec<String> = vec!["plot".into(), input.to_owned()];
        // `--mark` is the mark itself; everything else is drawn with `point`.
        if flag.name != "mark" {
            args.extend(["--mark".to_owned(), "point".to_owned()]);
        }
        for pair in flag.needs.chunks(2) {
            args.push(format!("--{}", pair[0]));
            args.push(pair[1].to_owned());
        }
        args.push(format!("--{}", flag.name));
        args.push(sample.to_owned());
        // A flag that is not itself an axis gets both axes, so the document is
        // one the validator could accept.
        if !matches!(flag.name, "x" | "y") {
            args.extend([
                "--x".to_owned(),
                "g".to_owned(),
                "--y".to_owned(),
                "v".to_owned(),
            ]);
        }
        args.extend(["--emit-spec".to_owned(), "-".to_owned()]);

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
        let expected = flag.document_value().expect("the table names a value");
        // A numeric sample is a JSON number; anything else is a string.
        let expected: serde_json::Value = serde_json::from_str(expected)
            .unwrap_or_else(|_| serde_json::Value::String(expected.to_owned()));
        assert_eq!(
            found, &expected,
            "`--{} {sample}` filled {} with {found}, but the table says {expected}",
            flag.name, flag.document
        );
    }

    assert!(
        checked >= 15,
        "the table only exercised {checked} flags; is the sample set complete?"
    );
}

/// The two spellings of a stacking mode are one request, so the document says
/// the same thing either way — and it says it with the document's own word.
#[test]
fn stacked_and_zero_are_the_same_document() {
    let scratch = Scratch::new("stack-spelling");
    let input = scratch.write("groups.csv", GROUPS);

    let mut documents = Vec::new();
    for mode in ["stacked", "zero"] {
        let output = run(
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
        assert_eq!(document["encoding"]["y"]["stack"], "zero", "--stack {mode}");
        documents.push(document);
    }
    assert_eq!(documents[0], documents[1], "one request, one document");
}

/// `--aggregate` takes the words the plugin takes, and overrides the sum that
/// `bar` writes down by default.
#[test]
fn aggregate_overrides_the_default_bar_sum() {
    let scratch = Scratch::new("aggregate");
    let input = scratch.write("groups.csv", GROUPS);

    for (written, expected) in [
        ("mean", "mean"),
        ("avg", "mean"),
        ("average", "mean"),
        ("median", "median"),
        ("count", "count"),
    ] {
        let output = run(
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

/// `--bins` is one name for the count every binning mark understands: the
/// bin count for `hist`/`rect`, the grid size for `density_2d`, the iso-levels
/// for `contour`. The document writes each to the field the plugin's explicit
/// flag writes, so the two shells cannot disagree about what it means.
#[test]
fn bins_is_the_count_for_every_mark_that_takes_one() {
    let scratch = Scratch::new("bins-alias");
    let points = scratch.write("points.csv", POINTS);
    let heat = scratch.write("heat.csv", HEAT);

    let density = run(
        &scratch,
        &[
            "plot",
            points.to_str().unwrap(),
            "--mark",
            "density_2d",
            "-x",
            "x",
            "-y",
            "y",
            "--bins",
            "20",
            "--emit-spec",
            "-",
            "-o",
            "density.svg",
        ],
    );
    assert_eq!(code(&density), 0, "stderr: {}", stderr(&density));
    let document: serde_json::Value = serde_json::from_str(&stdout(&density)).unwrap();
    assert_eq!(document["charton"]["gridSize"], 20);
    assert_eq!(document["encoding"]["x"].get("bin"), None);

    let contour = run(
        &scratch,
        &[
            "plot",
            heat.to_str().unwrap(),
            "--mark",
            "contour",
            "-x",
            "x",
            "-y",
            "y",
            "--z",
            "z",
            "--bins",
            "12",
            "--emit-spec",
            "-",
            "-o",
            "contour.svg",
        ],
    );
    assert_eq!(code(&contour), 0, "stderr: {}", stderr(&contour));
    let document: serde_json::Value = serde_json::from_str(&stdout(&contour)).unwrap();
    assert_eq!(document["charton"]["levels"], 12);
    assert_eq!(document["encoding"]["x"].get("bin"), None);
}

/// `--bins` bins the x channel, and the chart it describes renders.
#[test]
fn bins_round_trips_through_the_document() {
    let scratch = Scratch::new("bins");
    let input = scratch.write("groups.csv", GROUPS);

    let plot = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "hist",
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
    assert_eq!(code(&plot), 0, "stderr: {}", stderr(&plot));
    let document: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(scratch.join("hist.json")).unwrap())
            .expect("valid JSON");
    assert_eq!(document["encoding"]["x"]["bin"]["maxbins"], 5);

    let render = run(&scratch, &["render", "hist.json", "-o", "render.svg"]);
    assert_eq!(code(&render), 0, "stderr: {}", stderr(&render));
    assert_eq!(
        std::fs::read(scratch.join("hist.svg")).unwrap(),
        std::fs::read(scratch.join("render.svg")).unwrap(),
        "render(emit-spec(plot)) must equal plot"
    );
}

/// A facet wraps the same chart into panels, and replays from its document.
#[test]
fn facet_wrap_round_trips_through_the_document() {
    let scratch = Scratch::new("facet");
    let input = scratch.write("groups.csv", GROUPS);

    let plot = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "point",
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
    assert_eq!(code(&plot), 0, "stderr: {}", stderr(&plot));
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
        "render(emit-spec(plot)) must equal plot"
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
            "plot",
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

/// A flag that exists on the other front-end is answered, not just rejected:
/// the hint names the shell spelling, or says where the flag lives.
#[test]
fn a_plugin_only_flag_gets_a_hint() {
    let scratch = Scratch::new("hint");
    let input = sales(&scratch);

    let output = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "-x",
            "month",
            "-y",
            "revenue",
            "--layout",
            "beeswarm",
        ],
    );
    assert_eq!(code(&output), 2);
    let message = stderr(&output);
    assert!(
        message.contains("`--layout` is a Nushell plugin flag"),
        "stderr: {message}"
    );

    // A concept the shell spells differently gets the shell's spelling.
    let output = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "polygon",
            "--geojson",
            "world.geojson",
        ],
    );
    assert_eq!(code(&output), 2);
    assert!(
        stderr(&output).contains("`INPUT`"),
        "stderr: {}",
        stderr(&output)
    );

    // A typo is not a front-end gap: clap's message is the whole answer.
    let output = run(
        &scratch,
        &[
            "plot",
            input.to_str().unwrap(),
            "-x",
            "month",
            "-y",
            "revenue",
            "--stak",
        ],
    );
    assert_eq!(code(&output), 2);
    assert!(
        !stderr(&output).contains("hint:"),
        "a typo must not get a front-end hint: {}",
        stderr(&output)
    );
}

/// A mode the vocabulary does not have is named, with the set that does.
#[test]
fn an_unknown_mode_lists_the_vocabulary() {
    let scratch = Scratch::new("bad-mode");
    let input = scratch.write("groups.csv", GROUPS);

    let output = run(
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
            "plot",
            input.to_str().unwrap(),
            "--mark",
            "bar",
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
