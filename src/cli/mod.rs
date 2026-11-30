use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;

#[derive(Debug, Parser)]
#[command(
    name = "dswk",
    version,
    about = "Diagnóstico e testes de armazenamento Linux"
)]
pub struct Cli {
    /// Emite um relatório JSON em stdout; desativa barras de progresso.
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Executa a batelada completa em uma partição USB desmontada.
    Batch {
        device: PathBuf,
        #[arg(long)]
        filesystem: String,
        /// Diretório existente onde criar a pasta exclusiva da execução.
        #[arg(long, default_value = ".")]
        output: PathBuf,
        #[command(flatten)]
        level: BatchLevel,
    },
    /// Consulta páginas VPD e opcodes anunciados pelo dispositivo.
    ScsiScan { device: PathBuf },
    /// Captura transferências USB do dispositivo em PCAPNG com timestamps.
    ScsiCapture {
        device: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u32).range(1..))]
        seconds: u32,
    },
    /// Lista os dispositivos de bloco e suas partições, sem escrever na mídia.
    List,
    /// Mostra os metadados de um dispositivo ou partição.
    Info { device: PathBuf },
    /// Mede escrita e leitura com O_DIRECT em um arquivo temporário.
    BenchIo {
        /// Diretório existente no sistema de arquivos a testar.
        directory: PathBuf,
        #[arg(long, default_value = "256MiB", value_parser = parse_size)]
        size: u64,
        #[arg(long, value_enum, default_value = "sequential")]
        pattern: Pattern,
        /// Padrão: 1MiB sequencial, 4KiB aleatório; máximo: 8MiB.
        #[arg(long, value_parser = parse_size)]
        block_size: Option<u64>,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },
    /// Escreve e verifica dados determinísticos em um arquivo temporário.
    Integrity {
        directory: PathBuf,
        /// Quantidade explícita a verificar, múltipla de 1MiB (ex.: 2GiB).
        #[arg(long, value_parser = parse_size)]
        size: u64,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },
    /// Mede syscalls de montagem somente leitura e desmontagem (CAP_SYS_ADMIN).
    BenchMount {
        device: PathBuf,
        /// Tipos suportados: ext4, vfat, exfat, btrfs e xfs.
        #[arg(long)]
        filesystem: String,
        #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..=1000))]
        iterations: u32,
    },
}

#[derive(Debug, clap::Args)]
#[group(required = true, multiple = false)]
pub struct BatchLevel {
    #[arg(long)]
    pub low: bool,
    #[arg(long)]
    pub medium: bool,
    #[arg(long)]
    pub high: bool,
}

#[derive(Debug, Clone, Copy, Serialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum Pattern {
    Sequential,
    Random,
}

impl Pattern {
    pub fn default_block_size(self) -> u64 {
        match self {
            Self::Sequential => 1024 * 1024,
            Self::Random => 4096,
        }
    }
}

pub fn parse_size(input: &str) -> Result<u64, String> {
    let value = input.trim();
    let split = value
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(value.len());
    let number = value[..split].parse::<u64>().map_err(|_| {
        "use um inteiro positivo e uma unidade: 4096, 4KiB, 256MiB, 2GiB".to_owned()
    })?;
    let unit = value[split..].trim().to_ascii_lowercase();
    let multiplier = match unit.as_str() {
        "" | "b" => 1,
        "kib" => 1024,
        "mib" => 1024 * 1024,
        "gib" => 1024 * 1024 * 1024,
        "tib" => 1024_u64.pow(4),
        "kb" => 1000,
        "mb" => 1000 * 1000,
        "gb" => 1000 * 1000 * 1000,
        "tb" => 1000_u64.pow(4),
        _ => return Err("unidade inválida; use B, KiB, MiB, GiB, TiB, KB, MB, GB ou TB".into()),
    };
    number
        .checked_mul(multiplier)
        .filter(|&bytes| bytes > 0 && bytes <= i64::MAX as u64)
        .ok_or_else(|| "tamanho deve estar entre 1 e i64::MAX bytes".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_units_and_overflow() {
        assert_eq!(parse_size("4KiB").unwrap(), 4096);
        assert_eq!(parse_size("1MB").unwrap(), 1_000_000);
        assert_eq!(parse_size(" 2 GiB ").unwrap(), 2 * 1024_u64.pow(3));
        for invalid in ["0", "-1", "1.5GiB", "1wat", "18446744073709551615TiB", ""] {
            assert!(parse_size(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn integrity_requires_an_explicit_limit_and_raw_writes_are_unavailable() {
        assert!(Cli::try_parse_from(["dswk", "integrity", "/tmp"]).is_err());
        assert!(Cli::try_parse_from(["dswk", "--danger-zero-drive"]).is_err());
        assert!(
            Cli::try_parse_from([
                "dswk",
                "bench-mount",
                "/dev/example",
                "--filesystem",
                "ext4",
                "--iterations",
                "0"
            ])
            .is_err()
        );
    }
}
