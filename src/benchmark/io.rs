use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::cli::Pattern;
use crate::output::progress;
use crate::storage::{Random, ScratchFile, buffer, fill_pattern, read_block, write_block};

#[derive(Debug, Serialize)]
pub struct IoReport {
    pub directory: PathBuf,
    pub direct_io: bool,
    pub alignment_bytes: usize,
    pub pattern: Pattern,
    pub seed: u64,
    pub size_bytes: u64,
    pub block_size_bytes: u64,
    pub preparation_bytes: u64,
    pub write: Metrics,
    pub read: Metrics,
}

#[derive(Debug, Serialize)]
pub struct Metrics {
    pub bytes: u64,
    pub operations: u64,
    /// Time spent in I/O calls, excluding data generation and progress rendering.
    pub io_seconds: f64,
    pub sync_seconds: f64,
    pub wall_seconds: f64,
    /// Decimal MB/s, including the final fdatasync for writes.
    pub megabytes_per_second: f64,
    pub iops: f64,
    pub average_latency_us: f64,
}

pub fn run(
    directory: &Path,
    size: u64,
    block_size: u64,
    pattern: Pattern,
    seed: u64,
    quiet: bool,
) -> Result<IoReport> {
    let scratch = ScratchFile::create(directory, size, block_size)?;
    let mut data = buffer(block_size as usize, scratch.alignment);
    let preparation_bytes = if matches!(pattern, Pattern::Random) {
        // Random sampling is with replacement; prefill every block to avoid
        // measuring reads of sparse holes and to isolate overwrite performance.
        let bar = progress(size, "Preparando arquivo", quiet);
        for offset in (0..size).step_by(block_size as usize) {
            crate::check_cancelled()?;
            fill_pattern(&mut data, seed, offset);
            write_block(&scratch.file, &data, offset)?;
            bar.inc(block_size);
        }
        scratch
            .file
            .sync_data()
            .context("falha ao sincronizar preparação")?;
        bar.finish_and_clear();
        size
    } else {
        0
    };

    let mut measure = |writing: bool| -> Result<Metrics> {
        let count = size / block_size;
        let mut random = Random::new(seed);
        let mut io_duration = Duration::ZERO;
        let bar = progress(size, if writing { "Escrevendo" } else { "Lendo" }, quiet);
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
            let start = Instant::now();
            scratch
                .file
                .sync_data()
                .context("falha ao sincronizar escrita na mídia")?;
            start.elapsed()
        } else {
            Duration::ZERO
        };
        let wall_seconds = wall_start.elapsed().as_secs_f64();
        bar.finish_and_clear();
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
