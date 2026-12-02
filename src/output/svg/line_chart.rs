//! Line chart for an ordered series indexed by integers (1st, 2nd, 3rd...).
//!
//! The y axis starts at zero and ends at the largest value, with five evenly
//! spaced guide lines. The x axis spans the first to the last index, with at
//! most seven integer ticks. A single point is drawn as a dot, since a
//! polyline needs at least two.

use anyhow::{Result, ensure};

use super::{Svg, palette};

pub struct LineChart<'a> {
    pub title: &'a str,
    pub x_label: &'a str,
    pub y_label: &'a str,
    /// `(index, value)` pairs with strictly increasing indices and
    /// non-negative values.
    pub points: &'a [(u32, f64)],
}

// Layout, in SVG units.
const WIDTH: u32 = 900;
const HEIGHT: u32 = 448;
/// Plot area: data is mapped into this rectangle; labels sit outside it.
const LEFT: f64 = 80.;
const RIGHT: f64 = 860.;
const TOP: f64 = 60.;
const BOTTOM: f64 = 380.;
/// Guide lines are drawn at 0/4, 1/4, ... 4/4 of the maximum.
const Y_DIVISIONS: u32 = 4;
/// At most this many intervals between x ticks, to keep labels readable.
const MAX_X_DIVISIONS: u64 = 6;
const SMALL: &str = r#"font-size="13""#;

pub fn render(chart: &LineChart) -> Result<String> {
    let (Some(&(first, _)), Some(&(last, _))) = (chart.points.first(), chart.points.last()) else {
        anyhow::bail!("a line chart needs at least one point");
    };
    ensure!(
        chart.points.windows(2).all(|pair| pair[0].0 < pair[1].0),
        "line chart indices must be strictly increasing"
    );

    // --- Scales: data space -> SVG space -----------------------------------
    let max = chart
        .points
        .iter()
        .map(|&(_, value)| value)
        .fold(f64::EPSILON, f64::max);
    let span = u64::from(last - first);
    let x = |index: u64| {
        if span == 0 {
            // A single index: center it instead of dividing by zero.
            (LEFT + RIGHT) / 2.
        } else {
            LEFT + (RIGHT - LEFT) * (index - u64::from(first)) as f64 / span as f64
        }
    };
    // SVG's y grows downwards, so larger values map closer to TOP.
    let y = |value: f64| BOTTOM - (BOTTOM - TOP) * value / max;

    // --- Frame: title, guide lines, ticks and axes --------------------------
    let mut svg = Svg::new(WIDTH, HEIGHT, chart.title);
    svg.text(LEFT, 30., r#"font-size="20""#, chart.title);
    svg.text(20., 45., SMALL, chart.y_label);

    for tick in 0..=Y_DIVISIONS {
        let value = max * f64::from(tick) / f64::from(Y_DIVISIONS);
        let position = y(value);
        svg.path(&format!("M {LEFT} {position:.2} H {RIGHT}"), palette::GRID);
        svg.text(
            LEFT - 10.,
            position,
            r#"dy=".35em" text-anchor="end" font-size="13""#,
            &format!("{value:.2}"),
        );
    }

    // Integer ticks only: with fewer intervals than MAX_X_DIVISIONS, every
    // index gets a tick; otherwise they are spread as evenly as integers allow.
    let divisions = span.min(MAX_X_DIVISIONS);
    for tick in 0..=divisions {
        let index = u64::from(first) + tick * span / divisions.max(1);
        let position = x(index);
        svg.path(&format!("M {position:.2} {BOTTOM} v 5"), palette::INK);
        svg.text(
            position,
            BOTTOM + 25.,
            r#"text-anchor="middle" font-size="13""#,
            &index.to_string(),
        );
    }

    // Axes are drawn after the grid so they stay on top of it.
    svg.path(
        &format!("M {LEFT} {TOP} V {BOTTOM} H {RIGHT}"),
        palette::INK,
    );
    svg.text(
        (LEFT + RIGHT) / 2.,
        BOTTOM + 53.,
        r#"text-anchor="middle""#,
        chart.x_label,
    );

    // --- Data ---------------------------------------------------------------
    if let [(index, value)] = chart.points {
        svg.circle(x(u64::from(*index)), y(*value), 4., palette::ACCENT);
    } else {
        svg.polyline(
            chart
                .points
                .iter()
                .map(|&(index, value)| (x(u64::from(index)), y(value))),
            palette::ACCENT,
        );
    }
    Ok(svg.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(points: &[(u32, f64)]) -> Result<String> {
        render(&LineChart {
            title: "Speed",
            x_label: "Order",
            y_label: "MB/s",
            points,
        })
    }

    #[test]
    fn single_point_is_a_centered_dot() {
        let svg = chart(&[(1, 5.)]).unwrap();
        assert!(svg.contains(r#"<circle cx="470.00" cy="60.00""#));
        assert!(!svg.contains("<polyline"));
    }

    #[test]
    fn series_spans_the_plot_area() {
        let svg = chart(&[(1, 0.), (2, 10.), (3, 5.)]).unwrap();
        assert!(svg.contains(r#"points="80.00,380.00 470.00,60.00 860.00,220.00""#));
        assert!(svg.contains("MB/s"));
    }

    #[test]
    fn rejects_empty_or_unordered_series() {
        assert!(chart(&[]).is_err());
        assert!(chart(&[(2, 1.), (1, 1.)]).is_err());
    }
}
