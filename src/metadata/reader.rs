use std::ffi::OsString;
use std::fs::{self, File};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{FileExt, FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use udev::Device;

#[derive(Debug, Clone, Serialize)]
pub struct DeviceInfo {
    pub name: String,
    pub path: PathBuf,
    pub kind: String,
    pub vendor_id: Option<String>,
    pub product_id: Option<String>,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub transport: String,
    pub size_bytes: u64,
    pub partition_table: Option<String>,
    pub filesystem: Option<String>,
    pub logical_block_size: Option<u64>,
    pub physical_block_size: Option<u64>,
    pub removable: bool,
    pub mounts: Vec<MountInfo>,
    pub partitions: Vec<DeviceInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MountInfo {
    pub mount_point: PathBuf,
    pub filesystem: String,
    pub available_bytes: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct MountEntry {
    pub major: u32,
    pub minor: u32,
    pub mount_point: PathBuf,
    pub filesystem: String,
}

pub fn list() -> Result<Vec<DeviceInfo>> {
    let mounts = read_mounts()?;
    let mut enumerator = udev::Enumerator::new().context("failed to initialize libudev")?;
    enumerator.match_subsystem("block")?;
    let devices: Vec<_> = enumerator.scan_devices()?.collect();
    let mut result = Vec::new();
    for device in &devices {
        if device.devtype().is_some_and(|kind| kind == "disk") {
            let mut info = describe(device, &mounts);
            for child in &devices {
                if child.devtype().is_some_and(|kind| kind == "partition")
                    && child
                        .parent()
                        .is_some_and(|parent| parent.syspath() == device.syspath())
                {
                    info.partitions.push(describe(child, &mounts));
                }
            }
            info.partitions.sort_by(|a, b| a.name.cmp(&b.name));
            result.push(info);
        }
    }
    result.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(result)
}

pub fn info(path: &Path) -> Result<DeviceInfo> {
    let metadata =
        fs::metadata(path).with_context(|| format!("could not access {}", path.display()))?;
    ensure!(
        metadata.file_type().is_block_device(),
        "{} is not a block device",
        path.display()
    );
    let device = Device::from_devnum(udev::DeviceType::Block, metadata.rdev())?;
    if device.devtype().is_some_and(|kind| kind == "disk") {
        let canonical = fs::canonicalize(path)?;
        if let Some(info) = list()?.into_iter().find(|info| info.path == canonical) {
            return Ok(info);
        }
    }
    Ok(describe(&device, &read_mounts()?))
}

fn property(device: &Device, name: &str) -> Option<String> {
    device
        .property_value(name)
        .map(|value| value.to_string_lossy().trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn attribute(device: &Device, name: &str) -> Option<String> {
    device
        .attribute_value(name)
        .map(|value| value.to_string_lossy().trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn ancestor_property(device: &Device, name: &str) -> Option<String> {
    let mut cursor = Some(device.clone());
    while let Some(device) = cursor {
        if let Some(value) = property(&device, name) {
            return Some(value);
        }
        // Stop at the endpoint; a PCI bridge's vendor is not the drive vendor.
        if device.subsystem().is_some_and(|value| value == "pci") {
            return None;
        }
        cursor = device.parent();
    }
    None
}

fn ancestor_attribute(device: &Device, name: &str) -> Option<String> {
    let mut cursor = Some(device.clone());
    while let Some(device) = cursor {
        if let Some(value) = attribute(&device, name) {
            return Some(value);
        }
        cursor = device.parent();
    }
    None
}

fn describe(device: &Device, mounts: &[MountEntry]) -> DeviceInfo {
    let path = device
        .devnode()
        .map(Path::to_owned)
        .unwrap_or_else(|| Path::new("/dev").join(device.sysname()));
    let devnum = device.devnum().unwrap_or(0);
    let mounts: Vec<_> = mounts
        .iter()
        .filter(|mount| mount.major == libc::major(devnum) && mount.minor == libc::minor(devnum))
        .map(|mount| MountInfo {
            mount_point: mount.mount_point.clone(),
            filesystem: mount.filesystem.clone(),
            available_bytes: File::open(&mount.mount_point)
                .ok()
                .and_then(|file| crate::storage::available_bytes(&file).ok()),
        })
        .collect();
    let logical =
        ancestor_attribute(device, "queue/logical_block_size").and_then(|value| value.parse().ok());
    let transport = transport(device);
    let is_nvme = transport == "NVMe";
    DeviceInfo {
        name: device.sysname().to_string_lossy().into_owned(),
        kind: device
            .devtype()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        vendor_id: property(device, "ID_VENDOR_ID")
            .or_else(|| ancestor_attribute(device, "idVendor"))
            .or_else(|| {
                is_nvme
                    .then(|| ancestor_attribute(device, "vendor"))
                    .flatten()
            }),
        product_id: property(device, "ID_MODEL_ID")
            .or_else(|| ancestor_attribute(device, "idProduct"))
            .or_else(|| {
                is_nvme
                    .then(|| ancestor_attribute(device, "device"))
                    .flatten()
            }),
        vendor: property(device, "ID_VENDOR_FROM_DATABASE")
            .or_else(|| property(device, "ID_VENDOR"))
            .or_else(|| ancestor_attribute(device, "manufacturer"))
            .or_else(|| {
                ancestor_attribute(device, "vendor").filter(|value| !value.starts_with("0x"))
            })
            .or_else(|| {
                is_nvme
                    .then(|| ancestor_property(device, "ID_VENDOR_FROM_DATABASE"))
                    .flatten()
            }),
        model: property(device, "ID_MODEL")
            .or_else(|| ancestor_attribute(device, "model"))
            .or_else(|| ancestor_attribute(device, "name")),
        serial: property(device, "ID_SERIAL_SHORT")
            .or_else(|| ancestor_attribute(device, "serial")),
        transport,
        size_bytes: attribute(device, "size")
            .and_then(|s| s.parse::<u64>().ok())
            .and_then(|sectors| sectors.checked_mul(512))
            .unwrap_or(0),
        partition_table: property(device, "ID_PART_TABLE_TYPE")
            .or_else(|| probe_partition_table(&path, logical.unwrap_or(512))),
        filesystem: property(device, "ID_FS_TYPE")
            .or_else(|| mounts.first().map(|m| m.filesystem.clone())),
        logical_block_size: logical,
        physical_block_size: ancestor_attribute(device, "queue/physical_block_size")
            .and_then(|value| value.parse().ok()),
        removable: ancestor_attribute(device, "removable").is_some_and(|value| value == "1"),
        path,
        mounts,
        partitions: Vec::new(),
    }
}

fn transport(device: &Device) -> String {
    let mut cursor = Some(device.clone());
    while let Some(device) = cursor {
        match device.subsystem().and_then(|s| s.to_str()) {
            Some("usb") => return "USB".into(),
            Some("nvme") => return "NVMe".into(),
            Some("mmc") => return "MMC/SD".into(),
            _ => {}
        }
        cursor = device.parent();
    }
    match property(device, "ID_BUS").as_deref() {
        Some("ata") => "SATA".into(),
        Some(bus) => bus.to_uppercase(),
        None if device.syspath().to_string_lossy().contains("/ata") => "SATA".into(),
        _ => "unknown".into(),
    }
}

fn probe_partition_table(path: &Path, logical_sector: u64) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut header = [0_u8; 512];
    if file.read_at(&mut header, logical_sector).ok()? == 512 && &header[..8] == b"EFI PART" {
        return Some("gpt".into());
    }
    if file.read_at(&mut header, 0).ok()? == 512
        && header[510..] == [0x55, 0xaa]
        && (0..4).any(|i| header[446 + i * 16 + 4] != 0)
    {
        return Some("dos".into());
    }
    None
}

pub fn read_mounts() -> Result<Vec<MountEntry>> {
    let data = fs::read("/proc/self/mountinfo").context("could not read /proc/self/mountinfo")?;
    parse_mountinfo(&data)
}

pub fn parse_mountinfo(data: &[u8]) -> Result<Vec<MountEntry>> {
    let mut entries = Vec::new();
    for line in data.split(|&b| b == b'\n').filter(|line| !line.is_empty()) {
        let fields: Vec<_> = line.split(|&b| b == b' ').collect();
        let separator = fields
            .iter()
            .position(|&s| s == b"-")
            .context("missing mountinfo separator")?;
        ensure!(
            separator >= 6 && fields.len() >= separator + 4,
            "incomplete mountinfo entry"
        );
        let device = std::str::from_utf8(fields[2])?;
        let (major, minor) = device
            .split_once(':')
            .context("invalid major:minor value")?;
        entries.push(MountEntry {
            major: major.parse()?,
            minor: minor.parse()?,
            mount_point: PathBuf::from(OsString::from_vec(unescape(fields[4]))),
            filesystem: String::from_utf8_lossy(fields[separator + 1]).into_owned(),
        });
    }
    Ok(entries)
}

pub fn unescape(value: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(value.len());
    let mut index = 0;
    while index < value.len() {
        if value[index] == b'\\'
            && index + 3 < value.len()
            && value[index + 1..index + 4]
                .iter()
                .all(|b| (b'0'..=b'7').contains(b))
        {
            let code = (value[index + 1] - b'0') as u16 * 64
                + (value[index + 2] - b'0') as u16 * 8
                + (value[index + 3] - b'0') as u16;
            if let Ok(code) = u8::try_from(code) {
                result.push(code);
                index += 4;
                continue;
            }
        }
        result.push(value[index]);
        index += 1;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mounts_with_optional_fields_escapes_and_non_utf8_paths() {
        let mounts = parse_mountinfo(b"25 1 8:1 / /media/My\\040Disk rw shared:1 - ext4 /dev/sda1 rw\n26 1 8:2 / /mnt/\xff rw - vfat /dev/sda2 rw\n").unwrap();
        assert_eq!(mounts[0].mount_point, Path::new("/media/My Disk"));
        assert_eq!(mounts[0].filesystem, "ext4");
        assert_eq!(mounts[1].minor, 2);
        assert!(parse_mountinfo(b"broken").is_err());
        assert_eq!(unescape(b"a\\134b\\011c"), b"a\\b\tc");
    }
}
