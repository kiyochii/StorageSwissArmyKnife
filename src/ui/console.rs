//! Human-readable rendering of a [`Report`] for the terminal (stdout).
//!
//! Tables use `comfy-table`; headers are colored only when stdout is a
//! terminal and `NO_COLOR` is unset (<https://no-color.org>).

use std::io::{IsTerminal, Write};
use std::path::Path;

use anyhow::Result;
use comfy_table::{Cell, Color, Table, presets::UTF8_FULL};

use crate::benchmark::{io::IoReport, mount::MountReport, small_files::SmallFilesReport};
use crate::integrity::checker::IntegrityReport;
use crate::metadata::reader::DeviceInfo;
use crate::report::Report;

use super::format::{MISSING, bytes, optional};

/// Columns shared by `list` and the volume table of `info`.
const VOLUME_HEADERS: [&str; 5] = [
    "Device",
    "Transport",
    "Model / FS",
    "Size",
    "Mount point (free space)",
];

/// Print `report`, followed by where its files were saved, if anywhere.
pub fn write(mut out: impl Write, report: &Report, saved: Option<&Path>) -> Result<()> {
    match report {
        Report::Batch(summary) => {
            writeln!(out, "Results saved to {}", summary.directory.display())?;
            if let Some(error) = &summary.error {
                writeln!(out, "Failure: {error}")?;
            }
        }
        // The inventory is raw tool output with no natural table shape.
        Report::ScsiScan(inventory) => {
            serde_json::to_writer_pretty(&mut out, inventory)?;
            writeln!(out)?;
        }
        Report::ScsiCapture(path) => writeln!(out, "Capture saved to {}", path.display())?,
        Report::List(devices) => list(&mut out, devices)?,
        Report::Info(device) => info(&mut out, device)?,
        Report::BenchIo(report) => bench_io(&mut out, report)?,
        Report::BenchSmallFiles(report) => small_files(&mut out, report)?,
        Report::Integrity(report) => integrity(&mut out, report)?,
        Report::BenchMount(report) => bench_mount(&mut out, report)?,
    }
    if let Some(directory) = saved {
        writeln!(out, "Results saved to {}", directory.display())?;
    }
    Ok(())
}

/// `list`: one row per disk, with its partitions indented beneath it.
fn list(out: &mut impl Write, devices: &[DeviceInfo]) -> Result<()> {
    writeln!(out, "{}", volumes(devices))?;
    if devices.is_empty() {
        writeln!(out, "No block devices found.")?;
    }
    Ok(())
}

/// `info`: a key/value table for the device, then its volumes.
fn info(out: &mut impl Write, device: &DeviceInfo) -> Result<()> {
    let block_size = |size: Option<u64>| size.map(bytes).unwrap_or_else(|| MISSING.into());
    // udev reports MBR as "dos"; show the name users know.
    let partition_table = match device.partition_table.as_deref() {
        Some("dos") => "MBR".into(),
        Some("gpt") => "GPT".into(),
        _ => optional(&device.partition_table),
    };

    let mut fields = table(&["Field", "Value"]);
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
        ("Partition table", partition_table),
        ("Filesystem", optional(&device.filesystem)),
        ("Logical block size", block_size(device.logical_block_size)),
        (
            "Physical block size",
            block_size(device.physical_block_size),
        ),
        (
            "Removable",
            if device.removable { "yes" } else { "no" }.into(),
        ),
    ] {
        fields.add_row([key, &value]);
    }
    writeln!(out, "{fields}")?;
    writeln!(out, "{}", volumes(std::slice::from_ref(device)))?;
    Ok(())
}

fn bench_io(out: &mut impl Write, report: &IoReport) -> Result<()> {
    writeln!(
        out,
        "Direct I/O · {} · {:?} · block {}",
        report.directory.display(),
        report.pattern,
        bytes(report.block_size_bytes)
    )?;
    let mut metrics = table(&[
        "Operation",
        "MB/s",
        "IOPS",
        "Average latency (µs)",
        "Sync (s)",
    ]);
    for (label, row) in [("Write", &report.write), ("Read", &report.read)] {
        metrics.add_row([
            label.to_owned(),
            format!("{:.2}", row.megabytes_per_second),
            format!("{:.0}", row.iops),
            format!("{:.2}", row.average_latency_us),
            format!("{:.4}", row.sync_seconds),
        ]);
    }
    writeln!(out, "{metrics}")?;
    writeln!(
        out,
        "Speeds are in decimal MB/s. Write speeds include synchronization. Latency measures I/O calls."
    )?;
    Ok(())
}

fn small_files(out: &mut impl Write, report: &SmallFilesReport) -> Result<()> {
    writeln!(
        out,
        "{} files of {} each written in {:.2} s · {}",
        report.samples.len(),
        bytes(report.file_size_bytes),
        report.wall_seconds,
        report.directory.display()
    )?;
    // First vs. last is a quick hint of slowdown; the SVG chart has the detail.
    if let (Some(first), Some(last)) = (report.samples.first(), report.samples.last()) {
        writeln!(
            out,
            "First file {:.2} MB/s · Last file {:.2} MB/s",
            first.megabytes_per_second, last.megabytes_per_second
        )?;
    }
    Ok(())
}

fn integrity(out: &mut impl Write, report: &IntegrityReport) -> Result<()> {
    let verdict = if report.verified {
        "VERIFIED"
    } else {
        "FAILED"
    };
    writeln!(out, "Integrity: {verdict}")?;
    writeln!(
        out,
        "{} verified in {:.2}s · seed {}",
        bytes(report.size_bytes),
        report.elapsed_seconds,
        report.seed
    )?;
    if let Some(offset) = report.first_mismatch_offset {
        writeln!(
            out,
            "{} blocks mismatched. First mismatch at byte {offset}.",
            report.mismatched_blocks
        )?;
    }
    // A pass says nothing about bytes outside the tested range.
    writeln!(out, "The result covers the tested bytes only.")?;
    Ok(())
}

fn bench_mount(out: &mut impl Write, report: &MountReport) -> Result<()> {
    writeln!(
        out,
        "{} · {} · read-only · {} iterations",
        report.device.display(),
        report.filesystem,
        report.samples.len()
    )?;
    let mut timings = table(&["Syscall", "Average time (µs)"]);
    timings.add_row(["mount".into(), format!("{:.2}", report.average_mount_us)]);
    timings.add_row(["umount".into(), format!("{:.2}", report.average_unmount_us)]);
    writeln!(out, "{timings}")?;
    Ok(())
}

/// A table with the shared style and (optionally colored) headers.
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

/// Disks followed by their partitions, as used by `list` and `info`.
fn volumes(devices: &[DeviceInfo]) -> Table {
    let mut table = table(&VOLUME_HEADERS);
    for device in devices {
        volume_row(&mut table, device, false);
        for partition in &device.partitions {
            volume_row(&mut table, partition, true);
        }
    }
    table
}

/// Disks show their model; partitions (`child`) show their filesystem instead,
/// which is what tells partitions apart.
fn volume_row(table: &mut Table, device: &DeviceInfo, child: bool) {
    // A device can be mounted in several places; list one per line.
    let mounts = device
        .mounts
        .iter()
        .map(|mount| {
            let free = mount
                .available_bytes
                .map(bytes)
                .unwrap_or_else(|| MISSING.into());
            format!("{} ({free})", mount.mount_point.display())
        })
        .collect::<Vec<_>>()
        .join("\n");
    let indent = if child { "  └─ " } else { "" };
    table.add_row([
        format!("{indent}{}", device.path.display()),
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
