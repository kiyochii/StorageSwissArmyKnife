//! Low-level helpers shared by the I/O engines: aligned buffers, scratch
//! files, positional reads/writes, and deterministic test data.
//!
//! `O_DIRECT` requires buffers, offsets and lengths aligned to the device's
//! block size, which is why sizes are validated against an alignment here.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use aligned_vec::{AVec, RuntimeAlign};
use anyhow::{Context, Result, bail, ensure};

pub const MIB: u64 = 1024 * 1024;
pub const MAX_BLOCK_SIZE: u64 = 8 * MIB;
/// Space always left free, so a test never fills the filesystem completely.
const FREE_SPACE_RESERVE: u64 = 16 * MIB;

pub type Buffer = AVec<u8, RuntimeAlign>;

/// A zeroed buffer of `size` bytes starting at an `alignment`-byte boundary.
pub fn buffer(size: usize, alignment: usize) -> Buffer {
    let mut result = Buffer::with_capacity(alignment, size);
    result.resize(size, 0);
    result
}

/// An unnamed file opened with `O_DIRECT`, released when dropped.
pub struct ScratchFile {
    pub file: File,
    pub directory: PathBuf,
    pub alignment: usize,
}

impl ScratchFile {
    pub fn create(directory: &Path, size: u64, block_size: u64) -> Result<Self> {
        validate_sizes(size, block_size, 4096)?;
        let directory = test_directory(directory)?;

        // Closing the last descriptor releases this private, unlinked file,
        // including after a crash; no user-supplied filename is overwritten.
        let file = anonymous_file(&directory)
            .context("could not create a temporary file. Check write permissions")?;
        ensure!(
            file.metadata()?.is_file(),
            "the temporary file must be a regular file"
        );
        check_test_space(&file, size)?;
        let alignment = device_alignment(file.metadata()?.dev());
        validate_sizes(size, block_size, alignment as u64)?;

        let fd = file.as_raw_fd();
        // SAFETY: fd is a live descriptor; F_GETFL has no pointer argument.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags == -1 {
            return Err(io::Error::last_os_error()).context("failed to read file flags");
        }
        // SAFETY: fd remains live, and F_SETFL accepts these integer status flags.
        if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_DIRECT) } == -1 {
            return Err(io::Error::last_os_error())
                .context("O_DIRECT is unavailable on this filesystem");
        }
        Ok(Self {
            file,
            directory,
            alignment,
        })
    }
}

/// Canonicalize `directory` and check that it is a directory.
pub(crate) fn test_directory(directory: &Path) -> Result<PathBuf> {
    let directory = fs::canonicalize(directory)
        .with_context(|| format!("invalid directory ({})", directory.display()))?;
    ensure!(
        directory.is_dir(),
        "provide a directory on a mounted filesystem"
    );
    Ok(directory)
}

/// Fail on RAM-backed filesystems or when `size` would not fit.
pub(crate) fn check_test_space(file: &File, size: u64) -> Result<()> {
    reject_memory_filesystem(file)?;
    let available = available_bytes(file)?;
    ensure!(
        size <= available.saturating_sub(FREE_SPACE_RESERVE),
        "insufficient space. Requested {size} bytes, with {available} bytes available. Keep 16 MiB free"
    );
    Ok(())
}

fn anonymous_file(directory: &Path) -> Result<File> {
    match OpenOptions::new()
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_TMPFILE | libc::O_CLOEXEC)
        .open(directory)
    {
        Ok(file) => Ok(file),
        Err(error)
            if matches!(
                error.raw_os_error(),
                Some(libc::EOPNOTSUPP | libc::EISDIR | libc::EINVAL | libc::ENOSYS)
            ) =>
        {
            // Some filesystems lack O_TMPFILE. Check unlink explicitly before
            // writing, instead of silently accepting a persistent scratch file.
            let temporary = tempfile::Builder::new()
                .prefix(".dswk-")
                .tempfile_in(directory)?;
            let (file, path) = temporary.into_parts();
            path.close()
                .context("could not unlink the temporary file")?;
            Ok(file)
        }
        Err(error) => Err(error.into()),
    }
}

/// Check that blocks are 4 KiB–8 MiB, aligned, and divide `size` evenly.
pub fn validate_sizes(size: u64, block: u64, alignment: u64) -> Result<()> {
    ensure!(size > 0 && size <= i64::MAX as u64, "invalid total size");
    ensure!(
        (4096..=MAX_BLOCK_SIZE).contains(&block),
        "block size must be between 4 KiB and 8 MiB"
    );
    ensure!(
        block.is_multiple_of(alignment),
        "block size must be a multiple of the {alignment}-byte alignment"
    );
    ensure!(
        size.is_multiple_of(block),
        "total size must be a multiple of the block size ({block} bytes)"
    );
    Ok(())
}

