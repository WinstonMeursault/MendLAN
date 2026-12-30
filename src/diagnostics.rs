use serde::{Deserialize, Serialize};
use std::io;

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Report {
    start: String,
    end: String,
    system: Option<System>,
    drivers: Vec<Driver>,
    events: Vec<Event>,
    issues: Vec<String>,
}
#[derive(Serialize, Deserialize, Debug)]
struct System {
    os: String,
    build: String,
    model: Option<String>,
    memory_bytes: Option<u64>,
    cpu: Vec<Option<String>>,
    gpu: Vec<Option<String>>,
}
#[derive(Serialize, Deserialize, Debug)]
struct Driver {
    name: String,
    version: Option<String>,
}
#[derive(Serialize, Deserialize, Debug)]
struct Event {
    time: String,
    source: String,
    id: u32,
    message: String,
}

impl Report {
    pub fn json(&self) -> serde_json::Value {
        let marker = self.events.iter().rev().find(|e| {
            matches!(
                (e.id, e.source.as_str()),
                (41, "Microsoft-Windows-Kernel-Power") | (6008, "EventLog")
            )
        });
        let mut value = serde_json::to_value(self).unwrap();
        value["restart_evidence"] = match marker {
            Some(e) => serde_json::json!({"recorded_at":e.time,"source":e.source,"id":e.id}),
            None => serde_json::json!("insufficient_evidence"),
        };
        value
    }
}
pub fn collect(hours: u16) -> io::Result<Report> {
    if !(1..=720).contains(&hours) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "hours must be 1..720",
        ));
    }
    if !cfg!(windows) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "collection requires Windows",
        ));
    }
    let output =
        std::process::Command::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                include_str!("collect.ps1"),
            ])
            .env("MENDLAN_HOURS", hours.to_string())
            .output()?;
    if !output.status.success() {
        return Err(io::Error::other("Windows diagnostics failed"));
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limits() {
        for hours in [0, 721] {
            assert_eq!(
                collect(hours).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
    }
    #[test]
    fn evidence() {
        let mut report: Report = serde_json::from_str(
            r#"{"start":"s","end":"e","drivers":[],"events":[],"issues":["events_access_denied"]}"#,
        )
        .unwrap();
        assert_eq!(report.json()["restart_evidence"], "insufficient_evidence");
        assert_eq!(report.json()["issues"][0], "events_access_denied");
        report.events.push(Event {
            time: "t".into(),
            source: "EventLog".into(),
            id: 6008,
            message: "异常重启".into(),
        });
        assert_eq!(report.json()["restart_evidence"]["id"], 6008);
        assert_eq!(report.json()["events"][0]["message"], "异常重启");
    }
    #[cfg(windows)]
    #[test]
    fn real_collection() {
        let report = collect(1).unwrap();
        assert!(
            report.system.is_some() && report.start < report.end,
            "{:?}",
            report.issues
        );
        assert!(!report.drivers.is_empty());
        assert!(report.issues.is_empty(), "{:?}", report.issues);
    }
}
