//! Artifacts written to disk: report directories, JSON documents and SVG charts.
//!
//! Nothing in this module talks to the terminal; progress bars and console
//! tables live in [`crate::ui`]. The split is:
//!
//! - [`directory`]: where a run's files go (`./results/testN` or `--output`).
//! - [`json`]: the versioned JSON envelope and plain JSON files.
//! - [`svg`]: generic, dependency-free chart primitives.
//! - [`charts`]: the concrete charts dswk produces, built on top of [`svg`].

pub mod charts;
pub mod directory;
pub mod json;
pub mod svg;

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::report::Report;

pub use directory::create_test_directory;

/// Persist the result of a standalone test command.
///
/// Every test gets `report.json` (byte-for-byte what `--json` prints), plus any
/// chart that makes sense for its data. Returns the new run directory.
pub fn save_test(report: &Report, output: Option<&Path>) -> Result<PathBuf> {
    let directory = create_test_directory(output, "dswk-test-")?;

    let mut file = BufWriter::new(File::create_new(directory.join("report.json"))?);
    json::write(&mut file, report)?;
    file.flush()?;

    if let Report::BenchSmallFiles(report) = report {
        charts::small_files_speed(&directory, report)?;
    }
    Ok(directory)
}
