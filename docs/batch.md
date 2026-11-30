# Batch and USB diagnostics

Use `batch` to collect USB traffic, query the SCSI inventory, and run mount, performance, and integrity tests on one USB partition.

## Prepare the partition

1. Use `dswk list` to identify the USB device, its partition, and the filesystem. Unmount the test partition and ensure it stays unmounted until the run starts.
2. Run from a directory outside the test partition. If you pass `--output`, choose an existing writable directory outside the partition.
3. Confirm that the host provides `sg_vpd` and `sg_opcodes` from `sg3-utils`, plus `dumpcap` from Wireshark. USB capture needs access to `usbmon`. The tool uses `modprobe` from `kmod` when it needs to load the module. The mount tests require `CAP_SYS_ADMIN`.

The suite measures read-only mount and unmount cycles. It then mounts the partition read-write to run the file tests using temporary files. Reserve the data size for the selected profile plus 16 MiB of free space on the partition.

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

## Read the results

The default output is the first available `./results/testN` folder in the working directory, starting at `test1`. Passing `--output` creates a dedicated `dswk-batch-*` folder inside the directory you specify.

| File | Contents |
| --- | --- |
| `summary.json` | Profile, target partition, stage timings, and any recorded error |
| `timings.svg` | Elapsed time for the recorded stages |
| `mounts.json`, `mounts.svg` | Read-only mount and unmount timings by cycle |
| `sequential.json`, `random.json` | Single-file I/O measurements by access pattern |
| `small-files.json`, `small-files.svg` | Per-file write speeds and the chart in write order |
| `integrity.json` | Verification result and mismatch counts |
| `list.json`, `info.json`, `vpd.json` | Block device inventory, target metadata, and SCSI query results |
| `scsi.pcapng`, `dumpcap.log` | USB capture and capture diagnostics |

Start with `summary.json`. A run can leave partial results when a stage fails. Read `error` for the failure and `vpd_error` for any recorded VPD validation error. For help interpreting the measurements, see the [benchmark guide](benchmarks.md).

## Capture SCSI queries separately

Start a capture in one terminal. Replace `/dev/sdX` with the USB disk from `dswk list`.

```sh
sudo ./target/release/dswk scsi-capture /dev/sdX --seconds 120 --output session.pcapng
```

Use a new filename with `--output`. If you omit it, the capture goes to `./results/testN/scsi.pcapng`. While the capture runs, query the device from another terminal.

```sh
sudo ./target/release/dswk scsi-scan /dev/sdX --json > inventory.json
```

The scan reports Vital Product Data (VPD) pages and the SCSI opcodes advertised by the device. Open the `.pcapng` file in Wireshark. The capture can include volume data. Stop it before reconnecting the device, since the USB address can change.
