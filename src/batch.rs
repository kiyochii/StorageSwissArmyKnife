use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use crate::benchmark::{io, mount};
use crate::cli::{BatchLevel, Pattern};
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
    serde_json::to_writer_pretty(File::create_new(directory.join(name))?, value)?;
    Ok(())
}

fn exercise_io(
    path: &Path,
    size: u64,
    directory: &Path,
    capture: &mut scsi::Capture,
    stages: &mut Vec<Sample>,
) -> Result<()> {
    for (label, pattern, name) in [
        ("sequencial", Pattern::Sequential, "sequencial.json"),
        ("aleatória", Pattern::Random, "aleatorio.json"),
    ] {
        capture.check()?;
        let io = io::run(path, size, pattern.default_block_size(), pattern, 42, true)?;
        stages.push(sample(format!("Escrita {label}"), io.write.wall_seconds));
        stages.push(sample(format!("Leitura {label}"), io.read.wall_seconds));
        save(directory, name, &io)?;
    }
    capture.check()?;
    let integrity = checker::run(path, size, 42, true)?;
    stages.push(sample("Integridade", integrity.elapsed_seconds));
    save(directory, "integridade.json", &integrity)?;
    ensure!(
        integrity.verified,
        "divergência de dados no teste de integridade"
    );
    Ok(())
}

pub fn run(device: &Path, filesystem: &str, output: &Path, level: &BatchLevel) -> Result<Summary> {
    let (profile, cycles, size) = if level.high {
        ("high", 30, 256 * MIB)
    } else if level.medium {
        ("medium", 10, 64 * MIB)
    } else {
        ("low", 3, 8 * MIB)
    };
    let directory = tempfile::Builder::new()
        .prefix("dswk-batch-")
        .tempdir_in(fs::canonicalize(output).context("diretório de saída inválido")?)?
        .keep();
    let mut stages = Vec::new();
    let mut mounts = Vec::new();
    let mut vpd_error = None;
    let start = Instant::now();
    let result = (|| -> Result<()> {
        let capture = scsi::Capture::start(device, &directory)?;
        let start = Instant::now();
        let result = capture.during(|capture| {
            save(&directory, "list.json", &reader::list()?)?;
            save(&directory, "info.json", &reader::info(device)?)?;
            let scan_start = Instant::now();
            let (inventory, validation) = scsi::scan_validated(device)?;
            stages.push(sample(
                "Consulta SCSI / VPD",
                scan_start.elapsed().as_secs_f64(),
            ));
            save(&directory, "vpd.json", &inventory)?;
            vpd_error = validation.as_ref().err().map(ToString::to_string);
            capture.check()?;
            let mut io_result = Ok(());
            let mount_report = mount::with_cycles(
                device,
                filesystem,
                cycles,
                true,
                Some(&mut |path| {
                    io_result = exercise_io(path, size, &directory, capture, &mut stages);
                    Ok(())
                }),
            )?;
            for (i, cycle) in mount_report.samples.iter().enumerate() {
                mounts.push(sample(
                    format!("Montagem {}", i + 1),
                    cycle.mount_ns as f64 / 1e9,
                ));
                mounts.push(sample(
                    format!("Desmontagem {}", i + 1),
                    cycle.unmount_ns as f64 / 1e9,
                ));
            }
            save(&directory, "montagens.json", &mount_report)?;
            io_result.and(validation)
        });
        stages.push(sample("Janela de captura", start.elapsed().as_secs_f64()));
        result
    })();
    stages.push(sample("Batelada completa", start.elapsed().as_secs_f64()));
    let error = result.err().map(|error| format!("{error:#}"));
    let report = serde_json::json!({
        "profile": profile, "device": device, "filesystem": filesystem,
        "cycles": cycles, "size_bytes": size, "stages": stages, "mounts": mounts,
        "error": error, "vpd_error": vpd_error
    });
    save(&directory, "resumo.json", &report)?;
    plot(
        &directory.join("tempos.svg"),
        "Duração por operação",
        &stages,
        1.,
        "s",
    )?;
    if !mounts.is_empty() {
        plot(
            &directory.join("montagens.svg"),
            "Montagem e desmontagem por ciclo",
            &mounts,
            1000.,
            "ms",
        )?;
    }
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
