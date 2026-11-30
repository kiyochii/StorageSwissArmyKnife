# Benchmarks

| Command | Target | What it measures |
| --- | --- | --- |
| `bench-io` | Directory on a mounted volume | Read and write throughput, IOPS, and latency in one temporary file |
| `bench-small-files` | Directory on a mounted volume | Write speed for each file in a sequence |
| `integrity` | Directory on a mounted volume | Whether the written data can be read back correctly |
| `bench-mount` | Unmounted partition | Read-only mount and unmount times |

## Prepare a test

Use `dswk list` to identify the target. In the examples, replace `/media/user/USB` with a directory on the mounted volume and `/dev/sdX1` with the partition you identified. Check the model, size, and mount point before running a write test.

For the file tests, choose an existing writable directory on a disk filesystem that supports direct I/O (`O_DIRECT`). Keep at least 16 MiB free in addition to the test data. `bench-io` and `integrity` use a temporary file that the filesystem releases when its last open descriptor closes. `bench-small-files` uses named files in a temporary directory and removes them at the end of the run.

The file tests request direct I/O to avoid the Linux page cache for data transfers. Results can still reflect device caches, filesystem work, and activity elsewhere on the system. When comparing devices, record the filesystem, connection, test settings, and other workloads active during the run.

## Single-file read and write performance

```sh
./target/release/dswk bench-io /media/user/USB --size 256MiB
./target/release/dswk bench-io /media/user/USB --size 256MiB --pattern random
```

The test writes the file, syncs its data once, and then reads it. It issues one operation at a time. Sequential access walks the file in order using 1 MiB blocks by default. Random access uses 4 KiB blocks by default and samples offsets with replacement, so some offsets may repeat. It fills and syncs the file before the measured phases so they operate on allocated blocks. The report records the extra writes separately as `preparation_bytes`. The measured random read and write phases use the same offset sequence for a given seed and geometry.

Use `--block-size` to choose an aligned size between 4 KiB and 8 MiB. The total size must be a multiple of the block size. Both examples above use the same data size but different block sizes. To compare access patterns at a fixed block size, add `--block-size 4KiB` to both commands if the device accepts that alignment.

The JSON report has separate `write` and `read` records. The formulas use `bytes` and `operations` from the corresponding phase.

| Field | Meaning |
| --- | --- |
| `io_seconds` | Total time spent in the block transfer calls |
| `sync_seconds` | Time spent syncing after the measured writes. The read phase reports zero. |
| `megabytes_per_second` | `bytes / 1,000,000 / (io_seconds + sync_seconds)`, in decimal MB/s |
| `iops` | `operations / (io_seconds + sync_seconds)` |
| `average_latency_us` | `io_seconds × 1,000,000 / operations`, in microseconds |
| `wall_seconds` | Elapsed time for the whole phase, including data generation, offset selection, progress updates, and any final sync |

For a like-for-like comparison across runs, use the same pattern, size, block size, and seed. Throughput and IOPS describe the whole phase. Use the per-file benchmark to see how write speeds change as a sequence progresses.

## Small-file write performance

```sh
./target/release/dswk bench-small-files /media/user/USB --file-size 64KiB --files 1024
```

The defaults are 1,024 files of 64 KiB each, for a total of 64 MiB. Each sample covers creating, writing, syncing, and closing one file. The timer starts after data generation, and the files stay on the volume until the sequence finishes. To calculate the space needed, multiply `--file-size` by `--files` and add 16 MiB. The workload performs one write and one data sync per file, so filesystem operations and sync time contribute to each speed measurement.

Open `small-files.svg` in the run folder. The horizontal axis shows file write order and the vertical axis shows MB/s. An isolated dip shows a slower file write. A stretch of lower values shows that writes slowed during that part of the run. The chart tracks speed over the sequence. Investigating the cause of a dip requires additional evidence.

Check the `samples` array in `report.json`, or in `small-files.json` after a batch run.

| Field | Meaning |
| --- | --- |
| `file_index` | File position in the sequence, starting at 1 |
| `elapsed_seconds` | Time from the start of the sequence until this file closed |
| `duration_seconds` | Time from starting file creation until the file closed |
| `megabytes_per_second` | `file_size_bytes / 1,000,000 / duration_seconds` |

For example, a 64 KiB file that takes 2 ms produces a sample of 32.768 MB/s. The report's top-level `wall_seconds` includes the full write loop, including data generation and progress updates, and ends before the temporary directory is removed.

## Data integrity

```sh
./target/release/dswk integrity /media/user/USB --size 2GiB
```

Pass an explicit `--size` in multiples of 1 MiB. The test writes deterministic data based on the seed and each byte's position, syncs the file, and reads the file back block by block. It regenerates the expected data for each offset and compares it with the actual bytes. If you suspect a defect or counterfeit capacity, back up important data before running the test.

The report records the tested size, `verified`, and `elapsed_seconds` for writing, syncing, and verifying the file. Each 1 MiB block with one or more wrong bytes contributes one to `mismatched_blocks`. `first_mismatch_offset` is a zero-based byte offset within the test file, or `null` when verification succeeds. A successful result covers the tested file's bytes. A completed run that finds mismatched data saves its report and exits with status `2`.

## Mount and unmount times

```sh
sudo ./target/release/dswk bench-mount /dev/sdX1 --filesystem ext4 --iterations 5
```

Use an unmounted partition and specify its filesystem. Supported filesystems are `ext4`, `vfat`, `exfat`, `btrfs`, and `xfs`. The command requires `CAP_SYS_ADMIN` and defaults to five cycles. Each cycle measures the read-only mount and subsequent unmount system calls in a private mount namespace. Device checks and temporary directory setup happen outside the measured calls. The ext4, XFS, and Btrfs mounts use filesystem-specific options to prevent journal or log replay during timing.

The report records `mount_ns` and `unmount_ns` for each cycle in nanoseconds. `average_mount_us` and `average_unmount_us` are arithmetic means in microseconds. These values describe the system calls after the device is already available. Use individual samples to see how much timing changes from cycle to cycle.

## Find reports

Each completed individual test saves `report.json` in the first available `./results/testN` folder, starting at `test1`. The path is relative to the directory where you run the command. To choose a different location, pass `--output` with an existing writable directory. The tool creates a dedicated run folder inside it. Use `--json` to also emit JSON on stdout.

- Check flags and defaults. [CLI reference](cli.md)
- Find reports from the full suite. [Batch and USB diagnostics](batch.md)
- Resolve issues with storage, permissions, and mount operations. [Troubleshooting](troubleshooting.md)
