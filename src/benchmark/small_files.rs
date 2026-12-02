//! `dswk bench-small-files`: write speed of each file in a long sequence.
//!
//! Each file is created, written with `O_DIRECT`, synced and closed on its
//! own, so every sample includes filesystem metadata work. Plotting the
//! samples in order shows when a device slows down, e.g. once its write cache
//! is full.

use std::fs::{File, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use crate::storage::{
    buffer, check_test_space, device_alignment, fill_pattern, test_directory, validate_sizes,
    write_block,
};
use crate::ui::ProgressDisplay;

pub const DEFAULT_FILE_SIZE: u64 = 64 * 1024;
/// Upper bound on `--files`, to keep reports and charts a manageable size.
pub const MAX_FILES: u32 = 100_000;

#[derive(Debug, Serialize)]
pub struct SmallFilesReport {
    pub directory: PathBuf,
    pub direct_io: bool,
    pub alignment_bytes: usize,
    pub file_size_bytes: u64,
    pub total_bytes: u64,
    pub seed: u64,
    pub wall_seconds: f64,
    pub samples: Vec<FileSample>,
}

/// Timing of one file.
#[derive(Debug, Serialize)]
pub struct FileSample {
    /// 1-based position in write order.
    pub file_index: u32,
    /// Time since the first file started, when this one finished.
    pub elapsed_seconds: f64,
    /// Time to create, write, sync and close this file.
    pub duration_seconds: f64,
    pub megabytes_per_second: f64,
}

/// Write `files` files of `file_size` bytes into a temporary directory under
/// `directory`, which is removed afterwards.
pub fn run<'a>(
    directory: &Path,
    file_size: u64,
    files: u32,
    seed: u64,
    display: impl Into<ProgressDisplay<'a>>,
) -> Result<SmallFilesReport> {
    let display = display.into();
    ensure!(
        (1..=MAX_FILES).contains(&files),
        "file count must be between 1 and {MAX_FILES}"
    );
    // Validate twice: cheaply before touching the filesystem, then against
    // the device's real alignment once it is known.
    validate_sizes(file_size, file_size, 4096)?;
    let total_bytes = file_size * u64::from(files);
    let directory = test_directory(directory)?;
    let target = File::open(&directory).context("failed to open the test directory")?;
    check_test_space(&target, total_bytes)?;
    let alignment = device_alignment(target.metadata()?.dev());
    validate_sizes(file_size, file_size, alignment as u64)?;

    let scratch = tempfile::Builder::new()
        .prefix(".dswk-small-files-")
        .tempdir_in(&directory)
        .context("failed to create a temporary directory for the test files")?;
    let mut options = OpenOptions::new();
    options
        .create_new(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_DIRECT);
    let mut data = buffer(file_size as usize, alignment);
    let mut samples = Vec::with_capacity(files as usize);
    let bar = display.bar(u64::from(files), "Writing small files");
    let start = Instant::now();
    for file_index in 1..=files {
        crate::check_cancelled()?;
        fill_pattern(&mut data, seed, u64::from(file_index - 1) * file_size);
        let path = scratch.path().join(file_index.to_string());

        let file_start = Instant::now();
        let file = options.open(path).with_context(|| {
            format!("failed to create test file {file_index}. Check O_DIRECT support")
        })?;
        write_block(&file, &data, 0)
            .with_context(|| format!("failed to write test file {file_index}"))?;
        file.sync_data()
            .with_context(|| format!("failed to sync test file {file_index}"))?;
        drop(file);
        let finished = Instant::now();
        let duration_seconds = (finished - file_start).as_secs_f64().max(f64::EPSILON);
        samples.push(FileSample {
            file_index,
            elapsed_seconds: (finished - start).as_secs_f64(),
            duration_seconds,
            megabytes_per_second: file_size as f64 / 1_000_000.0 / duration_seconds,
        });
        bar.inc(1);
    }
    let wall_seconds = start.elapsed().as_secs_f64();
    bar.finish_and_clear();
    scratch
        .close()
        .context("failed to remove temporary test files")?;
    Ok(SmallFilesReport {
        directory,
        direct_io: true,
        alignment_bytes: alignment,
        file_size_bytes: file_size,
        total_bytes,
        seed,
        wall_seconds,
        samples,
    })
}
