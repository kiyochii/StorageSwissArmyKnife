use std::ffi::CString;
use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::ptr;
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use tempfile::TempDir;

use crate::metadata::reader::{read_mounts, unescape};
use crate::output::progress;

#[derive(Debug, Serialize)]
pub struct MountSample {
    pub mount_ns: u64,
    pub unmount_ns: u64,
}

#[derive(Debug, Serialize)]
pub struct MountReport {
    pub device: PathBuf,
    pub filesystem: String,
    pub read_only: bool,
    pub journal_replay_disabled: bool,
    pub samples: Vec<MountSample>,
    pub average_mount_us: f64,
    pub average_unmount_us: f64,
}

pub fn run(device: &Path, filesystem: &str, iterations: u32, quiet: bool) -> Result<MountReport> {
    with_cycles(device, filesystem, iterations, quiet, None)
}

type Workload<'a> = &'a mut dyn FnMut(&Path) -> Result<()>;

/// Run the read-only measurements, then optionally use the same pinned partition
/// for a separate writable mount in this private namespace.
pub(crate) fn with_cycles(
    device: &Path,
    filesystem: &str,
    iterations: u32,
    quiet: bool,
    mut workload: Option<Workload<'_>>,
) -> Result<MountReport> {
    ensure!(
        (1..=1000).contains(&iterations),
        "iterações devem estar entre 1 e 1000"
    );
    let options = safe_options(filesystem)?;
    require_mount_capability()?;
    let device = fs::canonicalize(device).context("dispositivo inválido")?;
    let source = File::open(&device).context("sem permissão para ler o dispositivo")?;
    let metadata = source.metadata()?;
    ensure!(
        metadata.file_type().is_block_device(),
        "montagem requer um dispositivo de bloco"
    );
    let devnum = metadata.rdev();
    let sysfs = PathBuf::from(format!(
        "/sys/dev/block/{}:{}",
        libc::major(devnum),
        libc::minor(devnum)
    ));
    ensure!(
        sysfs.join("partition").exists(),
        "esta versão aceita somente partições no benchmark de montagem"
    );
    ensure_unused(devnum, &sysfs)?;
    isolate_mount_namespace()?;
    let directory = tempfile::Builder::new()
        .prefix("dswk-mount-")
        .tempdir_in("/tmp")?;
    let target = CString::new(directory.path().as_os_str().as_bytes())?;
    // Keep the original device descriptor open to prevent path replacement from
    // redirecting a later iteration to a different device.
    let source_path = CString::new(format!("/proc/self/fd/{}", source.as_raw_fd()))?;
    let filesystem_c = CString::new(filesystem)?;
    let options = CString::new(options)?;
    let mut guard = MountGuard {
        directory: Some(directory),
        target,
        mounted: false,
    };
    let bar = progress(iterations as u64, "Montando / desmontando", quiet);
    let mut samples = Vec::with_capacity(iterations as usize);
    let mounts = iterations + u32::from(workload.is_some());
    for index in 0..mounts {
        let writable = index == iterations;
        let flags = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
        crate::check_cancelled()?;
        ensure_unused(devnum, &sysfs)?;
        let start = Instant::now();
        // SAFETY: all arguments are NUL-terminated and live through the syscall.
        // Read-only measurements use filesystem-specific journal suppression.
        let code = unsafe {
            libc::mount(
                source_path.as_ptr(),
                guard.target.as_ptr(),
                filesystem_c.as_ptr(),
                flags | if writable { 0 } else { libc::MS_RDONLY },
                if writable {
                    ptr::null()
                } else {
                    options.as_ptr().cast()
                },
            )
        };
        let mount_ns = start.elapsed().as_nanos() as u64;
        if code == -1 {
            return Err(io::Error::last_os_error()).context(
                "mount falhou: confira filesystem, suporte do kernel, permissões e estado da partição"
            );
        }
        guard.mounted = true;
        if writable {
            let directory = guard.directory.as_ref().expect("live mount directory");
            workload.as_mut().expect("writable cycle has workload")(directory.path())?;
        }
        let start = Instant::now();
        // SAFETY: target identifies this process's live temporary mount.
        let code = unsafe { libc::umount2(guard.target.as_ptr(), 0) };
        let unmount_ns = start.elapsed().as_nanos() as u64;
        if code == -1 {
            return Err(io::Error::last_os_error())
                .context("umount falhou; dispositivo ocupado ou permissão insuficiente");
        }
        guard.mounted = false;
        if writable {
            break;
        }
        samples.push(MountSample {
            mount_ns,
            unmount_ns,
        });
        bar.inc(1);
    }
    bar.finish_and_clear();
    let average_mount_us = samples
        .iter()
        .map(|sample| sample.mount_ns as f64)
        .sum::<f64>()
        / iterations as f64
        / 1000.0;
    let average_unmount_us = samples
        .iter()
        .map(|sample| sample.unmount_ns as f64)
        .sum::<f64>()
        / iterations as f64
        / 1000.0;
    Ok(MountReport {
        device,
        filesystem: filesystem.into(),
        read_only: true,
        journal_replay_disabled: true,
        samples,
        average_mount_us,
        average_unmount_us,
    })
}

