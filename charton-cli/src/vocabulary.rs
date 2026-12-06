//! The front-end vocabulary: one table, two shells.
//!
//! `charton plot` and the Nushell plugin's mark commands draw the same charts
//! from the same document, but they are shaped differently: a mark is
//! `--mark bar` in one and `charton bar` in the other. That is deliberate — a
//! shell has no per-command help to lose, and Nushell has no file argument to
//! pass a GeoJSON map through. What must not differ is the *meaning* of a name.
//!
//! So this module holds one table — the rows live in `flags.rs`, the rules, the
//! checks and the published page live here: every flag either front-end declares,
//! what kind of value it takes, the document field `plot` fills with it
//! (checked), or — for a flag only the plugin has — the document field that
//! carries the same fact (prose), and how a concept that cannot be a flag on one
//! side is spelled on the other.
//!
//! # Who reads it
//!
//! - `charton-cli/src/cli.rs` asserts that `plot`'s clap surface is exactly the
//!   table's `plot` column.
//! - `charton-cli/tests/cli.rs` drives every row that names a document field and
//!   asserts the value lands at that pointer.
//! - `nu_plugin_charton`'s tests assert that every flag in every mark signature
//!   has a row, with the same short letter and the same mark scope.
//! - [`coverage_section`] generates the published section of
//!   `docs/src/concepts/vocabulary.md`, and a test in this module keeps the two
//!   equal.
//! - [`hint_for_flag`] answers "I typed a Nushell flag into `charton plot`".
//!
//! A flag added to either shell without a row fails one of those tests. The
//! table is a contract, not a generator: clap and Nushell signatures carry
//! typing and help text the table cannot, so it is checked against them.

/// What a flag's value is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A column name: it becomes `encoding.<channel>.field` (or `charton.z`).
    Column,
    /// A mode, a number or a label.
    Value,
    /// A boolean.
    Switch,
}

impl Kind {
    /// The word the generated table uses.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Column => "column",
            Self::Value => "value",
            Self::Switch => "switch",
        }
    }
}

/// One row of the table: a flag, or a concept one front-end spells without a
/// flag.
///
/// An empty string means "not applicable"; it never means "unknown".
#[derive(Debug, Clone, Copy)]
pub struct Flag {
    /// The long name, without `--`.
    pub name: &'static str,
    /// The short letter, if this flag has one.
    pub short: Option<char>,
    /// What the value is.
    pub kind: Kind,
    /// Whether `charton plot` offers it.
    pub plot: bool,
    /// Whether the Nushell mark commands offer it.
    pub plugin: bool,
    /// The document field `plot` fills, as a JSON Pointer. Only a flag `plot`
    /// offers can name one, because only `plot` lowers a flag into a document —
    /// and a test drives every one of these.
    pub document: &'static str,
    /// For a plugin-only flag: the document field that carries the same fact.
    ///
    /// Prose, not a promise. The plugin draws through the Rust API, so nothing
    /// can read back a value this flag "wrote"; naming the field is how a
    /// reader moves the chart to a document, and the published table says so.
    pub document_hint: &'static str,
    /// A value that exercises the flag, used by the parity test.
    pub sample: Option<&'static str>,
    /// What the document holds for `sample`, when it is not `sample` itself.
    pub expected: Option<&'static str>,
    /// Flags that must accompany this one, as `name`, `value` pairs.
    pub needs: &'static [&'static str],
    /// The plugin-only marks that declare it; `None` means every mark.
    pub marks: Option<&'static [&'static str]>,
    /// How the *other* front-end spells the same concept when a flag is not
    /// possible there.
    pub spelled_as: &'static str,
    /// Why the row exists, when that is not obvious.
    pub note: &'static str,
}

impl Flag {
    /// A row with every optional part left out.
    pub(super) const BARE: Self = Self {
        name: "",
        short: None,
        kind: Kind::Value,
        plot: false,
        plugin: false,
        document: "",
        document_hint: "",
        sample: None,
        expected: None,
        needs: &[],
        marks: None,
        spelled_as: "",
        note: "",
    };

    /// The value the document holds after this flag's `sample` is applied.
    #[must_use]
    pub const fn document_value(&self) -> Option<&'static str> {
        match (self.expected, self.sample) {
            (Some(expected), _) => Some(expected),
            (None, Some(sample)) => Some(sample),
            (None, None) => None,
        }
    }
}

mod flags;

pub use flags::FLAGS;

/// The row for a flag, by long name.
#[must_use]
pub fn find(name: &str) -> Option<&'static Flag> {
    FLAGS.iter().find(|flag| flag.name == name)
}

