use std::fs::{self, OpenOptions};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Inventory {
    device: PathBuf,
    vpd_directory: Query,
    pages: Vec<(u8, Query)>,
    reported_opcodes: Query,
}

#[derive(Debug, Serialize)]
pub struct Query {
    exit_code: Option<i32>,
    response: String,
    diagnostic: String,
}

fn usb_address(device: &Path) -> Result<(u16, u8)> {
    let meta = device.metadata()?;
    let kind = if meta.file_type().is_block_device() {
        "block"
    } else if meta.file_type().is_char_device() {
        "char"
    } else {
        bail!("informe um dispositivo de bloco USB ou SCSI genérico");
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
    bail!("sem dispositivo USB associado a {}", device.display())
}

fn query(tool: &str, args: &[&str], device: &Path) -> Result<(Query, Vec<u8>)> {
    crate::check_cancelled()?;
    let output = Command::new(tool)
        .args(args)
        .arg("--")
        .arg(device)
        .output()
        .with_context(|| format!("executando {tool} (pacote sg3-utils)"))?;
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

fn advertised(data: &[u8]) -> Result<&[u8]> {
    ensure!(
        data.len() >= 4 && data[1] == 0,
        "cabeçalho VPD 0x00 inválido"
    );
    let len = u16::from_be_bytes([data[2], data[3]]) as usize;
    data.get(4..4 + len).context("lista VPD truncada")
}

pub fn scan(device: &Path) -> Result<Inventory> {
    usb_address(device)?;
    let (mut vpd_directory, data) = query("sg_vpd", &["--page=0", "--raw"], device)?;
    let mut pages = Vec::new();
    if vpd_directory.exit_code == Some(0) {
        match advertised(&data) {
            Ok(ids) => {
                for &id in ids {
                    if id == 0 || pages.iter().any(|(seen, _)| *seen == id) {
                        continue;
                    }
                    let arg = format!("--page=0x{id:02x}");
                    let (reply, _) = query("sg_vpd", &[&arg, "--raw"], device)?;
                    pages.push((id, reply));
                }
            }
            Err(err) => vpd_directory.diagnostic.push_str(&err.to_string()),
        }
    }
    let (reported_opcodes, _) = query("sg_opcodes", &[], device)?;
    Ok(Inventory {
        device: device.into(),
        vpd_directory,
        pages,
        reported_opcodes,
    })
}

fn ensure_usbmon(bus: u16) -> Result<()> {
    let node = PathBuf::from(format!("/dev/usbmon{bus}"));
    if node.try_exists()? {
        return Ok(());
    }
    let result = Command::new("modprobe")
        .arg("usbmon")
        .output()
        .context("executando modprobe para carregar usbmon (pacote kmod)")?;
    ensure!(
        result.status.success(),
        "falha ao carregar usbmon; carregar módulos requer privilégio: {}",
        String::from_utf8_lossy(&result.stderr).trim()
    );
    ensure!(
        node.try_exists()?,
        "usbmon carregado, mas {} está indisponível neste ambiente",
        node.display()
    );
    Ok(())
}

pub fn capture(device: &Path, output: &Path, seconds: u32) -> Result<()> {
    let (bus, address) = usb_address(device)?;
    ensure_usbmon(bus)?;
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(output)
        .context("escolha um novo arquivo de captura")?;
    // In both Linux usbmon link-layer headers devnum is the byte at offset 11.
    let status = Command::new("dumpcap")
        .args([
            "-i",
            &format!("usbmon{bus}"),
            "-f",
            &format!("link[11] == {address}"),
            "-s",
            "0",
            "-a",
            &format!("duration:{seconds}"),
            "-w",
            "-",
        ])
        .stdout(file)
        .status()
        .context("executando dumpcap (Wireshark)")?;
    ensure!(
        status.success(),
        "dumpcap falhou ({status}); a captura pode estar incompleta"
    );
    Ok(())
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
