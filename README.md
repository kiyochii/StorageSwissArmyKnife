# dswk

A Linux command-line tool for identifying disks and partitions, measuring read and write performance, checking written data, and diagnosing USB devices.

## Installation

With stable Rust and Cargo installed, run these commands from the project directory. On Debian or Ubuntu, the first command installs the build dependencies.

```sh
sudo apt-get install build-essential pkg-config libudev-dev
cargo build --release --locked
./target/release/dswk --help
```

The examples use the executable built in this directory. Run `./target/release/dswk <command> --help` to see a command's options.

## Identify a device

Start with `list`. Check the model, size, and mount point, then replace `/dev/sdX` with the disk you identified.

```sh
./target/release/dswk list
./target/release/dswk info /dev/sdX
```

Both commands only read information. To save JSON output, run `./target/release/dswk list --json > devices.json`.

## Documentation

- Look up command arguments, defaults, reports, and exit statuses. [CLI reference](docs/cli.md)
- Run individual tests and interpret throughput, per-file charts, integrity results, and mount timings. [Benchmarks](docs/benchmarks.md)
- Run the full USB test suite, choose a profile, find its reports, and capture SCSI queries. [Batch and USB diagnostics](docs/batch.md)
- Resolve direct I/O, permissions, mount, and capture errors. [Troubleshooting](docs/troubleshooting.md)
- Follow a batch run through the Rust code and find the checks used by CI. [Architecture and development](docs/architecture.md)
