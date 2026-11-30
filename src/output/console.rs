use std::io::{IsTerminal, Write};

use anyhow::Result;
use comfy_table::{Cell, Color, Table, presets::UTF8_FULL};

use crate::metadata::reader::DeviceInfo;

use super::Report;

pub fn write(mut destination: impl Write, report: &Report) -> Result<()> {
    match report {
        Report::Batch(summary) => {
            writeln!(
                destination,
                "Results saved to {}",
                summary.directory.display()
            )?;
            if let Some(error) = &summary.error {
                writeln!(destination, "Failure: {error}")?;
            }
        }
        Report::ScsiScan(inventory) => {
            serde_json::to_writer_pretty(&mut destination, inventory)?;
            writeln!(destination)?;
        }
        Report::ScsiCapture(path) => writeln!(destination, "Capture saved to {}", path.display())?,
        Report::List(devices) => {
            let mut table = table(&[
                "Device",
                "Transport",
                "Model / FS",
                "Size",
                "Mount point (free space)",
            ]);
            for device in devices {
                device_row(&mut table, device, false);
                for partition in &device.partitions {
                    device_row(&mut table, partition, true);
                }
            }
            writeln!(destination, "{table}")?;
            if devices.is_empty() {
                writeln!(destination, "No block devices found.")?;
            }
        }
        Report::Info(device) => {
            let mut table = table(&["Field", "Value"]);
            for (key, value) in [
                ("Device", device.path.display().to_string()),
                ("Type", device.kind.clone()),
                ("Vendor ID", optional(&device.vendor_id)),
                ("Product ID", optional(&device.product_id)),
                ("Manufacturer", optional(&device.vendor)),
                ("Model", optional(&device.model)),
                ("Serial", optional(&device.serial)),
                ("Transport", device.transport.clone()),
                ("Size", bytes(device.size_bytes)),
                (
                    "Partition table",
                    match device.partition_table.as_deref() {
                        Some("dos") => "MBR".into(),
                        Some("gpt") => "GPT".into(),
                        _ => optional(&device.partition_table),
                    },
                ),
                ("Filesystem", optional(&device.filesystem)),
                (
                    "Logical block size",
                    device
                        .logical_block_size
                        .map(bytes)
                        .unwrap_or_else(|| "—".into()),
                ),
                (
                    "Physical block size",
                    device
                        .physical_block_size
                        .map(bytes)
                        .unwrap_or_else(|| "—".into()),
                ),
                (
                    "Removable",
                    if device.removable { "yes" } else { "no" }.into(),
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
                "Direct I/O · {} · {:?} · block {}",
                report.directory.display(),
                report.pattern,
                bytes(report.block_size_bytes)
            )?;
            let mut table = table(&[
                "Operation",
                "MB/s",
                "IOPS",
                "Average latency (µs)",
                "Sync (s)",
            ]);
            for (label, metrics) in [("Write", &report.write), ("Read", &report.read)] {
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
                "{table}\nSpeeds are in decimal MB/s. Write speeds include synchronization. Latency measures I/O calls."
            )?;
        }
        Report::BenchSmallFiles(report) => {
            writeln!(
                destination,
                "{} files of {} each written in {:.2} s · {}",
                report.samples.len(),
                bytes(report.file_size_bytes),
                report.wall_seconds,
                report.directory.display()
            )?;
            if let (Some(first), Some(last)) = (report.samples.first(), report.samples.last()) {
                writeln!(
                    destination,
                    "First file {:.2} MB/s · Last file {:.2} MB/s",
                    first.megabytes_per_second, last.megabytes_per_second
                )?;
            }
        }
        Report::Integrity(report) => {
            writeln!(
                destination,
                "Integrity: {}",
                if report.verified {
                    "VERIFIED"
                } else {
                    "FAILED"
                }
            )?;
            writeln!(
                destination,
                "{} verified in {:.2}s · seed {}",
                bytes(report.size_bytes),
                report.elapsed_seconds,
                report.seed
            )?;
            if let Some(offset) = report.first_mismatch_offset {
                writeln!(
                    destination,
                    "{} blocks mismatched. First mismatch at byte {offset}.",
                    report.mismatched_blocks
                )?;
            }
            writeln!(destination, "The result covers the tested bytes only.")?;
        }
        Report::BenchMount(report) => {
            writeln!(
                destination,
                "{} · {} · read-only · {} iterations",
                report.device.display(),
                report.filesystem,
                report.samples.len()
            )?;
            let mut table = table(&["Syscall", "Average time (µs)"]);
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
        "Device",
        "Transport",
        "Model / FS",
        "Size",
        "Mount point (free space)",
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
