//! `charton` command-line entry point.
//!
//! Parses arguments, runs the selected command, prints errors and returns the
//! documented exit code. A panic is reported as an internal error.

mod cli;
mod commands;
mod errors;
mod exit;
mod inline;
mod input;
mod mcp;
mod output;
mod relaxed_json;
mod sandbox;
mod tty;

use std::panic::AssertUnwindSafe;
use std::process::ExitCode;

use crate::cli::Invocation;
use crate::errors::CliError;
use crate::exit::Exit;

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
        return Exit::Usage.code();
    }

    let invocation = match cli::parse() {
        Ok(invocation) => invocation,
        Err(error) => return usage(error),
    };

    match std::panic::catch_unwind(AssertUnwindSafe(|| run(invocation))) {
        Ok(Ok(())) => Exit::Success.code(),
        Ok(Err(error)) => {
            error.print();
            error.exit().code()
        }
        Err(_) => Exit::Internal.code(),
    }
}

/// Print a command-line error and leave with clap's exit code.
fn usage(error: clap::Error) -> ExitCode {
    let code = error.exit_code();
    let _ = error.print();
    ExitCode::from(u8::try_from(code).unwrap_or(2))
}

fn run(invocation: Invocation) -> Result<(), CliError> {
    match invocation {
        Invocation::Mark(args) => commands::mark::run(*args),
        Invocation::Recipe(args) => commands::recipe::run(*args),
        Invocation::RecipeList => commands::recipe::list(),
        Invocation::Render(args) => commands::render::run(args),
        Invocation::Validate(args) => commands::validate::run(args),
        Invocation::Schema(args) => commands::schema::run(args),
        Invocation::Mcp(args) => commands::mcp::run(args),
    }
}
