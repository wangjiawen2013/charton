//! `charton` command-line entry point.
//!
//! Parses arguments, runs the selected command, prints errors and returns the
//! documented exit code. A panic is reported as an internal error.

mod cli;
mod commands;
mod inline;
mod mcp;
mod output;
mod tty;

use std::panic::AssertUnwindSafe;
use std::process::ExitCode;

use charton_cli::diag::{Failure, FailureKind};

use crate::cli::Invocation;

fn main() -> ExitCode {
    // A panic is a bug, but it is still our bug: say so, point at the tracker,
    // and leave with the documented exit code instead of a bare 101.
    std::panic::set_hook(Box::new(|info| {
        eprintln!("charton: internal error (this is a bug)");
        eprintln!("  {info}");
        eprintln!("  please report it at https://github.com/wangjiawen2013/charton/issues");
    }));

    // `--inline STYLE` takes its value after a space, and only there. Clap would
    // also accept `--inline=STYLE`; refusing it keeps the flag to one spelling,
    // which is what completions and the documentation promise.
    if let Some(arg) =
        std::env::args_os().find(|arg| arg.to_string_lossy().starts_with("--inline="))
    {
        eprintln!(
            "charton: write `--inline STYLE` with a space, not `{}`",
            arg.to_string_lossy()
        );
        return ExitCode::from(FailureKind::Usage.exit_code());
    }

    // `--json` is scanned before clap so a usage error (including clap's own)
    // still prints the JSON failure envelope instead of prose. A token after
    // `--` is a positional, never a flag.
    let wants_json = std::env::args_os()
        .skip(1)
        .take_while(|arg| arg != "--")
        .any(|arg| arg == "--json");

    let invocation = match cli::parse() {
        Ok(invocation) => invocation,
        Err(error) => return usage(error, wants_json),
    };

    match std::panic::catch_unwind(AssertUnwindSafe(|| run(invocation))) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(failure)) => {
            failure.print(wants_json);
            ExitCode::from(failure.kind.exit_code())
        }
        Err(_) => ExitCode::from(1),
    }
}

/// Print a command-line error and leave with clap's exit code.
fn usage(error: clap::Error, wants_json: bool) -> ExitCode {
    let code = error.exit_code();
    if wants_json {
        let failure = Failure::usage(error.to_string().trim().to_owned());
        failure.print(true);
    } else {
        let _ = error.print();
    }
    ExitCode::from(u8::try_from(code).unwrap_or(FailureKind::Usage.exit_code()))
}

fn run(invocation: Invocation) -> Result<(), Failure> {
    match invocation {
        Invocation::Mark(args) => commands::mark::run(*args),
        Invocation::Recipe(args) => commands::recipe::run(*args),
        Invocation::RecipeList { json } => commands::recipe::list(json),
        Invocation::Describe(args) => commands::describe::run(args),
        Invocation::Render(args) => commands::render::run(args),
        Invocation::Validate(args) => commands::validate::run(args),
        Invocation::Schema(args) => commands::schema::run(args),
        Invocation::Mcp(args) => commands::mcp::run(args),
        Invocation::McpInit(args) => commands::mcp::init(args),
    }
}
