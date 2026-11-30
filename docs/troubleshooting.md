# Troubleshooting

Run `./target/release/dswk list` to confirm the device and mount point. For a batch run, start with `summary.json` in the results folder and use `dumpcap.log` if the failure involves USB capture.

## File tests

| Symptom | What to check |
| --- | --- |
| The target is rejected or a temporary file cannot be created | Pass a writable directory on the mounted volume to `bench-io`, `bench-small-files`, or `integrity`. Check the directory permissions and whether the volume is mounted read-write. |
| `O_DIRECT` is unavailable or a transfer fails | Check that the target is on a disk filesystem with direct I/O support. If the error mentions alignment, use a block size (`bench-io`) or file size (`bench-small-files`) that is a multiple of 4 KiB and, if specified by the error, the larger device alignment. |
| The test reports insufficient space | Leave 16 MiB free in addition to `--size` for `bench-io` or `integrity`. For `bench-small-files`, multiply `--file-size` by `--files` before adding the reserve. |
| The total size is rejected | For `bench-io`, use a total size that is a multiple of the block size. For `integrity`, pass `--size` in multiples of 1 MiB. |
| Integrity verification finds mismatches | Open the JSON report and check `mismatched_blocks` and `first_mismatch_offset`. Back up important data before writing more to the device. |

See the [benchmark guide](benchmarks.md) for command examples and measurement details.

## Mount tests

- If the command reports missing `CAP_SYS_ADMIN`, run it with `sudo` on a Linux host that provides the capability. Root inside a restricted container may still lack it.
- If the partition is in use, check its mount point in `dswk list`. The test requires an unmounted partition that is also free of RAID, LVM, device mapper, and swap use.
- If mounting fails, confirm that `--filesystem` matches the partition and that the kernel supports it. Read-only mount timing uses filesystem-specific options to prevent journal or log replay where applicable.

## USB capture and SCSI queries

- If `dumpcap`, `sg_vpd`, or `sg_opcodes` cannot be launched, check that the required tools are installed and available on the command's `PATH`. See [batch prerequisites](batch.md#prepare-the-partition).
- If the tool cannot access `usbmon`, check that the host exposes `/dev/usbmonN` for the device's USB bus and that the running user has access. If loading the module fails, check kernel support and permissions to load modules.
- If the capture cannot be created, use a new filename with `scsi-capture --output` and ensure its parent directory is writable. For an interrupted batch capture, inspect `dumpcap.log` when present.
- If a VPD query fails, inspect the entry's `exit_code` and `diagnostic` in `vpd.json` or in the output of `scsi-scan --json`. For a batch run, check `vpd_error` in `summary.json` as well.

## Report location and exit status

The default `./results` path is relative to the command's working directory. If creating the run folder fails, check write permissions in that directory or pass an existing writable directory with `--output` for the test or batch command.

| Exit status | Meaning |
| --- | --- |
| `0` | The command completed successfully. |
| `1` | Execution or report output failed. Check the error message. With `--json`, execution errors are reported as `error.message` on stdout. |
| `2` | An integrity test reported mismatches, a batch run recorded a failure, or the CLI rejected the arguments. Check the report or the argument error printed by the CLI. |
