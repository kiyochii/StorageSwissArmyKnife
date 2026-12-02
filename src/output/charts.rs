//! The concrete charts dswk writes, built on the generic [`super::svg`] charts.
//!
//! This is the only place that knows both the benchmark data types and the
//! chart layout, so the SVG code stays free of domain types and the
//! benchmarks stay free of rendering code.

use std::path::Path;

use anyhow::Result;

use crate::benchmark::small_files::SmallFilesReport;

use super::svg::{
    self,
    bar_chart::{self, Bar, BarChart},
    line_chart::{self, LineChart},
};

/// File name of the small-file speed chart inside a run directory.
pub const SMALL_FILES_SPEED: &str = "small-files.svg";

/// Write `small-files.svg`: write speed of each file, in write order.
/// Slowdowns over the run (e.g. an exhausted SLC cache) show up as a drop.
pub fn small_files_speed(directory: &Path, report: &SmallFilesReport) -> Result<()> {
    let points: Vec<_> = report
        .samples
        .iter()
        .map(|sample| (sample.file_index, sample.megabytes_per_second))
        .collect();
    let markup = line_chart::render(&LineChart {
        title: "Write speed per file",
        x_label: "File write order",
        y_label: "MB/s",
        points: &points,
    })?;
    svg::save(&directory.join(SMALL_FILES_SPEED), &markup)
}

/// Write a horizontal bar chart of durations.
///
/// `seconds` holds `(label, duration in seconds)` rows; `unit` selects how
/// they are displayed. Bar lengths are relative, so the unit only affects the
/// printed numbers.
pub fn durations<'a>(
    path: &Path,
    title: &str,
    unit: TimeUnit,
    seconds: impl IntoIterator<Item = (&'a str, f64)>,
) -> Result<()> {
    let bars: Vec<_> = seconds
        .into_iter()
        .map(|(label, value)| Bar {
            label,
            value: value * unit.per_second(),
        })
        .collect();
    let markup = bar_chart::render(&BarChart {
        title,
        unit: unit.symbol(),
        bars: &bars,
    });
    svg::save(path, &markup)
}

/// Display unit for [`durations`].
#[derive(Clone, Copy)]
pub enum TimeUnit {
    Seconds,
    Milliseconds,
}

impl TimeUnit {
    fn per_second(self) -> f64 {
        match self {
            Self::Seconds => 1.,
            Self::Milliseconds => 1000.,
        }
    }

    fn symbol(self) -> &'static str {
        match self {
            Self::Seconds => "s",
            Self::Milliseconds => "ms",
        }
    }
}
