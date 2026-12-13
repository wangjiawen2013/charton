//! The text backend: draws a chart on the terminal's character grid.
//!
//! It is a peer of the SVG, raster, PDF and GPU backends: it consumes the same
//! semantic primitives ([`RectConfig`], [`LineConfig`], [`PathConfig`],
//! [`CircleConfig`], [`TextConfig`]) and turns them into characters. A tick label
//! is therefore drawn as its own characters at its own position, and stays text
//! at any terminal size.
//!
//! A character cell carries one glyph, and three layers decide which glyph it
//! is:
//!
//! | Layer | Characters | Drawn for |
//! |---|---|---|
//! | glyphs | `█` and the label's own characters | rect fills, text |
//! | rules | `─ │ ┌ ┬ ┼ ┐ └ ┴ ┘` | horizontal and vertical lines (axes, tick marks, frames) |
//! | dots | U+2800–28FF (braille) | everything else: curves, diagonals, points, circles |
//!
//! A cell shows the highest layer that wrote to it: a label wins over a mark, and
//! a mark wins over a rule. Grid lines are one exception; they belong to the dot
//! layer, so a data point sharing their cell stays visible. Axis spines and tick
//! marks are the other: they are drawn after the marks in every backend, so they
//! take a cell back from a fill that rounded into it.
//!
//! Resolution: the dot layer is a `2 × 4` grid inside each cell, so a chart on
//! an 80×24 terminal resolves 160×96 positions for line art while its labels
//! remain printable text. Colour is 24-bit ANSI foreground
//! (`ESC[38;2;r;g;bm`), emitted only when it changes, so a whole chart costs a
//! few kilobytes. Ink that must follow the screen — labels, axes and the default
//! mark colour — is the terminal's own default foreground instead, so a chart
//! reads on both a light and a dark background.
//!
//! Enabled by the `terminal` feature.
//!
//! # Prior art
//!
//! The layering and its conventions — one glyph per cell, block fills and the
//! labels' own characters above box-drawing rules above braille dots, and
//! therefore no need for the terminal to implement any image protocol — are
//! [kuva](https://github.com/Psy-Fer/kuva)'s terminal backend, a plotting crate
//! by James M. Ferguson released under the MIT licence. This implementation is
//! charton's own, written against its [`RenderBackend`], and extends that
//! arrangement with clip scopes, dash patterns, double-width characters, grid
//! lines routed by role, and fills sampled per cell.

use crate::Precision;
use crate::coordinate::Rect;
use crate::core::layer::{
    GradientRectConfig, LineConfig, PathConfig, PathTopology, RectConfig, RenderBackend, ShapeRun,
    ShapeTemplate, TextConfig,
};
use crate::core::semantic::{Group, Role};
use crate::core::utils::cell_width;
use crate::error::ChartonError;
use crate::visual::color::SingleColor;

/// A 24-bit colour, already composited over the backdrop.
type Rgb = (u8, u8, u8);

// ── Box-drawing bits ─────────────────────────────────────────────────────────

const TOP: u8 = 1;
const RIGHT: u8 = 2;
const BOTTOM: u8 = 4;
const LEFT: u8 = 8;

/// The box-drawing glyph for a set of connected edges.
///
/// Every combination of the four edges has a character, so two lines crossing in
/// one cell become `┼` instead of the last one drawn overwriting the first.
const fn box_glyph(bits: u8) -> char {
    match bits {
        1 => '╵',
        2 => '╶',
        3 => '└',
        4 => '╷',
        5 => '│',
        6 => '┌',
        7 => '├',
        8 => '╴',
        9 => '┘',
        10 => '─',
        11 => '┴',
        12 => '┐',
        13 => '┤',
        14 => '┬',
        15 => '┼',
        _ => ' ',
    }
}

// ── Canvas ───────────────────────────────────────────────────────────────────

/// A cell of the glyph layer.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Glyph {
    /// The character to emit. `'\0'` means the cell is covered by the double-width
    /// character to its left: the terminal has already advanced over it, so
    /// nothing is emitted.
    ch: char,
    rgb: Rgb,
    bold: bool,
}

/// A cell of the dot layer.
///
/// A cell carries one colour, and a chart with several series can put dots of
/// more than one colour in the same cell. The cell then belongs to the colour
/// that filled most of it: dots of the current colour add one, dots of another
/// colour take one away, and the cell changes hands when the count runs out.
#[derive(Clone, Copy)]
struct Dot {
    bits: u8,
    rgb: Rgb,
    weight: u8,
}

/// One open scope: its clip rectangle, whether it is a decorative grid, and
/// whether the text inside it belongs to an axis.
#[derive(Clone, Copy)]
struct Scope {
    clip: Option<Rect>,
    grid: bool,
    axis_text: bool,
    /// Axis spines and tick marks own their cells: the vector backends draw
    /// them after the marks, so a bar that rounds into the spine's cell must
    /// not hide it. Other rules (a mark outline) stay below the glyph layer.
    axis_rule: bool,
}

/// The terminal's character grid, one cell at a time.
///
/// Everything is stored in flat `cols × rows` vectors; `row * cols + col` is the
/// index and `None` means "nothing drawn here".
pub struct TerminalBackend {
    cols: usize,
    rows: usize,
    /// The logical canvas the primitives are expressed in, in pixels.
    width: f64,
    height: f64,

    glyphs: Vec<Option<Glyph>>,
    rules: Vec<Option<(u8, Rgb)>>,
    dots: Vec<Option<Dot>>,

    /// Colour that alpha is composited over: the chart's own background, so a
    /// translucent mark keeps the appearance it has in the vector output.
    backdrop: Rgb,

    /// Colours drawn with the terminal's own foreground instead of an explicit
    /// RGB value.
    ///
    /// The chart's ink — labels, axes and a mark left at the default colour —
    /// must contrast with the terminal's background, and the terminal already
    /// guarantees that its foreground does. Painting those cells with the
    /// terminal's default foreground is therefore the one way to be readable on
    /// both a light and a dark screen without asking which one it is. Series
    /// colours, grids and fills keep their own RGB.
    terminal_ink: Vec<Rgb>,

    /// Open scopes, innermost last.
    scopes: Vec<Scope>,
}

