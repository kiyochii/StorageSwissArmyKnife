use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;

use crate::benchmark::small_files::{DEFAULT_FILE_SIZE, MAX_FILES};

#[derive(Debug, Parser)]
#[command(
    name = "dswk",
    version,
    about = "Linux storage diagnostics and testing"
)]
pub struct Cli {
    /// Print a JSON report to stdout and disable progress bars.
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Run the suite on a USB partition, or create a temporary one on an idle USB disk with GPT or MBR.
    Batch {
        device: PathBuf,
        #[arg(long)]
        filesystem: String,
        #[command(flatten)]
        reports: TestOutput,
        #[command(flatten)]
        level: BatchLevel,
    },
    /// Query VPD pages and opcodes advertised by the device.
    ScsiScan { device: PathBuf },
    /// Capture timestamped USB transfers from the device in PCAPNG format.
    ScsiCapture {
        device: PathBuf,
        /// New PCAPNG file. Defaults to ./results/testN/scsi.pcapng.
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u32).range(1..))]
        seconds: u32,
    },
    /// List block devices and their partitions.
    List,
    /// Show metadata for a device or partition.
    Info { device: PathBuf },
    /// Benchmark writes and reads with O_DIRECT on a temporary file.
    BenchIo {
        /// Existing directory on the filesystem to test.
        directory: PathBuf,
        #[arg(long, default_value = "256MiB", value_parser = parse_size)]
        size: u64,
        #[arg(long, value_enum, default_value = "sequential")]
        pattern: Pattern,
        /// Defaults to 1 MiB for sequential access and 4 KiB for random access. Maximum 8 MiB.
        #[arg(long, value_parser = parse_size)]
        block_size: Option<u64>,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[command(flatten)]
        reports: TestOutput,
    },
    /// Measure write speed for each file and generate a chart.
    BenchSmallFiles {
        /// Existing directory on the filesystem to test.
        directory: PathBuf,
        /// Size of each file (4 KiB to 8 MiB, subject to alignment).
        #[arg(long, default_value_t = DEFAULT_FILE_SIZE, value_parser = parse_size)]
        file_size: u64,
        /// Number of distinct files to write in sequence.
        #[arg(long, default_value_t = 1024, value_parser = clap::value_parser!(u32).range(1..=i64::from(MAX_FILES)))]
        files: u32,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[command(flatten)]
        reports: TestOutput,
    },
    /// Write and verify deterministic data in a temporary file.
    Integrity {
        directory: PathBuf,
        /// Amount of data to verify, in multiples of 1 MiB (e.g. 2 GiB).
        #[arg(long, value_parser = parse_size)]
        size: u64,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[command(flatten)]
        reports: TestOutput,
    },
    /// Time read-only mount and unmount system calls (CAP_SYS_ADMIN).
    BenchMount {
        device: PathBuf,
        /// Supports ext4, vfat, exfat, btrfs, and xfs.
        #[arg(long)]
        filesystem: String,
        #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..=1000))]
        iterations: u32,
        #[command(flatten)]
        reports: TestOutput,
    },
}

#[derive(Debug, clap::Args)]
pub struct TestOutput {
    /// Existing directory for the run folder. Defaults to ./results/testN.
    #[arg(long)]
    pub output: Option<PathBuf>,
}

#[derive(Debug, clap::Args)]
#[group(required = true, multiple = false)]
pub struct BatchLevel {
    #[arg(long)]
    pub low: bool,
    #[arg(long)]
    pub medium: bool,
    #[arg(long)]
    pub high: bool,
}

#[derive(Debug, Clone, Copy, Serialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum Pattern {
    Sequential,
    Random,
}

impl Pattern {
    pub fn default_block_size(self) -> u64 {
        match self {
            Self::Sequential => 1024 * 1024,
            Self::Random => 4096,
        }
    }
}

pub fn parse_size(input: &str) -> Result<u64, String> {
    let value = input.trim();
    let split = value
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(value.len());
    let number = value[..split].parse::<u64>().map_err(|_| {
        "use a positive integer with an optional unit (e.g. 4096, 4KiB, 256MiB, 2GiB)".to_owned()
    })?;
    let unit = value[split..].trim().to_ascii_lowercase();
    let multiplier = match unit.as_str() {
        "" | "b" => 1,
        "kib" => 1024,
        "mib" => 1024 * 1024,
        "gib" => 1024 * 1024 * 1024,
        "tib" => 1024_u64.pow(4),
        "kb" => 1000,
        "mb" => 1000 * 1000,
        "gb" => 1000 * 1000 * 1000,
        "tb" => 1000_u64.pow(4),
        _ => return Err("invalid unit. Use B, KiB, MiB, GiB, TiB, KB, MB, GB, or TB".into()),
    };
    number
        .checked_mul(multiplier)
        .filter(|&bytes| bytes > 0 && bytes <= i64::MAX as u64)
        .ok_or_else(|| "size must be between 1 and i64::MAX bytes".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_units_and_overflow() {
        assert_eq!(parse_size("4KiB").unwrap(), 4096);
        assert_eq!(parse_size("1MB").unwrap(), 1_000_000);
        assert_eq!(parse_size(" 2 GiB ").unwrap(), 2 * 1024_u64.pow(3));
        for invalid in ["0", "-1", "1.5GiB", "1wat", "18446744073709551615TiB", ""] {
            assert!(parse_size(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn integrity_requires_an_explicit_limit_and_raw_writes_are_unavailable() {
        assert!(Cli::try_parse_from(["dswk", "integrity", "/tmp"]).is_err());
        assert!(Cli::try_parse_from(["dswk", "--danger-zero-drive"]).is_err());
        assert!(
            Cli::try_parse_from([
                "dswk",
                "bench-mount",
                "/dev/example",
                "--filesystem",
                "ext4",
                "--iterations",
                "0"
            ])
            .is_err()
        );
    }
}
