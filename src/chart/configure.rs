//! `configure_<mark>`: tuning one mark's own properties.
//!
//! Every mark exposes the same operation — take the mark out of the chart, hand
//! it to a closure, put the result back — so the operation is written once, in
//! [`Chart::configure_mark`], and the named methods below are only its
//! signatures. A mark that needs a knob of its own adds a builder to `MarkX`,
//! not a new mechanism here.

use crate::chart::Chart;
use crate::mark::{
    area::MarkArea, bar::MarkBar, boxplot::MarkBoxplot, contour::MarkContour, density::MarkDensity,
    density_2d::MarkDensity2D, errorbar::MarkErrorBar, histogram::MarkHist, line::MarkLine,
    path::MarkPath, point::MarkPoint, polygon::MarkPolygon, rect::MarkRect, rule::MarkRule,
    text::MarkText, tick::MarkTick, violin::MarkViolin,
};

/// Declares one `configure_<name>` method per mark.
macro_rules! configurators {
    ($(
        $(#[$doc:meta])*
        $method:ident for $mark:ty
    )*) => {
        $(
            impl Chart<$mark> {
                $(#[$doc])*
                pub fn $method<F>(self, f: F) -> Self
                where
                    F: FnOnce($mark) -> $mark,
                {
                    self.configure_mark(f)
                }
            }
        )*
    };
}

configurators! {
    /// Configures the visual properties of the area mark using a closure.
    configure_area for MarkArea

    /// Configures the visual properties of the bar mark using a closure.
    ///
    /// ```rust,ignore
    /// chart.mark_bar()?
    ///      .configure_bar(|b| b.with_color("steelblue").with_width(0.6).with_span(0.8))
    /// ```
    configure_bar for MarkBar

    /// Configures boxplot properties such as outliers and spacing.
    configure_boxplot for MarkBoxplot

    /// Configures the contour recipe and its visual style.
    ///
    /// ```rust,ignore
    /// chart!(x, y, z)?
    ///     .mark_contour("z")?
    ///     .configure_contour(|c| c.with_levels(12).with_stroke_width(1.5))
    ///     .encode((alt::x("x"), alt::y("y")))?;
    /// ```
    configure_contour for MarkContour

    /// Configures the density recipe and its visual style.
    ///
    /// ```rust,ignore
    /// chart!(iris)?
    ///     .mark_density()?
    ///     .configure_density(|d| d.with_opacity(0.5).with_bandwidth(BandwidthType::Silverman))
    ///     .encode((alt::x("sepal_length"), alt::color("species")))?;
    /// ```
    configure_density for MarkDensity

    /// Configures the 2-D density recipe and its visual style.
    ///
    /// ```rust,ignore
    /// chart!(iris)?
    ///     .mark_density_2d()?
    ///     .configure_density_2d(|d| d.with_grid_size(60).with_padding(0.2))
    ///     .encode((alt::x("sepal_length"), alt::y("petal_length")))?;
    /// ```
    configure_density_2d for MarkDensity2D

    /// Configures the error bar's appearance: cap length, stroke width and
    /// whether the centre mark is drawn.
    ///
    /// ```rust,ignore
    /// chart.mark_errorbar()?
    ///      .configure_errorbar(|e| e.with_color("blue").with_cap_length(5.0).with_center(true))
    /// ```
    configure_errorbar for MarkErrorBar

    /// Configures the visual properties of the histogram bars using a closure.
    configure_hist for MarkHist

    /// Configures the visual properties of the line mark using a closure.
    ///
    /// ```rust,ignore
    /// chart.mark_line()?
    ///      .configure_line(|l| l.with_color("blue").with_stroke_width(2.5).with_interpolation("basis"))
    /// ```
    configure_line for MarkLine

    /// Configures the visual properties of the open path mark using a closure.
    ///
    /// ```rust,ignore
    /// chart.mark_path()?
    ///      .configure_path(|p| p.with_stroke("#2563eb").with_stroke_width(1.5))
    /// ```
    configure_path for MarkPath

    /// Configures the visual properties of the point mark using a closure.
    ///
    /// The primary entry point for customising a scatter plot: the closure
    /// receives the mark and may chain any number of its builder methods.
    ///
    /// ```rust,ignore
    /// chart.mark_point()?
    ///      .configure_point(|m| m.with_color("red").with_size(5.0).with_opacity(0.8))
    /// ```
    configure_point for MarkPoint

    /// Configures the visual properties of the closed, filled polygon mark.
    ///
    /// ```rust,ignore
    /// chart.mark_polygon()?
    ///      .configure_polygon(|p| p.with_fill("#dbeafe").with_stroke("none"))
    /// ```
    configure_polygon for MarkPolygon

    /// Configures the visual properties of the rectangle mark using a closure.
    configure_rect for MarkRect

    /// Configures the visual properties of the rule mark (thresholds, guides).
    configure_rule for MarkRule

    /// Configures the text mark: font size, anchor and content.
    configure_text for MarkText

    /// Configures the visual properties of the tick mark using a closure.
    configure_tick for MarkTick

    /// Configures the violin recipe and its visual style.
    ///
    /// ```rust,ignore
    /// chart!(penguins)?
    ///     .mark_violin()?
    ///     .configure_violin(|v| v.with_split(true).with_color("#95a5a6"))
    ///     .encode((alt::x("Species"), alt::y("Body Mass (g)"), alt::color("Sex")))?;
    /// ```
    configure_violin for MarkViolin
}
