use std::io::{IsTerminal, Write};

use anyhow::Result;
use comfy_table::{Cell, Color, Table, presets::UTF8_FULL};

use crate::metadata::reader::DeviceInfo;

use super::Report;

pub fn write(mut destination: impl Write, report: &Report) -> Result<()> {
    match report {
        Report::Batch(summary) => {
            writeln!(destination, "Resultados em {}", summary.directory.display())?;
            if let Some(error) = &summary.error {
                writeln!(destination, "Falha: {error}")?;
            }
        }
        Report::ScsiScan(inventory) => {
            serde_json::to_writer_pretty(&mut destination, inventory)?;
            writeln!(destination)?;
        }
        Report::ScsiCapture(path) => writeln!(destination, "Captura salva em {}", path.display())?,
        Report::List(devices) => {
            let mut table = table(&[
                "Dispositivo",
                "Transporte",
                "Modelo / FS",
                "Tamanho",
                "Montagem (livre)",
            ]);
            for device in devices {
                device_row(&mut table, device, false);
                for partition in &device.partitions {
                    device_row(&mut table, partition, true);
                }
            }
            writeln!(destination, "{table}")?;
            if devices.is_empty() {
                writeln!(destination, "Nenhum dispositivo de bloco encontrado.")?;
            }
        }
        Report::Info(device) => {
            let mut table = table(&["Campo", "Valor"]);
            for (key, value) in [
                ("Dispositivo", device.path.display().to_string()),
                ("Tipo", device.kind.clone()),
                ("Vendor ID", optional(&device.vendor_id)),
                ("Product ID", optional(&device.product_id)),
                ("Fabricante", optional(&device.vendor)),
                ("Modelo", optional(&device.model)),
                ("Serial", optional(&device.serial)),
                ("Transporte", device.transport.clone()),
                ("Tamanho", bytes(device.size_bytes)),
                (
                    "Tabela",
                    match device.partition_table.as_deref() {
                        Some("dos") => "MBR".into(),
                        Some("gpt") => "GPT".into(),
                        _ => optional(&device.partition_table),
                    },
                ),
                ("Filesystem", optional(&device.filesystem)),
                (
                    "Bloco lógico",
                    device
                        .logical_block_size
                        .map(bytes)
                        .unwrap_or_else(|| "—".into()),
                ),
                (
                    "Bloco físico",
                    device
                        .physical_block_size
                        .map(bytes)
                        .unwrap_or_else(|| "—".into()),
                ),
                (
                    "Removível",
                    if device.removable { "sim" } else { "não" }.into(),
                ),
            ] {
                table.add_row([key, &value]);
            }
            writeln!(destination, "{table}")?;
            let mut volumes = table_volumes();
            device_row(&mut volumes, device, false);
            for partition in &device.partitions {
                device_row(&mut volumes, partition, true);
            }
            writeln!(destination, "{volumes}")?;
        }
        Report::BenchIo(report) => {
            writeln!(
                destination,
                "I/O direto · {} · {:?} · bloco {}",
                report.directory.display(),
                report.pattern,
                bytes(report.block_size_bytes)
            )?;
            let mut table = table(&[
                "Operação",
                "MB/s",
                "IOPS",
                "Latência média (µs)",
                "Sync (s)",
            ]);
            for (label, metrics) in [("Escrita", &report.write), ("Leitura", &report.read)] {
                table.add_row([
                    label.to_owned(),
                    format!("{:.2}", metrics.megabytes_per_second),
                    format!("{:.0}", metrics.iops),
                    format!("{:.2}", metrics.average_latency_us),
                    format!("{:.4}", metrics.sync_seconds),
                ]);
            }
            writeln!(
                destination,
                "{table}\nMB/s decimal; escrita inclui sincronização. Latência mede as chamadas de I/O."
            )?;
        }
        Report::Integrity(report) => {
            writeln!(
                destination,
                "Integridade: {}",
                if report.verified {
                    "VERIFICADA"
                } else {
                    "FALHOU"
                }
            )?;
            writeln!(
                destination,
                "{} verificados em {:.2}s · semente {}",
                bytes(report.size_bytes),
                report.elapsed_seconds,
                report.seed
            )?;
            if let Some(offset) = report.first_mismatch_offset {
                writeln!(
                    destination,
                    "{} blocos divergentes; primeira divergência no byte {offset}.",
                    report.mismatched_blocks
                )?;
            }
            writeln!(
                destination,
                "O resultado cobre apenas os bytes testados; não certifica a capacidade total da mídia."
            )?;
        }
        Report::BenchMount(report) => {
            writeln!(
                destination,
                "{} · {} · somente leitura · {} iterações",
                report.device.display(),
                report.filesystem,
                report.samples.len()
            )?;
            let mut table = table(&["Syscall", "Tempo médio (µs)"]);
            table.add_row(["mount".into(), format!("{:.2}", report.average_mount_us)]);
            table.add_row(["umount".into(), format!("{:.2}", report.average_unmount_us)]);
            writeln!(destination, "{table}")?;
        }
    }
    Ok(())
}

fn table(headers: &[&str]) -> Table {
    let mut table = Table::new();
    table.load_preset(UTF8_FULL);
    let colored = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    table.set_header(headers.iter().map(|header| {
        let cell = Cell::new(header);
        if colored { cell.fg(Color::Cyan) } else { cell }
    }));
    table
}

fn table_volumes() -> Table {
    table(&[
        "Dispositivo",
        "Transporte",
        "Modelo / FS",
        "Tamanho",
        "Montagem (livre)",
    ])
}

fn device_row(table: &mut Table, device: &DeviceInfo, child: bool) {
    let mounts = device
        .mounts
        .iter()
        .map(|mount| {
            format!(
                "{} ({})",
                mount.mount_point.display(),
                mount
                    .available_bytes
                    .map(bytes)
                    .unwrap_or_else(|| "—".into())
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    table.add_row([
        format!(
            "{}{}",
            if child { "  └─ " } else { "" },
            device.path.display()
        ),
        device.transport.clone(),
        if child {
            optional(&device.filesystem)
        } else {
            optional(&device.model)
        },
        bytes(device.size_bytes),
        mounts,
    ]);
}

fn optional(value: &Option<String>) -> String {
    value.clone().unwrap_or_else(|| "—".into())
}

fn bytes(value: u64) -> String {
    if value < 1024 {
        return format!("{value} B");
    }
    let mut value = value as f64;
    let mut unit = "B";
    for candidate in ["KiB", "MiB", "GiB", "TiB", "PiB"] {
        value /= 1024.0;
        unit = candidate;
        if value < 1024.0 {
            break;
        }
    }
    format!("{value:.2} {unit}")
}
