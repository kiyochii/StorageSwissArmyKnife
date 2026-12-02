//! dswk: Linux storage diagnostics and testing.
//!
//! Layout of the crate:
//!
//! - Engines that measure or inspect devices: [`benchmark`], [`integrity`],
//!   [`metadata`], [`scsi`], with shared low-level I/O in [`storage`].
//! - [`batch`] chains the engines into one run on a USB device.
//! - [`report`] is the data model of a command's result.
//! - Presentation is split by destination: [`ui`] for the terminal (progress
//!   bars, tables) and [`output`] for files (JSON, SVG charts).
//! - [`cli`] defines the command-line interface; `main.rs` wires it together.

#[cfg(not(target_os = "linux"))]
compile_error!("dswk requires Linux (kernel >= 4.18).");

pub mod batch;
pub mod benchmark;
pub mod cli;
pub mod integrity;
pub mod metadata;
pub mod output;
pub mod report;
pub mod scsi;
pub mod storage;
pub mod ui;

use std::sync::atomic::{AtomicBool, Ordering};

/// Set by the Ctrl-C/SIGTERM handler and polled by long-running loops.
static CANCELLED: AtomicBool = AtomicBool::new(false);

/// Turn SIGINT/SIGTERM into a cancellation request instead of killing the
/// process, so guards (mounts, captures, temporary partitions) get to clean up.
pub fn install_signal_handler() -> anyhow::Result<()> {
    ctrlc::set_handler(|| CANCELLED.store(true, Ordering::Relaxed))?;
    Ok(())
}

/// Return an error if the user asked to stop. Call it between operations;
/// the error then unwinds through the normal `?` path and its cleanup.
pub fn check_cancelled() -> anyhow::Result<()> {
    anyhow::ensure!(
        !CANCELLED.load(Ordering::Relaxed),
        "operation interrupted. Temporary files were released"
    );
    Ok(())
}
