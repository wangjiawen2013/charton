mod common;

use charton::prelude::*;
use std::error::Error;

#[test]
fn test_pie() -> Result<(), Box<dyn Error>> {
    // Create sample data frame for donut chart
    let category = ["A", "B", "C", "E", "D", "E"];
    let value = [25.0, 30.0, 15.0, 30.0, 20.0, 10.0];

    // Create donut chart
    chart!(value, category)?
        .mark_bar()?
        .encode((
            alt::x(""),             // x encoding for donut chart (empty string for donut chart)
            alt::y("value"),        // theta encoding for donut slices
            alt::color("category"), // color encoding for different segments
        ))?
        .with_coord(CoordSystem::Polar)
        .save("./target/test-output/pie.svg")?;

    Ok(())
}

#[test]
fn test_donut() -> Result<(), Box<dyn Error>> {
    // Create sample data frame for donut chart
    let category = ["A", "B", "C", "E", "D", "E"];
    let value = [25.0, 30.0, 15.0, 30.0, 20.0, 10.0];

    // Create donut chart
    chart!(value, category)?
        .mark_bar()?
        .encode((
            alt::x(""),             // x encoding for donut chart (empty string for donut chart)
            alt::y("value"),        // theta encoding for donut slices
            alt::color("category"), // color encoding for different segments
        ))?
        .with_coord(CoordSystem::Polar)
        .with_inner_radius(0.5) // Creates a donut chart
        .save("./target/test-output/donut.svg")?;

    Ok(())
}

#[test]
fn test_rose() -> Result<(), Box<dyn Error>> {
    // Create sample data with x and y values
    let type1 = ["a", "b", "c", "d"];
    let value = [4.9, 5.3, 5.5, 6.5];

    chart!(type1, value)?
        .mark_bar()?
        .encode((alt::x("type1"), alt::y("value"), alt::color("type1")))?
        .with_y_label("value")
        .with_coord(CoordSystem::Polar)
        .save("./target/test-output/rose.svg")?;

    Ok(())
}

#[test]
fn test_nightingale() -> Result<(), Box<dyn Error>> {
    let month = [
        "Jan", "Jan", "Jan", "Jan", "Feb", "Feb", "Feb", "Feb", "Mar", "Mar", "Mar", "Mar",
    ];
    let revenue = [
        500.0, 120.1, 90.0, 140.0, 110.0, 130.0, 100.0, 120.0, 90.0, 140.0, 110.0, 130.0,
    ];
    let region = [
        "North", "South", "East", "West", "North", "South", "East", "West", "North", "South",
        "East", "West",
    ];

    // Create a bar chart with color encoding
    chart!(month, revenue, region)?
        .mark_bar()?
        .encode((
            alt::x("month"),
            alt::y("revenue")
                .with_stack("stacked")
                .with_normalize(false),
            alt::color("region"),
        ))?
        .with_title("Colored Bar Chart Example")
        .with_coord(CoordSystem::Polar)
        .save("./target/test-output/nightingale.svg")?;

    Ok(())
}


// ---------------------------------------------------------------------------
// Polar geometry: pie, donut and rose must be true circles
// ---------------------------------------------------------------------------

/// The closed filled paths of a polar chart (one per slice/wedge).
fn closed_paths(svg: &str) -> Vec<Vec<(f64, f64)>> {
    svg.lines()
        .filter(|line| {
            line.starts_with("<path") && line.contains(" Z\"") && !line.contains("fill=\"none\"")
        })
        .map(|line| {
            let d = line
                .split("d=\"")
                .nth(1)
                .and_then(|rest| rest.split('\"').next())
                .expect("a path has a d attribute");
            let numbers: Vec<f64> = d
                .replace(['M', 'L', 'Z'], " ")
                .split_whitespace()
                .map(|token| token.parse::<f64>().expect("a coordinate"))
                .collect();
            numbers
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| (pair[0], pair[1]))
                .collect()
        })
        .collect()
}

