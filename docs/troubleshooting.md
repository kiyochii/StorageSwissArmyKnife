# Troubleshooting

Run `./target/release/dswk list` to confirm the device and mount point. File tests take a mounted directory such as `/media/user/USB`. The mount benchmark and batch take a partition path such as `/dev/sdb1`. For a failed batch run, start with `summary.json` in the run folder and consult `dumpcap.log` for capture failures.

## Build and startup

- If the build cannot find `libudev`, make sure its development files and `pkg-config` are installed. Use the installation instructions for the project. [Installation](../README.md#installation)
- If the shell cannot find `./target/release/dswk`, build the release binary from the project directory with `cargo build --release --locked`, or use the binary's full path.
- If the CLI rejects the arguments, run `./target/release/dswk <command> --help`. A batch run requires exactly one of `--low`, `--medium`, or `--high`, plus `--filesystem`.

## File tests

| Symptom | What to check |
| --- | --- |
| The target is rejected or a temporary file cannot be created | Pass a writable directory on the mounted volume to `bench-io`, `bench-small-files`, or `integrity`. Check the directory permissions and whether the volume is mounted read-write. |
| `O_DIRECT` is unavailable or a transfer fails | Check that the target is on a disk filesystem with direct I/O support. If the error mentions alignment, use a block size (`bench-io`) or file size (`bench-small-files`) that is a multiple of 4 KiB and, if specified by the error, the larger device alignment. |
| The test reports insufficient space | Check available space with `df -h /media/user/USB` after substituting the actual test directory. Leave 16 MiB free in addition to `--size` for `bench-io` or `integrity`. For `bench-small-files`, multiply `--file-size` by `--files` before adding the reserve. If a small-file run exhausts file entries, check inode availability with `df -i` on filesystems that report it. |
| The total size is rejected | For `bench-io`, use a total size that is a multiple of the block size. For `integrity`, pass `--size` in multiples of 1 MiB. |
| Integrity verification finds mismatches | Open the JSON report and check `mismatched_blocks` and `first_mismatch_offset`. Back up important data before writing more to the device. |

For command examples and measurement details, see the benchmark guide. [Benchmarks](benchmarks.md)

## Mount tests

- If the command reports missing `CAP_SYS_ADMIN`, run it with `sudo` on a Linux host that provides the capability. Root inside a restricted container may still lack it.
- If the tool cannot create a private mount namespace, check whether the environment permits namespace creation and mount operations. A restricted container can block those operations even when the device is visible.
- If the partition is in use, check its mount point in `dswk list`. The test requires an unmounted partition that is also free of RAID, LVM, device mapper, and swap use.
- If mounting fails, confirm that `--filesystem` matches the partition and that the kernel supports it. Read-only mount timing uses filesystem-specific options to prevent journal or log replay where applicable.
- If unmounting fails, check whether another process is using the mount. The tool attempts to detach the mount during cleanup and reports the temporary directory if it has to keep it.

## USB capture and SCSI queries

- If `dumpcap`, `sg_vpd`, or `sg_opcodes` cannot be launched, check that the required tools are installed and available on the command's `PATH`, including the path used by `sudo` when applicable. [Batch prerequisites](batch.md#prepare-the-partition)
- If a device has no associated USB address, identify a device with USB transport using `dswk list`. The USB commands resolve the address from the device node through sysfs.
- If the tool cannot access `usbmon`, check that the host exposes `/dev/usbmonN` for the device's USB bus and that the running user has access. If loading the module fails, check kernel support and permissions to load modules. The node must be visible inside the environment that runs `dswk`.
- If the capture cannot be created, use a new filename with `scsi-capture --output` and ensure its parent directory is writable. For an interrupted batch capture, inspect `dumpcap.log` when present.
- If a VPD query fails, inspect the entry's `exit_code` and `diagnostic` in `vpd.json` or in the output of `scsi-scan --json`. A standalone scan can return an inventory and exit successfully even when a query entry reports an error. For a batch run, check `vpd_error` in `summary.json` as well.

## Report location and exit status

The default `./results` path is relative to the command's working directory. If creating the run folder fails, check write permissions in that directory or pass an existing writable directory with `--output` for the test or batch command. If you ran the command with `sudo`, the generated files may be owned by root.

| Exit status | Meaning |
| --- | --- |
| `0` | The command completed successfully. |
| `1` | Execution or report output failed. Check the error message. With `--json`, execution errors are reported as `error.message` on stdout. |
| `2` | An integrity test reported mismatches, a batch run recorded a failure, or the CLI rejected the arguments. Check the report or the argument error printed by the CLI. |

For the available flags and JSON output details, see the command reference. [CLI reference](cli.md)
