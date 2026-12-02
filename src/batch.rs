//! `dswk batch`: the full test suite on one USB device, in a single run.
//!
//! Stages, in order (each one is a line in the progress checklist):
//!
//! 1. Prepare the target. A whole disk gets a temporary partition, see
//!    [`temporary::with_target`].
//! 2. Start a USB capture (`dumpcap`) that records the rest of the run.
//! 3. Save the device inventory, device information and SCSI VPD pages.
//! 4. Time read-only mount/unmount cycles, then mount read-write once and run
//!    the file tests on it ([`exercise_io`]).
//! 5. Stop the capture, remove any temporary partition, and write
//!    `summary.json` plus the timing charts.
//!
//! Results can be partial: each stage saves its own JSON as soon as it
//! finishes, and the summary records the first error, so a failed run still
//! leaves everything that was measured.

mod temporary;

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Result, ensure};
use serde::Serialize;

use crate::benchmark::{io, mount, small_files};
use crate::cli::{BatchLevel, Pattern};
use crate::output::{
    self,
    charts::{self, TimeUnit},
    json,
};
use crate::ui::Checklist;
use crate::{integrity::checker, metadata::reader, scsi, storage::MIB};

/// Seed for every generated data pattern, so batch runs are comparable.
const SEED: u64 = 42;

/// Number of checklist stages: target setup, capture start and end, two
/// inventory steps, VPD, mounts, four file tests, and the final reports.
const STAGES: u64 = 12;

/// What `--json` prints for a batch run. The detail lives in its files.
#[derive(Debug, Serialize)]
pub struct Summary {
    pub directory: PathBuf,
    pub error: Option<String>,
}

/// How much work each `--low/--medium/--high` level does.
struct Profile {
    name: &'static str,
    /// Read-only mount/unmount cycles to time.
    cycles: u32,
    /// Bytes per file test (each I/O pattern, small files, integrity).
    size: u64,
}

impl Profile {
    fn from_level(level: &BatchLevel) -> Self {
        let (name, cycles, size) = if level.high {
            ("high", 30, 256 * MIB)
        } else if level.medium {
            ("medium", 10, 64 * MIB)
        } else {
            ("low", 3, 8 * MIB)
        };
        Self { name, cycles, size }
    }
}

/// A labelled duration, used both in `summary.json` and in the charts.
#[derive(Serialize)]
struct Sample {
    label: String,
    seconds: f64,
}

impl Sample {
    fn new(label: impl Into<String>, seconds: f64) -> Self {
        Self {
            label: label.into(),
            seconds,
        }
    }
}

/// Contents of `summary.json`.
#[derive(Serialize)]
struct SummaryFile<'a> {
    profile: &'a str,
    device: &'a Path,
    filesystem: &'a str,
    cycles: u32,
    size_bytes: u64,
    /// Duration of each stage that ran.
    stages: &'a [Sample],
    /// Duration of each mount and unmount call.
    mounts: &'a [Sample],
    /// First error that stopped the run, if any.
    error: Option<&'a str>,
    /// VPD validation failure. Recorded separately because it does not stop
    /// the run, but still fails it.
    vpd_error: Option<&'a str>,
}

/// Run the batch without progress output (library entry point).
pub fn run(
    device: &Path,
    filesystem: &str,
    output: Option<&Path>,
    level: &BatchLevel,
) -> Result<Summary> {
    run_with_progress(device, filesystem, output, level, true)
}

