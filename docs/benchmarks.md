# Benchmarks

| Command | Target | What it measures |
| --- | --- | --- |
| `bench-io` | Directory on a mounted volume | Read and write throughput, IOPS, and latency in one temporary file |
| `bench-small-files` | Directory on a mounted volume | Write speed for each file in a sequence |
| `integrity` | Directory on a mounted volume | Whether the written data can be read back correctly |
| `bench-mount` | Unmounted partition | Read-only mount and unmount times |

Use `dswk list` to identify the target. For the first three commands, choose an existing writable directory on a filesystem that supports direct I/O (`O_DIRECT`). Keep at least 16 MiB free in addition to the bytes the test writes. In the examples, replace `/media/user/USB` with the volume's mount point and `/dev/sdX1` with the partition you identified.

## Single-file read and write performance

```sh
./target/release/dswk bench-io /media/user/USB --size 256MiB
./target/release/dswk bench-io /media/user/USB --size 256MiB --pattern random
```

Sequential access uses 1 MiB blocks by default. Random access uses 4 KiB blocks by default and can revisit the same offsets. The random test fills and syncs the file before timing the random writes and reads. You can override the block size with `--block-size`. Use an aligned block size from 4 KiB to 8 MiB and a total size that is a multiple of the block size.

- `megabytes_per_second` reports throughput in decimal MB/s (1 MB = 1,000,000 bytes).
- `iops` is the number of block operations per second. Both write throughput and write IOPS include the final data sync.
- `average_latency_us` is the average time spent in each read or write call, in microseconds. It excludes the final sync, which is recorded separately as `sync_seconds`.
- `wall_seconds` is the elapsed time for each measured phase, including time spent generating data and updating progress.

Compare runs with the same pattern, size, block size, and seed. Treat each metric as an average over the measured phase.

## Small-file write performance

```sh
./target/release/dswk bench-small-files /media/user/USB --file-size 64KiB --files 1024
```

The defaults are 1,024 files of 64 KiB each, for a total of 64 MiB. Each sample covers creating, writing, syncing, and closing one file. The timer starts after data generation, and the files stay on the volume until the sequence finishes. To calculate the space needed, multiply `--file-size` by `--files` and add 16 MiB.

Open `small-files.svg` in the run folder. The horizontal axis shows file write order and the vertical axis shows MB/s. An isolated dip shows a slower file write. A stretch of lower values shows that writes slowed during that part of the run. Check the `samples` array in `report.json` for the exact values, including the time since the write sequence began (`elapsed_seconds`) and the duration of each write sample (`duration_seconds`). In a batch run, the samples are in `small-files.json`.

## Data integrity

```sh
./target/release/dswk integrity /media/user/USB --size 2GiB
```

Pass an explicit `--size` in multiples of 1 MiB. The test writes deterministic data, syncs the file, and compares the bytes it reads back against the expected values. If you suspect a defect or counterfeit capacity, back up important data before running the test.

The report records `verified`, the number of mismatched blocks, and the byte offset of the first mismatch when present. A successful result covers only the tested bytes. A completed run that finds mismatched data saves its report and exits with status `2`.

## Mount and unmount times

```sh
sudo ./target/release/dswk bench-mount /dev/sdX1 --filesystem ext4 --iterations 5
```

Use an unmounted partition and specify its filesystem. Supported filesystems are `ext4`, `vfat`, `exfat`, `btrfs`, and `xfs`. The command requires `CAP_SYS_ADMIN` and defaults to five cycles. It times the read-only mount and unmount system calls. The report records each measurement in nanoseconds and the averages in microseconds.

## Find reports

Each completed individual test saves `report.json` in the first available `./results/testN` folder, starting at `test1`. The path is relative to the directory where you run the command. To choose a different location, pass `--output` with an existing writable directory. The tool creates a dedicated run folder inside it. Use `--json` to also emit JSON on stdout.

See [Batch and USB diagnostics](batch.md) for reports from the full suite and [Troubleshooting](troubleshooting.md) for common errors.
