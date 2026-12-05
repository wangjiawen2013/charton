//! Where a finished chart goes, decided once for both front-ends.
//!
//! A chart has three destinations, and exactly one flag each:
//!
//! | Destination | Flag | Effect |
//! |---|---|---|
//! | a file | `-o FILE` | save a copy, and nothing else |
//! | the terminal | `--inline` | draw it where the person is looking |
//! | stdout / the pipeline | `--raw`, `--png` | emit the bytes instead |
//!
//! With no flag at all, a terminal is shown the chart and a pipe produces
//! nothing here; each front-end then falls back to its own product — the CLI
//! writes `chart.svg`, the plugin returns the SVG on the pipeline.
//!
//! `-o` and `--inline` are the one pair that composes, because keeping a chart
//! and looking at it are different wishes: `-o chart.svg --inline` does both.
//! Everything else is a contradiction, rejected here rather than in each
//! front-end, so the two cannot disagree about which combinations are legal or
//! which message explains them.
//!
//! The *renderer* is not part of this decision. It is a property of the terminal
//! — a person sets it once per machine, in `CHARTON_INLINE_STYLE` or the plugin's
//! config — so it arrives here already resolved, and `--inline` only says
//! whether to use it.
//!
//! Enabled by the same feature as [`crate::terminal`].

use std::path::PathBuf;

use crate::terminal::InlineStyle;

/// The format a chart is emitted in on stdout or the pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// SVG: text, greppable, and what a pipe usually wants.
    Svg,
    /// PNG bytes, for `--raw --png`.
    Png,
}

/// What the command line asked for, in the front-end's own terms.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// `-o`: save a copy here.
    pub output: Option<PathBuf>,
    /// `--raw`: emit the chart instead of drawing it.
    pub raw: bool,
    /// `--png`: with `--raw`, emit PNG instead of SVG.
    pub png: bool,
    /// `--inline`: draw the chart in the terminal.
    pub inline: bool,
    /// The renderer the terminal gets: the environment's or the config's
    /// choice, already resolved, defaulting to the text renderer.
    pub renderer: InlineStyle,
    /// Whether the front-end saw a terminal on stdout.
    pub stdout_is_terminal: bool,
    /// Whether something else already owns stdout (`--emit-spec -`).
    pub stdout_reserved: bool,
}

/// What will actually happen. Every field is independent of the others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Save a copy here.
    pub save: Option<PathBuf>,
    /// Draw in the terminal with this renderer.
    pub terminal: Option<InlineStyle>,
    /// Emit the chart on stdout or the pipeline.
    pub emit: Option<Format>,
}

impl Plan {
    /// Whether the plan produces nothing at all.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.save.is_none() && self.terminal.is_none() && self.emit.is_none()
    }
}