/// Run the batch, drawing the stage checklist on stderr unless `quiet`.
///
/// Returns `Err` only if no results directory could be created or the final
/// reports could not be written; test failures are reported in
/// [`Summary::error`] instead.
pub fn run_with_progress(
    device: &Path,
    filesystem: &str,
    output: Option<&Path>,
    level: &BatchLevel,
    quiet: bool,
) -> Result<Summary> {
    let profile = Profile::from_level(level);
    let directory = output::create_test_directory(output, "dswk-batch-")?;
    let checklist = Checklist::new(STAGES, "Preparing batch target", quiet);

    // Filled in as stages run; whatever is here at the end goes in the summary.
    let mut stages = Vec::new();
    let mut mounts = Vec::new();
    let mut vpd_error = None;
    let start = Instant::now();

    // `with_target` can fail before calling the closure; this flag tells the
    // two cases apart so the checklist shows the setup stage either way.
    let mut target_ready = false;
    let result = temporary::with_target(device, filesystem, profile.size, &checklist, |device| {
        target_ready = true;
        checklist.record("Prepare batch target", true);
        let mut capture = checklist.stage("Start USB capture", || {
            scsi::Capture::start(device, &directory)
        })?;
        let capture_start = Instant::now();

        // Everything that runs while the capture is recording. Wrapped in a
        // closure so the capture is finalized below even if a stage fails.
        let result = (|| {
            checklist.stage("Block device inventory", || {
                json::save(&directory.join("list.json"), &reader::list()?)
            })?;
            checklist.stage("Device information", || {
                json::save(&directory.join("info.json"), &reader::info(device)?)
            })?;

            // The outer Result is "could the query run"; the inner one is "is
            // the reply valid". Only the first stops the batch.
            checklist.set_message("SCSI VPD query");
            let scan: Result<Result<()>> = (|| {
                let scan_start = Instant::now();
                let (inventory, validation) = scsi::scan_validated(device)?;
                stages.push(Sample::new(
                    "SCSI VPD query",
                    scan_start.elapsed().as_secs_f64(),
                ));
                json::save(&directory.join("vpd.json"), &inventory)?;
                Ok(validation)
            })();
            checklist.record("SCSI VPD query", matches!(scan, Ok(Ok(()))));
            let validation = scan?;
            vpd_error = validation.as_ref().err().map(ToString::to_string);
            capture.check()?;

            let mut io_result = Ok(());
            checklist.stage("Mount and unmount", || {
                let mount_report = mount::with_cycles(
                    device,
                    filesystem,
                    profile.cycles,
                    checklist.display(),
                    // Called once on a read-write mount, after the timed cycles.
                    Some(&mut |path| {
                        // Keep the file-test error instead of returning it, so
                        // the partition is still unmounted and the mount
                        // timings are still saved. It is reported below.
                        io_result = exercise_io(
                            path,
                            profile.size,
                            &directory,
                            &mut capture,
                            &mut stages,
                            &checklist,
                        );
                        checklist.set_message("Unmounting test partition");
                        Ok(())
                    }),
                )?;
                for (cycle, sample) in mount_report.samples.iter().enumerate() {
                    let cycle = cycle + 1;
                    mounts.push(Sample::new(
                        format!("Mount {cycle}"),
                        sample.mount_ns as f64 / 1e9,
                    ));
                    mounts.push(Sample::new(
                        format!("Unmount {cycle}"),
                        sample.unmount_ns as f64 / 1e9,
                    ));
                }
                json::save(&directory.join("mounts.json"), &mount_report)
            })?;
            io_result.and(validation)
        })();

        let finish = checklist.stage("Finalize USB capture", || capture.finish());
        checklist.set_message("Cleaning up batch target");
        stages.push(Sample::new(
            "Capture window",
            capture_start.elapsed().as_secs_f64(),
        ));
        result.and(finish)
    });
    if !target_ready {
        checklist.record("Prepare batch target", false);
    }
    stages.push(Sample::new("Full batch run", start.elapsed().as_secs_f64()));

    let error = result.err().map(|error| format!("{error:#}"));
    checklist.stage("Save batch reports", || {
        json::save(
            &directory.join("summary.json"),
            &SummaryFile {
                profile: profile.name,
                device,
                filesystem,
                cycles: profile.cycles,
                size_bytes: profile.size,
                stages: &stages,
                mounts: &mounts,
                error: error.as_deref(),
                vpd_error: vpd_error.as_deref(),
            },
        )?;
        save_chart(
            &directory,
            "timings.svg",
            "Duration by operation",
            TimeUnit::Seconds,
            &stages,
        )?;
        // No mounts when the run stopped before the mount stage.
        if !mounts.is_empty() {
            save_chart(
                &directory,
                "mounts.svg",
                "Mount and unmount times by cycle",
                TimeUnit::Milliseconds,
                &mounts,
            )?;
        }
        Ok(())
    })?;
    checklist.finish();
    Ok(Summary { directory, error })
}

/// The file tests, run on the read-write mount at `path`.
///
/// Each test checks that the USB capture is still recording first, so the
/// capture always covers the traffic of the tests that ran.
fn exercise_io(
    path: &Path,
    size: u64,
    directory: &Path,
    capture: &mut scsi::Capture,
    stages: &mut Vec<Sample>,
    checklist: &Checklist,
) -> Result<()> {
    let display = checklist.display();
    for (label, pattern, name) in [
        ("Sequential", Pattern::Sequential, "sequential.json"),
        ("Random", Pattern::Random, "random.json"),
    ] {
        checklist.stage(&format!("{label} I/O"), || {
            capture.check()?;
            let report = io::run(
                path,
                size,
                pattern.default_block_size(),
                pattern,
                SEED,
                display,
            )?;
            stages.push(Sample::new(
                format!("{label} writes"),
                report.write.wall_seconds,
            ));
            stages.push(Sample::new(
                format!("{label} reads"),
                report.read.wall_seconds,
            ));
            json::save(&directory.join(name), &report)
        })?;
    }
    checklist.stage("Small-file writes", || {
        capture.check()?;
        // Write the same total amount of data as the other tests.
        let files = (size / small_files::DEFAULT_FILE_SIZE) as u32;
        let report = small_files::run(path, small_files::DEFAULT_FILE_SIZE, files, SEED, display)?;
        stages.push(Sample::new("Small-file writes", report.wall_seconds));
        json::save(&directory.join("small-files.json"), &report)?;
        charts::small_files_speed(directory, &report)
    })?;
    checklist.stage("Integrity verification", || {
        capture.check()?;
        let integrity = checker::run(path, size, SEED, display)?;
        stages.push(Sample::new("Integrity", integrity.elapsed_seconds));
        // Save before judging, so the mismatch details are kept on failure.
        json::save(&directory.join("integrity.json"), &integrity)?;
        ensure!(
            integrity.verified,
            "data mismatch during the integrity test"
        );
        Ok(())
    })
}

/// Write `samples` as a bar chart named `file` in `directory`.
fn save_chart(
    directory: &Path,
    file: &str,
    title: &str,
    unit: TimeUnit,
    samples: &[Sample],
) -> Result<()> {
    charts::durations(
        &directory.join(file),
        title,
        unit,
        samples
            .iter()
            .map(|sample| (sample.label.as_str(), sample.seconds)),
    )
}