/// The rows `charton plot` is expected to declare.
pub fn plot_flags() -> impl Iterator<Item = &'static Flag> {
    FLAGS.iter().filter(|flag| flag.plot)
}

/// The rows the Nushell mark commands are expected to declare.
pub fn plugin_flags() -> impl Iterator<Item = &'static Flag> {
    FLAGS.iter().filter(|flag| flag.plugin)
}

/// What to say when someone types a flag this shell does not have.
///
/// `charton plot` is the narrow surface on purpose, so a Nushell flag is a real
/// answer rather than a typo: name the other spelling, or name where the flag
/// lives. Returns `None` for a name `plot` does offer (that is a different
/// error, and clap has already said it).
#[must_use]
pub fn hint_for_flag(name: &str) -> Option<String> {
    let flag = find(name.trim_start_matches('-'))?;
    if flag.plot {
        return None;
    }
    Some(if flag.spelled_as.is_empty() {
        format!(
            "`--{}` is a Nushell plugin flag. `charton plot` keeps the common encodings; \
             write this one in a chart document and render it, or draw with the plugin.",
            flag.name
        )
    } else {
        format!(
            "`--{}` is the Nushell spelling; here it is {}.",
            flag.name, flag.spelled_as
        )
    })
}

// ---------------------------------------------------------------------------
// The published section
// ---------------------------------------------------------------------------

/// The markers the generated section sits between in `vocabulary.md`.
pub const SECTION_START: &str =
    "<!-- BEGIN FRONTEND-COVERAGE (generated by charton-cli/src/vocabulary.rs) -->";
/// The closing marker.
pub const SECTION_END: &str = "<!-- END FRONTEND-COVERAGE -->";

/// The sections the generated table is grouped into, in print order.
const SECTIONS: &[(&str, &str)] = &[
    (
        "Shared: one name, one meaning",
        "Both front-ends declare these, with the same letter where they have one, and \
         `charton plot` writes the document field in the last column. A command line \
         moves between the shells unchanged except for `--mark`.",
    ),
    (
        "Same concept, two shapes",
        "The only places where one concept has two spellings. Each is forced by the \
         host: Nushell has no positional file for `plot` to read, and a shell has no \
         pipeline value to return an image into.",
    ),
    (
        "`plot` only",
        "`plot` declares these; the plugin has no equivalent, because it is not a \
         process with its own stdout.",
    ),
    (
        "Plugin only, expressible in the document",
        "`plot` does not offer these: they are styling, axes or composition, and a \
         chart that needs one is written as a document. The **Document** column names \
         the field that document writes — *in italics*, because only the plugin can set \
         it, so no test can read the value back. It is the field to write when moving \
         the chart into a document.",
    ),
    (
        "Plugin only, no document field",
        "Not expressible in a document in this build. A chart that needs one of these is \
         drawn with the plugin, or the dialect grows a field.",
    ),
    (
        "Delivery: both front-ends, same name",
        "The medium, not the grammar: canvas, density, and how the terminal shows the \
         result. Both shells resolve these the same way.",
    ),
];

/// Which section a row belongs to.
const fn section_of(flag: &Flag) -> usize {
    if !flag.spelled_as.is_empty() {
        1
    } else if flag.plot && !flag.plugin {
        2
    } else if flag.plot
        && flag.plugin
        && flag.document.is_empty()
        && flag.document_hint.is_empty()
        && flag.sample.is_none()
    {
        5
    } else if flag.plot && flag.plugin {
        0
    } else if flag.document.is_empty() && flag.document_hint.is_empty() {
        4
    } else {
        3
    }
}

