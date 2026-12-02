use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;

use crate::{benchmark::mount, storage::MIB};

fn command(tool: &str, args: &[&str], device: &Path) -> Result<String> {
    command_with_tail(tool, args, device, &[])
}

fn command_with_tail(tool: &str, args: &[&str], device: &Path, tail: &[&str]) -> Result<String> {
    let output = Command::new(tool)
        .env("LC_ALL", "C")
        .args(args)
        .arg(device)
        .args(tail)
        .output()
        .with_context(|| format!("starting {tool}"))?;
    ensure!(
        output.status.success(),
        "{tool} on {} failed: {} {}",
        device.display(),
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn table(disk: &Path) -> Result<Value> {
    let json: Value = serde_json::from_str(&command("sfdisk", &["--json"], disk)?)?;
    let table = &json["partitiontable"];
    ensure!(
        matches!(table["label"].as_str(), Some("gpt" | "dos")),
        "unsupported partition table {} (expected GPT or DOS/MBR)",
        table["label"]
    );
    Ok(table.clone())
}

fn sys_path(id: u64) -> Result<PathBuf> {
    Ok(fs::canonicalize(format!(
        "/sys/dev/block/{}:{}",
        libc::major(id),
        libc::minor(id)
    ))?)
}

fn extent(first: u64, last: u64, sectors: u64) -> Result<u64> {
    first
        .checked_add(sectors - 1)
        .filter(|end| first > 0 && *end <= last)
        .context("insufficient contiguous unallocated space for the temporary partition")
}

fn mbr_space(disk: &Path, layout: &Value, sectors: u64) -> Result<u64> {
    for entry in layout["partitions"].as_array().into_iter().flatten() {
        let kind = u8::from_str_radix(
            entry["type"]
                .as_str()
                .context("missing MBR partition type")?,
            16,
        )?;
        ensure!(
            !matches!(kind, 0x05 | 0x0f | 0x85 | 0xee),
            "temporary MBR partitions require a primary-only, non-protective table"
        );
    }
    let free = command("sfdisk", &["--list-free"], disk)?;
    free.lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let start = fields.next()?.parse::<u64>().ok()?;
            let end = fields.next()?.parse::<u64>().ok()?.min(u32::MAX.into());
            extent(start, end, sectors).ok().map(|_| start)
        })
        .next()
        .context("insufficient contiguous unallocated MBR space for the temporary partition")
}

fn create_mbr(disk: &Path, number: u32, start: u64, sectors: u64) -> Result<()> {
    let mut child = Command::new("sfdisk")
        .args([
            "--lock=no",
            "--wipe",
            "never",
            "--wipe-partitions",
            "never",
            "-N",
            &number.to_string(),
        ])
        .arg(disk)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let input = writeln!(
        child.stdin.take().context("opening sfdisk stdin")?,
        "start={start},size={sectors},type=83"
    );
    let output = child.wait_with_output()?;
    ensure!(
        output.status.success(),
        "sfdisk creation failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    input?;
    Ok(())
}

fn verify_mbr(disk: &Path, original: &Value, node: &Path, first: u64, sectors: u64) -> Result<()> {
    let mut current = table(disk)?;
    let entries = current["partitions"]
        .as_array_mut()
        .context("missing MBR entries")?;
    let index = entries
        .iter()
        .position(|p| p["node"].as_str().map(Path::new) == Some(node))
        .context("temporary MBR partition missing")?;
    let part = entries.remove(index);
    ensure!(
        part["start"] == first && part["size"] == sectors && part["type"] == "83",
        "temporary MBR entry changed"
    );
    if entries.is_empty() && original.get("partitions").is_none() {
        current.as_object_mut().unwrap().remove("partitions");
    }
    ensure!(&current == original, "MBR layout or disk signature changed");
    Ok(())
}

fn uuid_node(disk: &Path, uuid: &str) -> Result<PathBuf> {
    let layout = table(disk)?;
    let part = layout["partitions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| {
            p["uuid"]
                .as_str()
                .is_some_and(|id| id.eq_ignore_ascii_case(uuid))
        })
        .context("temporary PARTUUID missing from GPT")?;
    Ok(PathBuf::from(
        part["node"].as_str().context("missing partition path")?,
    ))
}

