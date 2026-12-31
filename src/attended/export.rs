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
        "logs" => {
            result["query"]["messages"] == false
                && result["events"]
                    .as_array()
                    .is_some_and(|rows| rows.iter().all(|r| r.get("message").is_none()))
        }
        "diagnose" => result["findings"].is_array() && result.get("events").is_none(),
        other => Topic::from_str(other, false).is_ok() && result["topic"] == other,
    };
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
