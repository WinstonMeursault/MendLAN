pub mod advice;
mod hardware;
pub mod inspect;
pub mod logs;
pub mod monitor;
pub mod report;
#[cfg(unix)]
mod unix;

use serde::{Deserialize, Serialize};
use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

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
    #[cfg(unix)]
    #[serde(skip)]
    record: String,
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
        value["coverage"] = self.coverage();
        value["restart_evidence"] = match marker {
            Some(e) => serde_json::json!({"recorded_at":e.time,"source":e.source,"id":e.id}),
            None => serde_json::json!("insufficient_evidence"),
        };
        value
    }
}
pub fn collect(hours: u16) -> io::Result<Report> {
    collect_until(hours, || false)
}

pub fn collect_until(hours: u16, cancelled: impl Fn() -> bool) -> io::Result<Report> {
    if !(1..=720).contains(&hours) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "hours must be 1..720",
        ));
    }
    if cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "collection cancelled",
        ));
    }
    let deadline = Instant::now() + Duration::from_secs(75);
    #[cfg(unix)]
    {
        unix::collect(hours, deadline, &cancelled)
    }
    #[cfg(windows)]
    {
        windows(hours, deadline, &cancelled)
    }
}

#[cfg(windows)]
fn windows(hours: u16, deadline: Instant, cancelled: &dyn Fn() -> bool) -> io::Result<Report> {
    let mut command = crate::privilege::powershell()?;
    command
        .arg(include_str!("collect.ps1"))
        .env("MENDLAN_HOURS", hours.to_string());
    Ok(serde_json::from_slice(&capture(
        &mut command,
        deadline,
        cancelled,
    )?)?)
}

fn capture(
    command: &mut Command,
    deadline: Instant,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<Vec<u8>> {
    capture_with(command, deadline, cancelled, |stdout| {
        let mut bytes = Vec::new();
        stdout.take(4 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        Ok(bytes)
    })
}

fn capture_with<T: Send + 'static>(
    command: &mut Command,
    deadline: Instant,
    cancelled: &dyn Fn() -> bool,
    read: impl FnOnce(std::process::ChildStdout) -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    let check = || {
        if cancelled() {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "collection cancelled",
            ))
        } else if Instant::now() >= deadline {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "collection timed out",
            ))
        } else {
            Ok(())
        }
    };
    check()?;
    let mut child = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || read(stdout));

    let status = loop {
        if let Err(error) = check() {
            let _ = child.kill();
            child.wait()?;
            return Err(error);
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let bytes = reader
        .join()
        .map_err(|_| io::Error::other("collector pipe failed"))??;
    if !status.success() {
        return Err(io::Error::other("diagnostics failed or exceeded limit"));
    }
    Ok(bytes)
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
            #[cfg(unix)]
            record: String::new(),
            time: "t".into(),
            source: "EventLog".into(),
            id: 6008,
            message: "异常重启".into(),
        });
        assert_eq!(report.json()["restart_evidence"]["id"], 6008);
        assert_eq!(report.json()["events"][0]["message"], "异常重启");
    }
    #[test]
    fn one_shot_interrupt_is_not_a_timeout() {
        let signal = std::cell::Cell::new(true);
        let mut cmd = Command::new("invalid-collector");
        let err = capture(&mut cmd, Instant::now() + Duration::from_secs(5), &|| {
            signal.replace(false)
        })
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        let err = capture(&mut cmd, Instant::now(), &|| false).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    }
    #[test]
    fn revoked_collection_returns_no_report() {
        let error = collect_until(1, || true).unwrap_err();
        assert!(error.to_string().contains("cancelled"));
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
        assert!(
            report
                .issues
                .iter()
                .all(|s| s.ends_with("_limit") || s == "message_unavailable"),
            "{:?}",
            report.issues
        );
    }
}
