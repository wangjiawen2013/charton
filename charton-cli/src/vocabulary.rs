//! Flag table for the mark commands.
//!
//! Each flag describes its value type, the marks that accept it and the JSON
//! Pointer it writes in the chart document. The table drives clap help, document
//! generation, tests and the generated table in `docs/src/concepts/vocabulary.md`.

use std::fmt;

mod flags;

pub use flags::FLAGS;

/// What a flag's value is.
///
/// The kind decides three things at once: the parser clap installs, how the
/// value is read back, and how the published table describes it. A kind that
/// exists here and nowhere else would be a silent hole, so
/// `flags.rs` asserts this list is exhaustive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A column name: it becomes `encoding.<channel>.field`.
    Column,
    /// A string that is not a column (a title, a colour, a mode).
    Text,
    /// A number.
    Number,
    /// A whole number.
    Int,
    /// A fraction of a range, or a `LOW,HIGH` pair in data units.
    Expand,
    /// A boolean that is present or absent.
    Switch,
    /// A boolean that is written `true` or `false`.
    OptionalSwitch,
    /// A JSON record, or `@file` naming one.
    Json,
    /// A comma-separated list of numbers, like `0,2,4`.
    Numbers,
    /// A tick label format: a preset name or a JSON record.
    Format,
}

impl Kind {
    /// The word the published table uses.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Column => "column",
            Self::Text => "text",
            Self::Number => "number",
            Self::Int => "integer",
            Self::Expand => "fraction or LOW,HIGH",
            Self::Switch => "switch",
            Self::OptionalSwitch => "true/false",
            Self::Json => "JSON",
            Self::Numbers => "numbers",
            Self::Format => "format",
        }
    }

    /// Whether a flag of this kind is a boolean switch.
    #[must_use]
    pub const fn is_switch(self) -> bool {
        matches!(self, Self::Switch | Self::OptionalSwitch)
    }
}

/// One row of the table: a flag.
///
/// An empty `document` means "the medium, not the chart"; it never means
/// "unknown". An empty `applies_to` means every mark.
#[derive(Debug, Clone, Copy)]
pub struct Flag {
    /// The long name, without `--`.
    pub name: &'static str,
    /// The short letter, if this flag has one.
    pub short: Option<char>,
    /// What the value is.
    pub kind: Kind,
    /// The document field the flag fills, as a JSON Pointer. Empty for the
    /// medium.
    pub document: &'static str,
    /// The marks that read it. Empty means every mark.
    pub applies_to: &'static [&'static str],
    /// A value that exercises the flag, used by the parity test.
    pub sample: Option<&'static str>,
    /// A closed set of accepted values, enforced by the parser.
    pub values: &'static [&'static str],
    /// For a switch, the boolean it writes when it is present. `--no-center`
    /// writes `false`; `--flip` writes `true`.
    pub writes: bool,
    /// Flags that must accompany this one.
    pub needs: &'static [&'static str],
    /// One line of help.
    pub help: &'static str,
    /// Why the row exists, when that is not obvious.
    pub note: &'static str,
}

impl Flag {
    const BARE: Self = Self {
        name: "",
        short: None,
        kind: Kind::Text,
        document: "",
        applies_to: &[],
        sample: None,
        values: &[],
        writes: true,
        needs: &[],
        help: "",
        note: "",
    };

