//! SCSI inquiry and USB traffic capture for USB storage devices.
//!
//! Inquiries use `sg_vpd`/`sg_opcodes` (sg3-utils); captures use `dumpcap`
//! (Wireshark) on the kernel's `usbmon` interface, filtered to the device.

use std::fs::{self, OpenOptions};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;

/// Raw replies to every SCSI query made by `scan`.
#[derive(Debug, Serialize)]
pub struct Inventory {
    device: PathBuf,
    vpd_directory: Query,
    pages: Vec<(u8, Query)>,
    reported_opcodes: Query,
}

/// One external tool invocation: exit code, stdout (hex for raw replies) and
/// stderr.
#[derive(Debug, Serialize)]
pub struct Query {
    exit_code: Option<i32>,
    response: String,
    diagnostic: String,
}

/// USB `(bus, device address)` of a block or SCSI generic device, found by
/// walking up sysfs to the USB device.
pub(crate) fn usb_address(device: &Path) -> Result<(u16, u8)> {
    let meta = device.metadata()?;
    let kind = if meta.file_type().is_block_device() {
        "block"
    } else if meta.file_type().is_char_device() {
        "char"
    } else {
        bail!("provide a USB block device or a SCSI generic device");
    };
    let id = meta.rdev();
    let sys = fs::canonicalize(format!(
        "/sys/dev/{kind}/{}:{}",
        libc::major(id),
        libc::minor(id)
    ))?;
    for parent in sys.ancestors() {
        if parent.join("idVendor").exists() {
            let bus = fs::read_to_string(parent.join("busnum"))?;
            let addr = fs::read_to_string(parent.join("devnum"))?;
            return Ok((bus.trim().parse()?, addr.trim().parse()?));
        }
    }
    bail!("no USB device is associated with {}", device.display())
}

