//! The two JSON Schema views: `core` (`charton::spec::schema_core`) and
//! `full` (`charton::spec::schema`), plus the mark focus around them.

use serde_json::{Value, json};

use crate::catalog;
use crate::diag::Diagnostic;

/// How much of the document format to describe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// The small view, sized for tool output.
    Core,
    /// Every field and every prose description.
    Full,
}

impl Tier {
    /// Parse `"core"` or `"full"`.
    ///
    /// # Errors
    ///
    /// Returns a usage diagnostic for any other word.
    pub fn parse(text: &str) -> Result<Self, Diagnostic> {
        match text {
            "core" => Ok(Self::Core),
            "full" => Ok(Self::Full),
            other => {
                Err(Diagnostic::usage(format!("unknown tier `{other}`")).expected(["core", "full"]))
            }
        }
    }

    /// The word this tier is named by.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Full => "full",
        }
    }
}

/// The schema value at `tier`.
#[must_use]
pub fn schema_value(tier: Tier) -> Value {
    match tier {
        Tier::Full => charton::spec::schema(),
        Tier::Core => charton::spec::schema_core(),
    }
}

/// The `get_schema` object: schema, optional mark focus, and examples.
///
/// # Errors
///
/// Returns a usage diagnostic listing every mark when `mark` is unknown.
pub fn get_schema(tier: Tier, mark: Option<&str>) -> Result<Value, Diagnostic> {
    let mut value = json!({
        "tier": tier.name(),
        "schema": schema_value(tier),
    });
    match mark {
        Some(name) => {
            let entry = catalog::mark_entry(name)?;
            let example = entry.get("example").cloned().unwrap_or(Value::Null);
            value["mark"] = entry;
            value["examples"] = json!([example]);
        }
        None => {
            value["examples"] = json!([catalog::example_for_mark("line")]);
        }
    }
    Ok(value)
}
