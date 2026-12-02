# Architecture and development

`dswk` is a Linux CLI that uses a local Rust library for measurements, device discovery, USB capture, and reporting. The binary parses arguments, delegates work to a command handler, and writes the result to stdout.

## Source map

| Area | Responsibility |
| --- | --- |
| [src/cli/mod.rs](../src/cli/mod.rs) and [src/main.rs](../src/main.rs) | Define commands and arguments, dispatch to their handlers, save standalone test reports, and set the exit status. |
| [src/batch.rs](../src/batch.rs) and [src/batch/temporary.rs](../src/batch/temporary.rs) | Select the batch profile, create a temporary partition on a whole disk, coordinate capture and file tests, and write stage reports and charts. |
| [src/metadata/reader.rs](../src/metadata/reader.rs) | Enumerate block devices with udev, describe disks and partitions, and associate devices with mounts from `/proc/self/mountinfo`. |
| [src/scsi.rs](../src/scsi.rs) | Resolve the USB bus and address, query SCSI data with `sg3-utils`, and manage `dumpcap`. |
| [src/benchmark/mount.rs](../src/benchmark/mount.rs) | Validate the partition, create a private mount namespace, and time the mount and unmount calls. |
| [src/benchmark/io.rs](../src/benchmark/io.rs) and [src/benchmark/small_files.rs](../src/benchmark/small_files.rs) | Measure block I/O in one temporary file or collect a throughput sample for each small file. |
| [src/integrity/checker.rs](../src/integrity/checker.rs) | Write a deterministic pattern and compare the readback block by block. |
| [src/storage.rs](../src/storage.rs) | Check file sizes and free space, allocate aligned buffers, create scratch files, and perform I/O at explicit offsets. |
| [src/report.rs](../src/report.rs) | Define the `Report` data model returned by every command and decide whether a run passed. |
| [src/output/](../src/output) | Write files: create report directories ([directory.rs](../src/output/directory.rs)), serialize JSON ([json.rs](../src/output/json.rs)), and render SVG charts. [svg/](../src/output/svg) holds generic bar and line charts; [charts.rs](../src/output/charts.rs) maps benchmark data onto them. |
| [src/ui/](../src/ui) | Draw on the terminal: progress bars and spinners ([progress.rs](../src/ui/progress.rs)), the batch stage checklist ([checklist.rs](../src/ui/checklist.rs)), and human-readable reports ([console.rs](../src/ui/console.rs)). |
| [src/lib.rs](../src/lib.rs) | Expose library modules and provide the signal handler and cancellation helpers. |

## Trace a low-profile batch run

Consider a run with partition `/dev/sdb1`, filesystem `ext4`, and profile `--low`. The trace assumes that capture starts and each mount succeeds.

1. `main::execute` dispatches to `batch::run`. The profile sets `cycles = 3` and `size = 8 * MIB`. The batch creates its results directory and starts `dumpcap`.
2. Once the capture is ready, `Capture::during` runs the batch closure. The closure saves the device list, partition metadata, and SCSI inventory, then checks that capture is still running.
3. The closure initializes `io_result` to `Ok(())` and calls `mount::with_cycles` with the device, filesystem, three iterations, `quiet = true`, and the optional workload below. The `quiet` flag suppresses the progress bar. Creating and passing the workload closure defers its body until the mount code calls it.

   ```rust
   Some(&mut |path| {
       io_result = exercise_io(path, size, &directory, capture, &mut stages);
       Ok(())
   })
   ```

4. `with_cycles` checks the partition and opens its device descriptor. It creates a private mount namespace and a temporary directory under `/tmp`. Since `workload.is_some()` is true, `mounts = iterations + u32::from(workload.is_some())` evaluates to four.

   | Loop index | `writable = index == iterations` | What happens |
   | --- | --- | --- |
   | 0 | `false` | Mount read-only, unmount, and record the first timing sample. |
   | 1 | `false` | Mount read-only, unmount, and record the second timing sample. |
   | 2 | `false` | Mount read-only, unmount, and record the third timing sample. |
   | 3 | `true` | Mount read-write, call the workload, and unmount. The mount report contains the three read-only samples. |

5. On index 3, the mount code reaches the following line. The first part obtains the closure from `Some`. The second pair of parentheses calls it with the temporary mount path, which becomes `path` in the closure. For example, `path` could be `/tmp/dswk-mount-abc123`. The captured `directory` points to the batch reports folder.

   ```rust
   workload.as_mut().expect("writable cycle has workload")(directory.path())?;
   ```

6. `exercise_io` uses that mount path to run sequential writes and reads, random writes and reads, small-file writes, and integrity verification, in that order. With 8 MiB of data and 64 KiB per small file, it writes 128 small files and generates `small-files.svg` from their samples.
7. The closure assigns the result of `exercise_io` to `io_result` and returns `Ok(())` to `with_cycles`. This lets the mount function perform the regular unmount and return its timing report even when a file test returned an error. Back in `batch::run`, the code saves `mounts.json` before checking `io_result.and(validation)`.
8. `Capture::during` attempts to stop and reap `dumpcap` after the batch closure returns, including when it returns an error. The outer batch code records the result in `summary.json` and renders the timing charts from the samples it has.

`|path| { ... }` is Rust's closure syntax, the equivalent of a lambda here. `&mut` borrows the closure mutably because it can modify captured state such as `io_result` and `stages`. The `FnMut` in the workload type describes that callable interface. In the mount function signature, `mut workload` makes the local `Option` binding mutable so `as_mut()` can borrow its contents. The standalone `bench-mount` command passes `None`, so the loop executes exactly `iterations` read-only cycles.

Follow the trace in the source. [Batch orchestration](../src/batch.rs) · [Mount loop and workload call](../src/benchmark/mount.rs)

## Resource lifetime and errors

- The mount code holds the original device descriptor throughout the run and uses a mount guard to attempt cleanup on early return. If the guard cannot detach the mount, it keeps the temporary directory to avoid running recursive directory cleanup on a mounted volume.
- The single-file I/O and integrity engines use an unnamed or unlinked scratch file, whose storage is released when the last descriptor closes. The small-file engine retains its files in a temporary directory through the write sequence and removes that directory during cleanup.
- The signal handler sets a cancellation flag, which loops check between operations. A cancellation observed inside a loop returns through the ordinary error path and allows its resource guards to clean up.
- Batch results can be partial. The code saves completed stage reports as it goes. A VPD validation failure can be recorded independently of a file-test failure, and a failure to write the final summary or charts can itself cause the command to fail.

## Development checks

Use the stable toolchain and native build dependencies listed in the [README](../README.md). These are the checks in the repository's CI workflow. [CI configuration](../.github/workflows/ci.yml)

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
```

The integration test for direct I/O is ignored by default. To run it, point `DSWK_TEST_DIRECTORY` at a writable directory on a disk filesystem that supports `O_DIRECT`. The example creates test files in a temporary subdirectory of the current working directory.

```sh
DSWK_TEST_DIRECTORY="$PWD" cargo test --locked --test cli -- --ignored
```

The test exercises sequential and random I/O, integrity verification, and small-file writes. It checks report naming, file cleanup, and preservation of an existing file. USB capture and privileged mounting require a suitable host and device to exercise the complete batch path. [CLI integration tests](../tests/cli.rs)