fn query(tool: &str, args: &[&str], device: &Path) -> Result<(Query, Vec<u8>)> {
    crate::check_cancelled()?;
    let output = Command::new(tool)
        .args(args)
        .arg("--")
        .arg(device)
        .output()
        .with_context(|| format!("running {tool} (sg3-utils package)"))?;
    let response = if args.contains(&"--raw") {
        output.stdout.iter().map(|b| format!("{b:02x}")).collect()
    } else {
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    Ok((
        Query {
            exit_code: output.status.code(),
            response,
            diagnostic: String::from_utf8_lossy(&output.stderr).into_owned(),
        },
        output.stdout,
    ))
}

/// Page codes listed in a VPD page 0x00 (Supported VPD Pages) reply.
fn advertised(data: &[u8]) -> Result<&[u8]> {
    ensure!(data.len() >= 4 && data[1] == 0, "invalid VPD 0x00 header");
    let len = u16::from_be_bytes([data[2], data[3]]) as usize;
    data.get(4..4 + len).context("truncated VPD list")
}

fn validate_directory(reply: &Query, data: &[u8]) -> Result<()> {
    validate_page(0, reply, data)?;
    ensure!(
        advertised(data)?.contains(&0),
        "VPD directory does not list page 0"
    );
    Ok(())
}

fn validate_page(id: u8, reply: &Query, data: &[u8]) -> Result<()> {
    ensure!(
        reply.exit_code == Some(0),
        "VPD query for page 0x{id:02x} failed: {}",
        reply.diagnostic
    );
    ensure!(
        data.len() >= 4 && data[1] == id,
        "invalid VPD 0x{id:02x} header"
    );
    ensure!(
        data.len() - 4 >= u16::from_be_bytes([data[2], data[3]]) as usize,
        "truncated VPD page 0x{id:02x}"
    );
    Ok(())
}

/// Query the VPD directory, every page it lists, and the supported opcodes.
pub fn scan(device: &Path) -> Result<Inventory> {
    Ok(scan_validated(device)?.0)
}

/// Like [`scan`], also returning whether the replies are well-formed.
/// Failing to run a tool stops the scan; error exits and malformed replies
/// are only recorded in the returned validation result.
pub(crate) fn scan_validated(device: &Path) -> Result<(Inventory, Result<()>)> {
    usb_address(device)?;
    let (mut vpd_directory, data) = query("sg_vpd", &["--page=0", "--raw"], device)?;
    let mut pages = Vec::new();
    let mut validation = validate_directory(&vpd_directory, &data);
    if vpd_directory.exit_code == Some(0) {
        match advertised(&data) {
            Ok(ids) => {
                for &id in ids {
                    if id == 0 || pages.iter().any(|(seen, _)| *seen == id) {
                        continue;
                    }
                    let arg = format!("--page=0x{id:02x}");
                    let (reply, raw) = query("sg_vpd", &[&arg, "--raw"], device)?;
                    if validation.is_ok() {
                        validation = validate_page(id, &reply, &raw);
                    }
                    pages.push((id, reply));
                }
            }
            Err(err) => vpd_directory.diagnostic.push_str(&err.to_string()),
        }
    }
    let (reported_opcodes, _) = query("sg_opcodes", &[], device)?;
    Ok((
        Inventory {
            device: device.into(),
            vpd_directory,
            pages,
            reported_opcodes,
        },
        validation,
    ))
}

/// Make sure `/dev/usbmonN` exists, loading the module if needed.
fn ensure_usbmon(bus: u16) -> Result<()> {
    let node = PathBuf::from(format!("/dev/usbmon{bus}"));
    if node.try_exists()? {
        return Ok(());
    }
    let result = Command::new("modprobe")
        .arg("usbmon")
        .output()
        .context("running modprobe to load usbmon (kmod package)")?;
    ensure!(
        result.status.success(),
        "failed to load usbmon. Loading kernel modules requires elevated privileges: {}",
        String::from_utf8_lossy(&result.stderr).trim()
    );
    ensure!(
        node.try_exists()?,
        "usbmon loaded. {} is unavailable in this environment",
        node.display()
    );
    Ok(())
}

fn capture_command(device: &Path, output: &Path, snaplen: &str) -> Result<Command> {
    let (bus, address) = usb_address(device)?;
    ensure_usbmon(bus)?;
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(output)
        .context("choose a new capture filename")?;
    // In both Linux usbmon link-layer headers devnum is the byte at offset 11.
    let mut command = Command::new("dumpcap");
    command
        .args([
            "-i",
            &format!("usbmon{bus}"),
            "-f",
            &format!("link[11] == {address}"),
            "-s",
            snaplen,
            "-w",
            "-",
        ])
        .stdout(file);
    Ok(command)
}

/// Capture the device's USB traffic into `output` for `seconds` seconds.
pub fn capture(device: &Path, output: &Path, seconds: u32) -> Result<()> {
    let status = capture_command(device, output, "0")?
        .args(["-a", &format!("duration:{seconds}")])
        .status()
        .context("running dumpcap (Wireshark)")?;
    ensure!(
        status.success(),
        "dumpcap failed ({status}). The capture may be incomplete"
    );
    Ok(())
}

/// A background capture running for the duration of a batch. Dropping it
/// kills `dumpcap`; call [`Capture::finish`] to stop it cleanly.
pub(crate) struct Capture(Child);

impl Capture {
    pub fn start(device: &Path, directory: &Path) -> Result<Self> {
        let output = directory.join("scsi.pcapng");
        let log = directory.join("dumpcap.log");
        let child = capture_command(device, &output, "256")?
            .env("LC_ALL", "C")
            .stderr(fs::File::create_new(&log)?)
            .spawn()
            .context("running dumpcap (Wireshark)")?;
        let mut capture = Self(child);
        let start = Instant::now();
        loop {
            crate::check_cancelled()?;
            capture
                .check()
                .with_context(|| format!("see {}", log.display()))?;
            // dumpcap announces the output after activation. Some versions flush
            // the pcapng section header before printing the filename.
            if output.metadata()?.len() >= 28
                || fs::read_to_string(&log)?
                    .lines()
                    .any(|line| line.starts_with("File:"))
            {
                return Ok(capture);
            }
            ensure!(
                start.elapsed() < Duration::from_secs(15),
                "dumpcap did not start. See {}",
                log.display()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Fail if `dumpcap` has exited, which would leave a gap in the capture.
    pub fn check(&mut self) -> Result<()> {
        if let Some(status) = self.0.try_wait()? {
            bail!("capture ended before the tests finished ({status})");
        }
        Ok(())
    }

    pub(crate) fn finish(&mut self) -> Result<()> {
        self.check()?;
        // SAFETY: the child has not been reaped, so its PID cannot be reused.
        if unsafe { libc::kill(self.0.id() as i32, libc::SIGINT) } == -1 {
            return Err(std::io::Error::last_os_error().into());
        }
        let start = Instant::now();
        loop {
            if let Some(status) = self.0.try_wait()? {
                ensure!(
                    status.success(),
                    "failed to finalize the capture ({status})"
                );
                return Ok(());
            }
            ensure!(
                start.elapsed() < Duration::from_secs(10),
                "dumpcap did not finalize the capture"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::advertised;

    #[test]
    fn directory_respects_page_and_declared_length() {
        assert_eq!(
            advertised(&[0, 0, 0, 2, 0x80, 0x83, 0]).unwrap(),
            &[0x80, 0x83]
        );
        assert!(advertised(&[0, 0, 0, 2, 0x80]).is_err());
        assert!(advertised(&[0, 0x83, 0, 0]).is_err());
    }
}