fn safe_options(filesystem: &str) -> Result<&'static str> {
    match filesystem {
        "ext4" => Ok("noload"),
        "xfs" => Ok("norecovery"),
        "btrfs" => Ok("nologreplay"),
        "vfat" | "exfat" => Ok(""),
        _ => anyhow::bail!(
            "filesystem não suportado para montagem segura: use ext4, xfs, btrfs, vfat ou exfat"
        ),
    }
}

fn require_mount_capability() -> Result<()> {
    // Root in a container may still lack CAP_SYS_ADMIN; inspect effective
    // capabilities rather than assuming UID 0 grants mount permissions.
    let status = fs::read_to_string("/proc/self/status")?;
    let capabilities = status
        .lines()
        .find_map(|line| line.strip_prefix("CapEff:"))
        .and_then(|value| u64::from_str_radix(value.trim(), 16).ok())
        .context("não foi possível verificar CAP_SYS_ADMIN")?;
    ensure!(
        capabilities & (1 << 21) != 0,
        "bench-mount requer CAP_SYS_ADMIN; execute com sudo em um host Linux com essa capacidade disponível"
    );
    Ok(())
}

fn ensure_unused(devnum: u64, sysfs: &Path) -> Result<()> {
    let (major, minor) = (libc::major(devnum), libc::minor(devnum));
    ensure!(
        !read_mounts()?
            .iter()
            .any(|mount| mount.major == major && mount.minor == minor),
        "dispositivo já montado; desmonte-o antes do benchmark"
    );
    ensure!(
        fs::read_dir(sysfs.join("holders"))?.next().is_none(),
        "dispositivo em uso por RAID, LVM ou device-mapper"
    );
    let swaps = fs::read("/proc/swaps")?;
    for line in swaps.split(|&b| b == b'\n').skip(1) {
        if let Some(path) = line
            .split(|b| b.is_ascii_whitespace())
            .next()
            .filter(|p| !p.is_empty())
        {
            let path = PathBuf::from(std::ffi::OsString::from_vec(unescape(path)));
            if let Ok(metadata) = fs::metadata(path) {
                ensure!(
                    !metadata.file_type().is_block_device() || metadata.rdev() != devnum,
                    "dispositivo em uso como swap"
                );
            }
        }
    }
    Ok(())
}

fn isolate_mount_namespace() -> Result<()> {
    // SAFETY: unshare takes flags only and detaches mount state for this process.
    if unsafe { libc::unshare(libc::CLONE_NEWNS) } == -1 {
        return Err(io::Error::last_os_error())
            .context("não foi possível criar um namespace privado de montagem");
    }
    let root = c"/";
    // SAFETY: root is a static C string; null arguments are valid for this operation.
    if unsafe {
        libc::mount(
            ptr::null(),
            root.as_ptr(),
            ptr::null(),
            libc::MS_REC | libc::MS_PRIVATE,
            ptr::null(),
        )
    } == -1
    {
        return Err(io::Error::last_os_error())
            .context("não foi possível isolar propagação de montagens");
    }
    Ok(())
}

struct MountGuard {
    directory: Option<TempDir>,
    target: CString,
    mounted: bool,
}

impl Drop for MountGuard {
    fn drop(&mut self) {
        if self.mounted {
            // SAFETY: the target CString outlives the syscall. Lazy detach is
            // cleanup only; it is never counted as a benchmark sample.
            let result = unsafe { libc::umount2(self.target.as_ptr(), libc::MNT_DETACH) };
            if result == -1 {
                // Never run TempDir's recursive removal against a mounted volume.
                if let Some(directory) = self.directory.take() {
                    eprintln!(
                        "não foi possível desmontar {}; diretório temporário preservado",
                        directory.keep().display()
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journaled_filesystems_must_disable_replay() {
        assert_eq!(safe_options("ext4").unwrap(), "noload");
        assert_eq!(safe_options("btrfs").unwrap(), "nologreplay");
        assert_eq!(safe_options("xfs").unwrap(), "norecovery");
        assert!(safe_options("ntfs3").is_err());
        assert!(safe_options("arbitrary").is_err());
    }
}
