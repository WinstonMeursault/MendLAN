use super::{Driver, Event, Report, System, capture};
use serde_json::Value;
use std::{io, process::Command, time::Instant};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;

struct Probe<'a> {
    deadline: Instant,
    cancelled: &'a dyn Fn() -> bool,
}
impl Probe<'_> {
    fn read(&self, program: &str, args: &[&str]) -> io::Result<String> {
        let bytes = capture(
            Command::new(program).args(args).env("LC_ALL", "C"),
            self.deadline,
            self.cancelled,
        )?;
        Ok(String::from_utf8_lossy(&bytes).trim().to_string())
    }
}
fn utc(t: OffsetDateTime) -> String {
    t.format(&Rfc3339).unwrap()
}

pub(super) fn collect(
    hours: u16,
    deadline: Instant,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<Report> {
    let end = OffsetDateTime::now_utc();
    let start = end - time::Duration::hours(hours.into());
    let p = Probe {
        deadline,
        cancelled,
    };
    let mut issues = vec![];
    let system = platform::system(&p)?;
    let drivers = platform::drivers(&p).unwrap_or_default();
    if drivers.is_empty() {
        issues.push("drivers_unavailable".into());
    }
    if system.gpu.is_empty() {
        issues.push("gpu_unavailable".into());
    }
    let events = platform::events(&p, start, end, &mut issues).unwrap_or_else(|_| {
        issues.push("events_unavailable".into());
        vec![]
    });
    if cancelled() {
        return Err(io::Error::other("collection cancelled"));
    }
    if Instant::now() >= deadline {
        issues.push("collection_timed_out".into());
    }
    Ok(Report {
        start: utc(start),
        end: utc(end),
        system: Some(system),
        drivers,
        events,
        issues,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_summary() {
        let report = super::super::collect(1).unwrap();
        let system = report.system.unwrap();
        assert!(!system.os.is_empty() && !system.build.is_empty());
        assert!(!system.cpu.is_empty());
        assert!(system.memory_bytes.unwrap_or_default() > 0);
        assert!(report.events.len() <= 100);
    }
}
