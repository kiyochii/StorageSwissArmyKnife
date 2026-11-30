use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::{Context, Result};

use crate::benchmark::small_files::SmallFilesReport;

pub const FILENAME: &str = "small-files.svg";

pub fn write(path: &Path, report: &SmallFilesReport) -> Result<()> {
    let last = report.samples.last().context("no write samples")?;
    let mut svg = BufWriter::new(
        File::create_new(path).with_context(|| format!("failed to create {}", path.display()))?,
    );
    let max = report
        .samples
        .iter()
        .map(|sample| sample.megabytes_per_second)
        .fold(f64::EPSILON, f64::max);
    let x_min = 80.;
    let x_max = 860.;
    let y_min = 60.;
    let y_max = 380.;
    let intervals = last.file_index - 1;
    let x = |index: u32| {
        if intervals == 0 {
            (x_min + x_max) / 2.
        } else {
            x_min + (x_max - x_min) * f64::from(index - 1) / f64::from(intervals)
        }
    };
    let y = |speed: f64| y_max - (y_max - y_min) * speed / max;

    writeln!(
        svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="900" height="448" viewBox="0 0 900 448" role="img" aria-labelledby="title"><title id="title">Write speed per file</title><rect width="100%" height="100%" fill="white"/><g font-family="sans-serif" fill="#263238"><text x="80" y="30" font-size="20">Write speed per file</text><text x="20" y="45" font-size="13">MB/s</text>"##
    )?;
    for tick in 0..=4 {
        let value = max * f64::from(tick) / 4.;
        let pos = y(value);
        writeln!(
            svg,
            r##"<path d="M {x_min} {pos:.2} H {x_max}" stroke="#d6dce0"/><text x="70" y="{pos:.2}" dy=".35em" text-anchor="end" font-size="13">{value:.2}</text>"##
        )?;
    }
    let ticks = intervals.min(6);
    for tick in 0..=ticks {
        let index = 1 + tick * intervals / ticks.max(1);
        let pos = x(index);
        writeln!(
            svg,
            r##"<path d="M {pos:.2} {y_max} v 5" stroke="#263238"/><text x="{pos:.2}" y="405" text-anchor="middle" font-size="13">{index}</text>"##
        )?;
    }
    writeln!(
        svg,
        r##"<path d="M {x_min} {y_min} V {y_max} H {x_max}" fill="none" stroke="#263238"/><text x="470" y="433" text-anchor="middle">File write order</text>"##
    )?;
    if report.samples.len() == 1 {
        writeln!(
            svg,
            r##"<circle cx="{:.2}" cy="{:.2}" r="4" fill="#267d85"/>"##,
            x(last.file_index),
            y(last.megabytes_per_second)
        )?;
    } else {
        write!(
            svg,
            r##"<polyline fill="none" stroke="#267d85" stroke-width="2" points=""##
        )?;
        for sample in &report.samples {
            write!(
                svg,
                "{:.2},{:.2} ",
                x(sample.file_index),
                y(sample.megabytes_per_second)
            )?;
        }
        writeln!(svg, r#""/>"#)?;
    }
    writeln!(svg, "</g></svg>")?;
    svg.flush()?;
    Ok(())
}