impl TerminalBackend {
    /// Create a backend for a `cols × rows` grid describing a `width × height`
    /// pixel canvas.
    ///
    /// `backdrop` is the chart's background colour. It is only ever composited
    /// over, never painted: the terminal already has a background, and a cell
    /// the chart does not use must stay empty rather than become a coloured
    /// space.
    #[must_use]
    pub fn new(cols: usize, rows: usize, width: f64, height: f64, backdrop: Rgb) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        Self {
            cols,
            rows,
            width: width.max(1.0),
            height: height.max(1.0),
            glyphs: vec![None; cols * rows],
            rules: vec![None; cols * rows],
            dots: vec![None; cols * rows],
            backdrop,
            terminal_ink: Vec::new(),
            scopes: vec![Scope {
                clip: None,
                grid: false,
                axis_text: false,
                axis_rule: false,
            }],
        }
    }

    /// Draw the colours in `colors` with the terminal's own foreground.
    ///
    /// The caller passes the theme's ink colours and the default mark colour:
    /// those are the cells that must follow the screen rather than a preset.
    /// A colour that is not listed keeps its explicit RGB value.
    #[must_use]
    pub(crate) fn with_terminal_ink(
        mut self,
        colors: impl IntoIterator<Item = (u8, u8, u8)>,
    ) -> Self {
        self.terminal_ink.extend(colors);
        self
    }

    /// The RGB to emit, or `None` for the terminal's default foreground.
    fn ink(&self, rgb: Rgb) -> Option<Rgb> {
        if self.terminal_ink.contains(&rgb) {
            None
        } else {
            Some(rgb)
        }
    }

    /// Render the accumulated grid as ANSI text, one line per row.
    ///
    /// Each line ends with `\n` and starts at column 0, so the caller can wrap
    /// the result in the inline frame unchanged.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::with_capacity(self.cols * self.rows * 2);
        for row in 0..self.rows {
            // The colour is re-emitted only when it changes, which is what keeps
            // the payload small: a row of one colour costs one sequence.
            // `None` means the terminal's default foreground, which needs no
            // colour sequence at all.
            let mut current: Option<(Option<Rgb>, bool)> = None;
            for col in 0..self.cols {
                let idx = row * self.cols + col;
                let cell = self.glyphs[idx]
                    .map(|glyph| (glyph.ch, glyph.rgb, glyph.bold))
                    .or_else(|| self.rules[idx].map(|(bits, rgb)| (box_glyph(bits), rgb, false)))
                    .or_else(|| {
                        self.dots[idx].map(|dot| {
                            // Eight dots of one colour *is* a block: a filled
                            // area's interior reads better as `█` than as a dense
                            // braille mass, and its edge keeps the dots that
                            // describe the shape.
                            let ch = if dot.bits == 0xFF {
                                '█'
                            } else {
                                char::from_u32(0x2800 + u32::from(dot.bits)).unwrap_or(' ')
                            };
                            (ch, dot.rgb, false)
                        })
                    });
                match cell {
                    None => {
                        if current.take().is_some() {
                            out.push_str(RESET);
                        }
                        out.push(' ');
                    }
                    // A double-width character already advanced the cursor over
                    // this cell, so it must emit nothing at all.
                    Some(('\0', _, _)) => {}
                    Some((ch, rgb, bold)) => {
                        let ink = self.ink(rgb);
                        if current != Some((ink, bold)) {
                            // RESET also restores the default foreground, so a
                            // cell drawn as ink needs no colour sequence.
                            out.push_str(RESET);
                            if bold {
                                out.push_str(BOLD);
                            }
                            if let Some(rgb) = ink {
                                push_color(&mut out, rgb);
                            }
                            current = Some((ink, bold));
                        }
                        out.push(ch);
                    }
                }
            }
            if current.is_some() {
                out.push_str(RESET);
            }
            out.push('\n');
        }
        out
    }

    // ── Coordinate mapping ───────────────────────────────────────────────────

    fn to_col(&self, px: f64) -> isize {
        (px * self.cols as f64 / self.width).floor() as isize
    }

    fn to_row(&self, py: f64) -> isize {
        (py * self.rows as f64 / self.height).floor() as isize
    }

    /// The dot grid is `cols * 2` wide and `rows * 4` tall.
    fn to_dot_x(&self, px: f64) -> isize {
        (px * (self.cols * 2) as f64 / self.width).floor() as isize
    }

    fn to_dot_y(&self, py: f64) -> isize {
        (py * (self.rows * 4) as f64 / self.height).floor() as isize
    }

    const fn dot_width(&self) -> isize {
        (self.cols * 2) as isize
    }

    const fn dot_height(&self) -> isize {
        (self.rows * 4) as isize
    }

    // ── Scopes and clipping ──────────────────────────────────────────────────

    fn scope(&self) -> Scope {
        *self.scopes.last().unwrap_or(&Scope {
            clip: None,
            grid: false,
            axis_text: false,
            axis_rule: false,
        })
    }

    /// Whether a point is inside the effective clip rectangle.
    fn visible(&self, x: f64, y: f64) -> bool {
        match self.scope().clip {
            None => true,
            Some(clip) => {
                x >= clip.x && x < clip.x + clip.width && y >= clip.y && y < clip.y + clip.height
            }
        }
    }

    /// Whether the cell at `(row, col)` is inside the effective clip rectangle.
    fn cell_visible(&self, row: isize, col: isize) -> bool {
        if row < 0 || col < 0 || row as usize >= self.rows || col as usize >= self.cols {
            return false;
        }
        if self.scope().clip.is_none() {
            return true;
        }
        let x = (col as f64 + 0.5) * self.width / self.cols as f64;
        let y = (row as f64 + 0.5) * self.height / self.rows as f64;
        self.visible(x, y)
    }

    // ── Painting ─────────────────────────────────────────────────────────────

    /// Composite `color` (and the primitive's own `opacity`) over the backdrop.
    ///
    /// Returns `None` for paint that would be invisible, which is how "no fill"
    /// and "fully transparent" both end up drawing nothing.
    fn paint(&self, color: &SingleColor, opacity: Precision) -> Option<Rgb> {
        let [r, g, b, a] = color.rgba();
        let alpha = (a * opacity).clamp(0.0, 1.0) as f64;
        if alpha <= 0.0 {
            return None;
        }
        if alpha >= 1.0 {
            return Some(to_rgb([r, g, b]));
        }
        let mix = |src: f32, dst: u8| {
            (f64::from(src) * alpha + f64::from(dst) * (1.0 - alpha)).round() as u8
        };
        Some((
            mix(r, self.backdrop.0),
            mix(g, self.backdrop.1),
            mix(b, self.backdrop.2),
        ))
    }

    /// Whether a stroke of `width` pixels would read as a line of its own.
    ///
    /// A character cell is `width / cols` pixels across, so a stroke thinner
    /// than half a cell cannot be told apart from the edge of whatever it
    /// outlines. Painting it anyway would cost a whole cell of the mark it
    /// surrounds, which is why a filled rectangle keeps its fill and drops a
    /// hairline border.
    fn stroke_is_visible(&self, width: f64) -> bool {
        width * 2.0 >= self.width / self.cols as f64
    }

    fn set_glyph(&mut self, row: isize, col: isize, glyph: Glyph) {
        if !self.cell_visible(row, col) {
            return;
        }
        let idx = row as usize * self.cols + col as usize;
        // A double-width character owns the cell it covers: writing there would
        // shift every character after it and misalign the whole row.
        if matches!(self.glyphs[idx], Some(g) if g.ch == '\0') && glyph.ch != '\0' {
            return;
        }
        self.glyphs[idx] = Some(glyph);
    }

    /// Whether any cell of `[col, col + width)` in `row` already carries a line.
    ///
    /// Rules are what a label must not sit on: the axis line and its tick marks
    /// are drawn from pixel coordinates that a pixel gap smaller than a cell
    /// rounds onto the label's own row.
    fn rule_across(&self, row: isize, col: isize, width: isize) -> bool {
        (col..col + width).any(|c| {
            c >= 0
                && (c as usize) < self.cols
                && row >= 0
                && (row as usize) < self.rows
                && self.rules[row as usize * self.cols + c as usize].is_some()
        })
    }

    /// Whether the cells a text run would occupy are free.
    fn free_column(&self, row: isize, col: isize, rows: isize) -> bool {
        (row..row + rows.max(1)).all(|line| {
            line < 0
                || line as usize >= self.rows
                || col < 0
                || col as usize >= self.cols
                || self.glyphs[line as usize * self.cols + col as usize].is_none()
        })
    }

    fn set_rule(&mut self, row: isize, col: isize, bits: u8, rgb: Rgb) {
        if !self.cell_visible(row, col) {
            return;
        }
        let idx = row as usize * self.cols + col as usize;
        if self.scope().axis_rule {
            // An axis is drawn after the marks in every backend. On the grid a
            // bar can round into the spine's cell, where the glyph layer would
            // otherwise win; clearing it is how the axis keeps its cell.
            self.glyphs[idx] = None;
        }
        let entry = self.rules[idx].get_or_insert((0, rgb));
        entry.0 |= bits;
        entry.1 = rgb;
    }

    fn set_dot(&mut self, bx: isize, by: isize, rgb: Rgb) {
        if bx < 0 || by < 0 || bx >= self.dot_width() || by >= self.dot_height() {
            return;
        }
        if !self.visible(
            (bx as f64 + 0.5) * self.width / self.dot_width() as f64,
            (by as f64 + 0.5) * self.height / self.dot_height() as f64,
        ) {
            return;
        }
        let bit = match (bx % 2, by % 4) {
            (0, 0) => 1,
            (0, 1) => 2,
            (0, 2) => 4,
            (1, 0) => 8,
            (1, 1) => 16,
            (1, 2) => 32,
            (0, 3) => 64,
            (1, 3) => 128,
            _ => return,
        };
        let idx = (by as usize / 4) * self.cols + bx as usize / 2;
        match &mut self.dots[idx] {
            Some(dot) if dot.rgb == rgb => {
                dot.bits |= bit;
                dot.weight = dot.weight.saturating_add(1);
            }
            Some(dot) => {
                dot.bits |= bit;
                if dot.weight <= 1 {
                    dot.rgb = rgb;
                    dot.weight = 1;
                } else {
                    dot.weight -= 1;
                }
            }
            slot @ None => {
                *slot = Some(Dot {
                    bits: bit,
                    rgb,
                    weight: 1,
                });
            }
        }
    }

    // ── Lines ────────────────────────────────────────────────────────────────

    /// Draw a solid horizontal run of box-drawing characters.
    fn rule_hline(&mut self, col0: isize, col1: isize, row: isize, rgb: Rgb) {
        let (lo, hi) = if col0 <= col1 {
            (col0, col1)
        } else {
            (col1, col0)
        };
        for col in lo..=hi {
            let bits = if lo == hi {
                LEFT | RIGHT
            } else if col == lo {
                RIGHT
            } else if col == hi {
                LEFT
            } else {
                LEFT | RIGHT
            };
            self.set_rule(row, col, bits, rgb);
        }
    }

    /// Draw a solid vertical run of box-drawing characters.
    fn rule_vline(&mut self, row0: isize, row1: isize, col: isize, rgb: Rgb) {
        let (lo, hi) = if row0 <= row1 {
            (row0, row1)
        } else {
            (row1, row0)
        };
        for row in lo..=hi {
            let bits = if lo == hi {
                TOP | BOTTOM
            } else if row == lo {
                BOTTOM
            } else if row == hi {
                TOP
            } else {
                TOP | BOTTOM
            };
            self.set_rule(row, col, bits, rgb);
        }
    }

    /// Stroke `p0 → p1` in the dot layer, honouring the dash pattern.
    ///
    /// The walk is measured in pixels, so a dash array means here what it means
    /// in the vector backends: `[4, 4]` alternates four device pixels of ink and
    /// four of gap.
    fn stroke(&mut self, p0: (f64, f64), p1: (f64, f64), rgb: Rgb, width: f64, dash: &Dash) {
        let (x0, y0) = p0;
        let (x1, y1) = p1;
        let length = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
        if !length.is_finite() || length <= 0.0 {
            // A degenerate segment is still a mark: a point, or a one-pixel tick.
            self.set_dot(self.to_dot_x(x0), self.to_dot_y(y0), rgb);
            return;
        }
        // One step per dot along the dominant axis keeps the walk dense enough
        // that no dot can be skipped.
        let steps = ((x1 - x0).abs() * self.dot_width() as f64 / self.width)
            .max((y1 - y0).abs() * self.dot_height() as f64 / self.height)
            .ceil()
            .clamp(1.0, 20_000.0) as usize;
        // A hairline is one dot; anything thicker grows symmetrically around it.
        // Diagonal ink stays one dot wide, because widening it crosswise would
        // fill whole cells instead of drawing a line.
        let pad = if width < 1.5 {
            0
        } else {
            ((width / 2.0).floor() as isize).min(2)
        };
        let horizontal = (y1 - y0).abs() < 0.5;
        let vertical = (x1 - x0).abs() < 0.5;

        for step in 0..=steps {
            let t = step as f64 / steps as f64;
            if !dash.allows(t * length) {
                continue;
            }
            let (bx, by) = (
                self.to_dot_x(x0 + (x1 - x0) * t),
                self.to_dot_y(y0 + (y1 - y0) * t),
            );
            for offset in -pad..=pad {
                self.set_dot(
                    if vertical { bx + offset } else { bx },
                    if horizontal { by + offset } else { by },
                    rgb,
                );
            }
        }
    }

    /// Draw one segment, using whichever layer suits it.
    ///
    /// An unbroken horizontal or vertical segment — an axis spine, a tick, a
    /// frame edge — becomes box-drawing characters when `crisp` allows it: one
    /// cell, exactly one row tall, and joined to whatever it crosses. Everything
    /// else is ink in the dot layer. The choice lives here, so a spine drawn as
    /// a two-point path and the same spine drawn as a line render identically.
    fn segment(
        &mut self,
        p0: (f64, f64),
        p1: (f64, f64),
        rgb: Rgb,
        width: f64,
        dash: &Dash,
        crisp: bool,
    ) {
        let ((x0, y0), (x1, y1)) = (p0, p1);
        if crisp && dash.is_solid() && (y1 - y0).abs() < 0.5 {
            let (first, last, row) = (self.to_col(x0), self.to_col(x1), self.to_row(y0));
            if first == last {
                // A stroke that begins and ends inside one cell is a stub, not
                // a line across it, so it claims only the side it leaves by.
                let bit = if x1 >= x0 { RIGHT } else { LEFT };
                self.set_rule(row, first, bit, rgb);
            } else {
                self.rule_hline(first, last, row, rgb);
            }
        } else if crisp && dash.is_solid() && (x1 - x0).abs() < 0.5 {
            let (first, last, col) = (self.to_row(y0), self.to_row(y1), self.to_col(x0));
            if first == last {
                let bit = if y1 >= y0 { BOTTOM } else { TOP };
                self.set_rule(first, col, bit, rgb);
            } else {
                self.rule_vline(first, last, col, rgb);
            }
        } else {
            self.stroke(p0, p1, rgb, width, dash);
        }
    }

    /// Stroke a polyline segment by segment.
    fn stroke_polyline(
        &mut self,
        points: &[(Precision, Precision)],
        rgb: Rgb,
        width: Precision,
        dash: &Dash,
        crisp: bool,
    ) {
        for pair in points.windows(2) {
            self.segment(
                (f64::from(pair[0].0), f64::from(pair[0].1)),
                (f64::from(pair[1].0), f64::from(pair[1].1)),
                rgb,
                f64::from(width),
                dash,
                crisp,
            );
        }
        if let [(x, y)] = points {
            self.set_dot(
                self.to_dot_x(f64::from(*x)),
                self.to_dot_y(f64::from(*y)),
                rgb,
            );
        }
    }

    // ── Fills ────────────────────────────────────────────────────────────────

    /// Fill the area enclosed by `rings`, one cell per sample.
    ///
    /// The sample is the cell's centre: a cell is filled when its middle is
    /// inside the shape. A filled area in a chart is usually a rectangle — a
    /// bar, a tile, a range — and a rectangle has an exact cell representation,
    /// so it gets square corners. The dots stay what they are best at: lines,
    /// curves and points.
    ///
    /// Rings are tested together with the even-odd rule, so a hole is a hole and
    /// the winding direction of the ring does not matter.
    fn fill_rings(&mut self, rings: &[Vec<(Precision, Precision)>], rgb: Rgb) {
        let rings: Vec<Vec<(f64, f64)>> = rings
            .iter()
            .filter(|ring| ring.len() >= 3)
            .map(|ring| {
                ring.iter()
                    .map(|&(x, y)| (f64::from(x), f64::from(y)))
                    .collect()
            })
            .collect();
        let (top, bottom) = rings
            .iter()
            .flatten()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), point| {
                (lo.min(point.1), hi.max(point.1))
            });
        let (left, right) = rings
            .iter()
            .flatten()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), point| {
                (lo.min(point.0), hi.max(point.0))
            });
        if !top.is_finite() || !bottom.is_finite() {
            return;
        }
        let first_row = self.to_row(top).max(0);
        let last_row = self.to_row(bottom).min(self.rows as isize - 1);
        let first_col = self.to_col(left).max(0);
        let last_col = self.to_col(right).min(self.cols as isize - 1);

        for row in first_row..=last_row {
            let y = (row as f64 + 0.5) * self.height / self.rows as f64;
            for col in first_col..=last_col {
                let x = (col as f64 + 0.5) * self.width / self.cols as f64;
                if enclosed(&rings, x, y) {
                    self.set_glyph(
                        row,
                        col,
                        Glyph {
                            ch: '█',
                            rgb,
                            bold: false,
                        },
                    );
                }
            }
        }
    }

    /// Write a rectangle's outline as box characters, over whatever is beneath.
    ///
    /// A filled rectangle's border cannot go to the rule layer: the fill is in
    /// the glyph layer, which is above it. Writing the corners and edges
    /// directly needs no bit accumulation, because a rectangle's outline is only
    /// ever itself.
    fn outline_glyphs(&mut self, c0: isize, c1: isize, r0: isize, r1: isize, rgb: Rgb) {
        let glyph = |ch: char| Glyph {
            ch,
            rgb,
            bold: false,
        };
        for col in c0..=c1 {
            let (top, bottom) = if col == c0 {
                ('┌', '└')
            } else if col == c1 {
                ('┐', '┘')
            } else {
                ('─', '─')
            };
            self.set_glyph(r0, col, glyph(top));
            self.set_glyph(r1, col, glyph(bottom));
        }
        for row in r0 + 1..r1 {
            self.set_glyph(row, c0, glyph('│'));
            self.set_glyph(row, c1, glyph('│'));
        }
    }

    /// The cell range a rectangle covers.
    ///
    /// A rectangle smaller than a cell snaps to the one cell that holds its
    /// centre, so a legend swatch or a 1px rule stays visible instead of
    /// straddling two boundaries and appearing or vanishing by rounding.
    fn cell_span(&self, x: f64, y: f64, width: f64, height: f64) -> (isize, isize, isize, isize) {
        let last_col = self.cols as isize - 1;
        let last_row = self.rows as isize - 1;
        let c0 = self.to_col(x).clamp(0, last_col);
        let r0 = self.to_row(y).clamp(0, last_row);
        let c1 = if width <= 0.0 {
            c0
        } else {
            // The rectangle covers [x, x + width), so the last cell is the one
            // the right edge falls in — not the cell the edge starts.
            let end = ((x + width) * self.cols as f64 / self.width).ceil() as isize - 1;
            end.max(c0).min(last_col)
        };
        let r1 = if height <= 0.0 {
            r0
        } else {
            let end = ((y + height) * self.rows as f64 / self.height).ceil() as isize - 1;
            end.max(r0).min(last_row)
        };
        (c0, c1, r0, r1)
    }

    // ── Text ─────────────────────────────────────────────────────────────────

    /// The row a text line is written on.
    ///
    /// A cell is one line tall, so the only decision is which line the anchor
    /// names: `hanging` puts the top of the glyphs at `y`, `central` puts their
    /// middle there, and the default (alphabetic) puts their baseline there —
    /// the bottom of the line above the anchor's cell.
    fn text_row(&self, y: f64, baseline: &str) -> isize {
        let row = self.to_row(y);
        match baseline {
            "hanging" | "text-before-edge" | "top" => row,
            "central" | "middle" => row,
            _ => row - 1,
        }
    }

    /// Write one character, reserving the second cell when it is double width.
    fn put_char(&mut self, row: isize, col: isize, ch: char, rgb: Rgb, bold: bool) {
        self.set_glyph(row, col, Glyph { ch, rgb, bold });
        if cell_width(ch) >= 2 {
            // The terminal advances two columns for this glyph, so nothing may
            // be emitted in the cell it covers.
            self.set_glyph(
                row,
                col + 1,
                Glyph {
                    ch: '\0',
                    rgb,
                    bold,
                },
            );
        }
    }

    fn put_text(&mut self, config: &TextConfig, rgb: Rgb, bold: bool) {
        let text = sanitize(&config.text);
        let width = display_width(&text) as isize;
        let row = self.text_row(f64::from(config.y), &config.dominant_baseline);
        let col = self.to_col(f64::from(config.x));
        let angle = f64::from(config.angle);
        let abs = angle.abs() % 180.0;

        if abs > 45.0 && abs < 135.0 {
            // A terminal cannot rotate a glyph, so a vertical label is stacked:
            // one character per row, centred on the anchor. The characters stay
            // upright and keep their own forms; only their order follows the
            // rotation. A label rotated -90° reads bottom to top, so its first
            // character sits at the bottom and its last at the top, exactly as
            // it would in the image.
            let width = display_width(&text) as isize;
            // A double-width label is two cells wide, twice the line the layout
            // reserved (a CJK axis title sits in one line's worth of margin), so
            // the stack borrows the margin to keep a blank column between itself
            // and the labels beside it.
            let wide = text.chars().any(|ch| cell_width(ch) >= 2);
            let start = row - width / 2;
            let mut col = col;
            if wide {
                let mut borrowed = 0;
                while col > 0 && borrowed < 2 && !self.free_column(start, col + 2, width) {
                    col -= 1;
                    borrowed += 1;
                }
            }
            for (i, ch) in text.chars().enumerate() {
                let line = start + width - 1 - i as isize;
                self.put_char(line, col, ch, rgb, bold);
            }
            return;
        }

        let start = match config.text_anchor.as_str() {
            "middle" => col - width / 2,
            "end" => col - width,
            _ => col,
        };
        // An axis label never sits on its own axis. The layout separates the two
        // by fewer pixels than a cell is tall, so the label moves down a row.
        let mut row = row;
        if self.scope().axis_text {
            let mut nudges = 0;
            while nudges < 2 && self.rule_across(row, start, width) {
                row += 1;
                nudges += 1;
            }
        }
        // A slanted label (a rotated tick) becomes a staircase: one column right
        // and one row down (or up) per character, which reads as the slope
        // without colliding with the label beside it.
        let slant = if abs >= 15.0 {
            if angle > 0.0 { 1 } else { -1 }
        } else {
            0
        };
        let mut cursor = start;
        let mut line = row;
        for ch in text.chars() {
            self.put_char(line, cursor, ch, rgb, bold);
            cursor += cell_width(ch) as isize;
            line += slant;
        }
    }

    /// Draw the outline of a circle whose fill is transparent.
    fn circle_outline(
        &mut self,
        cx: f64,
        cy: f64,
        r: f64,
        stroke: SingleColor,
        stroke_width: Precision,
        opacity: Precision,
    ) {
        let Some(rgb) = self.paint(&stroke, opacity) else {
            return;
        };
        let steps = ((2.0 * std::f64::consts::PI * r).max(8.0) * 2.0) as usize;
        let mut previous: Option<(f64, f64)> = None;
        for step in 0..=steps {
            let angle = step as f64 / steps as f64 * 2.0 * std::f64::consts::PI;
            let point = (cx + r * angle.cos(), cy + r * angle.sin());
            if let Some(previous) = previous {
                self.stroke(
                    previous,
                    point,
                    rgb,
                    f64::from(stroke_width),
                    &Dash::solid(),
                );
            }
            previous = Some(point);
        }
    }
    /// Draws one circle into the character grid.
    #[allow(clippy::too_many_arguments)]
    fn circle(
        &mut self,
        x: Precision,
        y: Precision,
        radius: Precision,
        fill: SingleColor,
        stroke: SingleColor,
        stroke_width: Precision,
        opacity: Precision,
    ) {
        let Some(rgb) = self.paint(&fill, opacity) else {
            self.circle_outline(
                f64::from(x),
                f64::from(y),
                f64::from(radius),
                stroke,
                stroke_width,
                opacity,
            );
            return;
        };
        let (cx, cy, r) = (f64::from(x), f64::from(y), f64::from(radius));
        let by_start = self.to_dot_y(cy - r).max(0);
        let by_end = self.to_dot_y(cy + r).min(self.dot_height() - 1);
        let bx_start = self.to_dot_x(cx - r).max(0);
        let bx_end = self.to_dot_x(cx + r).min(self.dot_width() - 1);
        for by in by_start..=by_end {
            let py = (by as f64 + 0.5) * self.height / self.dot_height() as f64;
            for bx in bx_start..=bx_end {
                let px = (bx as f64 + 0.5) * self.width / self.dot_width() as f64;
                if (px - cx).powi(2) + (py - cy).powi(2) <= r * r {
                    self.set_dot(bx, by, rgb);
                }
            }
        }
    }
}

