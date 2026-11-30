pub mod console;
pub mod json;

use std::io::IsTerminal;

use indicatif::{ProgressBar, ProgressStyle};
use serde::Serialize;

use crate::benchmark::{io::IoReport, mount::MountReport};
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
    Integrity(IntegrityReport),
    BenchMount(MountReport),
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
        .expect("template constante válido"),
    );
    bar.set_message(label.to_owned());
    bar
}
