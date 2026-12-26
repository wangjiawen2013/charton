//! The MCP server driven over the real binary's stdin/stdout.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

/// A scratch directory that cleans itself up.
struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "charton-mcp-{}-{}-{name}",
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
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create fixture dir");
        }
        std::fs::write(&path, text).expect("write fixture");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

const SALES: &str = "month,revenue,region\nJan,12.5,east\nFeb,15,east\nMar,9.5,west\nApr,11,west\n";
const GEOJSON: &str = r#"{"type":"FeatureCollection","features":[
 {"type":"Feature","properties":{"name":"A","value":10},
  "geometry":{"type":"Polygon","coordinates":[[[0,0],[2,0],[2,2],[0,2],[0,0]]]}},
 {"type":"Feature","properties":{"name":"B","value":20},
  "geometry":{"type":"Polygon","coordinates":[[[3,0],[5,0],[5,2],[3,2],[3,0]]]}}
]}"#;

/// A running server, and the pipes to talk to it.
struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
}

impl Server {
    fn start(scratch: &Scratch) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_charton"))
            .arg("mcp")
            .arg("--cwd")
            .arg(&scratch.path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the server starts");

        let stdin = child.stdin.take().expect("stdin piped");
        let stdout = BufReader::new(child.stdout.take().expect("stdout piped"));
        Self {
            child,
            stdin: Some(stdin),
            stdout,
        }
    }

    /// Send a message and read exactly one response.
    fn exchange(&mut self, message: &Value) -> Value {
        self.send(message);
        self.read()
    }

    fn send(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().expect("stdin open");
        writeln!(stdin, "{message}")
            .and_then(|()| stdin.flush())
            .expect("write a message");
    }

