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

#[cfg(any(target_os = "linux", test))]
fn linux_default(table: &str, ipv6: bool) -> bool {
    table.lines().any(|line| {
        let fields: Vec<_> = line.split_whitespace().collect();
        let flags = if ipv6 {
            if fields.len() < 10
                || fields[0] != "00000000000000000000000000000000"
                || fields[1] != "00"
            {
                return false;
            }
            fields[8]
        } else {
            if fields.len() < 8 || fields[1] != "00000000" || fields[7] != "00000000" {
                return false;
            }
            fields[3]
        };
        // Require RTF_UP and exclude RTF_REJECT, including the IPv6 unreachable default.
        u32::from_str_radix(flags, 16).is_ok_and(|f| f & 0x201 == 1)
    })
}

fn dns_families(text: &str) -> (bool, bool) {
    let (mut v4, mut v6) = (false, false);
    for line in text.lines() {
        let mut words = line.split_whitespace();
        let value = match words.next() {
            Some("nameserver") => words.next(),
            Some(key) if key.starts_with("nameserver[") && words.next() == Some(":") => {
                words.next()
            }
            _ => continue,
        };
        let Some(ip) = value.and_then(|s| s.split('%').next()?.parse::<std::net::IpAddr>().ok())
        else {
            continue;
        };
        if !ip.is_unspecified() && !ip.is_multicast() {
            v4 |= ip.is_ipv4();
            v6 |= ip.is_ipv6();
        }
    }
    (v4, v6)
}

pub(super) fn network(data: &mut Value, _deadline: Instant, _cancel: &dyn Fn() -> bool) {
    #[cfg(target_os = "linux")]
    let (v4, v6, dns) = (
        std::fs::read_to_string("/proc/net/route").map(|s| linux_default(&s, false)),
        std::fs::read_to_string("/proc/net/ipv6_route").map(|s| linux_default(&s, true)),
        std::fs::read_to_string("/etc/resolv.conf"),
    );
    #[cfg(target_os = "macos")]
    let (v4, v6, dns) = {
        let p = Probe {
            deadline: _deadline,
            cancelled: _cancel,
        };
        let route = |family: &str| {
            p.read("/usr/sbin/netstat", &["-rn", "-f", family])
                .map(|s| {
                    s.lines().any(|line| {
                        let mut fields = line.split_whitespace();
                        fields.next() == Some("default")
                            && fields.nth(1).is_some_and(|flags| {
                                flags.contains('U') && !flags.contains(['R', 'B'])
                            })
                    })
                })
        };
        (
            route("inet"),
            route("inet6"),
            p.read("/usr/sbin/scutil", &["--dns"]),
        )
    };
    let mut issues = vec![];
    // Keep the legacy Unix gateway flag IPv4-only for comparisons with older snapshots.
    match v4 {
        Ok(value) => {
            data["gateway_configured"] = json!(value);
            data["ipv4_gateway_configured"] = json!(value);
        }
        Err(_) => issues.push("gateway_unavailable"),
    }
    match v6 {
        Ok(value) => data["ipv6_gateway_configured"] = json!(value),
        Err(_) => issues.push("ipv6_gateway_unavailable"),
    }
    match dns {
        Ok(s) => {
            let (ipv4, ipv6) = dns_families(&s);
            data["ipv4_dns_configured"] = json!(ipv4);
            data["ipv6_dns_configured"] = json!(ipv6);
            data["dns_configured"] = json!(ipv4 || ipv6);
        }
        Err(_) => issues.push("dns_unavailable"),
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
    fn dns_families_handle_scoped_addresses_and_comments() {
        use super::dns_families;
        assert_eq!(
            dns_families("# nameserver 1.1.1.1\nnameserver bogus\nnameserver ::"),
            (false, false)
        );
        assert_eq!(dns_families("nameserver 127.0.0.53 # stub"), (true, false));
        assert_eq!(dns_families("  nameserver[0] : fe80::1%en0"), (false, true));
        assert_eq!(
            dns_families("nameserver 192.0.2.1\nnameserver 2001:db8::1"),
            (true, true)
        );
    }

    #[test]
    fn default_route_requires_zero_prefix_and_active_flags() {
        use super::linux_default;
        assert!(!linux_default(
            "eth0 00000000 00000000 0001 0 0 0 00000080",
            false
        ));
        assert!(!linux_default(
            "eth0 00000000 00000000 0000 0 0 0 00000000",
            false
        ));
        assert!(linux_default(
            "eth0 00000000 0100000A 0003 0 0 0 00000000",
            false
        ));
        let route = "00000000000000000000000000000000 00 :: 00 :: 0 0 0 00000201 lo";
        assert!(!linux_default(route, true));
        assert!(linux_default(&route.replace("0201", "0001"), true));
        assert!(!linux_default("invalid", true));
    }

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
