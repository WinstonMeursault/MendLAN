//! Operator-selected JSON Lines. Never save owner prompts, commands or message pages.
use super::*;
use std::{
    fs::{File, OpenOptions},
    path::Path,
};

#[derive(Debug)]
pub(super) struct Save {
    file: File,
    session: String,
}

pub(super) fn create(path: &Path) -> io::Result<Save> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    let session = format!("{:032x}", u128::from_be_bytes(bytes));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    Ok(Save {
        file: options.open(path)?,
        session,
    })
}

// Reject an entire result rather than save an incomplete or mixed record.
pub(crate) fn sensitive(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.iter().any(|(key, value)| {
            matches!(
                key.to_ascii_lowercase().as_str(),
                "message"
                    | "eventmessage"
                    | "stdout"
                    | "stderr"
                    | "command"
                    | "line"
                    | "path"
                    | "username"
                    | "hostname"
                    | "serial"
                    | "serial_number"
                    | "serialnumber"
                    | "password"
                    | "token"
            ) || sensitive(value)
        }),
        Value::Array(rows) => rows.iter().any(sensitive),
        _ => false,
    }
}

pub(super) fn append(save: &mut Save, event: &Value, focus: Option<&str>) -> io::Result<()> {
    let Some(kind) = event["kind"].as_str() else {
        return Ok(());
    };
    let Some(id) = event["id"].as_u64() else {
        return Ok(());
    };
    let result = &event["result"];
    let state = &event["event"];
    let failed = state == "failed" || state == "cancelled";
    if !failed && (state != "completed" || !result.is_object()) {
        return Ok(());
    }
    let allowed = match kind {
        "monitor" => diagnostics::monitor::checked(result).is_ok(),
        "logs" => result["query"]["messages"] == false && result["events"].is_array(),
        "diagnose" => result["findings"].is_array() && result.get("events").is_none(),
        other => Topic::from_str(other, false).is_ok() && result["topic"] == other,
    };
    let allowed = allowed
        || (failed
            && (matches!(kind, "logs" | "diagnose" | "monitor")
                || Topic::from_str(kind, false).is_ok()));
    if allowed && sensitive(result) {
        eprintln!("Skipped diagnostic task {id}: unexpected sensitive fields.");
        return Ok(());
    }
    if allowed {
        use time::{OffsetDateTime, format_description::well_known::Rfc3339};
        let recorded = OffsetDateTime::now_utc()
            .format(&Rfc3339)
            .map_err(io::Error::other)?;
        let mut row = json!({"session":save.session,"recorded_utc":recorded,"event":state,"id":id,"kind":kind,"result":result});
        if let Some(name) = focus {
            row["focus"] = json!(name);
        }
        if failed {
            row["result"] = Value::Null;
            row["reason"] = json!(match event["reason"].as_str() {
                Some(
                    s @ ("timeout" | "access_denied" | "unsupported" | "component_missing"
                    | "invalid_data" | "result_too_large" | "worker_failed"),
                ) => s,
                _ if state == "cancelled" => "cancelled",
                _ => "collection_failed",
            });
        }
        writeln!(save.file, "{row}")?;
        save.file.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_mixed_sensitive_fields_even_inside_an_allowed_result() {
        for (kind, result) in [
            (
                "logs",
                json!({"query":{"messages":false},"events":[{"extra":{"message":"private"}}]}),
            ),
            (
                "diagnose",
                json!({"findings":[],"details":[{"stdout":"private"}]}),
            ),
            (
                "hardware",
                json!({"topic":"hardware","drivers":[{"serial_number":"private"}]}),
            ),
        ] {
            let mut output = Save {
                file: tempfile::tempfile().unwrap(),
                session: String::new(),
            };
            append(
                &mut output,
                &json!({"event":"completed","kind":kind,"id":1,"result":result}),
                None,
            )
            .unwrap();
            assert_eq!(output.file.metadata().unwrap().len(), 0, "{kind}");
        }
    }
    #[test]
    fn export_is_opt_in_and_excludes_sensitive_results() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("case.jsonl");
        let mut file = create(&path).unwrap();
        assert_eq!(
            create(&path).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        let mut event = json!({"event":"completed","kind":"logs","id":1,"result":{"query":{"messages":false},"events":[]}});
        append(&mut file, &event, None).unwrap();
        event["result"]["events"] = json!([{"message":"private"}]);
        append(&mut file, &event, None).unwrap();
        for kind in ["command", "log_messages", "unknown", "diagnose"] {
            event["kind"] = json!(kind);
            append(&mut file, &event, None).unwrap();
        }
        let rows = std::fs::read_to_string(path).unwrap();
        assert_eq!(rows.lines().count(), 1);
        assert!(!rows.contains("private"));
    }
}