impl RenderBackend for TerminalBackend {
    fn draw_shape_run(&mut self, run: &ShapeRun<'_>) {
        if run.items.is_empty() {
            return;
        }
        match run.template {
            ShapeTemplate::Circle => {
                for item in run.items {
                    self.circle(
                        item.x,
                        item.y,
                        item.scale,
                        run.fill,
                        run.stroke,
                        run.stroke_width,
                        run.opacity,
                    );
                }
            }
            ShapeTemplate::Path {
                subpaths, topology, ..
            } => {
                // The terminal draws into a character grid, where the per-cell
                // work dwarfs one small Vec per copy; the shared implementation
                // of `draw_path` is worth more here than an allocation.
                for item in run.items {
                    let placed = subpaths
                        .iter()
                        .map(|points| points.iter().map(|&(x, y)| item.place(x, y)).collect())
                        .collect();
                    self.draw_path(PathConfig {
                        subpaths: placed,
                        fill: run.fill,
                        stroke: run.stroke,
                        stroke_width: run.stroke_width,
                        opacity: run.opacity,
                        dash: Vec::new(),
                        topology,
                    });
                }
            }
        }
    }

    fn draw_rect(&mut self, config: RectConfig) {
        let (x, y) = (f64::from(config.x), f64::from(config.y));
        let (width, height) = (f64::from(config.width), f64::from(config.height));
        let (c0, c1, r0, r1) = self.cell_span(x, y, width, height);
        let fill = self.paint(&config.fill, config.opacity);

        if let Some(fill) = fill {
            for row in r0..=r1 {
                for col in c0..=c1 {
                    self.set_glyph(
                        row,
                        col,
                        Glyph {
                            ch: '█',
                            rgb: fill,
                            bold: false,
                        },
                    );
                }
            }
        }
        // An unfilled rectangle is its outline, so the outline is always drawn.
        // A filled one keeps a border only when the border is thick enough to
        // be a border rather than the fill's own edge.
        let stroke = self
            .paint(&config.stroke, config.opacity)
            .filter(|_| fill.is_none() || self.stroke_is_visible(f64::from(config.stroke_width)));
        let Some(stroke) = stroke else {
            return;
        };
        // A rectangle thinner than half a cell in one direction *is* a line in
        // that direction — a tick mark, a rule, a hairline separator. Drawing
        // its four edges would collapse them into one cell and turn a tick into
        // a `┼`, so it is stroked on its centre line instead, in the dot layer,
        // which is the layer for anything smaller than a cell.
        let px_w = self.width / self.cols as f64;
        let px_h = self.height / self.rows as f64;
        let thin_x = width < px_w / 2.0;
        let thin_y = height < px_h / 2.0;
        if thin_x || thin_y {
            let (cx, cy) = (x + width / 2.0, y + height / 2.0);
            let (from, to) = if thin_x {
                ((cx, y), (cx, y + height))
            } else {
                ((x, cy), (x + width, cy))
            };
            self.stroke(
                from,
                to,
                stroke,
                f64::from(config.stroke_width).max(1.0),
                &Dash::solid(),
            );
            return;
        }
        if fill.is_some() {
            // Over a fill the border belongs to the shape, not to the line
            // layer, so it is written as glyphs: the layer above the fill.
            self.outline_glyphs(c0, c1, r0, r1, stroke);
        } else {
            self.rule_hline(c0, c1, r0, stroke);
            self.rule_hline(c0, c1, r1, stroke);
            self.rule_vline(r0, r1, c0, stroke);
            self.rule_vline(r0, r1, c1, stroke);
        }
    }