    /// A flag that names a column.
    #[must_use]
    pub const fn column(
        name: &'static str,
        short: Option<char>,
        document: &'static str,
        applies_to: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            short,
            kind: Kind::Column,
            document,
            applies_to,
            ..Self::BARE
        }
    }

    /// A string flag.
    #[must_use]
    pub const fn text(
        name: &'static str,
        short: Option<char>,
        document: &'static str,
        applies_to: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            short,
            kind: Kind::Text,
            document,
            applies_to,
            ..Self::BARE
        }
    }

    /// A mode or label that is not a column and not a number.
    #[must_use]
    pub const fn value(
        name: &'static str,
        short: Option<char>,
        document: &'static str,
        applies_to: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            short,
            kind: Kind::Text,
            document,
            applies_to,
            ..Self::BARE
        }
    }

    /// A number flag.
    #[must_use]
    pub const fn number(
        name: &'static str,
        short: Option<char>,
        document: &'static str,
        applies_to: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            short,
            kind: Kind::Number,
            document,
            applies_to,
            ..Self::BARE
        }
    }

    /// A whole-number flag.
    #[must_use]
    pub const fn int(
        name: &'static str,
        short: Option<char>,
        document: &'static str,
        applies_to: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            short,
            kind: Kind::Int,
            document,
            applies_to,
            ..Self::BARE
        }
    }

    /// A switch that is present or absent.
    #[must_use]
    pub const fn switch(
        name: &'static str,
        short: Option<char>,
        document: &'static str,
        applies_to: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            short,
            kind: Kind::Switch,
            document,
            applies_to,
            ..Self::BARE
        }
    }

    /// A boolean flag that writes `true` or `false`.
    #[must_use]
    pub const fn optional_switch(
        name: &'static str,
        short: Option<char>,
        document: &'static str,
        applies_to: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            short,
            kind: Kind::OptionalSwitch,
            document,
            applies_to,
            ..Self::BARE
        }
    }

    /// A JSON record (or `@file`).
    #[must_use]
    pub const fn json(
        name: &'static str,
        short: Option<char>,
        document: &'static str,
        applies_to: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            short,
            kind: Kind::Json,
            document,
            applies_to,
            ..Self::BARE
        }
    }

    /// A fraction, or a `LOW,HIGH` pair in data units.
    #[must_use]
    pub const fn expand(
        name: &'static str,
        short: Option<char>,
        document: &'static str,
        applies_to: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            short,
            kind: Kind::Expand,
            document,
            applies_to,
            ..Self::BARE
        }
    }

    /// A comma-separated list of numbers.
    #[must_use]
    pub const fn numbers(
        name: &'static str,
        short: Option<char>,
        document: &'static str,
        applies_to: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            short,
            kind: Kind::Numbers,
            document,
            applies_to,
            ..Self::BARE
        }
    }

    /// A tick label format.
    #[must_use]
    pub const fn format(
        name: &'static str,
        short: Option<char>,
        document: &'static str,
        applies_to: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            short,
            kind: Kind::Format,
            document,
            applies_to,
            ..Self::BARE
        }
    }

    /// A flag that describes the medium rather than the chart.
    #[must_use]
    pub const fn medium(name: &'static str, short: Option<char>) -> Self {
        Self {
            name,
            short,
            document: "",
            ..Self::BARE
        }
    }

    /// One line of help.
    #[must_use]
    pub const fn doc(mut self, help: &'static str) -> Self {
        self.help = help;
        self
    }

    /// A closed set of accepted values.
    #[must_use]
    pub const fn values(mut self, values: &'static [&'static str]) -> Self {
        self.values = values;
        self
    }

    /// A value the parity test can drive.
    #[must_use]
    pub const fn sample(mut self, sample: &'static str) -> Self {
        self.sample = Some(sample);
        self
    }

    /// The boolean a switch writes when it is present.
    #[must_use]
    pub const fn writes(mut self, writes: bool) -> Self {
        self.writes = writes;
        self
    }

    /// Flags that must accompany this one.
    #[must_use]
    pub const fn needs(mut self, needs: &'static [&'static str]) -> Self {
        self.needs = needs;
        self
    }

    /// Why the row exists, when that is not obvious.
    #[must_use]
    pub const fn note(mut self, note: &'static str) -> Self {
        self.note = note;
        self
    }

    /// Whether `mark` reads this flag.
    #[must_use]
    pub fn applies(&self, mark: &str) -> bool {
        self.applies_to.is_empty() || self.applies_to.contains(&mark)
    }
}

/// The row for a flag, by long name.
#[must_use]
pub fn find(name: &str) -> Option<&'static Flag> {
    FLAGS.iter().find(|flag| flag.name == name)
}

/// Every flag, in help order.
pub fn flags() -> impl Iterator<Item = &'static Flag> {
    FLAGS.iter()
}

/// The flags one mark reads.
pub fn flags_for(mark: &str) -> impl Iterator<Item = &'static Flag> {
    FLAGS.iter().filter(move |flag| flag.applies(mark))
}

// The published section

/// The markers the generated section sits between in `vocabulary.md`.
pub const SECTION_START: &str =
    "<!-- BEGIN FLAG-TABLE (generated by charton-cli/src/vocabulary.rs) -->";
/// The closing marker.
pub const SECTION_END: &str = "<!-- END FLAG-TABLE -->";

