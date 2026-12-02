//! The result of one command, independent of how it is presented.
//!
//! A [`Report`] is produced by `main` after a command finishes and is then
//! handed to a presenter: [`crate::ui::console`] for humans,
//! [`crate::output::json`] for machines, and [`crate::output::save_test`] for
//! the files kept under `./results`. Keeping the data model here, instead of in
//! one of those presenters, lets each of them evolve without touching the rest.

use std::path::PathBuf;

use serde::Serialize;

use crate::benchmark::{io::IoReport, mount::MountReport, small_files::SmallFilesReport};
use crate::integrity::checker::IntegrityReport;
use crate::metadata::reader::DeviceInfo;

/// One variant per subcommand.
///
/// Serialized as `{"command": "<kebab-case name>", "result": {...}}`. This
/// shape is part of the public JSON schema (see `output::json::SCHEMA_VERSION`),
/// so renaming a variant is a breaking change for consumers of `--json`.
#[derive(Debug, Serialize)]
#[serde(tag = "command", content = "result", rename_all = "kebab-case")]
pub enum Report {
    Batch(crate::batch::Summary),
    ScsiScan(crate::scsi::Inventory),
    ScsiCapture(PathBuf),
    List(Vec<DeviceInfo>),
    // Boxed because `DeviceInfo` is much larger than the other variants.
    Info(Box<DeviceInfo>),
    BenchIo(IoReport),
    BenchSmallFiles(SmallFilesReport),
    Integrity(IntegrityReport),
    BenchMount(MountReport),
}

impl Report {
    /// Whether the command ran to completion *and* the device passed.
    ///
    /// A `false` here maps to exit code 2: the tool worked, but the device did
    /// not (for example, the integrity readback did not match).
    pub fn passed(&self) -> bool {
        match self {
            Self::Batch(summary) => summary.error.is_none(),
            Self::Integrity(report) => report.verified,
            _ => true,
        }
    }
}