impl Request {
    /// Turn a request into a plan, rejecting combinations that cannot be
    /// honoured.
    ///
    /// # Errors
    ///
    /// Returns the message a person needs: which flags conflict, and what to
    /// type instead.
    pub fn plan(&self) -> Result<Plan, String> {
        if self.png && !self.raw {
            return Err(
                "--png only applies with --raw: it chooses the format --raw emits".to_string(),
            );
        }
        if self.raw && self.inline {
            return Err(
                "--raw emits the chart and --inline draws it; ask for one of them".to_string(),
            );
        }
        if self.stdout_reserved && (self.raw || self.inline) {
            return Err(
                "stdout is already carrying the document; drop --raw or --inline".to_string(),
            );
        }

        let emit = self
            .raw
            .then_some(if self.png { Format::Png } else { Format::Svg });
        // A terminal is shown the chart unless a file was asked for, and
        // `--inline` overrides even that. This is the one place the three
        // destinations meet, so the rule is stated once.
        let drawn = self.inline || (self.stdout_is_terminal && self.output.is_none());
        let terminal = if drawn && !self.raw && !self.stdout_reserved {
            Some(self.renderer)
        } else {
            None
        };

        Ok(Plan {
            save: self.output.clone(),
            terminal,
            emit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request from a pipe: no terminal, no flags.
    fn piped() -> Request {
        Request {
            renderer: InlineStyle::Text,
            ..Request::default()
        }
    }

    /// A request from a terminal, with no flags.
    fn terminal() -> Request {
        Request {
            stdout_is_terminal: true,
            ..piped()
        }
    }

    /// Resolve a base request with some fields changed.
    fn plan(mut request: Request, apply: impl FnOnce(&mut Request)) -> Result<Plan, String> {
        apply(&mut request);
        request.plan()
    }

    #[test]
    fn a_terminal_is_shown_the_chart() {
        let plan = plan(terminal(), |_| {}).unwrap();
        assert_eq!(plan.terminal, Some(InlineStyle::Text));
        assert_eq!(plan.save, None);
        assert_eq!(plan.emit, None);
    }

    #[test]
    fn a_pipe_produces_nothing_and_leaves_the_fallback_to_the_front_end() {
        assert!(plan(piped(), |_| {}).unwrap().is_empty());
    }

    #[test]
    fn saving_a_copy_saves_only() {
        let plan = plan(terminal(), |r| r.output = Some("chart.svg".into())).unwrap();
        assert_eq!(plan.save, Some(PathBuf::from("chart.svg")));
        assert_eq!(
            plan.terminal, None,
            "-o means the file, not the file and a chart"
        );
        assert_eq!(plan.emit, None);
    }

    #[test]
    fn inline_asks_for_both() {
        let plan = plan(terminal(), |r| {
            r.output = Some("chart.svg".into());
            r.inline = true;
        })
        .unwrap();
        assert_eq!(plan.save, Some(PathBuf::from("chart.svg")));
        assert_eq!(plan.terminal, Some(InlineStyle::Text));
    }

    #[test]
    fn inline_draws_into_a_pipe() {
        // The one way to write the escape codes somewhere other than a terminal.
        let plan = plan(piped(), |r| r.inline = true).unwrap();
        assert_eq!(plan.terminal, Some(InlineStyle::Text));
    }

    #[test]
    fn the_renderer_comes_from_the_front_ends_choice() {
        let plan = plan(terminal(), |r| r.renderer = InlineStyle::Kitty).unwrap();
        assert_eq!(plan.terminal, Some(InlineStyle::Kitty));
    }

    #[test]
    fn raw_emits_and_never_draws() {
        let plan = plan(terminal(), |r| r.raw = true).unwrap();
        assert_eq!(plan.emit, Some(Format::Svg));
        assert_eq!(plan.terminal, None);
    }

    #[test]
    fn raw_png_emits_png() {
        let plan = plan(terminal(), |r| {
            r.raw = true;
            r.png = true;
        })
        .unwrap();
        assert_eq!(plan.emit, Some(Format::Png));
    }

    #[test]
    fn raw_still_saves_the_requested_copy() {
        let plan = plan(terminal(), |r| {
            r.raw = true;
            r.output = Some("chart.png".into());
        })
        .unwrap();
        assert_eq!(plan.save, Some(PathBuf::from("chart.png")));
        assert_eq!(plan.emit, Some(Format::Svg));
    }

    #[test]
    fn contradictions_are_rejected_with_an_explanation() {
        let png_without_raw = plan(piped(), |r| r.png = true).unwrap_err();
        assert!(png_without_raw.contains("--raw"), "{png_without_raw}");

        let both = plan(terminal(), |r| {
            r.raw = true;
            r.inline = true;
        })
        .unwrap_err();
        assert!(both.contains("--inline"), "{both}");

        assert!(
            plan(terminal(), |r| {
                r.raw = true;
                r.stdout_reserved = true;
            })
            .is_err()
        );
        assert!(
            plan(terminal(), |r| {
                r.inline = true;
                r.stdout_reserved = true;
            })
            .is_err()
        );
    }

    #[test]
    fn a_reserved_stdout_keeps_the_terminal_untouched() {
        let plan = plan(terminal(), |r| r.stdout_reserved = true).unwrap();
        assert_eq!(plan.terminal, None);
    }
}
