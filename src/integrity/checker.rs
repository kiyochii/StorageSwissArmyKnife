//! `dswk integrity`: write a known pattern, read it back, compare.
//!
//! The pattern depends on the absolute offset (see `storage::fill_pattern`),
//! so a fake-capacity device that wraps writes around to the start fails
//! instead of passing with repeated data.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use serde::Serialize;

use crate::storage::{MIB, ScratchFile, buffer, fill_pattern, read_block, write_block};
use crate::ui::ProgressDisplay;

#[derive(Debug, Serialize)]
pub struct IntegrityReport {
    pub directory: PathBuf,
    pub size_bytes: u64,
    pub seed: u64,
    pub direct_io: bool,
    pub verified: bool,
    /// Count of 1 MiB blocks with at least one wrong byte.
    pub mismatched_blocks: u64,
    /// Byte offset of the first wrong byte, if any.
    pub first_mismatch_offset: Option<u64>,
    pub elapsed_seconds: f64,
}

pub fn run<'a>(
    directory: &Path,
    size: u64,
    seed: u64,
    display: impl Into<ProgressDisplay<'a>>,
) -> Result<IntegrityReport> {
    let display = display.into();
    let scratch = ScratchFile::create(directory, size, MIB)?;
    let start = Instant::now();
    let mut data = buffer(MIB as usize, scratch.alignment);
    let bar = display.bar(size, "Writing test pattern");
    for offset in (0..size).step_by(MIB as usize) {
        crate::check_cancelled()?;
        fill_pattern(&mut data, seed, offset);
        write_block(&scratch.file, &data, offset)?;
        bar.inc(MIB);
    }
    bar.set_message("Syncing test pattern");
    scratch
        .file
        .sync_data()
        .context("failed to sync data before verification")?;
    bar.finish_and_clear();
    // Free the write buffer before verify allocates its two.
    drop(data);
    let (mismatched_blocks, first_mismatch_offset) =
        verify(&scratch.file, size, seed, scratch.alignment, display)?;
    Ok(IntegrityReport {
        directory: scratch.directory,
        size_bytes: size,
        seed,
        direct_io: true,
        verified: mismatched_blocks == 0,
        mismatched_blocks,
        first_mismatch_offset,
        elapsed_seconds: start.elapsed().as_secs_f64(),
    })
}

/// Read `size` bytes back and compare them with the expected pattern.
/// Returns the number of mismatched blocks and the first bad byte offset.
fn verify(
    file: &File,
    size: u64,
    seed: u64,
    alignment: usize,
    display: ProgressDisplay<'_>,
) -> Result<(u64, Option<u64>)> {
    let mut actual = buffer(MIB as usize, alignment);
    let mut expected = buffer(MIB as usize, alignment);
    let mut mismatches = 0;
    let mut first = None;
    let bar = display.bar(size, "Verifying");
    for offset in (0..size).step_by(MIB as usize) {
        crate::check_cancelled()?;
        read_block(file, &mut actual, offset)?;
        fill_pattern(&mut expected, seed, offset);
        if let Some(index) = actual.iter().zip(expected.iter()).position(|(a, b)| a != b) {
            mismatches += 1;
            first.get_or_insert(offset + index as u64);
        }
        bar.inc(MIB);
    }
    bar.finish_and_clear();
    Ok((mismatches, first))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::FileExt;

    #[test]
    fn detects_corruption_and_wrapped_capacity() {
        let file = tempfile::tempfile().unwrap();
        let mut data = buffer(MIB as usize, 4096);
        for offset in [0, MIB] {
            fill_pattern(&mut data, 42, offset);
            write_block(&file, &data, offset).unwrap();
        }
        assert_eq!(
            verify(&file, 2 * MIB, 42, 4096, true.into()).unwrap(),
            (0, None)
        );
        // Simulate an aliased controller returning the second block at offset 0.
        write_block(&file, &data, 0).unwrap();
        let (count, first) = verify(&file, 2 * MIB, 42, 4096, true.into()).unwrap();
        assert_eq!(count, 1);
        assert!(first.unwrap() < MIB);
        fill_pattern(&mut data, 42, 0);
        write_block(&file, &data, 0).unwrap();
        let original = data[1234];
        file.write_at(&[original ^ 0xff], 1234).unwrap();
        assert_eq!(
            verify(&file, 2 * MIB, 42, 4096, true.into()).unwrap(),
            (1, Some(1234))
        );
        file.set_len(MIB).unwrap();
        assert!(verify(&file, 2 * MIB, 42, 4096, true.into()).is_err());
    }
}
