//! Allocation of the directory that holds one run's reports.

use std::fs::{self, DirBuilder};
use std::io::ErrorKind;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Create a fresh, empty directory for a run's reports and return its path.
///
/// - With `output`, a uniquely named `<prefix>XXXXXX` directory is created
///   inside that (existing) directory.
/// - Without it, the first free `./results/testN` is used, so consecutive runs
///   are numbered in order and never overwrite earlier results.
///
/// Either way the directory is new, so later `File::create_new` calls inside it
/// cannot collide with existing files.
pub fn create_test_directory(output: Option<&Path>, prefix: &str) -> Result<PathBuf> {
    if let Some(output) = output {
        let parent = fs::canonicalize(output).context("invalid output directory")?;
        return Ok(tempfile::Builder::new()
            .prefix(prefix)
            .tempdir_in(parent)
            .context("failed to create report directory")?
            // `keep` disarms TempDir's delete-on-drop: results must outlive us.
            .keep());
    }

    fs::create_dir_all("results").context("failed to create ./results")?;
    let parent = fs::canonicalize("results").context("failed to access ./results")?;
    let mut builder = DirBuilder::new();
    builder.mode(0o700);

    // `mkdir` is atomic, so probing with create (instead of checking for
    // existence first) is race-free even with concurrent dswk processes.
    // Any entry named testN, including a plain file, is skipped.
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
