//! Horizontal bar chart: one labelled row per value, on a shared linear scale.
//!
//! ```text
//!  Title (unit)
//!  label A        ██████████████████████        1.234 unit
//!  label B        ███████                       0.412 unit
//! ```

use super::{Svg, palette};

/// One row of the chart.
pub struct Bar<'a> {
    pub label: &'a str,
    /// Value in the chart's display unit. Must be non-negative.
    pub value: f64,
}

pub struct BarChart<'a> {
    pub title: &'a str,
    /// Unit appended to the title and to each value, e.g. `"s"` or `"ms"`.
    pub unit: &'a str,
    pub bars: &'a [Bar<'a>],
}

// Layout, in SVG units. Rows are stacked top to bottom.
const WIDTH: u32 = 760;
const HEADER: u32 = 54; // space above the first row, for the title
const ROW_HEIGHT: u32 = 26;
const LABEL_X: f64 = 12.;
const BAR_X: f64 = 220.;
const BAR_MAX_WIDTH: f64 = 420.;
const BAR_THICKNESS: f64 = 14.;
const VALUE_X: f64 = 650.;

/// Render the chart. The longest bar spans the full width; an empty chart
/// renders just the title.
pub fn render(chart: &BarChart) -> String {
    // EPSILON avoids dividing by zero when every value is 0.
    let max = chart
        .bars
        .iter()
        .map(|bar| bar.value)
        .fold(f64::EPSILON, f64::max);
    let height = HEADER + chart.bars.len() as u32 * ROW_HEIGHT;
    let title = format!("{} ({})", chart.title, chart.unit);

    let mut svg = Svg::new(WIDTH, height, &title);
    svg.text(LABEL_X, 25., r#"font-size="18""#, &title);
    for (row, bar) in chart.bars.iter().enumerate() {
        // `baseline` is where the row's text sits; the bar is drawn just above.
        let baseline = f64::from(HEADER - 1 + row as u32 * ROW_HEIGHT);
        svg.text(LABEL_X, baseline, "", bar.label);
        svg.rect(
            BAR_X,
            baseline - 13.,
            BAR_MAX_WIDTH * bar.value / max,
            BAR_THICKNESS,
            palette::ACCENT,
        );
        svg.text(
            VALUE_X,
            baseline,
            "",
            &format!("{:.3} {}", bar.value, chart.unit),
        );
    }
    svg.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_bars_to_the_largest_value() {
        let bars = [
            Bar {
                label: "fast",
                value: 1.,
            },
            Bar {
                label: "slow",
                value: 2.,
            },
        ];
        let svg = render(&BarChart {
            title: "Durations",
            unit: "s",
            bars: &bars,
        });
        assert!(svg.contains(r#"height="106""#));
        assert!(svg.contains(r#"width="210.00""#));
        assert!(svg.contains(r#"width="420.00""#));
        assert!(svg.contains("2.000 s"));
    }

    #[test]
    fn empty_and_zero_charts_do_not_divide_by_zero() {
        let bars = [Bar {
            label: "idle",
            value: 0.,
        }];
        let svg = render(&BarChart {
            title: "t",
            unit: "s",
            bars: &bars,
        });
        assert!(!svg.contains("NaN") && !svg.contains("inf"));
        let svg = render(&BarChart {
            title: "t",
            unit: "s",
            bars: &[],
        });
        assert!(!svg.contains("<rect x="));
    }
}