/// Alignment for direct I/O on a device: its physical block size, at least
/// 4 KiB. Partitions inherit the value of their parent disk.
pub(crate) fn device_alignment(device: u64) -> usize {
    let major = libc::major(device);
    let minor = libc::minor(device);
    let path = PathBuf::from(format!("/sys/dev/block/{major}:{minor}"));
    let Ok(mut path) = fs::canonicalize(path) else {
        return 4096;
    };
    if path.join("partition").exists() {
        path.pop();
    }
    let physical = fs::read_to_string(path.join("queue/physical_block_size"))
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(4096);
    if physical.is_power_of_two() {
        physical.max(4096)
    } else {
        4096
    }
}

fn reject_memory_filesystem(file: &File) -> Result<()> {
    let mut info = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: info has the correct layout and sufficient writable storage; fd is live.
    if unsafe { libc::fstatfs(file.as_raw_fd(), info.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error()).context("failed to inspect the filesystem");
    }
    // SAFETY: successful fstatfs initialized the structure.
    let kind = unsafe { info.assume_init() }.f_type;
    // tmpfs, ramfs, procfs and sysfs: not backed by a disk.
    ensure!(
        !matches!(kind, 0x0102_1994 | 0x8584_58f6 | 0x9fa0 | 0x6265_6572),
        "choose a directory on disk to measure storage performance"
    );
    Ok(())
}

pub fn available_bytes(file: &File) -> Result<u64> {
    let mut info = MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: info points to storage for statvfs; fd belongs to the live file.
    if unsafe { libc::fstatvfs(file.as_raw_fd(), info.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error()).context("failed to check free space");
    }
    // SAFETY: successful fstatvfs initialized info.
    let info = unsafe { info.assume_init() };
    let bytes = u128::from(info.f_bavail) * u128::from(info.f_frsize);
    Ok(u64::try_from(bytes).unwrap_or(u64::MAX))
}

/// Write all of `data` at `offset`, failing on a short write.
pub fn write_block(file: &File, data: &[u8], offset: u64) -> Result<()> {
    transfer(data.len(), || file.write_at(data, offset), "write", offset)
}

/// Fill `data` from `offset`, failing on a short read (e.g. past the end).
pub fn read_block(file: &File, data: &mut [u8], offset: u64) -> Result<()> {
    transfer(data.len(), || file.read_at(data, offset), "read", offset)
}

fn transfer(
    length: usize,
    mut action: impl FnMut() -> io::Result<usize>,
    operation: &str,
    offset: u64,
) -> Result<()> {
    loop {
        match action() {
            Ok(count) if count == length => return Ok(()),
            Ok(count) => bail!("incomplete {operation} at offset {offset}: {count}/{length} bytes"),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => crate::check_cancelled()?,
            Err(error) => return Err(error).with_context(|| format!(
                "{operation} failed at offset {offset}. Check free space, permissions, and O_DIRECT support and alignment"
            )),
        }
    }
}

/// SplitMix64 is deterministic and non-cryptographic; each word depends on its
/// absolute position, so aliased capacity cannot pass with repeated blocks.
pub fn fill_pattern(data: &mut [u8], seed: u64, offset: u64) {
    for (index, chunk) in data.chunks_mut(8).enumerate() {
        let word = mix(seed.wrapping_add(offset / 8).wrapping_add(index as u64));
        chunk.copy_from_slice(&word.to_le_bytes()[..chunk.len()]);
    }
}

fn mix(mut value: u64) -> u64 {
    value = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

/// Deterministic pseudo-random block picker for the random I/O pattern.
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Uniform value in `0..count`. Rejection sampling avoids modulo bias.
    pub fn index(&mut self, count: u64) -> u64 {
        let threshold = count.wrapping_neg() % count;
        loop {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let value = mix(self.0);
            if value >= threshold {
                return value % count;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_bounds_before_allocating_or_opening() {
        for (size, block) in [(0, 4096), (8193, 4096), (8192, 1), (16 * MIB, 16 * MIB)] {
            assert!(validate_sizes(size, block, 4096).is_err());
        }
        assert!(validate_sizes(MIB, 4096, 8192).is_err());
        assert!(validate_sizes(MIB, 4096, 4096).is_ok());
    }

    #[test]
    fn buffers_are_aligned_and_patterns_depend_on_position_and_seed() {
        let mut first = buffer(8192, 8192);
        assert_eq!(first.as_ptr() as usize % 8192, 0);
        fill_pattern(&mut first, 42, 0);
        let mut next = buffer(4096, 4096);
        fill_pattern(&mut next, 42, 4096);
        assert_eq!(&first[4096..], &next[..]);
        assert_ne!(&first[..4096], &next[..]);
        fill_pattern(&mut next, 43, 0);
        assert_ne!(&first[..4096], &next[..]);
    }

    #[test]
    fn random_offsets_are_repeatable_and_in_range() {
        let (mut a, mut b) = (Random::new(7), Random::new(7));
        for _ in 0..1000 {
            let value = a.index(19);
            assert!(value < 19);
            assert_eq!(value, b.index(19));
        }
    }
}
