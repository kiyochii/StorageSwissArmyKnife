use std::process::ExitCode;

use anyhow::Result;
use clap::Parser;
use dswk::cli::{Cli, Command};
use dswk::output::{self, Report};

fn main() -> ExitCode {
    let cli = Cli::parse();
    match execute(&cli) {
        Ok(report) => {
            let output = if cli.json {
                output::json::write(std::io::stdout().lock(), &report)
            } else {
                output::console::write(std::io::stdout().lock(), &report)
            };
            if let Err(error) = output {
                eprintln!("erro ao emitir relatório: {error:#}");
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
                eprintln!("erro: {error:#}");
            }
            ExitCode::FAILURE
        }
    }
}

fn execute(cli: &Cli) -> Result<Report> {
    dswk::install_signal_handler()?;
    Ok(match &cli.command {
        Command::Batch {
            device,
            filesystem,
            output,
            level,
        } => Report::Batch(dswk::batch::run(device, filesystem, output, level)?),
        Command::ScsiScan { device } => Report::ScsiScan(dswk::scsi::scan(device)?),
        Command::ScsiCapture {
            device,
            output,
            seconds,
        } => {
            dswk::scsi::capture(device, output, *seconds)?;
            Report::ScsiCapture(output.clone())
        }
        Command::List => Report::List(dswk::metadata::reader::list()?),
        Command::Info { device } => Report::Info(Box::new(dswk::metadata::reader::info(device)?)),
        Command::BenchIo {
            directory,
            size,
            pattern,
            block_size,
            seed,
        } => Report::BenchIo(dswk::benchmark::io::run(
            directory,
            *size,
            block_size.unwrap_or_else(|| pattern.default_block_size()),
            *pattern,
            *seed,
            cli.json,
        )?),
        Command::Integrity {
            directory,
            size,
            seed,
        } => Report::Integrity(dswk::integrity::checker::run(
            directory, *size, *seed, cli.json,
        )?),
        Command::BenchMount {
            device,
            filesystem,
            iterations,
        } => Report::BenchMount(dswk::benchmark::mount::run(
            device,
            filesystem,
            *iterations,
            cli.json,
        )?),
    })
}
