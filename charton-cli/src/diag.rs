//! Diagnostics shared by the CLI and the MCP server: the main crate's
//! `SpecError` shape plus the entry-point codes below.

use charton::spec::SpecError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Entry-point diagnostic codes.
pub mod codes {
    /// The request itself is malformed: an unknown flag, a missing argument, a
    /// rejected combination.
    pub const USAGE: &str = "E_USAGE";
    /// A file could not be found, read or written.
    pub const IO: &str = "E_IO";
    /// An input or output limit was exceeded.
    pub const LIMIT: &str = "E_LIMIT";
    /// Data could not be parsed into a table.
    pub const DATA: &str = "E_DATA";
    /// Rendering or delivering the chart failed.
    pub const RENDER: &str = "E_RENDER";
}

/// One problem, in the shared `code / at / message / hint / expected` shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Stable code.
    pub code: String,
    /// JSON Pointer into the offending document; empty at the root or when the
    /// failure is not about a document.
    #[serde(default)]
    pub at: String,
    /// One sentence a person can act on.
    pub message: String,
    /// How to fix it, when that is not obvious.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Candidate values, when the failure is "this name is not one of ours".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expected: Vec<String>,
}

impl Diagnostic {
    /// A diagnostic with a code and a sentence.
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            at: String::new(),
            message: message.into(),
            hint: None,
            expected: Vec::new(),
        }
    }

    /// A usage failure.
    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(codes::USAGE, message)
    }

    /// A file-system failure.
    pub fn io(message: impl Into<String>) -> Self {
        Self::new(codes::IO, message)
    }

    /// A limit failure.
    pub fn limit(message: impl Into<String>) -> Self {
        Self::new(codes::LIMIT, message)
    }

    /// A data failure.
    pub fn data(message: impl Into<String>) -> Self {
        Self::new(codes::DATA, message)
    }

    /// A render failure.
    pub fn render(message: impl Into<String>) -> Self {
        Self::new(codes::RENDER, message)
    }

    /// Attach a hint.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Attach candidate values.
    #[must_use]
    pub fn expected<I, S>(mut self, expected: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.expected = expected.into_iter().map(Into::into).collect();
        self
    }

    /// The JSON value of the diagnostic.
    #[must_use]
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

impl From<SpecError> for Diagnostic {
    fn from(error: SpecError) -> Self {
        Self {
            code: error.code,
            at: error.at,
            message: error.message,
            hint: error.hint,
            expected: error.expected,
        }
    }
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "[{}] {}", self.code, self.message)?;
        if !self.at.is_empty() {
            write!(formatter, " (at {})", self.at)?;
        }
        if let Some(hint) = &self.hint {
            write!(formatter, " — {hint}")?;
        }
        if !self.expected.is_empty() {
            write!(formatter, " — expected: {}", self.expected.join(", "))?;
        }
        Ok(())
    }
}

/// A failed set of diagnostics, plus the exit-code family it belongs to.
#[derive(Debug, Clone)]
pub struct Failure {
    /// The human-facing exit-code family (`usage`, `data`, `spec`, `render`).
    pub kind: FailureKind,
    /// Every diagnostic, never truncated.
    pub errors: Vec<Diagnostic>,
}

/// The four failure families, matching the documented exit codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// Exit code 2.
    Usage,
    /// Exit code 3.
    Data,
    /// Exit code 4.
    Spec,
    /// Exit code 5.
    Render,
}

impl FailureKind {
    /// The documented process exit code for this family.
    #[must_use]
    pub const fn exit_code(self) -> u8 {
        match self {
            Self::Usage => 2,
            Self::Data => 3,
            Self::Spec => 4,
            Self::Render => 5,
        }
    }

    /// The family an entry-point code belongs to.
    #[must_use]
    pub fn of_code(code: &str) -> Self {
        match code {
            codes::USAGE => Self::Usage,
            codes::IO | codes::DATA | codes::LIMIT => Self::Data,
            codes::RENDER => Self::Render,
            _ => Self::Render,
        }
    }
}

impl Failure {
    /// A single-diagnostic failure.
    pub fn one(kind: FailureKind, diagnostic: Diagnostic) -> Self {
        Self {
            kind,
            errors: vec![diagnostic],
        }
    }

    /// A single-diagnostic failure whose family follows the code.
    #[must_use]
    pub fn from_diagnostic(diagnostic: Diagnostic) -> Self {
        let kind = FailureKind::of_code(&diagnostic.code);
        Self::one(kind, diagnostic)
    }

    /// A usage failure.
    pub fn usage(message: impl Into<String>) -> Self {
        Self::one(FailureKind::Usage, Diagnostic::usage(message))
    }

    /// A data failure.
    pub fn data(message: impl Into<String>) -> Self {
        Self::one(FailureKind::Data, Diagnostic::data(message))
    }

    /// A render failure.
    pub fn render(message: impl Into<String>) -> Self {
        Self::one(FailureKind::Render, Diagnostic::render(message))
    }

    /// Spec diagnostics from the main crate.
    pub fn spec(errors: Vec<SpecError>) -> Self {
        Self {
            kind: FailureKind::Spec,
            errors: errors.into_iter().map(Diagnostic::from).collect(),
        }
    }

    /// The `{ "ok": false, "errors": [...] }` value.
    #[must_use]
    pub fn to_value(&self) -> Value {
        serde_json::json!({
            "ok": false,
            "errors": self.errors.iter().map(Diagnostic::to_value).collect::<Vec<_>>(),
        })
    }

    /// The first diagnostic, for a one-line message.
    #[must_use]
    pub fn summary(&self) -> String {
        match self.errors.first() {
            Some(first) if self.errors.len() == 1 => first.to_string(),
            Some(first) => format!("{} (and {} more)", first, self.errors.len() - 1),
            None => "unknown failure".to_owned(),
        }
    }

    /// Print the failure: text to stderr, or the JSON envelope to stdout when
    /// `json` is set.
    pub fn print(&self, json: bool) {
        if json {
            match serde_json::to_string_pretty(&self.to_value()) {
                Ok(text) => println!("{text}"),
                Err(error) => eprintln!("charton: cannot serialise the report: {error}"),
            }
            return;
        }
        if self.kind == FailureKind::Spec {
            eprintln!("charton: {} problem(s) in the spec", self.errors.len());
        } else if let Some(first) = self.errors.first() {
            eprintln!("charton: {first}");
        }
        for error in &self.errors {
            if self.kind != FailureKind::Spec && self.errors.len() == 1 {
                continue;
            }
            eprintln!("  [{}] {}", error.code, display_at(&error.at));
            eprintln!("    {}", error.message);
            if let Some(hint) = error.hint.as_ref() {
                eprintln!("    hint: {hint}");
            }
            if !error.expected.is_empty() {
                eprintln!("    expected: {}", error.expected.join(", "));
            }
        }
    }
}

/// The pointer, or a word for the root, so the line is never blank.
fn display_at(at: &str) -> &str {
    if at.is_empty() { "(document root)" } else { at }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.summary())
    }
}

impl std::error::Error for Failure {}

impl From<Diagnostic> for Failure {
    fn from(diagnostic: Diagnostic) -> Self {
        Self::from_diagnostic(diagnostic)
    }
}
