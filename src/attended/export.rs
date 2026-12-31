//! Operator-selected JSON Lines. Never save owner prompts, commands or message pages.
use super::*;
use std::{
    fs::{File, OpenOptions},
    path::Path,
};

pub(super) fn create(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

// Reject an entire result rather than save an incomplete or mixed record.
fn sensitive(value: &Value) -> bool {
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

pub(super) fn append(out: &mut impl Write, event: &Value) -> io::Result<()> {
    let Some(kind) = event["kind"].as_str() else {
        return Ok(());
    };
    let Some(id) = event["id"].as_u64() else {
        return Ok(());
    };
    let result = &event["result"];
    if event["event"] != "completed" || !result.is_object() {
        return Ok(());
    }
    let allowed = match kind {
        "logs" => result["query"]["messages"] == false && result["events"].is_array(),
        "diagnose" => result["findings"].is_array() && result.get("events").is_none(),
        other => Topic::from_str(other, false).is_ok() && result["topic"] == other,
    };
    if allowed && sensitive(result) {
        eprintln!("Skipped diagnostic task {id}: unexpected sensitive fields.");
        return Ok(());
    }
    if allowed {
        writeln!(out, "{}", json!({"id":id,"kind":kind,"result":result}))?;
        out.flush()?;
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
            let mut output = vec![];
            append(
                &mut output,
                &json!({"event":"completed","kind":kind,"id":1,"result":result}),
            )
            .unwrap();
            assert!(output.is_empty(), "{kind}");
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
        append(&mut file, &event).unwrap();
        event["result"]["events"] = json!([{"message":"private"}]);
        append(&mut file, &event).unwrap();
        for kind in ["command", "log_messages", "unknown", "diagnose"] {
            event["kind"] = json!(kind);
            append(&mut file, &event).unwrap();
        }
        let rows = std::fs::read_to_string(path).unwrap();
        assert_eq!(rows.lines().count(), 1);
        assert!(!rows.contains("private"));
    }
}