fn check_idle(node: &Path) -> Result<PathBuf> {
    let id = node.metadata()?.rdev();
    let sys = sys_path(id)?;
    mount::ensure_unused(id, &sys)?;
    Ok(sys)
}

pub(super) fn with_target<T>(
    device: &Path,
    filesystem: &str,
    size: u64,
    bar: &indicatif::ProgressBar,
    run: impl FnOnce(&Path) -> Result<T>,
) -> Result<T> {
    let disk = fs::canonicalize(device)?;
    let meta = disk.metadata()?;
    ensure!(
        meta.file_type().is_block_device(),
        "batch requires a USB block device"
    );
    let sys = sys_path(meta.rdev())?;
    if sys.join("partition").exists() {
        return run(device);
    }
    crate::scsi::usb_address(&disk)?;
    mount::safe_options(filesystem)?;
    mount::require_mount_capability()?;
    let handle = File::open(&disk)?;
    handle
        .try_lock()
        .context("disk is locked by another operation")?;
    let idle_disk = || -> Result<()> {
        ensure!(
            disk.metadata()?.rdev() == handle.metadata()?.rdev(),
            "disk identity changed"
        );
        check_idle(&disk)?;
        for child in fs::read_dir(&sys)? {
            let child = child?;
            if child.path().join("partition").exists() {
                check_idle(&Path::new("/dev").join(child.file_name()))?;
            }
        }
        Ok(())
    };
    idle_disk()?;
    let layout = table(&disk)?;
    let sector = layout["sectorsize"]
        .as_u64()
        .filter(|v| matches!(v, 512 | 1024 | 2048 | 4096))
        .context("unsupported sector size")?;
    let bytes = (size * 2).max(if matches!(filesystem, "xfs" | "btrfs") {
        512 * MIB
    } else {
        64 * MIB
    });
    let mbr = layout["label"] == "dos";
    let sectors = bytes / sector;
    let first = if mbr {
        mbr_space(&disk, &layout, sectors)?
    } else {
        let first = command("sgdisk", &["-F"], &disk)?.parse::<u64>()?;
        let last = command("sgdisk", &["-E"], &disk)?.parse::<u64>()?;
        extent(first, last, sectors)?;
        first
    };
    let disk_name = disk.to_str().context("invalid disk path")?;
    let separator = if disk_name.ends_with(|c: char| c.is_ascii_digit()) {
        "p"
    } else {
        ""
    };
    let number = (1..=if mbr { 4 } else { 128 })
        .find(|n| {
            let path = format!("{disk_name}{separator}{n}");
            !layout["partitions"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|p| p["node"] == path)
        })
        .context("no free primary partition slot")?;
    let answer = bar.suspend(|| -> Result<String> {
    eprint!(
        "Batch target must be a partition. Create, format ({filesystem}), and later remove a temporary {} MiB partition on {}? Are you sure (yes/no)? ",
        bytes / MIB,
        disk.display()
    );
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(answer)
    })?;
    ensure!(
        answer.trim() == "yes",
        "temporary partition creation cancelled"
    );
    idle_disk()?;
    ensure!(
        layout == table(&disk)?,
        "partition table changed during confirmation"
    );
    crate::check_cancelled()?;
    let node = PathBuf::from(format!("{disk_name}{separator}{number}"));
    let uuid = if mbr {
        let id = layout["id"]
            .as_str()
            .context("missing MBR disk signature")?
            .trim_start_matches("0x");
        format!("{:08x}-{number:02x}", u32::from_str_radix(id, 16)?)
    } else {
        fs::read_to_string("/proc/sys/kernel/random/uuid")?
            .trim()
            .to_owned()
    };
    bar.suspend(|| eprintln!(
        "Temporary partition {} has PARTUUID {uuid}, start sector {first}, length {sectors} sectors",
        node.display()
    ));
    if mbr {
        create_mbr(&disk, number, first, sectors)
    } else {
        let end = first + (sectors - 1);
        command(
            "sgdisk",
            &[
                &format!("--new={number}:{first}:{end}"),
                &format!("--partition-guid={number}:{uuid}"),
            ],
            &disk,
        )
        .map(|_| ())
    }
    .with_context(|| {
        format!(
            "inspect {} for PARTUUID {uuid} after creation failure",
            disk.display()
        )
    })?;
    let verified = || -> Result<PathBuf> {
        ensure!(
            disk.metadata()?.rdev() == handle.metadata()?.rdev(),
            "disk identity changed"
        );
        if mbr {
            verify_mbr(&disk, &layout, &node, first, sectors)?;
        } else {
            ensure!(
                uuid_node(&disk, &uuid)? == node,
                "temporary GPT partition changed"
            );
        }
        let child = check_idle(&node)?;
        ensure!(
            child.parent() == Some(sys.as_path())
                && fs::read_to_string(child.join("partition"))?.trim() == number.to_string()
                && fs::read_to_string(child.join("start"))?
                    .trim()
                    .parse::<u64>()?
                    == first * (sector / 512)
                && fs::read_to_string(child.join("size"))?
                    .trim()
                    .parse::<u64>()?
                    == bytes / 512,
            "kernel partition does not match the temporary partition entry"
        );
        Ok(node.clone())
    };
    let result = (|| {
        let node = verified()?;
        crate::check_cancelled()?;
        command(&format!("mkfs.{filesystem}"), &[], &node)?;
        run(&node)
    })();
    let cleanup = verified().and_then(|_| {
        if mbr {
            command_with_tail(
                "sfdisk",
                &["--lock=no", "--delete"],
                &disk,
                &[&number.to_string()],
            )?;
        } else {
            command("sgdisk", &[&format!("--delete={number}")], &disk)?;
        }
        Ok(())
    });
    if let Err(error) = cleanup {
        let workload = result
            .err()
            .map(|e| format!("; batch: {e:#}"))
            .unwrap_or_default();
        bail!(
            "could not clean up PARTUUID {uuid} on {}: {error:#}{workload}",
            disk.display()
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::extent;
    #[test]
    #[ignore = "requires util-linux sfdisk"]
    fn adds_and_removes_primary_partition_on_image() -> anyhow::Result<()> {
        use super::*;
        let directory = tempfile::tempdir()?;
        let disk = directory.path().join("usb.img");
        File::create_new(&disk)?.set_len(128 * MIB)?;
        let mut init = Command::new("sfdisk")
            .arg(&disk)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()?;
        init.stdin
            .take()
            .unwrap()
            .write_all(b"label: dos\nstart=504,size=204800,type=83\n")?;
        ensure!(init.wait()?.success());
        let original = table(&disk)?;
        assert!(mbr_space(&disk, &original, 131072).is_err());
        let start = mbr_space(&disk, &original, 32768)?;
        create_mbr(&disk, 2, start, 32768)?;
        let node = directory.path().join("usb.img2");
        verify_mbr(&disk, &original, &node, start, 32768)?;
        assert!(verify_mbr(&disk, &original, &node, start + 1, 32768).is_err());
        command_with_tail("sfdisk", &["--lock=no", "--delete"], &disk, &["2"])?;
        assert_eq!(table(&disk)?, original);
        Ok(())
    }
    #[test]
    fn requires_one_complete_inclusive_extent() {
        assert_eq!(extent(2048, 4095, 2048).unwrap(), 4095);
        assert!(extent(2048, 4094, 2048).is_err());
        assert!(extent(0, 0, 1).is_err());
        assert!(extent(u64::MAX, u64::MAX, 2).is_err());
    }
}