/// Panel centre and inscribed radius, plus the polar axis ring's own check.
fn polar_geometry(svg: &str) -> (f64, f64, f64) {
    let (x, y, width, height) = common::plot_rect(svg);
    let (cx, cy, r) = (x + width / 2.0, y + height / 2.0, width.min(height) / 2.0);
    let ring = svg
        .lines()
        .find(|line| line.starts_with("<circle") && line.contains("fill=\"none\""))
        .expect("the polar axis draws its outer ring as a real circle");
    assert!((common::attr(ring, "cx") - cx).abs() < 1e-6, "{ring}");
    assert!((common::attr(ring, "cy") - cy).abs() < 1e-6, "{ring}");
    assert!((common::attr(ring, "r") - r).abs() < 1e-6, "{ring}");
    (cx, cy, r)
}

fn radius(x: f64, y: f64, cx: f64, cy: f64) -> f64 {
    (x - cx).hypot(y - cy)
}

fn pie_svg(inner_radius: Option<f64>) -> Result<String, Box<dyn Error>> {
    let category = ["A", "B", "C", "D"];
    let value = [35.0, 25.0, 20.0, 15.0];
    let mut chart = chart!(value, category)?
        .mark_bar()?
        .encode((
            alt::x(""),
            alt::y("value"),
            alt::color("category"),
        ))?
        .with_coord(CoordSystem::Polar);
    if let Some(radius) = inner_radius {
        chart = chart.with_inner_radius(radius);
    }
    Ok(chart.to_svg()?)
}

#[test]
fn pie_and_donut_are_true_circles() -> Result<(), Box<dyn Error>> {
    for inner in [None, Some(0.5)] {
        let svg = pie_svg(inner)?;
        let (cx, cy, r) = polar_geometry(&svg);
        let paths = closed_paths(&svg);
        assert!(!paths.is_empty(), "expected filled slices");

        let inner_r = inner.unwrap_or(0.0) * r;
        let mut outer = Vec::new();
        for point in paths.iter().flatten() {
            let rad = radius(point.0, point.1, cx, cy);
            let near_outer = (rad - r).abs() < 0.02;
            let near_inner = (rad - inner_r).abs() < 0.02;
            assert!(
                near_outer || near_inner,
                "slice point at radius {rad} is neither on the outer circle ({r}) nor the inner one ({inner_r})"
            );
            if near_outer {
                outer.push(*point);
            }
        }
        assert!(!outer.is_empty());
        let min_x = outer.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let max_x = outer.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        let min_y = outer.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let max_y = outer.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
        assert!(
            ((max_x - min_x) - 2.0 * r).abs() < 0.05,
            "outer circle width {} != height {}",
            max_x - min_x,
            max_y - min_y
        );
        assert!(
            ((max_y - min_y) - 2.0 * r).abs() < 0.05,
            "outer circle height {} != diameter {}",
            max_y - min_y,
            2.0 * r
        );
    }
    Ok(())
}

#[test]
fn rose_wedges_are_circular_sectors() -> Result<(), Box<dyn Error>> {
    let category = ["a", "b", "c", "d"];
    let value = [5.0, 10.0, 15.0, 20.0];
    let svg = chart!(category, value)?
        .mark_bar()?
        .encode((
            alt::x("category"),
            alt::y("value"),
            alt::color("category"),
        ))?
        .with_coord(CoordSystem::Polar)
        .to_svg()?;

    let (cx, cy, r) = polar_geometry(&svg);
    let paths = closed_paths(&svg);
    assert_eq!(paths.len(), 4, "one wedge per category");

    let mut outer_radii = Vec::new();
    for path in &paths {
        let radii: Vec<f64> = path
            .iter()
            .map(|point| radius(point.0, point.1, cx, cy))
            .collect();
        let outer: Vec<f64> = radii.iter().copied().filter(|rad| *rad > 1e-6).collect();
        assert!(!outer.is_empty(), "a wedge has an outer arc");
        let mean = outer.iter().sum::<f64>() / outer.len() as f64;
        for rad in &outer {
            assert!(
                (rad - mean).abs() < 0.02,
                "wedge outer arc is not a circle: radius {rad} vs {mean}"
            );
        }
        assert!(
            outer.iter().all(|rad| *rad <= r + 0.01),
            "a wedge must stay inside the polar ring"
        );
        outer_radii.push(mean);
    }
    // A Nightingale-style rose scales radius by sqrt(value), so larger values
    // still get strictly larger circular wedges.
    for pair in outer_radii.windows(2) {
        assert!(pair[1] > pair[0], "rose radii should grow with value: {outer_radii:?}");
    }
    Ok(())
}