    fn draw_path(&mut self, config: PathConfig) {
        let fill = self.paint(&config.fill, config.opacity).filter(|_| {
            matches!(
                config.topology,
                PathTopology::Convex | PathTopology::Complex
            )
        });
        if let Some(fill) = fill {
            self.fill_rings(&config.subpaths, fill);
        }
        let stroke = self
            .paint(&config.stroke, config.opacity)
            .filter(|_| fill.is_none() || self.stroke_is_visible(f64::from(config.stroke_width)));
        if let Some(stroke) = stroke {
            let dash = Dash::new(&config.dash);
            let crisp = !self.scope().grid;
            for subpath in &config.subpaths {
                self.stroke_polyline(subpath, stroke, config.stroke_width, &dash, crisp);
            }
        }
    }

    fn draw_text(&mut self, config: TextConfig) -> Result<(), ChartonError> {
        let Some(rgb) = self.paint(&config.color, config.opacity) else {
            return Ok(());
        };
        let bold = config.font_weight == "bold"
            || config
                .font_weight
                .parse::<u16>()
                .is_ok_and(|weight| weight >= 600);
        self.put_text(&config, rgb, bold);
        Ok(())
    }

    fn supports_rotated_text(&self) -> bool {
        false
    }

    fn draw_line(&mut self, config: LineConfig) {
        let Some(rgb) = self.paint(&config.color, config.opacity) else {
            return;
        };
        let (x0, y0) = (f64::from(config.x1), f64::from(config.y1));
        let (x1, y1) = (f64::from(config.x2), f64::from(config.y2));

        self.segment(
            (x0, y0),
            (x1, y1),
            rgb,
            f64::from(config.width),
            &Dash::new(&config.dash),
            !self.scope().grid,
        );
    }

