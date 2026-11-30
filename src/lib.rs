#[cfg(not(target_os = "linux"))]
compile_error!("dswk requer Linux (kernel >= 4.18).");

pub mod batch;
pub mod benchmark;
pub mod cli;
pub mod integrity;
pub mod metadata;
pub mod output;
pub mod scsi;
pub mod storage;

use std::sync::atomic::{AtomicBool, Ordering};

static CANCELLED: AtomicBool = AtomicBool::new(false);

pub fn install_signal_handler() -> anyhow::Result<()> {
    ctrlc::set_handler(|| CANCELLED.store(true, Ordering::Relaxed))?;
    Ok(())
}

pub fn check_cancelled() -> anyhow::Result<()> {
    anyhow::ensure!(
        !CANCELLED.load(Ordering::Relaxed),
        "operação interrompida; os arquivos temporários foram liberados"
    );
    Ok(())
}
