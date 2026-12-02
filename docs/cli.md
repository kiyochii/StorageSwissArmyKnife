# Command reference

Examples use `dswk` as the executable name. From a local build, use `./target/release/dswk`. Run `dswk --help` for the command list or `dswk <command> --help` for command options. Run `dswk --version` to check the installed version.

The global `--json` flag emits a JSON report on stdout and disables progress bars. It works before or after the subcommand.

## Commands and targets

| Command | Target | Purpose |
| --- | --- | --- |
| `dswk list` | None | List disks, partitions, and mount points. |
| `dswk info <device>` | Block device, such as `/dev/sdb` or `/dev/sdb1` | Show metadata for one disk or partition. |
| `dswk bench-io <directory>` | Writable directory on the mounted volume | Measure sequential or random reads and writes on a temporary file. |
| `dswk bench-small-files <directory>` | Writable directory on the mounted volume | Measure write speed for each file in a sequence. |
| `dswk integrity <directory> --size <size>` | Writable directory on the mounted volume | Write and verify a specified amount of data. |
| `dswk bench-mount <partition> --filesystem <type>` | Unmounted block partition | Time read-only mount and unmount calls. |
| `dswk scsi-scan <device>` | USB block device or USB-backed SCSI generic device | Inspect VPD pages and reported SCSI opcodes. |
| `dswk scsi-capture <device>` | USB block device or USB-backed SCSI generic device | Capture the device's USB traffic in PCAPNG format. |
| `dswk batch <device> --filesystem <type> --low` | Unmounted USB partition or idle USB disk with GPT or MBR | Capture USB traffic while running device queries and storage tests. |

`list`, `info`, and `scsi-scan` use the global `--json` flag for machine-readable output. To save stdout to a file, run `dswk info /dev/sdb1 --json > partition.json` or apply the same redirection to another command.

## File test options

The file tests use temporary files and require direct I/O support. Their input is a directory on the target filesystem. See [Benchmarks](benchmarks.md) for free space requirements and metric definitions.

| Command | Option | Default or requirement |
| --- | --- | --- |
| `bench-io` | `--size <size>` | `256MiB`. Must be a multiple of the block size. |
| `bench-io` | `--pattern <pattern>` | `sequential`. Also accepts `random`. |
| `bench-io` | `--block-size <size>` | `1MiB` for sequential I/O or `4KiB` for random I/O. Must be aligned and between 4 KiB and 8 MiB. |
| `bench-small-files` | `--file-size <size>` | `64KiB`. Must be aligned and between 4 KiB and 8 MiB. |
| `bench-small-files` | `--files <count>` | `1024`. Accepts 1 through 100,000. |
| `integrity` | `--size <size>` | Required. Must be a positive multiple of 1 MiB. |
| All three | `--seed <value>` | `42`. An unsigned 64-bit integer that controls the generated data. It also controls offset selection for random I/O. |
| All three | `--output <directory>` | Optional. See [Report files](#report-files). |

Sizes are positive integers with an optional unit. The CLI accepts bytes with no suffix or with `B`, binary units `KiB`, `MiB`, `GiB`, and `TiB`, and decimal units `KB`, `MB`, `GB`, and `TB`. Unit names are case insensitive. Each command applies its own alignment and size checks after parsing.

## Mount, capture, and batch options

| Command | Option | Default or requirement |
| --- | --- | --- |
| `bench-mount`, `batch` | `--filesystem <type>` | Required. Accepts `ext4`, `vfat`, `exfat`, `btrfs`, or `xfs`. |
| `bench-mount` | `--iterations <count>` | `5`. Accepts 1 through 1,000. |
| `bench-mount`, `batch` | `--output <directory>` | Optional. See [Report files](#report-files). |
| `batch` | `--low`, `--medium`, `--high` | Exactly one is required. Controls the number of read-only mount cycles and the amount of data per file test. |
| `scsi-capture` | `--seconds <duration>` | `60`. Accepts a positive unsigned 32-bit integer. |
| `scsi-capture` | `--output <file>` | Optional. Supply a new file path with an existing writable parent directory. |

For `batch`, replace the `--low` flag in the command table with the desired profile. See [Batch and USB diagnostics](batch.md) for profile sizes, privileges, and external tools.

## Report files

The default result directory is the first available `./results/testN` in the current working directory, starting at `test1`. When `--output` takes a directory, that directory must already exist. The program creates a dedicated subdirectory inside it.

| Command | Default files | Effect of `--output` |
| --- | --- | --- |
| `bench-io`, `bench-mount`, `integrity` | `./results/testN/report.json` | Creates a `dswk-test-*` subdirectory in the specified directory. |
| `bench-small-files` | `./results/testN/report.json` and `small-files.svg` in the same folder | Creates a `dswk-test-*` subdirectory in the specified directory. |
| `batch` | `./results/testN/summary.json` and the artifacts produced by each completed stage | Creates a `dswk-batch-*` subdirectory in the specified directory. |
| `scsi-capture` | `./results/testN/scsi.pcapng` | Writes the capture to the exact file path supplied. |

The `report.json` files use the same format as `--json`. Batch artifacts such as `summary.json` and `sequential.json` contain their own top-level fields. See [Read the results](batch.md#read-the-results) for the full batch file list.

## JSON output and exit status

With `--json`, a completed command emits `schema_version`, `command`, and `result`. The result may be an object, an array for `list`, or a path string for `scsi-capture`. The following example shows a successful capture report.

```json
{
  "schema_version": 1,
  "command": "scsi-capture",
  "result": "session.pcapng"
}
```

For a completed batch run, `result.directory` is the run folder and `result.error` is either `null` or the recorded error. For integrity checks, inspect `result.verified`. For SCSI scans, inspect the individual queries' `exit_code` and `diagnostic` fields. A scan can return a report even when a device query reports a failure.

| Status | Meaning |
| --- | --- |
| `0` | Success. |
| `1` | Execution or report output failed. With `--json`, errors during execution, including errors saving files, use an object with `schema_version` and `error.message`. Failure to write the final report to stdout is reported on stderr. |
| `2` | Argument validation failed, an integrity report found mismatches, or a batch report recorded a failure. Argument errors are printed to stderr. The completed test reports use the normal `result` structure. |
