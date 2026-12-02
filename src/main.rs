use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Result;
use clap::Parser;
use dswk::cli::{Cli, Command};
use dswk::output::{self, Report};

fn main() -> ExitCode {
    let cli = Cli::parse();
    match execute(&cli) {
        Ok((report, saved)) => {
            let output = if cli.json {
                output::json::write(std::io::stdout().lock(), &report)
            } else {
                let mut stdout = std::io::stdout().lock();
                output::console::write(&mut stdout, &report).and_then(|()| {
                    if let Some(directory) = saved {
                        writeln!(stdout, "Results saved to {}", directory.display())?;
                    }
                    Ok(())
                })
            };
            if let Err(error) = output {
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
            if cli.json {
                let _ = output::json::error(std::io::stdout().lock(), &format!("{error:#}"));
            } else {
                eprintln!("error: {error:#}");
            }
            ExitCode::FAILURE
        }
    }
}

fn execute(cli: &Cli) -> Result<(Report, Option<PathBuf>)> {
    dswk::install_signal_handler()?;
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
            cli.json,
        )?),
        Command::ScsiScan { device } => Report::ScsiScan(output::while_working(
            "Querying SCSI inventory",
            cli.json,
            || dswk::scsi::scan(device),
        )?),
        Command::ScsiCapture {
            device,
            output,
            seconds,
        } => {
            let path = match output {
                Some(path) => path.clone(),
                None => output::create_test_directory(None, "dswk-test-")?.join("scsi.pcapng"),
            };
            output::while_working("Capturing USB traffic", cli.json, || {
                dswk::scsi::capture(device, &path, *seconds)
            })?;
            Report::ScsiCapture(path)
        }
        Command::List => Report::List(output::while_working(
            "Listing block devices",
            cli.json,
            dswk::metadata::reader::list,
        )?),
        Command::Info { device } => Report::Info(Box::new(output::while_working(
            "Reading device information",
            cli.json,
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
            cli.json,
        )?),
        Command::BenchSmallFiles {
            directory,
            file_size,
            files,
            seed,
            ..
        } => Report::BenchSmallFiles(dswk::benchmark::small_files::run(
            directory, *file_size, *files, *seed, cli.json,
        )?),
        Command::Integrity {
            directory,
            size,
            seed,
            ..
        } => Report::Integrity(dswk::integrity::checker::run(
            directory, *size, *seed, cli.json,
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
            cli.json,
        )?),
    };
    let saved = match &cli.command {
        Command::BenchIo { reports, .. }
        | Command::BenchSmallFiles { reports, .. }
        | Command::Integrity { reports, .. }
        | Command::BenchMount { reports, .. } => {
            Some(output::while_working("Saving reports", cli.json, || {
                output::save_test(&report, reports.output.as_deref())
            })?)
        }
        _ => None,
    };
    Ok((report, saved))
}
