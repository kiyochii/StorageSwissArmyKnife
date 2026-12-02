pub mod console;
pub mod json;
pub mod speed_chart;

use std::fs::{self, DirBuilder, File};
use std::io::{BufWriter, ErrorKind, IsTerminal, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use indicatif::{ProgressBar, ProgressStyle};
use serde::Serialize;

use crate::benchmark::{io::IoReport, mount::MountReport, small_files::SmallFilesReport};
use crate::integrity::checker::IntegrityReport;
use crate::metadata::reader::DeviceInfo;

#[derive(Debug, Serialize)]
#[serde(tag = "command", content = "result", rename_all = "kebab-case")]
pub enum Report {
    Batch(crate::batch::Summary),
    ScsiScan(crate::scsi::Inventory),
    ScsiCapture(std::path::PathBuf),
    List(Vec<DeviceInfo>),
    Info(Box<DeviceInfo>),
    BenchIo(IoReport),
    BenchSmallFiles(SmallFilesReport),
    Integrity(IntegrityReport),
    BenchMount(MountReport),
}

pub fn create_test_directory(output: Option<&Path>, prefix: &str) -> Result<PathBuf> {
    if let Some(output) = output {
        let parent = fs::canonicalize(output).context("invalid output directory")?;
        return Ok(tempfile::Builder::new()
            .prefix(prefix)
            .tempdir_in(parent)
            .context("failed to create report directory")?
            .keep());
    }

    fs::create_dir_all("results").context("failed to create ./results")?;
    let parent = fs::canonicalize("results").context("failed to access ./results")?;
    let mut builder = DirBuilder::new();
    builder.mode(0o700);
    let mut index = 1_u64;
    loop {
        let directory = parent.join(format!("test{index}"));
        match builder.create(&directory) {
            Ok(()) => return Ok(directory),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => index += 1,
            Err(error) => return Err(error).context("failed to create report directory"),
        }
    }
}

pub fn save_test(report: &Report, output: Option<&Path>) -> Result<PathBuf> {
    let directory = create_test_directory(output, "dswk-test-")?;
    let mut file = BufWriter::new(File::create_new(directory.join("report.json"))?);
    json::write(&mut file, report)?;
    file.flush()?;
    if let Report::BenchSmallFiles(report) = report {
        speed_chart::write(&directory.join(speed_chart::FILENAME), report)?;
    }
    Ok(directory)
}

impl Report {
    pub fn passed(&self) -> bool {
        if let Self::Batch(summary) = self {
            return summary.error.is_none();
        }
        !matches!(self, Self::Integrity(report) if !report.verified)
    }
}

pub fn progress(total: u64, label: &str, quiet: bool) -> ProgressBar {
    if quiet || !std::io::stderr().is_terminal() {
        return ProgressBar::hidden();
    }
    let bar = ProgressBar::new(total);
    bar.set_style(
        ProgressStyle::with_template(
            "{spinner:.cyan} {msg} [{bar:32.cyan/blue}] {percent}% {elapsed_precise}",
        )
        .expect("valid progress template"),
    );
    bar.set_message(label.to_owned());
    bar.enable_steady_tick(Duration::from_millis(120));
    bar
}

pub fn activity(label: &str, quiet: bool) -> ProgressBar {
    if quiet || !std::io::stderr().is_terminal() {
        return ProgressBar::hidden();
    }
    let bar = ProgressBar::new_spinner();
    bar.set_style(
        ProgressStyle::with_template("{spinner:.cyan} {msg} {elapsed_precise}")
            .expect("valid activity template")
            .tick_strings(&[
                "[=    ]", "[ =   ]", "[  =  ]", "[   = ]", "[    =]", "[   = ]", "[  =  ]",
                "[ =   ]",
            ]),
    );
    bar.set_message(label.to_owned());
    bar.enable_steady_tick(Duration::from_millis(120));
    bar
}

pub fn while_working<T>(label: &str, quiet: bool, work: impl FnOnce() -> Result<T>) -> Result<T> {
    let bar = activity(label, quiet);
    let result = work();
    bar.finish_and_clear();
    result
}
