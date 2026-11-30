# dswk

A Linux command-line tool for identifying disks and partitions, measuring read and write performance, checking written data, and diagnosing USB devices.

## Installation

With stable Rust and Cargo installed, run these commands from the project directory. On Debian or Ubuntu, the first command installs the build dependencies.

```sh
sudo apt-get install build-essential pkg-config libudev-dev
cargo build --release --locked
./target/release/dswk --help
```

The examples below use the executable built in this directory. To see a command's options, run `./target/release/dswk <command> --help`.

## Identify a device

Start with `list`. Check the model, size, and mount point to choose a destination. In the examples, replace `/dev/sdX` with the disk, `/dev/sdX1` with a partition, and `/media/user/USB` with the mounted volume's directory.

```sh
./target/release/dswk list
./target/release/dswk info /dev/sdX
```

These commands only read information. To redirect a command's JSON output, add `--json`, as in `./target/release/dswk list --json > devices.json`.

## Report locations

Individual tests and batch runs save results in `./results/test1`, `./results/test2`, and so on, relative to the command's working directory. Each run uses the first available number. To choose another location, pass `--output` with an existing directory where the tool can create a dedicated run folder. Individual tests save `report.json` and also print their results in the terminal. The `--json` option keeps terminal output in JSON.

## Measure performance and check integrity

Choose an existing directory on the mounted volume with write access and support for direct I/O (`O_DIRECT`). The tests create temporary files and require the requested amount of free space, plus a 16 MiB reserve.

```sh
./target/release/dswk bench-io /media/user/USB --size 256MiB
./target/release/dswk bench-io /media/user/USB --size 256MiB --pattern random
./target/release/dswk integrity /media/user/USB --size 2GiB
```

`bench-io` measures read and write speeds in MB/s, operations per second (IOPS), and average latency. The first example uses sequential access and the second uses random access.

```sh
./target/release/dswk bench-small-files /media/user/USB --file-size 64KiB --files 1024
```

`bench-small-files` writes distinct files one at a time using `O_DIRECT`. Each sample measures file creation, writing, synchronization, and closing. Temporary files remain on the volume until the sequence finishes. Reserve enough space for all files plus 16 MiB. The report records elapsed time and the speed of each file in MB/s. Open `small-files.svg` in the run folder to see how speed changes with write order.

`integrity` writes and reads back the amount specified by `--size`, in multiples of 1 MiB. The result covers only the tested bytes. If you suspect a defect or counterfeit capacity, back up important data before writing to the media.

## Measure mount time

Use an unmounted partition and specify its filesystem. The test requires `CAP_SYS_ADMIN` and measures read-only mount and unmount cycles. Supported filesystems are `ext4`, `vfat`, `exfat`, `btrfs`, and `xfs`.

```sh
sudo ./target/release/dswk bench-mount /dev/sdX1 --filesystem ext4 --iterations 5
```

## Diagnose a USB device

`scsi-scan` uses `sg3-utils` to query Vital Product Data (VPD) pages and the SCSI commands advertised by the device. `scsi-capture` uses `dumpcap` (Wireshark) and requires access to the `usbmon` interface. If the module needs to be loaded, the tool uses `modprobe` (from the `kmod` package).

To record queries, start a capture in one terminal. Use `--output` to choose a new filename. Without this option, the capture is saved to `./results/testN/scsi.pcapng`.

```sh
sudo ./target/release/dswk scsi-capture /dev/sdX --seconds 120 --output session.pcapng
```

While the capture is running, query the device inventory in another terminal.

```sh
sudo ./target/release/dswk scsi-scan /dev/sdX --json > inventory.json
```

Open the `.pcapng` file in Wireshark. The capture may include volume data. Stop the capture before reconnecting the device, since its USB address may change.

## Run all tests on a USB partition

`batch` combines USB capture, SCSI inventory, mount, performance, and integrity tests. Use an unmounted USB partition intended for testing. After the read-only mount cycles, the tool mounts the partition read-write for tests using temporary files.

```sh
sudo ./target/release/dswk batch /dev/sdX1 --filesystem ext4 --low
```

| Profile | Mount and unmount cycles | Data per test | 64 KiB files in the write test |
| --- | ---: | ---: | ---: |
| `--low` | 3 | 8 MiB | 128 |
| `--medium` | 10 | 64 MiB | 1,024 |
| `--high` | 30 | 256 MiB | 4,096 |

Run the command from a directory outside the tested partition. If you use `--output`, choose an existing directory outside that partition. The run folder contains JSON reports, the capture, and charts. See `summary.json` for results or to identify a failed stage. The small-file write test produces `small-files.json` and `small-files.svg`.
