mod temporary;

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Result, ensure};
use indicatif::ProgressBar;
use serde::Serialize;

use crate::benchmark::{io, mount, small_files};
use crate::cli::{BatchLevel, Pattern};
use crate::output::{self, speed_chart};
use crate::{integrity::checker, metadata::reader, scsi, storage::MIB};

#[derive(Debug, Serialize)]
pub struct Summary {
    pub directory: PathBuf,
    pub error: Option<String>,
}

#[derive(Serialize)]
struct Sample {
    label: String,
    seconds: f64,
}

fn sample(label: impl Into<String>, seconds: f64) -> Sample {
    Sample {
        label: label.into(),
        seconds,
    }
}

fn save(directory: &Path, name: &str, value: &impl Serialize) -> Result<()> {
    let mut file = BufWriter::new(File::create_new(directory.join(name))?);
    serde_json::to_writer_pretty(&mut file, value)?;
    file.flush()?;
    Ok(())
}

// Count attempted stages, including failures, so the bar reflects work performed.
struct Checklist(ProgressBar);

impl Checklist {
    fn stage<T>(&self, label: &str, work: impl FnOnce() -> Result<T>) -> Result<T> {
        self.0.set_message(label.to_owned());
        let result = work();
        self.record(label, result.is_ok());
        result
    }

    fn record(&self, label: &str, passed: bool) {
        let mark = if passed { "✓" } else { "✗" };
        self.0.println(format!("{mark} {label}"));
        self.0.inc(1);
    }
}

fn exercise_io(
    path: &Path,
    size: u64,
    directory: &Path,
    capture: &mut scsi::Capture,
    stages: &mut Vec<Sample>,
    checklist: &Checklist,
) -> Result<()> {
    for (label, pattern, name) in [
        ("Sequential", Pattern::Sequential, "sequential.json"),
        ("Random", Pattern::Random, "random.json"),
    ] {
        let title = format!("{label} I/O");
        checklist.stage(&title, || {
            capture.check()?;
            let io = io::run(path, size, pattern.default_block_size(), pattern, 42, true)?;
            stages.push(sample(format!("{label} writes"), io.write.wall_seconds));
            stages.push(sample(format!("{label} reads"), io.read.wall_seconds));
            save(directory, name, &io)
        })?;
    }
    checklist.stage("Small-file writes", || {
        capture.check()?;
        let files = (size / small_files::DEFAULT_FILE_SIZE) as u32;
        let report = small_files::run(path, small_files::DEFAULT_FILE_SIZE, files, 42, true)?;
        stages.push(sample("Small-file writes", report.wall_seconds));
        save(directory, "small-files.json", &report)?;
        speed_chart::write(&directory.join(speed_chart::FILENAME), &report)
    })?;
    checklist.stage("Integrity verification", || {
        capture.check()?;
        let integrity = checker::run(path, size, 42, true)?;
        stages.push(sample("Integrity", integrity.elapsed_seconds));
        save(directory, "integrity.json", &integrity)?;
        ensure!(
            integrity.verified,
            "data mismatch during the integrity test"
        );
        Ok(())
    })
}

pub fn run(
    device: &Path,
    filesystem: &str,
    output: Option<&Path>,
    level: &BatchLevel,
) -> Result<Summary> {
    run_with_progress(device, filesystem, output, level, true)
}

