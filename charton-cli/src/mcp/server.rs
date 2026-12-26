//! MCP stdio loop: one JSON-RPC message per line on stdin/stdout, diagnostics
//! on stderr, lines longer than [`limits::MAX_MESSAGE_BYTES`] refused.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use charton_cli::limits;

use charton_cli::diag::Failure;

use super::protocol::{self, Message};
use super::tools::{self, Call, Content, Outcome};

/// Serve MCP over stdin/stdout until stdin closes.
///
/// # Errors
///
/// Fails when stdin cannot be read or stdout cannot be written.
pub fn serve(base: PathBuf) -> Result<(), Failure> {
    let stdin = std::io::stdin();
    let mut reader = std::io::BufReader::new(stdin.lock());
    let mut stdout = std::io::stdout().lock();
    let mut state = State::default();

    loop {
        let message = match read_line(&mut reader)? {
            Line::Eof => break,
            Line::TooLong => {
                let response = protocol::failure(
                    Value::Null,
                    protocol::INVALID_REQUEST,
                    format!(
                        "message exceeds the {} byte limit",
                        limits::MAX_MESSAGE_BYTES
                    ),
                );
                write_message(&mut stdout, &response)?;
                continue;
            }
            Line::Text(text) => text,
        };
        if message.trim().is_empty() {
            continue;
        }
        if let Some(response) = handle(&message, &base, &mut state) {
            write_message(&mut stdout, &response)?;
        }
        if state.closed {
            break;
        }
    }
    Ok(())
}

/// Session state: a `shutdown` request ends the loop after its response.
#[derive(Default)]
struct State {
    closed: bool,
}

enum Line {
    Eof,
    Text(String),
    TooLong,
}

fn read_line(reader: &mut impl BufRead) -> Result<Line, Failure> {
    let mut line: Vec<u8> = Vec::new();
    let mut overflow = false;
    let mut any = false;
    loop {
        let available = reader
            .fill_buf()
            .map_err(|error| Failure::data(format!("cannot read stdin: {error}")))?;
        if available.is_empty() {
            break;
        }
        any = true;
        if let Some(position) = available.iter().position(|byte| *byte == b'\n') {
            if !overflow {
                if line.len() + position > limits::MAX_MESSAGE_BYTES {
                    overflow = true;
                } else {
                    line.extend_from_slice(&available[..position]);
                }
            }
            reader.consume(position + 1);
            break;
        }
        let length = available.len();
        if !overflow {
            if line.len() + length > limits::MAX_MESSAGE_BYTES {
                overflow = true;
            } else {
                line.extend_from_slice(available);
            }
        }
        reader.consume(length);
    }
    if !any && !overflow && line.is_empty() {
        return Ok(Line::Eof);
    }
    if overflow {
        return Ok(Line::TooLong);
    }
    let text = String::from_utf8(line)
        .map_err(|error| Failure::data(format!("stdin is not UTF-8: {error}")))?;
    Ok(Line::Text(text))
}

fn handle(line: &str, base: &Path, state: &mut State) -> Option<Value> {
    let message: Message = match serde_json::from_str(line) {
        Ok(message) => message,
        Err(error) => {
            return Some(protocol::failure(
                Value::Null,
                protocol::PARSE_ERROR,
                format!("cannot parse the message: {error}"),
            ));
        }
    };

    if message.jsonrpc.as_deref() != Some("2.0") {
        return Some(protocol::failure(
            message.id.unwrap_or(Value::Null),
            protocol::INVALID_REQUEST,
            "jsonrpc must be \"2.0\"",
        ));
    }

    let method = message.method.unwrap_or_default();
    let params = message.params.unwrap_or(Value::Null);

    // A notification has no id and gets no answer. Requests are served even
    // before `initialized`: the client knows its own business, and refusing here
    // only turns a protocol slip into a mystery.
    let id = message.id?;

    let outcome = match method.as_str() {
        "initialize" => Ok(initialize_result(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_list() })),
        "tools/call" => call_tool(&params, base),
        "shutdown" => {
            state.closed = true;
            Ok(json!({}))
        }
        other => Err((
            protocol::METHOD_NOT_FOUND,
            format!("unknown method `{other}`"),
        )),
    };

    Some(match outcome {
        Ok(result) => protocol::success(id, result),
        Err((code, message)) => protocol::failure(id, code, message),
    })
}

fn initialize_result(params: &Value) -> Value {
    let requested = params.get("protocolVersion").and_then(Value::as_str);

    json!({
        "protocolVersion": protocol::negotiate(requested),
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "charton", "version": env!("CARGO_PKG_VERSION") },
        "instructions": "Charton turns a table into a chart. \
            Shortest path: describe_data on the table, then render_chart with \
            data + mark (or recipe) + the column names, plus output when a file is wanted. \
            render_chart renders, optionally saves (the extension picks svg/png/pdf) and \
            returns a PNG preview. \
            For full control (transforms, layers, facets) use get_schema → write a document → \
            validate_spec → render_spec. \
            Call list_recipes / list_marks / list_transforms / list_themes to discover what exists. \
            Everything is checked; nothing is guessed.",
    })
}

fn tool_list() -> Vec<Value> {
    tools::all()
        .iter()
        .map(|tool| {
            let mut entry = json!({
                "name": tool.name,
                "title": tool.title,
                "description": tool.description,
                "inputSchema": (tool.schema)(),
                "annotations": {
                    "readOnlyHint": tool.annotations.read_only,
                    "destructiveHint": tool.annotations.destructive,
                    "idempotentHint": tool.annotations.idempotent,
                    "openWorldHint": tool.annotations.open_world,
                },
            });
            if let Some(keys) = tool.output_keys {
                entry["outputSchema"] = tools::output_schema(Some(keys));
            }
            entry
        })
        .collect()
}

/// Run one tool. `Err` is a JSON-RPC error; a tool failure is in its result.
fn call_tool(params: &Value, base: &Path) -> Result<Value, (i32, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((protocol::INVALID_PARAMS, "`name` is missing".to_owned()))?;

    let tool = tools::find(name).ok_or((
        protocol::INVALID_PARAMS,
        format!(
            "unknown tool `{name}`; available: {}",
            tools::all()
                .iter()
                .map(|tool| tool.name)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    ))?;

    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    Ok(outcome_to_value((tool.call)(Call {
        arguments: &arguments,
        base,
        tool: tool.name,
    })))
}

fn outcome_to_value(outcome: Outcome) -> Value {
    let content: Vec<Value> = outcome
        .content
        .into_iter()
        .map(|content| match content {
            Content::Text(text) => json!({ "type": "text", "text": text }),
            Content::Image { data, mime } => {
                json!({ "type": "image", "data": data, "mimeType": mime })
            }
        })
        .collect();

    let mut result = json!({ "content": content, "isError": outcome.is_error });
    if let Some(structured) = outcome.structured {
        result["structuredContent"] = structured;
    }
    result
}

fn write_message(out: &mut impl Write, message: &Value) -> Result<(), Failure> {
    serde_json::to_writer(&mut *out, message)
        .map_err(|error| Failure::render(format!("cannot write a response: {error}")))?;
    out.write_all(b"\n")
        .and_then(|()| out.flush())
        .map_err(|error| Failure::render(format!("cannot write a response: {error}")))
}