    fn draw_gradient_rect(&mut self, config: GradientRectConfig) {
        // A terminal has no gradient: the ramp is sampled per cell, which is the
        // same loss of resolution the colour bar already has on screen.
        let (x, y) = (f64::from(config.x), f64::from(config.y));
        let (width, height) = (f64::from(config.width), f64::from(config.height));
        let (c0, c1, r0, r1) = self.cell_span(x, y, width, height);
        for row in r0..=r1 {
            for col in c0..=c1 {
                let fx = (col as f64 + 0.5) * self.width / self.cols as f64;
                let fy = (row as f64 + 0.5) * self.height / self.rows as f64;
                let t = if config.is_vertical {
                    ((fy - y) / height).clamp(0.0, 1.0)
                } else {
                    ((fx - x) / width).clamp(0.0, 1.0)
                };
                if let Some(rgb) =
                    ramp(&config.stops, t as Precision).and_then(|color| self.paint(&color, 1.0))
                {
                    self.set_glyph(
                        row,
                        col,
                        Glyph {
                            ch: '█',
                            rgb,
                            bold: false,
                        },
                    );
                }
            }
        }
    }

    fn begin_group(&mut self, group: &Group<'_>) {
        let current = self.scope();
        let clip = match (current.clip, group.clip) {
            (None, clip) => clip,
            (Some(outer), None) => Some(outer),
            (Some(outer), Some(inner)) => Some(intersect(outer, inner)),
        };
        self.scopes.push(Scope {
            clip,
            grid: current.grid || group.role == Role::Grid,
            axis_text: current.axis_text
                || matches!(
                    group.role,
                    Role::TickLabel | Role::AxisTitle | Role::AxisLine
                ),
            axis_rule: current.axis_rule
                || matches!(group.role, Role::AxisLine | Role::Tick | Role::Frame),
        });
    }

