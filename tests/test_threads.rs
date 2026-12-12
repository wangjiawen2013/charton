//! The drawing must not depend on how many workers computed it.
//!
//! These tests render the same chart twice, once on one worker and once on every
//! available core, and compare the output byte for byte. They are also the
//! regression guard for the chunk-ordered reductions in `par`: if worker count
//! ever leaks into the result, a snapshot here changes even though the data did
//! not.

use charton::prelude::*;

fn scatter_svg(threads: usize, rows: usize) -> Result<String, Box<dyn std::error::Error>> {
    let x: Vec<f64> = (0..rows).map(|i| i as f64).collect();
    let y: Vec<f64> = (0..rows).map(|i| ((i * 37) % 1_000) as f64).collect();

    let svg = chart!(x, y)?
        .with_threads(threads)
        .mark_point()?
        .encode((alt::x("x"), alt::y("y")))?
        .with_size(420, 320)
        .to_svg()?;
    Ok(svg)
}

#[test]
fn a_scatter_does_not_depend_on_the_worker_count() {
    // Above `MIN_PARALLEL_LEN`, so `with_threads(0)` really does take the
    // chunked path on a multi-core machine.
    let serial = scatter_svg(1, 50_000).expect("serial render");
    let parallel = scatter_svg(0, 50_000).expect("parallel render");
    assert_eq!(serial, parallel);
}

#[test]
fn a_small_chart_does_not_depend_on_the_worker_count() {
    // Below the threshold, both runs are serial by construction; this pins down
    // that the small-data shortcut is also order-stable.
    let one = scatter_svg(1, 500).expect("serial render");
    let many = scatter_svg(0, 500).expect("parallel-configured render");
    assert_eq!(one, many);
}

#[test]
fn with_threads_is_the_same_on_a_layered_chart() {
    let x: Vec<f64> = (0..20_000).map(|i| i as f64).collect();
    let y: Vec<f64> = (0..20_000).map(|i| ((i * 13) % 500) as f64).collect();

    let build = |threads: usize| -> Result<String, Box<dyn std::error::Error>> {
        let chart = chart!(x, y)?
            .mark_point()?
            .encode((alt::x("x"), alt::y("y")))?;
        Ok(chart.with_threads(threads).to_svg()?)
    };

    assert_eq!(
        build(1).expect("serial render"),
        build(0).expect("parallel render")
    );
}
