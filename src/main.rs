use std::process::ExitCode;

use anyhow::Result;
use clap::Parser;
use ssak::cli::{Cli, Command};
use ssak::output::{self, Report};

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
    ssak::install_signal_handler()?;
    Ok(match &cli.command {
        Command::List => Report::List(ssak::metadata::reader::list()?),
        Command::Info { device } => Report::Info(Box::new(ssak::metadata::reader::info(device)?)),
        Command::BenchIo {
            directory,
            size,
            pattern,
            block_size,
            seed,
        } => Report::BenchIo(ssak::benchmark::io::run(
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
        } => Report::Integrity(ssak::integrity::checker::run(
            directory, *size, *seed, cli.json,
        )?),
        Command::BenchMount {
            device,
            filesystem,
            iterations,
        } => Report::BenchMount(ssak::benchmark::mount::run(
            device,
            filesystem,
            *iterations,
            cli.json,
        )?),
    })
}