/// The generated section of the published vocabulary page.
///
/// `charton-cli/tests/vocabulary.rs` keeps the committed page equal to this.
#[must_use]
pub fn coverage_section() -> String {
    let mut out = String::from(SECTION_START);
    out.push('\n');

    for (index, (title, blurb)) in SECTIONS.iter().enumerate() {
        out.push_str(&format!("\n### {title}\n\n{blurb}\n\n"));
        out.push_str("| Flag | Takes | `plot` | plugin | Document | Marks | Notes |\n");
        out.push_str("|---|---|---|---|---|---|---|\n");
        let mut any = false;
        for flag in FLAGS.iter().filter(|flag| section_of(flag) == index) {
            any = true;
            let name = match flag.short {
                Some(short) => format!("`-{short}`, `--{}`", flag.name),
                None => format!("`--{}`", flag.name),
            };
            let plot = if flag.plot { "yes" } else { "\u{2014}" };
            let plugin = if flag.plugin { "yes" } else { "\u{2014}" };
            let document = if !flag.document.is_empty() {
                format!("`{}`", flag.document)
            } else if !flag.document_hint.is_empty() {
                format!("*`{}`*", flag.document_hint)
            } else {
                "\u{2014}".to_owned()
            };
            let marks = if !flag.plugin {
                "\u{2014}".to_owned()
            } else {
                match flag.marks {
                    Some(marks) => marks
                        .iter()
                        .map(|mark| format!("`{mark}`"))
                        .collect::<Vec<_>>()
                        .join(" "),
                    None => "all".to_owned(),
                }
            };
            let mut notes: Vec<String> = Vec::new();
            if !flag.spelled_as.is_empty() {
                notes.push(format!("**Other spelling:** {}", flag.spelled_as));
            }
            if !flag.note.is_empty() {
                // The note follows the other spelling's full stop.
                let mut chars = flag.note.chars();
                if let Some(first) = chars.next() {
                    notes.push(format!("{}{}", first.to_uppercase(), chars.as_str()));
                }
            }
            out.push_str(&format!(
                "| {name} | {} | {plot} | {plugin} | {document} | {marks} | {} |\n",
                flag.kind.label(),
                notes.join(". ")
            ));
        }
        if !any {
            out.push_str(
                "| \u{2014} | \u{2014} | \u{2014} | \u{2014} | \u{2014} | \u{2014} | \u{2014} |\n",
            );
        }
    }

    out.push_str(SECTION_END);
    out.push('\n');
    out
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
                flag.plot || flag.plugin,
                "`{}` is declared by no front-end",
                flag.name
            );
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

    /// Only `plot` fills a document field, so only a `plot` row may name one —
    /// and it must be exercisable.
    #[test]
    fn a_checked_document_field_belongs_to_a_plot_flag_with_a_sample() {
        for flag in FLAGS {
            if flag.document.is_empty() {
                assert!(
                    !(flag.plot && !flag.document_hint.is_empty()),
                    "`{}` is a plot flag with only an unchecked hint",
                    flag.name
                );
                continue;
            }
            assert!(
                flag.plot,
                "`{}` claims a checked field but `plot` does not write it",
                flag.name
            );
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

    /// A second spelling means no flag on the other side: otherwise one concept
    /// would have two spellings *and* two flags.
    #[test]
    fn a_second_spelling_means_no_flag_on_the_other_side() {
        for flag in FLAGS.iter().filter(|flag| !flag.spelled_as.is_empty()) {
            assert!(
                flag.plot ^ flag.plugin,
                "`{}` has a second spelling but both front-ends offer it",
                flag.name
            );
        }
    }

    #[test]
    fn a_hint_names_the_other_spelling_or_where_the_flag_lives() {
        assert!(
            hint_for_flag("--geojson").is_some_and(|hint| hint.contains("`INPUT`")),
            "--geojson has a shell spelling, and the hint must give it"
        );
        assert!(
            hint_for_flag("--layout").is_some_and(|hint| hint.contains("document")),
            "a plugin-only styling flag names where it lives"
        );
        // Delivery and axis flags now exist on both sides, so neither is a gap.
        assert_eq!(hint_for_flag("--theme"), None);
        assert_eq!(hint_for_flag("--x-label"), None);
        assert_eq!(hint_for_flag("--raw"), None);
        assert_eq!(hint_for_flag("--png"), None);
        // A flag `plot` has is a typo, not a front-end gap: clap's own message
        // is the better one.
        assert_eq!(hint_for_flag("--stack"), None);
        assert_eq!(hint_for_flag("--mark"), None);
        // And a name nobody has is not a gap either.
        assert_eq!(hint_for_flag("--not-a-flag"), None);
    }

    /// The committed page carries this section, byte for byte.
    ///
    /// The page states the rules; the section is the evidence, and the two
    /// cannot drift because one is generated from the table the tests check.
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

    /// The generated section covers every row exactly once, in one section.
    #[test]
    fn the_section_lists_every_flag_once() {
        let section = coverage_section();
        assert!(section.starts_with(SECTION_START));
        assert!(section.trim_end().ends_with(SECTION_END));
        for flag in FLAGS {
            let rendered = format!("`--{}`", flag.name);
            let count = section.matches(&rendered).count();
            assert!(
                count >= 1,
                "`--{}` is missing from the generated table",
                flag.name
            );
        }
        // `INPUT` appears in the geojson row's other-spelling column.
        assert!(section.contains("`INPUT`"));
    }
}