pub fn run_with_progress(
    device: &Path,
    filesystem: &str,
    output: Option<&Path>,
    level: &BatchLevel,
    quiet: bool,
) -> Result<Summary> {
    let (profile, cycles, size) = if level.high {
        ("high", 30, 256 * MIB)
    } else if level.medium {
        ("medium", 10, 64 * MIB)
    } else {
        ("low", 3, 8 * MIB)
    };
    let directory = output::create_test_directory(output, "dswk-batch-")?;
    let mut stages = Vec::new();
    let mut mounts = Vec::new();
    let mut vpd_error = None;
    let start = Instant::now();
    // Target setup, capture start/end, two inventory steps, VPD, mounts, four file tests, reports.
    const STAGES: u64 = 12;
    let checklist = Checklist(output::progress(STAGES, "Preparing batch target", quiet));
    let mut target_ready = false;
    let result = temporary::with_target(device, filesystem, size, &checklist.0, |device| {
        target_ready = true;
        checklist.record("Prepare batch target", true);
        let mut capture = checklist.stage("Start USB capture", || {
            scsi::Capture::start(device, &directory)
        })?;
        let start = Instant::now();
        let result = (|| {
            checklist.stage("Block device inventory", || {
                save(&directory, "list.json", &reader::list()?)
            })?;
            checklist.stage("Device information", || {
                save(&directory, "info.json", &reader::info(device)?)
            })?;
            checklist.0.set_message("SCSI VPD query");
            let scan: Result<Result<()>> = (|| {
                let scan_start = Instant::now();
                let (inventory, validation) = scsi::scan_validated(device)?;
                stages.push(sample("SCSI VPD query", scan_start.elapsed().as_secs_f64()));
                save(&directory, "vpd.json", &inventory)?;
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
                    cycles,
                    true,
                    Some(&mut |path| {
                        // Report file-test errors after unmounting and saving mount timings.
                        io_result = exercise_io(
                            path,
                            size,
                            &directory,
                            &mut capture,
                            &mut stages,
                            &checklist,
                        );
                        checklist.0.set_message("Unmounting test partition");
                        Ok(())
                    }),
                )?;
                for (i, cycle) in mount_report.samples.iter().enumerate() {
                    mounts.push(sample(
                        format!("Mount {}", i + 1),
                        cycle.mount_ns as f64 / 1e9,
                    ));
                    mounts.push(sample(
                        format!("Unmount {}", i + 1),
                        cycle.unmount_ns as f64 / 1e9,
                    ));
                }
                save(&directory, "mounts.json", &mount_report)
            })?;
            io_result.and(validation)
        })();
        let finish = checklist.stage("Finalize USB capture", || capture.finish());
        checklist.0.set_message("Cleaning up batch target");
        stages.push(sample("Capture window", start.elapsed().as_secs_f64()));
        result.and(finish)
    });
    if !target_ready {
        checklist.record("Prepare batch target", false);
    }
    stages.push(sample("Full batch run", start.elapsed().as_secs_f64()));
    let error = result.err().map(|error| format!("{error:#}"));
    let report = serde_json::json!({
        "profile": profile, "device": device, "filesystem": filesystem,
        "cycles": cycles, "size_bytes": size, "stages": stages, "mounts": mounts,
        "error": error, "vpd_error": vpd_error
    });
    checklist.stage("Save batch reports", || {
        save(&directory, "summary.json", &report)?;
        plot(
            &directory.join("timings.svg"),
            "Duration by operation",
            &stages,
            1.,
            "s",
        )?;
        if !mounts.is_empty() {
            plot(
                &directory.join("mounts.svg"),
                "Mount and unmount times by cycle",
                &mounts,
                1000.,
                "ms",
            )?;
        }
        Ok(())
    })?;
    let skipped = STAGES - checklist.0.position();
    if skipped > 0 {
        checklist.0.println(format!("– {skipped} stages skipped"));
    }
    checklist.0.finish_and_clear();
    Ok(Summary { directory, error })
}

// Labels are generated internally. Each chart has its own linear time scale.
fn plot(path: &Path, title: &str, rows: &[Sample], factor: f64, unit: &str) -> Result<()> {
    let max = rows
        .iter()
        .map(|row| row.seconds)
        .fold(f64::EPSILON, f64::max);
    let height = 54 + rows.len() * 26;
    let mut svg = File::create_new(path)?;
    writeln!(
        svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="760" height="{height}" viewBox="0 0 760 {height}"><rect width="100%" height="100%" fill="white"/><g font-family="sans-serif" fill="#263238"><text x="12" y="25" font-size="18">{title} ({unit})</text>"##
    )?;
    for (i, row) in rows.iter().enumerate() {
        let y = 53 + i * 26;
        let width = 420. * row.seconds / max;
        writeln!(
            svg,
            r##"<text x="12" y="{y}">{}</text><rect x="220" y="{}" width="{width:.2}" height="14" fill="#267d85"/><text x="650" y="{y}">{:.3} {unit}</text>"##,
            row.label,
            y - 13,
            row.seconds * factor
        )?;
    }
    writeln!(svg, "</g></svg>")?;
    Ok(())
}
