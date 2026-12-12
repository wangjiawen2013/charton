use std::fmt;

/// The main error type for the charton crate.
///
/// One variant per stage that can fail. Each carries a message that names the
/// problem in the caller's terms; `Fmt` and `Io` instead wrap the standard
/// library error they are converted from, so `?` works at those call sites.
///
/// The trait impls are hand-written: the type is small and stable, and keeping
/// it free of `derive` macros leaves the core crate with no proc-macro
/// dependencies.
#[derive(Debug)]
pub enum ChartonError {
    /// Error related to data handling or processing.
    /// Used for inconsistent lengths, empty datasets, or invalid types.
    Data(String),

    /// Error related to mark definitions or configurations.
    Mark(String),

    /// Error related to encoding specifications.
    Encoding(String),

    /// Formatting error during string formatting operations.
    Fmt(fmt::Error),

    /// Error related to scale definitions or operations.
    Scale(String),

    /// Error related to rendering operations.
    Render(String),

    /// Error related to font resolution, such as a family stack that names no
    /// font available on the system.
    Font(String),

    /// I/O error from standard library operations.
    Io(std::io::Error),

    /// Error related to executable path validation.
    ExecutablePath(String),

    /// Error for unimplemented features.
    Unimplemented(String),

    /// Error for internal logic errors.
    Internal(String),
}

impl fmt::Display for ChartonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Every variant is a label followed by a detail, and the detail is
        // always something printable: either the variant's message or the
        // standard library error it wraps.
        let (label, detail): (&str, &dyn fmt::Display) = match self {
            Self::Data(detail) => ("Data error: ", detail),
            Self::Mark(detail) => ("Mark error: ", detail),
            Self::Encoding(detail) => ("Encoding error: ", detail),
            Self::Fmt(detail) => ("formatting error: ", detail),
            Self::Scale(detail) => ("Scale error: ", detail),
            Self::Render(detail) => ("Render error: ", detail),
            Self::Font(detail) => ("Font error: ", detail),
            Self::Io(detail) => ("io error: ", detail),
            Self::ExecutablePath(detail) => ("Executable path error: ", detail),
            Self::Unimplemented(detail) => ("Unimplemented feature: ", detail),
            Self::Internal(detail) => ("Internal error: ", detail),
        };
        write!(f, "{label}{detail}")
    }
}

impl std::error::Error for ChartonError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Fmt(error) => Some(error),
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<fmt::Error> for ChartonError {
    fn from(error: fmt::Error) -> Self {
        Self::Fmt(error)
    }
}

impl From<std::io::Error> for ChartonError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variant_prints_its_label_and_its_message() {
        let error = ChartonError::Scale("the x values are not numeric".to_string());
        assert_eq!(
            error.to_string(),
            "Scale error: the x values are not numeric"
        );
    }

    #[test]
    fn a_wrapped_standard_error_is_the_source() {
        let error = ChartonError::from(std::io::Error::other("disk is full"));
        assert_eq!(error.to_string(), "io error: disk is full");
        assert!(std::error::Error::source(&error).is_some());

        let message_only = ChartonError::Data("no rows".to_string());
        assert!(std::error::Error::source(&message_only).is_none());
    }
}
