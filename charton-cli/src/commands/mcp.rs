//! `charton mcp` serves the tools over stdio; `charton mcp init` /
//! `--print-config` writes or prints an `mcpServers.charton` entry.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use charton_cli::diag::Failure;

use crate::cli::{McpArgs, McpInitArgs};
use crate::mcp;
use crate::output;

/// Run `charton mcp`.
///
/// # Errors
///
/// Fails when `--cwd` is not a directory or the transport fails.
pub fn run(args: McpArgs) -> Result<(), Failure> {
    let base = charton_cli::paths::absolutize(&args.cwd);
    if !base.is_dir() {
        return Err(Failure::usage(format!(
            "`--cwd {}` is not a directory",
            base.display()
        )));
    }
    mcp::serve(base)
}

/// Run `charton mcp init` or `charton mcp --print-config`.
///
/// # Errors
///
/// Fails when the target config file is not valid JSON, or cannot be written.
pub fn init(args: McpInitArgs) -> Result<(), Failure> {
    let base = charton_cli::paths::absolutize(&args.cwd);
    let entry = server_entry(&base)?;

    // Print the entry for any client without touching a config file.
    if args.client == "generic" || args.print_only {
        let snippet = json!({ "mcpServers": { "charton": entry } });
        return print_json(&snippet, args.json);
    }

    let target = config_path(&args.client, &args.scope, &base)?;
    let mut root = match target.exists().then_some(&target) {
        Some(path) => read_object(path)?,
        None => Map::new(),
    };
    let servers = root
        .entry("mcpServers".to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(servers) = servers.as_object_mut() else {
        return Err(Failure::usage(format!(
            "{} has a non-object `mcpServers`; left untouched",
            target.display()
        )));
    };
    servers.insert("charton".to_owned(), entry.clone());

    if args.print_only {
        let snippet = json!({
            "mcpServers": { "charton": entry },
            "path": target.display().to_string(),
        });
        return print_json(&snippet, args.json);
    }
    let mut text = serde_json::to_string_pretty(&Value::Object(root))
        .map_err(|error| Failure::render(format!("cannot serialise the config: {error}")))?;
    text.push('\n');
    let written = charton_cli::paths::write_atomic(
        &target,
        text.as_bytes(),
        charton_cli::limits::MAX_DOCUMENT_BYTES,
        None,
    )?;
    let target = written.path;

    if args.json {
        let value = json!({
            "ok": true,
            "path": target.display().to_string(),
            "config": { "mcpServers": { "charton": entry } },
        });
        return print_json(&value, true);
    }
    eprintln!("wrote {}", target.display());
    Ok(())
}

fn server_entry(base: &Path) -> Result<Value, Failure> {
    let exe = std::env::current_exe()
        .map_err(|error| Failure::render(format!("cannot find the charton executable: {error}")))?;
    Ok(json!({
        "command": exe.display().to_string(),
        "args": ["mcp", "--cwd", base.display().to_string()],
    }))
}

fn config_path(client: &str, scope: &str, base: &Path) -> Result<PathBuf, Failure> {
    let home = || -> Result<PathBuf, Failure> {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| {
                Failure::usage("cannot find the home directory; set HOME or USERPROFILE")
            })
    };
    let path = match (client, scope) {
        ("pi", "project") => base.join(".pi").join("mcp.json"),
        ("pi", _) => home()?.join(".pi").join("agent").join("mcp.json"),
        ("claude", "project") => base.join(".mcp.json"),
        ("claude", _) => home()?.join(".claude.json"),
        (other, _) => {
            return Err(Failure::usage(format!(
                "unknown client `{other}`; use `pi`, `claude` or `generic`"
            )));
        }
    };
    Ok(path)
}

fn read_object(path: &Path) -> Result<Map<String, Value>, Failure> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| Failure::data(format!("cannot read {}: {error}", path.display())))?;
    let text = charton_cli::paths::strip_bom(text);
    let value: Value = serde_json::from_str(&text).map_err(|error| {
        Failure::data(format!(
            "{} is not valid JSON ({error}); left untouched",
            path.display()
        ))
    })?;
    match value {
        Value::Object(object) => Ok(object),
        _ => Err(Failure::data(format!(
            "{} is not a JSON object; left untouched",
            path.display()
        ))),
    }
}

fn print_json(value: &Value, json_mode: bool) -> Result<(), Failure> {
    let body = if json_mode {
        json!({ "ok": true, "config": value })
    } else {
        value.clone()
    };
    let mut text = serde_json::to_string_pretty(&body)
        .map_err(|error| Failure::render(format!("cannot serialise the config: {error}")))?;
    text.push('\n');
    output::write_stdout(text.as_bytes())
}
