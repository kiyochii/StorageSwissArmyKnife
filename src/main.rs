//! Entry point: parse arguments, run the command, present the result.
//!
//! Exit codes:
//! - `0`: the command ran and the device passed.
//! - `1`: the command could not run (bad arguments, I/O error, interrupted...).
//! - `2`: the command ran but the device failed (see `Report::passed`).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Result;
use clap::Parser;
use dswk::cli::{Cli, Command};
use dswk::output;
use dswk::report::Report;
use dswk::ui::{self, while_working};

fn main() -> ExitCode {
    let cli = Cli::parse();
    match execute(&cli) {
        Ok((report, saved)) => {
            if let Err(error) = present(&cli, &report, saved.as_deref()) {
                eprintln!("failed to write report: {error:#}");
                return ExitCode::FAILURE;
            }
            if report.passed() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
        Err(error) => {
            // With --json, errors go to stdout too, so scripts only read one stream.
            if cli.json {
                let _ = output::json::error(std::io::stdout().lock(), &format!("{error:#}"));
            } else {
                eprintln!("error: {error:#}");
            }
            ExitCode::FAILURE
        }
    }
}

/// Print the report to stdout as JSON or as human-readable text.
fn present(cli: &Cli, report: &Report, saved: Option<&Path>) -> Result<()> {
    let stdout = std::io::stdout().lock();
    if cli.json {
        output::json::write(stdout, report)
    } else {
        ui::console::write(stdout, report, saved)
    }
}

/// Run the selected command. Returns its report and, for test commands, the
/// directory where the report files were saved.
fn execute(cli: &Cli) -> Result<(Report, Option<PathBuf>)> {
    dswk::install_signal_handler()?;
    // `--json` implies quiet: no progress bars on stderr.
    let quiet = cli.json;
    let report = match &cli.command {
        Command::Batch {
            device,
            filesystem,
            reports,
            level,
        } => Report::Batch(dswk::batch::run_with_progress(
            device,
            filesystem,
            reports.output.as_deref(),
            level,
            quiet,
        )?),
        Command::ScsiScan { device } => {
            Report::ScsiScan(while_working("Querying SCSI inventory", quiet, || {
                dswk::scsi::scan(device)
            })?)
        }
        Command::ScsiCapture {
            device,
            output,
            seconds,
        } => {
            let path = match output {
                Some(path) => path.clone(),
                None => output::create_test_directory(None, "dswk-test-")?.join("scsi.pcapng"),
            };
            while_working("Capturing USB traffic", quiet, || {
                dswk::scsi::capture(device, &path, *seconds)
            })?;
            Report::ScsiCapture(path)
        }
        Command::List => Report::List(while_working(
            "Listing block devices",
            quiet,
            dswk::metadata::reader::list,
        )?),
        Command::Info { device } => Report::Info(Box::new(while_working(
            "Reading device information",
            quiet,
            || dswk::metadata::reader::info(device),
        )?)),
        Command::BenchIo {
            directory,
            size,
            pattern,
            block_size,
            seed,
            ..
        } => Report::BenchIo(dswk::benchmark::io::run(
            directory,
            *size,
            block_size.unwrap_or_else(|| pattern.default_block_size()),
            *pattern,
            *seed,
            quiet,
        )?),
        Command::BenchSmallFiles {
            directory,
            file_size,
            files,
            seed,
            ..
        } => Report::BenchSmallFiles(dswk::benchmark::small_files::run(
            directory, *file_size, *files, *seed, quiet,
        )?),
        Command::Integrity {
            directory,
            size,
            seed,
            ..
        } => Report::Integrity(dswk::integrity::checker::run(
            directory, *size, *seed, quiet,
        )?),
        Command::BenchMount {
            device,
            filesystem,
            iterations,
            ..
        } => Report::BenchMount(dswk::benchmark::mount::run(
            device,
            filesystem,
            *iterations,
            quiet,
        )?),
    };

    // Test commands keep their results on disk. Batch saves its own files as
    // it goes; the remaining commands only print their result.
    let saved = match &cli.command {
        Command::BenchIo { reports, .. }
        | Command::BenchSmallFiles { reports, .. }
        | Command::Integrity { reports, .. }
        | Command::BenchMount { reports, .. } => {
            Some(while_working("Saving reports", quiet, || {
                output::save_test(&report, reports.output.as_deref())
            })?)
        }
        _ => None,
    };
    Ok((report, saved))
}
