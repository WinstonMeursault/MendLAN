use super::logs::Level;
use super::{Driver, Event, Report, System, capture};
use serde_json::Value;
use std::{io, process::Command, time::Instant};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "linux")]
pub(super) use linux::sensors;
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

pub(super) fn kernel(
    start: OffsetDateTime,
    end: OffsetDateTime,
    level: Level,
    deadline: Instant,
    cancelled: &dyn Fn() -> bool,
    issues: &mut Vec<String>,
) -> io::Result<Vec<Event>> {
    let probe = Probe {
        deadline,
        cancelled,
    };
    platform::events(&probe, start, end, issues, 501, level)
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
    let mut drivers = platform::drivers(&p).unwrap_or_default();
    if drivers.len() > 512 {
        drivers.truncate(512);
        issues.push("drivers_limit".into());
    }
    if drivers.is_empty() {
        issues.push("drivers_unavailable".into());
    }
    if system.gpu.is_empty() {
        issues.push("gpu_unavailable".into());
    }
    let mut events = platform::events(&p, start, end, &mut issues, 101, Level::Warning)
        .unwrap_or_else(|_| {
            issues.push("events_unavailable".into());
            vec![]
        });
    if events.len() > 100 {
        events.remove(0);
        issues.push("events_limit".into());
    }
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

use super::{
    hardware::{Hardware, version},
    inspect::Topic,
};
use serde_json::json;

pub(super) fn network(data: &mut Value, _deadline: Instant, _cancel: &dyn Fn() -> bool) {
    #[cfg(target_os = "linux")]
    let (gateway, dns) = (
        std::fs::read_to_string("/proc/net/route").map(|s| {
            s.lines()
                .any(|line| line.split_whitespace().nth(1) == Some("00000000"))
        }),
        std::fs::read_to_string("/etc/resolv.conf").map(|s| {
            s.lines()
                .any(|line| line.split_whitespace().next() == Some("nameserver"))
        }),
    );
    #[cfg(target_os = "macos")]
    let (gateway, dns) = {
        let p = Probe {
            deadline: _deadline,
            cancelled: _cancel,
        };
        (
            p.read("/usr/sbin/netstat", &["-rn", "-f", "inet"])
                .map(|s| {
                    s.lines()
                        .any(|line| line.split_whitespace().next() == Some("default"))
                }),
            p.read("/usr/sbin/scutil", &["--dns"]).map(|s| {
                s.lines()
                    .any(|line| line.trim_start().starts_with("nameserver["))
            }),
        )
    };
    let mut issues = vec![];
    for (name, flag) in [("gateway", gateway), ("dns", dns)] {
        match flag {
            Ok(value) => data[format!("{name}_configured")] = json!(value),
            Err(_) => issues.push(format!("{name}_unavailable")),
        }
    }
    data["issues"] = json!(issues);
}

pub(super) fn inspect(
    topic: Topic,
    deadline: Instant,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<Value> {
    let p = Probe {
        deadline,
        cancelled,
    };
    Ok(match topic {
        Topic::Hardware => {
            let system = platform::system(&p)?;
            let mut data = json!(Hardware::new(Some(&system), &[]));
            data.as_object_mut().unwrap().remove("drivers");
            platform::inventory(&p, &mut data);
            data
        }
        Topic::Drivers => {
            let mut drivers = platform::drivers(&p)?;
            drivers.truncate(512);
            let mut versions = Vec::new();
            for d in &drivers {
                let Some(v) = d.version.as_deref().and_then(version) else {
                    continue;
                };
                let name = d.name.as_str();
                if name.len() <= 80
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                {
                    versions.push(json!({"module":name,"version":v}));
                }
            }
            let count = versions.len();
            versions.truncate(48);
            json!({"loaded_count":drivers.len(),"versioned_count":count,"drivers":versions,"issues":["device_problem_codes_unsupported"]})
        }
        Topic::Disk => {
            let df = p.read("/bin/df", &["-kP", "/"])?;
            let line = df.lines().next_back().ok_or(io::ErrorKind::InvalidData)?;
            let fields: Vec<_> = line.split_whitespace().rev().collect();
            let bytes = |i: usize| {
                fields
                    .get(i)
                    .and_then(|v| v.parse::<u64>().ok())
                    .and_then(|n| n.checked_mul(1024))
                    .ok_or(io::ErrorKind::InvalidData)
            };
            let mut data = json!({"system_volume_bytes":bytes(4)?,"free_bytes":bytes(2)?});
            platform::disk(&p, &mut data);
            data
        }
        Topic::Crash => {
            #[cfg(target_os = "macos")]
            let (folder, ext) = ("/Library/Logs/DiagnosticReports", "panic");
            #[cfg(target_os = "linux")]
            let (folder, ext) = ("/var/crash", "crash");
            let mut count = 0;
            let mut times = Vec::new();
            let mut missing = false;
            let entries = match std::fs::read_dir(folder) {
                Ok(entries) => entries,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    return Ok(json!({"issue":"directory_unavailable"}));
                }
                Err(e) => return Err(e),
            };
            for entry in entries {
                if cancelled() || Instant::now() >= deadline {
                    break;
                }
                let entry = entry?;
                if entry.path().extension() != Some(ext.as_ref()) || !entry.file_type()?.is_file() {
                    continue;
                }
                count += 1;
                if let Ok(t) = entry.metadata().and_then(|m| m.modified()) {
                    times.push(t);
                    times.sort_unstable_by(|a, b| b.cmp(a));
                    times.truncate(16);
                } else {
                    missing = true;
                }
            }
            let mut issues = Vec::new();
            if missing {
                issues.push("dump_metadata_unavailable");
            }
            if count > 16 {
                issues.push("crash_files_limit");
            }
            let files: Vec<_> = times
                .into_iter()
                .map(|t| json!({"file_type":ext,"time_utc":utc(t.into())}))
                .collect();
            json!({"file_type":ext,"count":count,"latest_modified_utc":files.first().map(|f|&f["time_utc"]),
                   "crash_files":files,"issues":issues})
        }
        Topic::System => platform::system_info(&p)?,
        Topic::Battery => platform::battery(&p)?,
        Topic::Performance => platform::performance(&p)?,
        Topic::Network => unreachable!(),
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
