//! `dswk bench-io`: throughput, IOPS and latency of direct I/O on one file.
//!
//! Writes then reads `size` bytes in `block_size` blocks, sequentially or at
//! random offsets, with `O_DIRECT` so the page cache is bypassed and the
//! device itself is measured.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::cli::Pattern;
use crate::storage::{Random, ScratchFile, buffer, fill_pattern, read_block, write_block};
use crate::ui::ProgressDisplay;

#[derive(Debug, Serialize)]
pub struct IoReport {
    /// Canonical directory the scratch file was created in.
    pub directory: PathBuf,
    pub direct_io: bool,
    pub alignment_bytes: usize,
    pub pattern: Pattern,
    pub seed: u64,
    pub size_bytes: u64,
    pub block_size_bytes: u64,
    /// Bytes written before measuring (random pattern only), not counted
    /// in the metrics.
    pub preparation_bytes: u64,
    pub write: Metrics,
    pub read: Metrics,
}

/// Measurements for one direction (write or read).
#[derive(Debug, Serialize)]
pub struct Metrics {
    pub bytes: u64,
    pub operations: u64,
    /// Time spent in I/O calls, excluding data generation and progress rendering.
    pub io_seconds: f64,
    /// Time in the final `fdatasync` (writes only).
    pub sync_seconds: f64,
    /// Elapsed time including data generation and overhead.
    pub wall_seconds: f64,
    /// Decimal MB/s, including the final fdatasync for writes.
    pub megabytes_per_second: f64,
    pub iops: f64,
    pub average_latency_us: f64,
}

/// Run the benchmark in a scratch file under `directory`.
///
/// The same `seed` yields the same data and the same random offsets, so runs
/// on different devices are comparable.
pub fn run<'a>(
    directory: &Path,
    size: u64,
    block_size: u64,
    pattern: Pattern,
    seed: u64,
    display: impl Into<ProgressDisplay<'a>>,
) -> Result<IoReport> {
    let display = display.into();
    let scratch = ScratchFile::create(directory, size, block_size)?;
    let mut data = buffer(block_size as usize, scratch.alignment);
    let preparation_bytes = if matches!(pattern, Pattern::Random) {
        // Random sampling is with replacement; prefill every block to avoid
        // measuring reads of sparse holes and to isolate overwrite performance.
        let bar = display.bar(size, "Preparing file");
        for offset in (0..size).step_by(block_size as usize) {
            crate::check_cancelled()?;
            fill_pattern(&mut data, seed, offset);
            write_block(&scratch.file, &data, offset)?;
            bar.inc(block_size);
        }
        bar.set_message("Syncing prepared file");
        scratch
            .file
            .sync_data()
            .context("failed to sync the prepared file")?;
        bar.finish_and_clear();
        size
    } else {
        0
    };

    // One pass in one direction. Only the I/O calls are timed, so generating
    // data and drawing progress do not count against the device.
    let mut measure = |writing: bool| -> Result<Metrics> {
        let count = size / block_size;
        // Same seed for both passes: reads visit the offsets writes touched.
        let mut random = Random::new(seed);
        let mut io_duration = Duration::ZERO;
        let bar = display.bar(size, if writing { "Writing" } else { "Reading" });
        let wall_start = Instant::now();
        for index in 0..count {
            crate::check_cancelled()?;
            let offset = match pattern {
                Pattern::Sequential => index * block_size,
                Pattern::Random => random.index(count) * block_size,
            };
            if writing {
                fill_pattern(&mut data, seed, offset);
            }
            let start = Instant::now();
            if writing {
                write_block(&scratch.file, &data, offset)?;
            } else {
                read_block(&scratch.file, &mut data, offset)?;
            }
            io_duration += start.elapsed();
            bar.inc(block_size);
        }
        let sync_duration = if writing {
            bar.set_message("Syncing writes");
            let start = Instant::now();
            scratch
                .file
                .sync_data()
                .context("failed to sync written data to storage")?;
            start.elapsed()
        } else {
            Duration::ZERO
        };
        let wall_seconds = wall_start.elapsed().as_secs_f64();
        bar.finish_and_clear();
        // Throughput charges the sync to the writes: without it, data could
        // still be in the device's cache. EPSILON avoids dividing by zero.
        let elapsed = (io_duration + sync_duration)
            .as_secs_f64()
            .max(f64::EPSILON);
        Ok(Metrics {
            bytes: size,
            operations: count,
            io_seconds: io_duration.as_secs_f64(),
            sync_seconds: sync_duration.as_secs_f64(),
            wall_seconds,
            megabytes_per_second: size as f64 / 1_000_000.0 / elapsed,
            iops: count as f64 / elapsed,
            average_latency_us: io_duration.as_secs_f64() * 1_000_000.0 / count as f64,
        })
    };
    let write = measure(true)?;
    let read = measure(false)?;
    Ok(IoReport {
        directory: scratch.directory,
        direct_io: true,
        alignment_bytes: scratch.alignment,
        pattern,
        seed,
        size_bytes: size,
        block_size_bytes: block_size,
        preparation_bytes,
        write,
        read,
    })
}