/// The generated section of the published vocabulary page.
#[must_use]
pub fn coverage_section() -> String {
    let mut out = String::from(SECTION_START);
    out.push('\n');
    out.push_str("\n| Flag | Marks | Takes | Document | Notes |\n");
    out.push_str("|---|---|---|---|---|\n");
    for flag in FLAGS {
        let name = match flag.short {
            Some(short) => format!("`-{short}`, `--{}`", flag.name),
            None => format!("`--{}`", flag.name),
        };
        let marks = if flag.applies_to.is_empty() {
            "all".to_owned()
        } else {
            flag.applies_to
                .iter()
                .map(|mark| format!("`{mark}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let document = if flag.document.is_empty() {
            "\u{2014}".to_owned()
        } else {
            format!("`{}`", flag.document)
        };
        let note = Capitalised(flag.note);
        out.push_str(&format!(
            "| {name} | {marks} | {} | {document} | {note} |\n",
            flag.kind.label()
        ));
    }
    out.push_str(SECTION_END);
    out.push('\n');
    out
}

/// A note with its first letter capitalised, for the table.
struct Capitalised(&'static str);

impl fmt::Display for Capitalised {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut chars = self.0.chars();
        match chars.next() {
            Some(first) => write!(formatter, "{}{}", first.to_uppercase(), chars.as_str()),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_is_reachable_by_name_and_names_are_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for flag in FLAGS {
            assert!(!flag.name.is_empty(), "a row has no name");
            assert!(
                seen.insert(flag.name),
                "`{}` appears twice in the table",
                flag.name
            );
            assert_eq!(
                find(flag.name).map(|found| found.name),
                Some(flag.name),
                "`{}` is not found by name",
                flag.name
            );
            assert!(!flag.help.is_empty(), "`{}` has no help", flag.name);
        }
    }

    /// A short letter is a promise that it means one thing, so the table is
    /// where the promise is written down. `cli.rs` checks clap agrees.
    #[test]
    fn short_flags_are_the_five_and_spelled_the_same_everywhere() {
        let shorts: Vec<(char, &str)> = FLAGS
            .iter()
            .filter_map(|flag| flag.short.map(|short| (short, flag.name)))
            .collect();
        assert_eq!(
            shorts,
            [
                ('x', "x"),
                ('y', "y"),
                ('c', "color"),
                ('t', "title"),
                ('o', "output"),
            ]
        );
    }

    /// A named document field is a checked promise: a JSON Pointer, with a
    /// sample the parity test can drive and read back.
    #[test]
    fn a_named_document_field_has_a_pointer_and_a_sample() {
        for flag in FLAGS {
            if flag.document.is_empty() {
                assert!(
                    flag.sample.is_none(),
                    "`{}` writes no field but has a sample",
                    flag.name
                );
                continue;
            }
            assert!(
                flag.document.starts_with('/'),
                "`{}` names `{}`, which is not a JSON Pointer",
                flag.name,
                flag.document
            );
            assert!(
                flag.sample.is_some(),
                "`{}` names {} but has no sample",
                flag.name,
                flag.document
            );
        }
    }

    /// Every mark a row names is a mark the dialect has.
    #[test]
    fn a_row_only_names_real_marks() {
        let known: Vec<&str> = flags::ALL.to_vec();
        for flag in FLAGS {
            for mark in flag.applies_to {
                assert!(
                    known.contains(mark),
                    "`{}` claims `{mark}`, which is not a mark",
                    flag.name
                );
            }
        }
    }

    /// The mark list is the dialect's, in the dialect's order. A mark added to
    /// the main crate's enums cannot be left out of the CLI table silently.
    #[test]
    fn the_mark_list_is_the_dialects() {
        use charton::spec::{ExtensionMark, MarkType};

        let expected: Vec<&str> = MarkType::ALL
            .iter()
            .map(|mark| mark.as_str())
            .chain(ExtensionMark::ALL.iter().map(|mark| mark.as_str()))
            .collect();
        assert_eq!(super::flags::ALL, expected.as_slice());
    }

    /// Closed value lists must match the main crate's enums.
    #[test]
    fn closed_value_lists_match_the_dialects_enums() {
        use charton::spec::{
            AggregateSpec, BandScaleSpec, BandSideSpec, ColorMapSpec, CoordSpec, FacetStrategySpec,
            InterpolateSpec, KernelSpec, LegendPositionSpec, PaletteName, PointLayoutSpec,
            ScaleTypeSpec, ShapeSpec, StackKind,
        };

        fn wire<T: Copy>(all: &[T], name: fn(T) -> &'static str) -> Vec<&'static str> {
            all.iter().copied().map(name).collect()
        }

        let cases: Vec<(&str, Vec<&'static str>)> = vec![
            ("stack", wire(StackKind::ALL, StackKind::as_str)),
            ("aggregate", wire(AggregateSpec::ALL, AggregateSpec::as_str)),
            ("density-kernel", wire(KernelSpec::ALL, KernelSpec::as_str)),
            (
                "layout",
                wire(PointLayoutSpec::ALL, PointLayoutSpec::as_str),
            ),
            ("side", wire(BandSideSpec::ALL, BandSideSpec::as_str)),
            (
                "violin-scale",
                wire(BandScaleSpec::ALL, BandScaleSpec::as_str),
            ),
            ("x-scale", wire(ScaleTypeSpec::ALL, ScaleTypeSpec::as_str)),
            ("y-scale", wire(ScaleTypeSpec::ALL, ScaleTypeSpec::as_str)),
            (
                "facet-strategy",
                wire(FacetStrategySpec::ALL, FacetStrategySpec::as_str),
            ),
            ("coord", wire(CoordSpec::ALL, CoordSpec::as_str)),
            (
                "legend",
                wire(LegendPositionSpec::ALL, LegendPositionSpec::as_str),
            ),
            ("mark-shape", wire(ShapeSpec::ALL, ShapeSpec::as_str)),
            (
                "interpolation",
                wire(InterpolateSpec::ALL, InterpolateSpec::as_str),
            ),
            ("palette", wire(PaletteName::ALL, PaletteName::as_str)),
            ("color-map", wire(ColorMapSpec::ALL, ColorMapSpec::as_str)),
        ];

        for (name, expected) in cases {
            let flag = find(name).unwrap_or_else(|| panic!("`{name}` is not in the table"));
            for value in &expected {
                assert!(
                    flag.values.contains(value),
                    "`--{name}` is missing `{value}`"
                );
            }
            for value in flag.values {
                assert!(
                    expected.contains(value),
                    "`--{name}` accepts `{value}`, which is not a valid value"
                );
            }
        }
    }

    /// The committed page carries this section, byte for byte.
    ///
    /// Regenerate after an intentional table change:
    ///
    /// ```text
    /// UPDATE_COVERAGE=1 cargo test -p charton-cli --lib
    /// ```
    #[test]
    fn the_published_section_matches_the_table() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../docs/src/concepts/vocabulary.md");
        let generated = coverage_section();
        let page = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!(
                "cannot read {}: {error}
Regenerate with: UPDATE_COVERAGE=1 cargo test -p charton-cli --lib",
                path.display()
            )
        });
        let start = page.find(SECTION_START).unwrap_or_else(|| {
            panic!(
                "{} has no {} marker; add the two markers and regenerate",
                path.display(),
                SECTION_START
            )
        });
        let end = page[start..]
            .find(SECTION_END)
            .map(|offset| start + offset + SECTION_END.len())
            .unwrap_or_else(|| panic!("{} has no {} marker", path.display(), SECTION_END));
        let committed = &page[start..end];
        // The table is written with LF; a checkout may hand it back with CRLF.
        // Line endings are not part of the contract.
        let normalize = |text: &str| text.replace("\r\n", "\n");

        if std::env::var_os("UPDATE_COVERAGE").is_some() {
            let newline = if page.contains("\r\n") { "\r\n" } else { "\n" };
            let section = normalize(generated.trim_end()).replace('\n', newline);
            let updated = format!("{}{section}{}", &page[..start], &page[end..]);
            std::fs::write(&path, updated).expect("write the vocabulary page");
            return;
        }

        assert_eq!(
            normalize(committed),
            normalize(generated.trim_end()),
            "the generated section of {} is stale; regenerate with: \
             UPDATE_COVERAGE=1 cargo test -p charton-cli --lib",
            path.display()
        );
    }

    /// The generated section lists every row once.
    #[test]
    fn the_section_lists_every_flag_once() {
        let section = coverage_section();
        assert!(section.starts_with(SECTION_START));
        assert!(section.trim_end().ends_with(SECTION_END));
        for flag in FLAGS {
            let rendered = format!("`--{}`", flag.name);
            assert_eq!(
                section.matches(&rendered).count(),
                1,
                "`--{}` is missing from the generated table, or appears twice",
                flag.name
            );
        }
    }
}
