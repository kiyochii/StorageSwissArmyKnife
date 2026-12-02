//! JSON serialization: the versioned `--json` envelope and plain JSON files.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use anyhow::{Context, Result};
use serde::Serialize;

use crate::report::Report;

/// Version of the `--json` document layout. Bump it on any breaking change to
/// the envelope or to the serialized shape of [`Report`].
pub const SCHEMA_VERSION: u8 = 1;

/// Top-level `--json` document: `{"schema_version": 1, "command": ..., "result": ...}`.
#[derive(Serialize)]
struct Envelope<'a> {
    schema_version: u8,
    // Flattening merges Report's `command`/`result` keys into this object.
    #[serde(flatten)]
    report: &'a Report,
}

/// Write a successful report as pretty-printed JSON followed by a newline.
pub fn write(mut destination: impl Write, report: &Report) -> Result<()> {
    serde_json::to_writer_pretty(
        &mut destination,
        &Envelope {
            schema_version: SCHEMA_VERSION,
            report,
        },
    )?;
    writeln!(destination)?;
    Ok(())
}

/// Write a failure as a single-line JSON object, so scripts can always parse
/// stdout even when the command failed.
pub fn error(mut destination: impl Write, message: &str) -> Result<()> {
    serde_json::to_writer(
        &mut destination,
        &serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "error": { "message": message }
        }),
    )?;
    writeln!(destination)?;
    Ok(())
}

/// Save any serializable value as pretty-printed JSON in a *new* file.
///
/// Uses `create_new`, so an existing file is never overwritten.
pub fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let file =
        File::create_new(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut file = BufWriter::new(file);
    serde_json::to_writer_pretty(&mut file, value)?;
    file.flush()?;
    Ok(())
}
