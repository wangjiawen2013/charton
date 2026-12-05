//! The `charton` binary: argument parsing, exit codes, and the one hint a
//! command line owes a user who typed a flag from the other front-end.

mod cli;
mod commands;
mod errors;
mod exit;
mod inline;
mod input;
mod mcp;
mod output;
mod sandbox;

use std::panic::AssertUnwindSafe;
use std::process::ExitCode;

use clap::Parser;
use clap::error::{ContextKind, ContextValue, ErrorKind};

use charton_cli::vocabulary;

use crate::cli::{Cli, Command};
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

    // `--inline STYLE` takes its value after a space, in this binary and in the
    // Nushell plugin. Clap would also accept `--inline=STYLE`; that second
    // spelling is deliberately refused so the two front-ends stay one command.
    if let Some(arg) =
        std::env::args_os().find(|arg| arg.to_string_lossy().starts_with("--inline="))
    {
        eprintln!(
            "charton: write `--inline STYLE` with a space, not `{}`",
            arg.to_string_lossy()
        );
        return Exit::Usage.code();
    }

    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return usage(error),
    };

    match std::panic::catch_unwind(AssertUnwindSafe(|| run(cli))) {
        Ok(Ok(())) => Exit::Success.code(),
        Ok(Err(error)) => {
            error.print();
            error.exit().code()
        }
        Err(_) => Exit::Internal.code(),
    }
}

/// Print a command-line error, adding the answer when the flag exists on the
/// other front-end.
///
/// `charton plot` is deliberately narrower than the Nushell plugin, so a flag
/// from the plugin's documentation is a question, not a typo: the vocabulary
/// knows the other spelling, or where the flag lives. Everything else is
/// clap's message, unchanged.
fn usage(error: clap::Error) -> ExitCode {
    let hint = unknown_flag(&error).and_then(vocabulary::hint_for_flag);
    let code = error.exit_code();
    let _ = error.print();
    if let Some(hint) = hint {
        eprintln!("\n  hint: {hint}");
    }
    ExitCode::from(u8::try_from(code).unwrap_or(2))
}

/// The argument clap rejected, when the rejection was "unknown flag".
fn unknown_flag(error: &clap::Error) -> Option<&str> {
    if error.kind() != ErrorKind::UnknownArgument {
        return None;
    }
    match error.get(ContextKind::InvalidArg) {
        Some(ContextValue::String(argument)) => Some(argument),
        _ => None,
    }
}

fn run(cli: Cli) -> Result<(), CliError> {
    match cli.command {
        Command::Plot(args) => commands::plot::run(*args),
        Command::Render(args) => commands::render::run(args),
        Command::Validate(args) => commands::validate::run(args),
        Command::Schema(args) => commands::schema::run(args),
        Command::Mcp(args) => commands::mcp::run(*args),
    }
}
