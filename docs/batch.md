# Batch and USB diagnostics

Use `batch` to collect USB traffic, query the SCSI inventory, and run mount, performance, and integrity tests on one USB partition.

## Prepare the partition

1. Run `./target/release/dswk list` and identify the USB disk by its model and size. Note the partition path (for example, `/dev/sdb1`), its filesystem, and any existing mount point. The batch supports `ext4`, `vfat`, `exfat`, `btrfs`, and `xfs`.
2. Unmount the test partition before starting and leave it unmounted in other applications during the run. The mount checks reject a partition already mounted in the current namespace or held by RAID, LVM, device mapper, or block-device swap.
3. Run from a directory outside the test partition. If you pass `--output`, choose an existing writable directory outside the partition with room for the capture and reports.
4. Confirm that the host provides `sg_vpd` and `sg_opcodes` from `sg3-utils`, plus `dumpcap` from Wireshark. USB capture needs access to `usbmon`. If the bus node is missing, the tool invokes `modprobe` from `kmod`. The mount tests require `CAP_SYS_ADMIN`.

The read-only cycles use a private mount namespace. The suite then mounts the partition read-write to run the file tests using temporary files. The filesystem must support direct I/O. Reserve at least the selected profile's data size plus 16 MiB of free space on the partition.

## Use a temporary partition

Pass the whole USB disk to request a temporary partition, for example:

```sh
sudo ./target/release/dswk batch /dev/sdX --filesystem ext4 --low
```

This requires an idle disk with all partitions unmounted, an existing GPT or DOS/MBR table, and the tools `sfdisk` and `mkfs.<filesystem>`. GPT also uses `sgdisk`. MBR requires a free primary slot and a table without extended or protective partitions. The batch checks for a contiguous unallocated extent before prompting. It reserves 64 MiB for low, 128 MiB for medium, and 512 MiB for high, with a 512 MiB minimum for XFS and Btrfs. Space inside existing filesystems does not count. Only an explicit `yes` authorizes creation and formatting.

The batch prints the temporary PARTUUID and attempts to remove that partition after success or failure. If the process is killed, power is lost, or cleanup fails, inspect the partition table and match the printed PARTUUID, start sector, and length before removing any leftover partition.

## Choose a profile

Pass exactly one profile flag. Replace `/dev/sdX1` and `ext4` with the partition and filesystem you identified.

```sh
sudo ./target/release/dswk batch /dev/sdX1 --filesystem ext4 --low
```

| Profile | Read-only mount cycles | Data per file test | Files of 64 KiB in the small-file test |
| --- | ---: | ---: | ---: |
| `--low` | 3 | 8 MiB | 128 |
| `--medium` | 10 | 64 MiB | 1,024 |
| `--high` | 30 | 256 MiB | 4,096 |

## Follow the run

In an interactive terminal, the batch shows the current operation and a count of finished stages. During file tests and mount cycles, a second line shows the percentage of the current operation, advancing with the bytes processed, files written, or cycles completed. Completed stages stay on screen with ✓ for success or ✗ for failure. If the batch stops early, it reports how many stages were skipped. Use `--json` to suppress progress output.

1. The batch starts `dumpcap`, saves the block device inventory and target metadata, then queries the USB device's SCSI VPD pages and supported opcodes.
2. It times the selected number of read-only mount and unmount cycles.
3. On one separate read-write mount, it runs sequential writes and reads, random writes and reads, the small-file write test, and integrity verification, in that order. In the random test, the file is filled and synced before the timed operations.
4. It unmounts the partition, finalizes the capture, and writes the summary and timing charts.

The batch checks the capture process between the file tests. It saves each file test's results as the test finishes, so an error later in the sequence can leave usable earlier reports. See the execution walkthrough for where the read-write mount calls into the file tests. [Trace a low profile batch run](architecture.md#trace-a-low-profile-batch-run)

## Read the results

The default output is the first available `./results/testN` folder in the working directory, starting at `test1`. Passing `--output` creates a dedicated `dswk-batch-*` folder inside the directory you specify. With `--json`, read the run directory from `result.directory` on stdout.

| File | Contents |
| --- | --- |
| `summary.json` | Profile, target partition, stage timings, and any recorded error |
| `timings.svg` | Elapsed time for the recorded stages, in seconds |
| `mounts.json`, `mounts.svg` | Read-only mount and unmount timings by cycle. JSON samples use nanoseconds, and the chart uses milliseconds. |
| `sequential.json`, `random.json` | Single-file I/O measurements by access pattern |
| `small-files.json`, `small-files.svg` | Per-file write speeds and the chart in write order |
| `integrity.json` | Verification result and mismatch counts |
| `list.json`, `info.json`, `vpd.json` | Block device inventory, target metadata, and SCSI query results |
| `scsi.pcapng`, `dumpcap.log` | USB capture and capture diagnostics |

Start with `summary.json`. Read `error` for the failure that determined the batch outcome and `vpd_error` for any recorded VPD validation error. If the batch reports a failure, check which stage reports exist before comparing the run with a completed one. Mount and unmount timings cover the read-only cycles. The full batch duration covers the run up to summary generation. For metric definitions, see the benchmark guide. [Benchmarks](benchmarks.md)

## Capture SCSI queries separately

Start a capture in one terminal. Replace `/dev/sdX` with the USB disk from `dswk list`.

```sh
sudo ./target/release/dswk scsi-capture /dev/sdX --seconds 120 --output session.pcapng
```

Use a new filename with `--output`. If you omit it, the capture goes to `./results/testN/scsi.pcapng`. While the capture runs, query the device from another terminal.

```sh
sudo ./target/release/dswk scsi-scan /dev/sdX --json > inventory.json
```

The scan queries Vital Product Data (VPD) page `0x00` first. This page lists the device's advertised pages. The scan queries the remaining unique pages and separately requests the supported SCSI opcodes. In the report, `vpd_directory` is the page `0x00` query, `pages` contains pairs of page number and query result, and `reported_opcodes` is the opcode query. Each query records its child process `exit_code`, `response`, and `diagnostic` text. VPD response bytes are stored as hexadecimal strings.

Open the `.pcapng` file in Wireshark. Both capture modes select the USB bus and device address at startup. Stop the capture before reconnecting the device, since that address can change. Batch capture limits each packet to 256 bytes. Standalone capture requests full packets. Either capture can include volume data.
