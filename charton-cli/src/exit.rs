//! Process exit codes.
//!
//! Scripts use these values to distinguish failure kinds.

use std::process::ExitCode;

/// The documented exit codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// Success.
    Success = 0,
    /// A bug in Charton: a panic, or a spec that validated but could not build.
    Internal = 1,
    /// Invalid command line (unknown flag, bad extension, no input).
    Usage = 2,
    /// The data could not be read, parsed, or resolved.
    Data = 3,
    /// The spec is invalid, or it disagrees with the data.
    Spec = 4,
    /// Building, rendering, or writing the output failed.
    Render = 5,
}

impl Exit {
    /// The code as the process exit status.
    ///
    /// No `#[must_use]` here: `ExitCode` has carried its own since Rust 1.100,
    /// and marking the function again is `clippy::double_must_use`.
    pub fn code(self) -> ExitCode {
        ExitCode::from(self as u8)
    }
}
