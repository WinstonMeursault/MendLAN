//! One self-contained JSONL file. No archive extraction or paths supplied by the file.
use super::{case::facts, invalid, utc};
use crate::diagnostics::{
    collect_until,
    inspect::{self, Topic},
};
use clap::ValueEnum;
use serde_json::{Value, json};
use std::{
    io::{self, Write},
    path::{Component, Path},
};
use tempfile::NamedTempFile;
use time::OffsetDateTime;

pub const KINDS: [&str; 9] = [
    "system",
    "hardware",
    "disk",
    "battery",
    "performance",
    "drivers",
    "crash",
    "network",
    "diagnose",
];

pub fn collect(
    cancel: &dyn Fn() -> bool,
    mut progress: impl FnMut(usize, &str),
) -> io::Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    let session = format!("{:032x}", u128::from_be_bytes(bytes));
    let mut output = String::new();
    for (i, kind) in KINDS.iter().enumerate() {
        if cancel() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        progress(i, kind);
        let data = if *kind == "diagnose" {
            collect_until(24, cancel).and_then(|r| r.redacted())
        } else {
            inspect::inspect(Topic::from_str(kind, false).map_err(|_| invalid())?, cancel)
        };
        if cancel() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let mut row = json!({"bundle_version":1,"focus":"basic","session":session,"recorded_utc":utc(OffsetDateTime::now_utc())?,"kind":kind,"id":i+1});
        match data {
            Ok(data) => {
                let mut safe = facts(&data, 0)?;
                safe["platform"] = json!(std::env::consts::OS);
                if *kind != "diagnose" {
                    safe["topic"] = json!(kind)
                }
                row["event"] = json!("completed");
                row["result"] = safe;
            }
            Err(e) => {
                row["event"] = json!("failed");
                row["reason"] = json!(inspect::reason(&e));
                row["result"] = Value::Null;
            }
        }
        let line = row.to_string();
        if line.len() > 65535 {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        output.push_str(&line);
        output.push('\n');
    }
    Ok(output)
}

pub fn run(export: Option<&Path>) -> io::Result<()> {
    let target = if let Some(path) = export {
        if path.file_name().is_none() || path.components().any(|c| c == Component::ParentDir) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if path.try_exists()? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        Some((dir, path))
    } else {
        None
    };
    let preview = collect(&|| false, |i, kind| {
        eprintln!("[{}/{}] {kind}", i + 1, KINDS.len())
    })?;
    if let Some((dir, path)) = target {
        let mut file = NamedTempFile::new_in(dir)?;
        file.write_all(preview.as_bytes())?;
        file.persist_noclobber(path).map_err(|e| e.error)?;
    }
    io::stdout().lock().write_all(preview.as_bytes())
}
