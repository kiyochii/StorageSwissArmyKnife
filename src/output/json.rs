use std::io::Write;

use anyhow::Result;
use serde::Serialize;

use super::Report;

#[derive(Serialize)]
struct Envelope<'a> {
    schema_version: u8,
    #[serde(flatten)]
    report: &'a Report,
}

pub fn write(mut destination: impl Write, report: &Report) -> Result<()> {
    serde_json::to_writer_pretty(
        &mut destination,
        &Envelope {
            schema_version: 1,
            report,
        },
    )?;
    writeln!(destination)?;
    Ok(())
}

pub fn error(mut destination: impl Write, message: &str) -> Result<()> {
    serde_json::to_writer(
        &mut destination,
        &serde_json::json!({
            "schema_version": 1,
            "error": { "message": message }
        }),
    )?;
    writeln!(destination)?;
    Ok(())
}