    fn send_raw(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("stdin open");
        stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .and_then(|()| stdin.flush())
            .expect("write a raw line");
    }

    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.stdout
            .read_line(&mut line)
            .expect("read a response line");
        serde_json::from_str(&line)
            .unwrap_or_else(|error| panic!("stdout is not JSON ({error}): {line}"))
    }

    fn notify(&mut self, message: &Value) {
        self.send(message);
    }

    fn call(&mut self, id: i64, tool: &str, arguments: Value) -> Value {
        self.exchange(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": tool, "arguments": arguments },
        }))
    }

    fn still_alive(&mut self, id: i64) -> Value {
        self.exchange(&json!({"jsonrpc": "2.0", "id": id, "method": "ping"}))
    }

    fn initialise(&mut self) -> Value {
        self.exchange(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "0" },
            },
        }))
    }

    fn stderr_text(mut self) -> String {
        let mut stderr = self.child.stderr.take().expect("stderr piped");
        drop(self.stdin.take());
        let _ = self.child.wait();
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn is_error(response: &Value) -> bool {
    response["result"]["isError"].as_bool().expect("isError")
}

fn structured(response: &Value) -> &Value {
    &response["result"]["structuredContent"]
}

fn content_types(response: &Value) -> Vec<&str> {
    response["result"]["content"]
        .as_array()
        .expect("content array")
        .iter()
        .map(|block| block["type"].as_str().expect("content type"))
        .collect()
}

// ---------------------------------------------------------------------------
// Handshake, catalogue and annotations
// ---------------------------------------------------------------------------

#[test]
fn the_server_initialises_and_offers_nine_tools() {
    let scratch = Scratch::new("init");
    let mut server = Server::start(&scratch);

    let initialize = server.initialise();
    assert_eq!(initialize["jsonrpc"], "2.0");
    assert_eq!(initialize["result"]["serverInfo"]["name"], "charton");
    assert_eq!(initialize["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(
        initialize["result"]["capabilities"]["tools"]["listChanged"],
        false
    );
    assert!(
        initialize["result"]["instructions"]
            .as_str()
            .is_some_and(|text| text.contains("render_chart"))
    );

    server.notify(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));

    let list = server.exchange(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
    let tools = list["result"]["tools"].as_array().expect("tools array");
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().expect("name"))
        .collect();
    assert_eq!(names, charton_cli::catalog::TOOL_NAMES);

    let read_only = [
        "describe_data",
        "list_recipes",
        "list_marks",
        "list_transforms",
        "list_themes",
        "get_schema",
        "validate_spec",
    ];
    for tool in tools {
        let name = tool["name"].as_str().expect("name");
        assert_eq!(tool["inputSchema"]["type"], "object", "{name}");
        assert!(
            tool["title"]
                .as_str()
                .is_some_and(|title| !title.is_empty()),
            "{name} has no title"
        );
        assert!(
            tool["description"]
                .as_str()
                .is_some_and(|text| !text.is_empty()),
            "{name} has no description"
        );
        let annotations = &tool["annotations"];
        assert!(annotations["openWorldHint"] == false, "{name}");
        if read_only.contains(&name) {
            assert_eq!(annotations["readOnlyHint"], true, "{name}");
            assert_eq!(annotations["destructiveHint"], false, "{name}");
        } else {
            assert_eq!(annotations["readOnlyHint"], false, "{name}");
            assert_eq!(annotations["destructiveHint"], true, "{name}");
            assert_eq!(annotations["idempotentHint"], true, "{name}");
        }
        let output = &tool["outputSchema"];
        assert_eq!(output["type"], "object", "{name} outputSchema");
        assert!(
            output["anyOf"]
                .as_array()
                .is_some_and(|branches| branches.len() == 2),
            "{name} outputSchema must describe success and failure"
        );
    }
}

#[test]
fn list_tools_return_catalogues_with_examples() {
    let scratch = Scratch::new("catalogues");
    let mut server = Server::start(&scratch);

    let marks = server.call(1, "list_marks", json!({}));
    assert!(!is_error(&marks));
    let payload = structured(&marks);
    assert_eq!(payload["ok"], true);
    let marks = payload["marks"].as_array().expect("marks");
    assert_eq!(marks.len(), 17);
    let line = marks
        .iter()
        .find(|mark| mark["name"] == "line")
        .expect("line");
    assert_eq!(line["namespace"], "vega");
    assert_eq!(line["supported"], true);
    assert_eq!(line["required"], json!(["x", "y"]));
    assert!(line["example"]["encoding"]["x"]["field"].is_string());
    let params = line["params"].as_array().expect("params");
    assert!(params.iter().any(|param| {
        param["flag"] == "interpolation"
            && param["choices"]
                .as_array()
                .is_some_and(|choices| choices.iter().any(|c| c == "step"))
    }));

    let recipes = server.call(2, "list_recipes", json!({}));
    let payload = structured(&recipes);
    let recipes = payload["recipes"].as_array().expect("recipes");
    assert_eq!(recipes.len(), 10);
    let candlestick = recipes
        .iter()
        .find(|recipe| recipe["name"] == "candlestick")
        .expect("candlestick");
    assert_eq!(candlestick["inputs"][0]["flag"], "date");
    assert!(candlestick["example"]["data"]["values"].is_array());

    let transforms = server.call(3, "list_transforms", json!({}));
    assert_eq!(structured(&transforms)["field"], "transform");
    assert!(
        structured(&transforms)["transforms"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
    );

    let themes = server.call(4, "list_themes", json!({}));
    assert_eq!(structured(&themes)["field"], "theme");
    assert_eq!(structured(&themes)["themes"][0]["name"], "light");
}

#[test]
fn get_schema_defaults_to_core_and_focuses_a_mark() {
    let scratch = Scratch::new("schema");
    let mut server = Server::start(&scratch);

    let core = server.call(1, "get_schema", json!({}));
    assert!(!is_error(&core));
    let payload = structured(&core);
    assert_eq!(payload["tier"], "core");
    assert!(
        payload["schema"]["$id"]
            .as_str()
            .is_some_and(|id| id.contains("charton"))
    );
    let core_bytes = serde_json::to_string(&payload["schema"])
        .expect("json")
        .len();
    assert!(core_bytes <= 20 * 1024, "core schema is {core_bytes} bytes");
    assert_eq!(payload["examples"].as_array().map(Vec::len), Some(1));

    let full = server.call(2, "get_schema", json!({ "tier": "full" }));
    let full_payload = structured(&full);
    assert_eq!(full_payload["tier"], "full");
    assert!(
        serde_json::to_string(&full_payload["schema"])
            .expect("json")
            .len()
            > core_bytes
    );

    let focused = server.call(3, "get_schema", json!({ "mark": "line" }));
    let focused_payload = structured(&focused);
    assert_eq!(focused_payload["mark"]["name"], "line");
    assert_eq!(focused_payload["mark"]["required"], json!(["x", "y"]));
    assert_eq!(
        focused_payload["examples"].as_array().map(Vec::len),
        Some(1)
    );

    let unknown = server.call(4, "get_schema", json!({ "mark": "nope" }));
    assert!(is_error(&unknown));
    let errors = structured(&unknown)["errors"].as_array().expect("errors");
    assert_eq!(errors[0]["code"], "E_USAGE");
    assert!(
        errors[0]["expected"]
            .as_array()
            .is_some_and(|list| list.len() == 17)
    );
}

// ---------------------------------------------------------------------------
// Data
// ---------------------------------------------------------------------------

#[test]
fn describe_data_profiles_a_file_and_recommends_columns() {
    let scratch = Scratch::new("describe");
    scratch.write("sales.csv", SALES);
    let mut server = Server::start(&scratch);

    let response = server.call(1, "describe_data", json!({ "data": "sales.csv" }));
    assert!(!is_error(&response), "{response}");
    let payload = structured(&response);
    assert_eq!(payload["ok"], true);
    assert_eq!(payload["rows"], 4);

    let columns = payload["columns"].as_array().expect("columns");
    let revenue = columns
        .iter()
        .find(|column| column["name"] == "revenue")
        .expect("revenue");
    assert_eq!(revenue["type"], "continuous");
    assert_eq!(revenue["missing"], 0);
    assert_eq!(revenue["min"], 9.5);
    assert_eq!(revenue["max"], 15.0);

    let month = columns
        .iter()
        .find(|column| column["name"] == "month")
        .expect("month");
    assert_eq!(month["type"], "categorical");

    assert_eq!(payload["sample"][0]["month"], "Jan");
    let recommendations = &payload["recommendations"];
    assert_eq!(recommendations["x"][0], "month");
    assert_eq!(recommendations["y"][0], "revenue");
    assert_eq!(recommendations["color"][0], "region");

    // The document's `data` block spelling (`{"url": ...}`) is accepted too.
    let as_document = server.call(
        2,
        "describe_data",
        json!({ "data": { "url": "sales.csv" } }),
    );
    assert!(!is_error(&as_document), "{as_document}");
    assert_eq!(structured(&as_document)["rows"], 4);

    // Every recommendation names a real column.
    let names: Vec<&str> = columns
        .iter()
        .filter_map(|column| column["name"].as_str())
        .collect();
    for channel in ["x", "y", "color", "facet"] {
        for name in recommendations[channel].as_array().expect("array") {
            assert!(
                names.contains(&name.as_str().expect("name")),
                "recommended `{name}` is not a column"
            );
        }
    }
}

#[test]
fn describe_data_accepts_inline_rows_and_bounds_the_sample() {
    let scratch = Scratch::new("describe-inline");
    scratch.write("sales.csv", SALES);
    let mut server = Server::start(&scratch);

    let inline = json!({ "values": [
        {"a": 1, "b": "x"}, {"a": 2, "b": "y"}, {"a": 3, "b": "x"}
    ]});
    let response = server.call(
        1,
        "describe_data",
        json!({ "data": inline, "sample_rows": 99 }),
    );
    assert!(!is_error(&response), "{response}");
    let payload = structured(&response);
    assert_eq!(payload["rows"], 3);
    assert!(
        payload["sample"]
            .as_array()
            .is_some_and(|rows| rows.len() == 3),
        "sample_rows is capped at the table size"
    );

    let missing = server.call(2, "describe_data", json!({ "data": "no-sales.csv" }));
    assert!(is_error(&missing));
    let errors = structured(&missing)["errors"].as_array().expect("errors");
    assert_eq!(errors[0]["code"], "E_IO");
    assert!(
        errors[0]["hint"]
            .as_str()
            .is_some_and(|hint| hint.contains("sales.csv")),
        "{errors:?}"
    );
}

#[test]
fn unknown_arguments_and_bad_columns_name_the_candidates() {
    let scratch = Scratch::new("args");
    scratch.write("sales.csv", SALES);
    let mut server = Server::start(&scratch);

    let unknown = server.call(
        1,
        "render_chart",
        json!({ "data": "sales.csv", "mark": "line", "x": "month", "y": "revenue", "bogus": 1 }),
    );
    assert!(is_error(&unknown));
    let errors = structured(&unknown)["errors"].as_array().expect("errors");
    assert_eq!(errors[0]["code"], "E_USAGE");
    assert!(
        errors[0]["expected"]
            .as_array()
            .is_some_and(|list| list.iter().any(|v| v == "x"))
    );

    let bad_column = server.call(
        2,
        "render_chart",
        json!({ "data": "sales.csv", "mark": "line", "x": "month", "y": "profit", "preview": false }),
    );
    assert!(is_error(&bad_column));
    let errors = structured(&bad_column)["errors"]
        .as_array()
        .expect("errors");
    assert_eq!(errors[0]["code"], "E_DATA_FIELD");
    assert_eq!(errors[0]["at"], "/encoding/y/field");

    let bad_value = server.call(
        3,
        "render_chart",
        json!({ "data": "sales.csv", "mark": "bar", "x": "month", "y": "revenue", "stack": "sideways" }),
    );
    assert!(is_error(&bad_value));
    let errors = structured(&bad_value)["errors"].as_array().expect("errors");
    assert_eq!(errors[0]["code"], "E_USAGE");
    assert!(
        errors[0]["expected"]
            .as_array()
            .is_some_and(|list| list.iter().any(|v| v == "zero"))
    );
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

#[test]
fn render_chart_writes_the_file_returns_a_preview_and_reports_overwrites() {
    let scratch = Scratch::new("chart");
    scratch.write("sales.csv", SALES);
    let mut server = Server::start(&scratch);

    let response = server.call(
        1,
        "render_chart",
        json!({
            "data": "sales.csv",
            "mark": "line",
            "x": "month",
            "y": "revenue",
            "color": "region",
            "output": "out/new/revenue.png",
        }),
    );
    assert!(!is_error(&response), "{response}");
    assert_eq!(content_types(&response), ["image", "text"]);
    let image = &response["result"]["content"][0];
    assert_eq!(image["mimeType"], "image/png");
    assert!(image["data"].as_str().is_some_and(|data| !data.is_empty()));

    let payload = structured(&response);
    assert_eq!(payload["ok"], true);
    let saved = &payload["saved"];
    let path = PathBuf::from(saved["path"].as_str().expect("path"));
    assert!(path.is_absolute(), "{path:?}");
    assert!(path.exists(), "the file was not written");
    assert_eq!(saved["format"], "png");
    assert_eq!(saved["overwritten"], false);
    assert!(saved["bytes"].as_u64().is_some_and(|bytes| bytes > 0));
    assert_eq!(payload["summary"]["mark"], "line");
    assert_eq!(payload["summary"]["rows"], 4);
    assert_eq!(payload["summary"]["width"], 800);
    assert_eq!(
        payload["spec"]["data"]["url"],
        path_is_absolute(&scratch, "sales.csv")
    );

    // Same call again: overwrite is reported, preview false drops the image.
    let again = server.call(
        2,
        "render_chart",
        json!({
            "data": "sales.csv",
            "mark": "line",
            "x": "month",
            "y": "revenue",
            "color": "region",
            "output": "out/new/revenue.png",
            "preview": false,
        }),
    );
    assert!(!is_error(&again), "{again}");
    assert_eq!(content_types(&again), ["text"]);
    let payload = structured(&again);
    assert_eq!(payload["saved"]["overwritten"], true);
    assert_eq!(payload["saved"]["bytes"], saved["bytes"]);
}

fn path_is_absolute(scratch: &Scratch, name: &str) -> String {
    let path = scratch.path.join(name);
    let canonical = path.canonicalize().unwrap_or(path);
    let text = canonical.display().to_string();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}

#[test]
fn render_chart_accepts_inline_data_and_recipes() {
    let scratch = Scratch::new("recipes");
    let mut server = Server::start(&scratch);

    let inline = json!([
        {"category": "a", "start": 1, "end": 4},
        {"category": "b", "start": 2, "end": 3}
    ]);
    let response = server.call(
        1,
        "render_chart",
        json!({
            "data": inline,
            "recipe": "dumbbell",
            "category": "category",
            "start": "start",
            "end": "end",
            "preview": false,
        }),
    );
    assert!(!is_error(&response), "{response}");
    let payload = structured(&response);
    assert_eq!(payload["saved"], Value::Null);
    assert_eq!(payload["summary"]["mark"], "dumbbell");
    assert_eq!(payload["summary"]["rows"], 2);
    assert!(payload["spec"]["data"]["values"].is_array());
    assert_eq!(payload["spec"]["charton"]["flip"], true);

    let missing_column = server.call(
        2,
        "render_chart",
        json!({ "data": inline, "recipe": "dumbbell", "category": "category", "preview": false }),
    );
    assert!(is_error(&missing_column));
    let errors = structured(&missing_column)["errors"]
        .as_array()
        .expect("errors");
    assert_eq!(errors[0]["code"], "E_USAGE");
    assert!(
        errors[0]["expected"]
            .as_array()
            .is_some_and(|list| list.iter().any(|value| value == "start"))
    );
}

#[test]
fn render_chart_writes_svg_and_pdf_by_extension() {
    let scratch = Scratch::new("formats");
    scratch.write("sales.csv", SALES);
    let mut server = Server::start(&scratch);

    let svg = server.call(
        1,
        "render_chart",
        json!({
            "data": "sales.csv", "mark": "bar", "x": "region", "y": "revenue",
            "output": "chart.svg", "preview": false,
        }),
    );
    assert!(!is_error(&svg), "{svg}");
    let path = PathBuf::from(structured(&svg)["saved"]["path"].as_str().expect("path"));
    let text = std::fs::read_to_string(&path).expect("svg");
    assert!(text.starts_with("<svg"), "{text:?}");
    assert_eq!(structured(&svg)["saved"]["format"], "svg");

    let pdf = server.call(
        2,
        "render_chart",
        json!({
            "data": "sales.csv", "mark": "bar", "x": "region", "y": "revenue",
            "output": "chart.pdf", "preview": false,
        }),
    );
    assert!(!is_error(&pdf), "{pdf}");
    let path = PathBuf::from(structured(&pdf)["saved"]["path"].as_str().expect("path"));
    let bytes = std::fs::read(&path).expect("pdf");
    assert!(bytes.starts_with(b"%PDF"), "not a PDF");

    let bad_extension = server.call(
        3,
        "render_chart",
        json!({
            "data": "sales.csv", "mark": "bar", "x": "region", "y": "revenue",
            "output": "chart.gif", "preview": false,
        }),
    );
    assert!(is_error(&bad_extension));
    let errors = structured(&bad_extension)["errors"]
        .as_array()
        .expect("errors");
    assert_eq!(errors[0]["code"], "E_USAGE");
    assert_eq!(errors[0]["expected"], json!(["svg", "png", "pdf"]));
}

#[test]
fn render_chart_honours_the_presentation_arguments() {
    let scratch = Scratch::new("presentation");
    scratch.write("sales.csv", SALES);
    let mut server = Server::start(&scratch);

    let sized = server.call(
        1,
        "render_chart",
        json!({
            "data": "sales.csv", "mark": "line", "x": "month", "y": "revenue",
            "width": 640, "height": 480, "theme": "dark", "preview": false,
        }),
    );
    assert!(!is_error(&sized), "{sized}");
    assert_eq!(structured(&sized)["summary"]["width"], 640);
    assert_eq!(structured(&sized)["summary"]["height"], 480);

    let too_wide = server.call(
        2,
        "render_chart",
        json!({
            "data": "sales.csv", "mark": "line", "x": "month", "y": "revenue",
            "width": 9000, "preview": false,
        }),
    );
    assert!(is_error(&too_wide));
    let errors = structured(&too_wide)["errors"].as_array().expect("errors");
    assert_eq!(errors[0]["code"], "E_LIMIT");
}

#[test]
fn render_spec_reads_a_spec_file_and_resolves_its_data_beside_it() {
    let scratch = Scratch::new("render-spec-file");
    scratch.write("charts/sales.csv", SALES);
    let spec = scratch.write(
        "charts/spec.json",
        r#"{
            "data": { "url": "sales.csv" },
            "mark": "line",
            "encoding": { "x": { "field": "month" }, "y": { "field": "revenue" } }
        }"#,
    );
    let mut server = Server::start(&scratch);

    let response = server.call(
        1,
        "render_spec",
        json!({ "spec": spec.display().to_string(), "output": "rendered.svg", "preview": false }),
    );
    assert!(!is_error(&response), "{response}");
    let payload = structured(&response);
    assert_eq!(payload["saved"]["format"], "svg");
    assert_eq!(
        PathBuf::from(payload["saved"]["path"].as_str().expect("path")),
        scratch.path.join("rendered.svg")
    );
    assert_eq!(payload["summary"]["rows"], 4);
}

#[test]
fn render_spec_returns_a_png_preview_by_default() {
    let scratch = Scratch::new("render-spec");
    scratch.write("sales.csv", SALES);
    let mut server = Server::start(&scratch);

    let spec = json!({
        "data": { "url": "sales.csv" },
        "mark": "line",
        "encoding": { "x": { "field": "month" }, "y": { "field": "revenue" } }
    });
    let response = server.call(1, "render_spec", json!({ "spec": spec }));
    assert!(!is_error(&response), "{response}");
    assert_eq!(content_types(&response), ["image", "text"]);
    assert_eq!(response["result"]["content"][0]["mimeType"], "image/png");
    assert_eq!(structured(&response)["saved"], Value::Null);
    assert_eq!(structured(&response)["summary"]["mark"], "line");

    let no_preview = server.call(
        2,
        "render_spec",
        json!({
            "spec": spec,
            "width": 640,
            "height": 480,
            "font_scale": 1.0,
            "theme": "light",
            "preview": false,
        }),
    );
    assert!(!is_error(&no_preview), "{no_preview}");
    assert_eq!(content_types(&no_preview), ["text"]);
    assert_eq!(structured(&no_preview)["summary"]["width"], 640);
}

#[test]
fn render_spec_renders_geo_documents() {
    let scratch = Scratch::new("geo");
    scratch.write("world.geojson", GEOJSON);
    let mut server = Server::start(&scratch);

    let geo = server.call(
        1,
        "render_spec",
        json!({ "spec": {
            "data": { "url": "world.geojson" },
            "charton": { "mark": "polygon", "coord": "geo" },
            "encoding": { "color": { "field": "value" } }
        }, "preview": false }),
    );
    assert!(!is_error(&geo), "{geo}");
    assert_eq!(structured(&geo)["ok"], true);
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

#[test]
fn validate_spec_returns_actionable_diagnostics() {
    let scratch = Scratch::new("validate");
    scratch.write("sales.csv", SALES);
    let mut server = Server::start(&scratch);

    let response = server.call(
        1,
        "validate_spec",
        json!({ "spec": {
            "data": { "url": "sales.csv" },
            "mark": "linee",
            "encoding": { "x": { "field": "month" } }
        }}),
    );
    assert!(is_error(&response), "a bad spec must be a tool error");
    let errors = structured(&response)["errors"].as_array().expect("errors");
    assert_eq!(errors[0]["code"], "E_UNKNOWN_MARK");
    assert_eq!(errors[0]["at"], "/mark");
    assert_eq!(errors[0]["hint"], "Did you mean `line`?");

    let ok = server.call(
        2,
        "validate_spec",
        json!({ "spec": {
            "data": { "url": "sales.csv" },
            "mark": "line",
            "encoding": { "x": { "field": "month" }, "y": { "field": "revenue" } }
        }}),
    );
    assert!(!is_error(&ok), "{ok}");
    assert_eq!(structured(&ok), &json!({"ok": true, "errors": []}));
}

#[test]
fn validate_spec_checks_the_data_it_can_find() {
    let scratch = Scratch::new("validate-data");
    scratch.write("sales.csv", SALES);
    let mut server = Server::start(&scratch);

    // The spec names its data: the check covers the columns.
    let response = server.call(
        1,
        "validate_spec",
        json!({ "spec": {
            "data": { "url": "sales.csv" },
            "mark": "line",
            "encoding": { "x": { "field": "month" }, "y": { "field": "profit" } }
        }}),
    );
    assert!(is_error(&response));
    let errors = structured(&response)["errors"].as_array().expect("errors");
    assert_eq!(errors[0]["code"], "E_DATA_FIELD");
    assert_eq!(errors[0]["at"], "/encoding/y/field");

    // An explicit `data` overrides the spec's own source.
    let override_response = server.call(
        2,
        "validate_spec",
        json!({
            "spec": {
                "data": { "url": "missing.csv" },
                "mark": "line",
                "encoding": { "x": { "field": "month" }, "y": { "field": "profit" } }
            },
            "data": "sales.csv",
        }),
    );
    assert!(is_error(&override_response));
    let errors = structured(&override_response)["errors"]
        .as_array()
        .expect("errors");
    assert_eq!(errors[0]["code"], "E_DATA_FIELD");

    // A spec file resolves its data.url relative to the spec file.
    scratch.write("charts/sales.csv", SALES);
    let spec = scratch.write(
        "charts/spec.json",
        r#"{
            "data": { "url": "sales.csv" },
            "mark": "line",
            "encoding": { "x": { "field": "month" }, "y": { "field": "revenue" } }
        }"#,
    );
    let ok = server.call(
        3,
        "validate_spec",
        json!({ "spec": spec.display().to_string() }),
    );
    assert!(!is_error(&ok), "{ok}");

    // A spec that names no data is reported by the validator as missing data.
    let structural = server.call(
        4,
        "validate_spec",
        json!({ "spec": { "mark": "line", "encoding": { "x": { "field": "a" }, "y": { "field": "b" } } } }),
    );
    assert!(is_error(&structural), "{structural}");
    let errors = structured(&structural)["errors"]
        .as_array()
        .expect("errors");
    assert_eq!(errors[0]["code"], "E_MISSING_FIELD");
    assert_eq!(errors[0]["at"], "/data");
}

// ---------------------------------------------------------------------------
// Protocol behaviour
// ---------------------------------------------------------------------------

#[test]
fn protocol_mistakes_are_jsonrpc_errors_and_the_server_survives() {
    let scratch = Scratch::new("protocol");
    let mut server = Server::start(&scratch);

    let unknown_method = server.exchange(&json!({
        "jsonrpc": "2.0", "id": 1, "method": "resources/list",
    }));
    assert_eq!(unknown_method["error"]["code"], -32601);

    let unknown_tool = server.call(2, "nope", json!({}));
    assert_eq!(unknown_tool["error"]["code"], -32602);

    server.send_raw("{not json");
    let parse_error = server.read();
    assert_eq!(parse_error["error"]["code"], -32700);

    // An oversized message is refused before it is parsed, and the loop goes on.
    let huge = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"ping","params":{{"pad":"{}"}}}}"#,
        "x".repeat(9 * 1024 * 1024)
    );
    server.send_raw(&huge);
    let too_long = server.read();
    assert_eq!(too_long["error"]["code"], -32600);
    assert!(
        too_long["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("limit"))
    );

    let alive = server.still_alive(4);
    assert_eq!(alive["result"], json!({}));

    server.notify(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
}

#[test]
fn reads_and_writes_leave_audit_lines_on_stderr_only() {
    let scratch = Scratch::new("audit");
    scratch.write("sales.csv", SALES);
    let mut server = Server::start(&scratch);

    let response = server.call(
        1,
        "render_chart",
        json!({
            "data": "sales.csv", "mark": "line", "x": "month", "y": "revenue",
            "output": "audit.svg", "preview": false,
        }),
    );
    assert!(!is_error(&response), "{response}");

    let stderr = server.stderr_text();
    let events: Vec<Value> = stderr
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["event"] == "mcp.io")
        .collect();
    assert!(
        events
            .iter()
            .any(|event| event["op"] == "read" && event["ok"] == true),
        "{stderr}"
    );
    assert!(
        events
            .iter()
            .any(|event| event["op"] == "write" && event["ok"] == true),
        "{stderr}"
    );
    for event in &events {
        assert!(event["tool"].is_string());
        assert!(event["path"].is_string());
        assert!(event["bytes"].is_u64());
    }
}

#[test]
fn absolute_paths_outside_the_cwd_are_read_and_written() {
    let scratch = Scratch::new("outside");
    let other = Scratch::new("elsewhere");
    let input = other.write("sales.csv", SALES);
    let output = other.path.join("nested").join("chart.svg");
    let mut server = Server::start(&scratch);

    let response = server.call(
        1,
        "render_chart",
        json!({
            "data": input.display().to_string(),
            "mark": "bar",
            "x": "region",
            "y": "revenue",
            "output": output.display().to_string(),
            "preview": false,
        }),
    );
    assert!(!is_error(&response), "{response}");
    assert!(output.exists(), "absolute output path was not written");
}