    fn end_group(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }
}

// ── Helpers ──────────────────────────────────────────────────────────────────

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";

fn push_color(out: &mut String, rgb: Rgb) {
    out.push_str("\x1b[38;2;");
    out.push_str(&rgb.0.to_string());
    out.push(';');
    out.push_str(&rgb.1.to_string());
    out.push(';');
    out.push_str(&rgb.2.to_string());
    out.push('m');
}

fn to_rgb([r, g, b]: [f32; 3]) -> Rgb {
    (
        (r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (b.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// The 8-bit colour a translucent paint is composited over.
///
/// The chart's own background is the only sensible backdrop: a mark at 50%
/// opacity must look the same here as it does in the SVG.
pub(crate) fn backdrop([r, g, b]: [f32; 3]) -> Rgb {
    to_rgb([r, g, b])
}

/// Whether a point is inside a set of rings, by the even-odd rule.
///
/// Each ring contributes the crossings of a ray cast to the right; an odd count
/// means inside. Testing every ring together is what makes an inner ring a hole
/// regardless of which way its vertices wind.
fn enclosed(rings: &[Vec<(f64, f64)>], x: f64, y: f64) -> bool {
    let mut inside = false;
    for ring in rings {
        for (i, p0) in ring.iter().enumerate() {
            let p1 = ring[(i + 1) % ring.len()];
            if (p0.1 > y) != (p1.1 > y) {
                let t = (y - p0.1) / (p1.1 - p0.1);
                if x < p0.0 + t * (p1.0 - p0.0) {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

/// The intersection of two clip rectangles. A zero or negative size clips
/// everything, which is the correct reading of "no overlap".
fn intersect(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    Rect {
        x,
        y,
        width: ((a.x + a.width).min(b.x + b.width) - x).max(0.0),
        height: ((a.y + a.height).min(b.y + b.height) - y).max(0.0),
    }
}

/// A dash pattern, resolved once per stroke.
struct Dash {
    pattern: Vec<f64>,
    total: f64,
}

impl Dash {
    const fn solid() -> Self {
        Self {
            pattern: Vec::new(),
            total: 0.0,
        }
    }

    fn new(dash: &[Precision]) -> Self {
        let mut pattern: Vec<f64> = dash.iter().map(|&v| f64::from(v).max(0.0)).collect();
        // An odd-length pattern repeats doubled, which is how SVG reads it: the
        // cycle of `[4]` is four on, four off, not always on.
        if pattern.len() % 2 == 1 {
            pattern.extend_from_within(..);
        }
        let total = pattern.iter().sum();
        if total <= 0.0 {
            Self::solid()
        } else {
            Self { pattern, total }
        }
    }

    /// Whether this pattern draws an unbroken line.
    fn is_solid(&self) -> bool {
        self.total <= 0.0
    }

    /// Whether the stroke is "on" at `distance` pixels along its length.
    fn allows(&self, distance: f64) -> bool {
        if self.total <= 0.0 {
            return true;
        }
        let mut offset = distance.rem_euclid(self.total);
        let mut on = true;
        // An odd-length pattern repeats doubled, which is how SVG reads it.
        for &part in self.pattern.iter().chain(self.pattern.iter()) {
            if offset < part {
                return on;
            }
            offset -= part;
            on = !on;
        }
        true
    }
}

/// Sample a stop list at `t` (0 = start of the ramp).
fn ramp(stops: &[(Precision, SingleColor)], t: Precision) -> Option<SingleColor> {
    let first = *stops.first()?;
    let t = t.clamp(0.0, 1.0);
    let mut previous = first;
    for &(offset, color) in stops {
        if offset >= t {
            let span = offset - previous.0;
            if span.abs() < Precision::EPSILON {
                return Some(color);
            }
            let local = (t - previous.0) / span;
            let a = previous.1.rgba();
            let b = color.rgba();
            let lerp = |from: f32, to: f32| f64::from(from + (to - from) * local);
            return Some(SingleColor::from_rgba(
                lerp(a[0], b[0]),
                lerp(a[1], b[1]),
                lerp(a[2], b[2]),
                lerp(a[3], b[3]),
            ));
        }
        previous = (offset, color);
    }
    Some(previous.1)
}

/// Drop characters that would let a data-file label drive the terminal.
///
/// A category name is user data: an `ESC` inside it would end the frame and
/// start an arbitrary escape sequence. Control characters become spaces, which
/// keeps the label visible instead of silently emptying it.
fn sanitize(text: &str) -> String {
    text.chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

/// How many terminal columns a string occupies.
fn display_width(text: &str) -> usize {
    text.chars().map(cell_width).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::layer::CircleConfig;

    /// A 40×12 grid over a 400×240 canvas: ten pixels per column, twenty per
    /// row, so `x = col * 10` and `y = row * 20` land on cell boundaries.
    fn backend() -> TerminalBackend {
        TerminalBackend::new(40, 12, 400.0, 240.0, (255, 255, 255))
    }

    fn rect(x: f64, y: f64, width: f64, height: f64, color: SingleColor) -> RectConfig {
        RectConfig {
            x: x as Precision,
            y: y as Precision,
            width: width as Precision,
            height: height as Precision,
            fill: color,
            stroke: SingleColor::none(),
            stroke_width: 0.0,
            opacity: 1.0,
        }
    }

    fn text(x: f64, y: f64, content: &str) -> TextConfig {
        TextConfig {
            x: x as Precision,
            y: y as Precision,
            text: content.to_string(),
            font_size: 12.0,
            font_family: "sans-serif".to_string(),
            color: SingleColor::literal("#000000"),
            text_anchor: "start".to_string(),
            dominant_baseline: "hanging".to_string(),
            font_weight: "normal".to_string(),
            font_style: "normal".to_string(),
            opacity: 1.0,
            angle: 0.0,
        }
    }

    fn line(x1: f64, y1: f64, x2: f64, y2: f64) -> LineConfig {
        LineConfig {
            x1: x1 as Precision,
            y1: y1 as Precision,
            x2: x2 as Precision,
            y2: y2 as Precision,
            color: SingleColor::literal("#000000"),
            width: 1.0,
            opacity: 1.0,
            dash: vec![],
        }
    }

    /// The rendered rows with escape sequences removed.
    fn plain(backend: &TerminalBackend) -> Vec<String> {
        backend
            .render()
            .lines()
            .map(|line| {
                let mut out = String::new();
                let mut chars = line.chars();
                while let Some(ch) = chars.next() {
                    if ch == '\x1b' {
                        for inner in chars.by_ref() {
                            if inner == 'm' {
                                break;
                            }
                        }
                    } else {
                        out.push(ch);
                    }
                }
                out.trim_end().to_string()
            })
            .collect()
    }

    fn is_braille(row: &str) -> bool {
        row.chars()
            .any(|ch| ('\u{2800}'..='\u{28ff}').contains(&ch))
    }

    #[test]
    fn fills_are_one_block_per_cell() {
        let mut backend = backend();
        backend.draw_rect(rect(0.0, 0.0, 30.0, 40.0, SingleColor::literal("#ff0000")));
        let rows = plain(&backend);
        assert_eq!(rows[0], "███");
        assert_eq!(rows[1], "███");
        assert_eq!(rows[2], "");
        assert!(
            backend.render().contains("\x1b[38;2;255;0;0m"),
            "the fill colour is the foreground"
        );
    }

    #[test]
    fn an_axis_line_keeps_its_cell_over_a_fill() {
        let mut backend = backend();
        // A bar rounds into the row of the x-axis spine; the spine is drawn
        // after the marks in every backend and must stay visible.
        backend.draw_rect(rect(0.0, 0.0, 40.0, 40.0, SingleColor::literal("#ff0000")));
        backend.begin_group(&Group::new(Role::AxisLine));
        backend.draw_line(line(0.0, 20.0, 40.0, 20.0));
        backend.end_group();
        let rows = plain(&backend);
        assert!(rows[1].contains('─'), "axis line: {:?}", rows[1]);
        assert!(
            !rows[1].contains('█'),
            "the fill must yield the spine's cells: {:?}",
            rows[1]
        );
    }

    #[test]
    fn the_text_backend_cannot_rotate_a_glyph() {
        assert!(!backend().supports_rotated_text());
    }

    #[test]
    fn a_sub_cell_rect_still_occupies_a_cell() {
        let mut backend = backend();
        // A 2px legend swatch, far narrower than a cell.
        backend.draw_rect(rect(20.0, 20.0, 2.0, 2.0, SingleColor::literal("#00ff00")));
        let rows = plain(&backend);
        assert_eq!(rows[1], "  █", "the swatch must not disappear");
    }

    #[test]
    fn a_filled_rect_drops_its_hairline_border() {
        let mut backend = backend();
        // A 1px outline around a fill is the fill's own edge at this
        // resolution; drawing it would cost a cell of the mark.
        backend.draw_rect(RectConfig {
            stroke: SingleColor::literal("#000000"),
            stroke_width: 1.0,
            ..rect(0.0, 0.0, 30.0, 40.0, SingleColor::literal("#ff0000"))
        });
        let rows = plain(&backend);
        assert_eq!(rows[0], "███", "the fill reaches the edge");
        assert_eq!(rows[1], "███");
    }

    #[test]
    fn a_thick_border_survives_a_fill() {
        let mut backend = backend();
        backend.draw_rect(RectConfig {
            stroke: SingleColor::literal("#000000"),
            // Half a cell: visible as a border rather than as an edge.
            stroke_width: 5.0,
            ..rect(0.0, 0.0, 30.0, 60.0, SingleColor::literal("#ff0000"))
        });
        let rows = plain(&backend);
        assert_eq!(rows[0], "┌─┐", "a thick border is a border");
        assert_eq!(rows[1], "│█│", "and it has sides, over the fill");
    }

    #[test]
    fn a_filled_path_is_sampled_per_cell() {
        let mut backend = backend();
        // A bar, as the bar renderer emits it: a closed four-point path.
        backend.draw_path(PathConfig {
            fill: SingleColor::literal("#4477aa"),
            stroke: SingleColor::literal("#000000"),
            stroke_width: 1.0,
            opacity: 1.0,
            dash: vec![],
            topology: PathTopology::Convex,
            ..PathConfig::new(vec![(10.0, 0.0), (30.0, 0.0), (30.0, 40.0), (10.0, 40.0)])
        });
        let rows = plain(&backend);
        assert_eq!(rows[0], " ██", "a bar is square, not fringed with dots");
        assert_eq!(rows[1], " ██");
    }

    #[test]
    fn an_axis_label_moves_off_the_axis_line() {
        let mut backend = backend();
        // The axis line and the label share a row once the pixel gap between
        // them is rounded to a cell.
        backend.draw_line(line(0.0, 0.0, 400.0, 0.0));
        backend.begin_group(&Group::new(Role::TickLabel));
        backend.draw_text(text(0.0, 2.0, "Jan")).unwrap();
        backend.end_group();
        let rows = plain(&backend);
        assert!(rows[0].contains('─'), "{:?}", rows[0]);
        assert!(!rows[0].contains("Jan"), "the label left the axis row");
        assert_eq!(rows[1], "Jan", "the label sits below its axis");
    }

    #[test]
    fn text_is_drawn_as_characters() {
        let mut backend = backend();
        backend.draw_text(text(0.0, 0.0, "Jan")).unwrap();
        assert_eq!(plain(&backend)[0], "Jan");
    }

    #[test]
    fn registered_ink_uses_the_terminals_default_foreground() {
        // A black label and a black mark are the default ink of the light theme;
        // the terminal's own foreground is what contrasts with its background,
        // whichever that is. The registered colour must cost no RGB sequence.
        let mut backend = backend().with_terminal_ink([(0, 0, 0)]);
        backend.draw_text(text(0.0, 0.0, "Jan")).unwrap();
        backend.draw_rect(rect(0.0, 20.0, 10.0, 20.0, SingleColor::literal("black")));
        let rendered = backend.render();
        assert!(!rendered.contains("\x1b[38;2;0;0;0m"), "{rendered:?}");
        assert_eq!(plain(&backend)[0], "Jan");
        assert_eq!(plain(&backend)[1], "█");
    }

    #[test]
    fn an_unregistered_colour_keeps_its_rgb_value() {
        let mut backend = backend().with_terminal_ink([(255, 255, 255)]);
        backend.draw_text(text(0.0, 0.0, "Jan")).unwrap();
        assert!(
            backend.render().contains("\x1b[38;2;0;0;0m"),
            "only the registered ink is replaced"
        );
    }

    #[test]
    fn a_middle_anchored_label_is_centred() {
        let mut backend = backend();
        let mut config = text(100.0, 0.0, "Feb");
        config.text_anchor = "middle".to_string();
        backend.draw_text(config).unwrap();
        // Column 10 is the anchor, so three characters span 9..=11.
        assert_eq!(plain(&backend)[0], "         Feb");
    }

    #[test]
    fn a_wide_character_reserves_two_cells() {
        let mut backend = backend();
        backend.draw_text(text(0.0, 0.0, "月份")).unwrap();
        assert_eq!(plain(&backend)[0], "月份");
        assert_eq!(display_width("月份"), 4);
    }

    #[test]
    fn a_shared_cell_belongs_to_the_series_with_more_ink() {
        let red = (255, 0, 0);
        let blue = (0, 0, 255);
        // Three dots of red, one of blue: red keeps the cell.
        let mut first = backend();
        for _ in 0..3 {
            first.set_dot(0, 0, red);
        }
        first.set_dot(0, 0, blue);
        assert_eq!(first.dots[0].unwrap().rgb, red);
        // The same in the other order: red still keeps it.
        let mut second = backend();
        second.set_dot(0, 0, blue);
        for _ in 0..3 {
            second.set_dot(0, 0, red);
        }
        assert_eq!(second.dots[0].unwrap().rgb, red);
        assert_eq!(second.dots[0].unwrap().bits, 1);
    }

    #[test]
    fn a_vertical_label_reads_bottom_to_top() {
        let mut backend = backend();
        // A y-axis title is rotated -90°, so its first character sits at the
        // bottom and its last at the top. The characters themselves stay
        // upright and keep their own forms.
        let mut config = text(0.0, 60.0, "value");
        config.angle = -90.0;
        backend.draw_text(config).unwrap();
        let rows: Vec<String> = plain(&backend)
            .into_iter()
            .filter(|row| !row.is_empty())
            .collect();
        assert_eq!(rows, ["e", "u", "l", "a", "v"]);
    }

    #[test]
    fn a_vertical_label_keeps_its_brackets() {
        let mut backend = backend();
        let mut config = text(0.0, 60.0, "a(b)");
        config.angle = -90.0;
        backend.draw_text(config).unwrap();
        let rows: Vec<String> = plain(&backend)
            .into_iter()
            .filter(|row| !row.is_empty())
            .collect();
        assert_eq!(rows, [")", "b", "(", "a"]);
    }

    #[test]
    fn a_horizontal_label_keeps_its_brackets() {
        let mut backend = backend();
        backend.draw_text(text(0.0, 0.0, "a(b)")).unwrap();
        assert_eq!(plain(&backend)[0], "a(b)");
    }

    #[test]
    fn control_characters_in_a_label_cannot_escape() {
        let mut backend = backend();
        backend
            .draw_text(text(0.0, 0.0, "a\x1b[31mb\u{7}"))
            .unwrap();
        // Every escape in the output is one the renderer emits: a reset, a
        // colour, and the row's closing reset. Nothing the label carried.
        let rendered = backend.render();
        let stripped: String = rendered
            .replace("\x1b[0m", "")
            .replace("\x1b[38;2;0;0;0m", "");
        assert!(!stripped.contains('\x1b'), "{rendered:?}");
        assert!(stripped.contains("a [31mb"), "the label stays visible");
    }

    #[test]
    fn horizontal_and_vertical_lines_become_box_drawing() {
        let mut backend = backend();
        backend.draw_line(line(0.0, 0.0, 40.0, 0.0));
        backend.draw_line(line(0.0, 0.0, 0.0, 40.0));
        let rows = plain(&backend);
        assert_eq!(rows[0], "┌───╴");
        assert_eq!(rows[1], "│");
        assert_eq!(rows[2], "╵");
    }

    #[test]
    fn crossing_lines_join_instead_of_overwriting() {
        let mut backend = backend();
        backend.draw_line(line(0.0, 20.0, 40.0, 20.0));
        backend.draw_line(line(20.0, 0.0, 20.0, 40.0));
        // The crossing cell has all four edges.
        assert_eq!(plain(&backend)[1].chars().nth(2), Some('┼'));
    }

    #[test]
    fn a_diagonal_line_uses_braille() {
        let mut backend = backend();
        backend.draw_line(line(0.0, 0.0, 40.0, 40.0));
        let rows = plain(&backend);
        assert!(is_braille(&rows[0]), "a slope must be drawn with dots");
    }

    #[test]
    fn grid_lines_do_not_mask_marks() {
        let mut backend = backend();
        backend.draw_circle(CircleConfig {
            x: 20.0,
            y: 10.0,
            radius: 4.0,
            fill: SingleColor::literal("#ff0000"),
            stroke: SingleColor::none(),
            stroke_width: 0.0,
            opacity: 1.0,
        });
        backend.begin_group(&Group::new(Role::Grid));
        backend.draw_line(line(0.0, 10.0, 400.0, 10.0));
        backend.end_group();
        let rows = plain(&backend);
        assert!(is_braille(&rows[0]), "the mark survives the grid line");
        assert!(
            !rows[0].contains('─'),
            "a grid line must not replace a mark's cell: {:?}",
            rows[0]
        );
    }

    #[test]
    fn axis_lines_outside_a_grid_scope_stay_crisp() {
        let mut backend = backend();
        backend.begin_group(&Group::new(Role::AxisLine));
        backend.draw_line(line(0.0, 0.0, 40.0, 0.0));
        backend.end_group();
        assert_eq!(plain(&backend)[0], "╶───╴");
    }

    #[test]
    fn translucent_paint_is_composited_over_the_background() {
        let mut backend = backend();
        let half_black = SingleColor::from_rgba(0.0, 0.0, 0.0, 0.5);
        backend.draw_rect(rect(0.0, 0.0, 10.0, 20.0, half_black));
        // 50% black over white is mid grey.
        assert!(
            backend.render().contains("\x1b[38;2;128;128;128m"),
            "{}",
            backend.render()
        );
    }

    #[test]
    fn clipping_keeps_marks_out_of_the_margin() {
        let mut backend = backend();
        backend.begin_group(&Group {
            role: Role::Plot,
            layer: None,
            series: None,
            mark: None,
            label: None,
            clip: Some(Rect::new(20.0, 0.0, 20.0, 40.0)),
        });
        backend.draw_rect(rect(0.0, 0.0, 400.0, 20.0, SingleColor::literal("#000000")));
        backend.end_group();
        assert_eq!(plain(&backend)[0], "  ██", "only the clipped half is drawn");
    }

    #[test]
    fn nested_clips_intersect() {
        let mut backend = backend();
        let outer = Group {
            role: Role::Plot,
            layer: None,
            series: None,
            mark: None,
            label: None,
            clip: Some(Rect::new(0.0, 0.0, 100.0, 240.0)),
        };
        let inner = Group {
            role: Role::Series,
            layer: None,
            series: None,
            mark: None,
            label: None,
            clip: Some(Rect::new(60.0, 0.0, 100.0, 240.0)),
        };
        backend.begin_group(&outer);
        backend.begin_group(&inner);
        backend.draw_rect(rect(0.0, 0.0, 400.0, 20.0, SingleColor::literal("#000000")));
        backend.end_group();
        backend.end_group();
        // Columns 6..=9 survive both clips.
        assert_eq!(plain(&backend)[0], "      ████");
    }

    #[test]
    fn the_colour_is_emitted_only_when_it_changes() {
        let mut backend = backend();
        for col in 0..10 {
            backend.draw_rect(rect(
                f64::from(col) * 10.0,
                0.0,
                10.0,
                20.0,
                SingleColor::literal("#123456"),
            ));
        }
        assert_eq!(
            backend.render().matches("\x1b[38;2;18;52;86m").count(),
            1,
            "one run of one colour costs one sequence"
        );
    }

    #[test]
    fn every_row_ends_with_a_newline() {
        let mut backend = backend();
        backend.draw_rect(rect(0.0, 0.0, 40.0, 40.0, SingleColor::literal("#abcdef")));
        let rendered = backend.render();
        assert_eq!(rendered.lines().count(), 12);
        assert!(rendered.ends_with('\n'));
    }

    #[test]
    fn dash_patterns_alternate() {
        assert!(Dash::new(&[4.0, 4.0]).allows(0.0));
        assert!(!Dash::new(&[4.0, 4.0]).allows(6.0));
        assert!(Dash::new(&[4.0, 4.0]).allows(8.0));
        // An odd pattern repeats doubled, so `[4]` is four on, four off.
        assert!(!Dash::new(&[4.0]).allows(5.0));
        // No pattern is solid.
        assert!(Dash::solid().allows(1_000.0));
    }

    #[test]
    fn a_gradient_rect_is_sampled_per_cell() {
        let mut backend = backend();
        backend.draw_gradient_rect(GradientRectConfig {
            x: 0.0,
            y: 0.0,
            width: 40.0,
            height: 20.0,
            stops: vec![
                (0.0, SingleColor::literal("#000000")),
                (1.0, SingleColor::literal("#ffffff")),
            ],
            is_vertical: false,
            field: "value".to_string(),
        });
        assert!(
            backend.render().matches("\x1b[38;2;").count() >= 4,
            "each cell samples the ramp: {}",
            backend.render()
        );
    }
}
