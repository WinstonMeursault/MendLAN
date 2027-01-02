use super::*;

pub(super) fn system(p: &Probe) -> io::Result<System> {
    let sysctl = |name| p.read("/usr/sbin/sysctl", &["-n", name]);
    let displays = p
        .read(
            "/usr/sbin/system_profiler",
            &["SPDisplaysDataType", "-json"],
        )
        .unwrap_or_default();
    let data: Value = serde_json::from_str(&displays).unwrap_or_default();
    let gpu = data["SPDisplaysDataType"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| Some(Some(d["sppci_model"].as_str()?.to_string())))
        .collect();
    Ok(System {
        os: format!(
            "macOS {}",
            p.read("/usr/bin/sw_vers", &["-productVersion"])?
        ),
        build: p.read("/usr/bin/sw_vers", &["-buildVersion"])?,
        model: sysctl("hw.model").ok(),
        memory_bytes: sysctl("hw.memsize")?.parse().ok(),
        cpu: vec![Some(sysctl("machdep.cpu.brand_string")?)],
        gpu,
    })
}
pub(super) fn drivers(p: &Probe) -> io::Result<Vec<Driver>> {
    let rows = p.read("/usr/bin/kmutil", &["showloaded", "--list-only"])?;
    Ok(rows
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let name = fields.nth(5)?;
            let version = fields.next()?.strip_prefix('(')?.strip_suffix(')')?;
            Some(Driver {
                name: name.into(),
                version: Some(version.into()),
            })
        })
        .take(513)
        .collect())
}

fn parse(row: &Value) -> Option<Event> {
    let t = row["timestamp"].as_str()?.strip_suffix("+0000")?;
    let message = row["eventMessage"].as_str()?.chars().take(1024).collect();
    Some(Event {
        record: format!("{}:{}", row["machTimestamp"], row["traceID"]),
        time: format!("{}Z", t.replace(' ', "T")),
        source: format!("kernel/{}", row["messageType"].as_str()?),
        id: 0,
        message,
    })
}

fn matching_rows(
    reader: impl io::BufRead,
    from: OffsetDateTime,
    until: OffsetDateTime,
    limit: usize,
) -> io::Result<(Vec<Event>, bool)> {
    use std::collections::VecDeque;
    let mut rows = VecDeque::new();
    let mut outside = false;
    for line in reader.lines() {
        let line = line?;
        let Some(event) = serde_json::from_str(&line).ok().and_then(|row| parse(&row)) else {
            continue;
        };
        let Ok(at) = OffsetDateTime::parse(&event.time, &Rfc3339) else {
            continue;
        };
        if at < from || at >= until {
            outside |= at >= until + time::Duration::seconds(1);
            continue;
        }
        if rows.len() == limit {
            rows.pop_front();
        }
        rows.push_back(event);
    }
    Ok((rows.into(), outside))
}

pub(super) fn events(
    p: &Probe,
    start: OffsetDateTime,
    end: OffsetDateTime,
    issues: &mut Vec<String>,
    limit: usize,
    level: Level,
) -> io::Result<Vec<Event>> {
    // Search newest first so busy machines do not scan days of Unified Log to fill 100 slots.
    let mut until = end;
    let mut result = vec![];
    let mut seconds = 30;
    while until > start && result.len() < limit {
        let from = start.max(until - time::Duration::seconds(seconds));
        let mut cmd = Command::new("/usr/bin/log");
        cmd.env("LC_ALL", "C").arg("show");
        if matches!(level, Level::Info | Level::All) {
            cmd.arg("--info");
        }
        if level == Level::All {
            cmd.arg("--debug");
        }
        let rows = super::super::capture_with(
            cmd.args([
                "--style",
                "ndjson",
                "--timezone",
                "UTC",
                "--no-backtrace",
                "--start",
                &format!("@{}", from.unix_timestamp()),
                "--end",
                &format!(
                    "@{}",
                    until.unix_timestamp() + i64::from(until.nanosecond() != 0)
                ),
                "--predicate",
                if matches!(level, Level::Info | Level::All) {
                    r#"process == "kernel""#
                } else if level == Level::Critical {
                    r#"process == "kernel" AND messageType == fault"#
                } else {
                    r#"process == "kernel" AND (messageType == error OR messageType == fault)"#
                },
            ]),
            p.deadline,
            p.cancelled,
            move |stdout| matching_rows(io::BufReader::new(stdout), from, until, limit),
        );
        let (rows, outside) = match rows {
            Ok(rows) => rows,
            Err(e) if result.is_empty() => return Err(e),
            Err(_) => {
                issues.push("events_partial".into());
                break;
            }
        };
        result.extend(rows.into_iter().rev().take(limit - result.len()));
        // log show can fall back to the retained store for very old ranges.
        if outside {
            issues.push("events_partial".into());
            break;
        }
        until = from;
        seconds *= 4;
    }
    result.reverse();
    Ok(result)
}
#[cfg(test)]
#[test]
fn historical_query_excludes_newer_fallback_rows() {
    let row=br#"{"timestamp":"2026-12-30 02:00:01.000000+0000","messageType":"Error","eventMessage":"private"}"#;
    let start = OffsetDateTime::UNIX_EPOCH;
    let (events, partial) =
        matching_rows(&row[..], start, start + time::Duration::minutes(1), 10).unwrap();
    assert!(events.is_empty() && partial);
}
#[cfg(test)]
#[test]
fn kernel_time_and_message() {
    let event=parse(&serde_json::json!({"timestamp":"2026-12-30 02:00:01.000000+0000","messageType":"Error","eventMessage":"测试"})).unwrap();
    assert_eq!(event.time, "2026-12-30T02:00:01.000000Z");
    assert_eq!(event.message, "测试");
}

pub(super) fn inventory(p: &Probe, data: &mut Value) {
    for (key, name) in [
        ("physical_cores", "hw.physicalcpu"),
        ("logical_processors", "hw.logicalcpu"),
    ] {
        if let Ok(n) = p.read("/usr/sbin/sysctl", &["-n", name])
            && let Ok(count) = n.parse::<u32>()
            && count > 0
        {
            data[key] = json!(count);
        }
    }
}

pub(super) fn system_info(p: &Probe) -> io::Result<Value> {
    let boot = p.read("/usr/sbin/sysctl", &["-n", "kern.boottime"])?;
    let sec = boot
        .split_once("sec = ")
        .and_then(|(_, rest)| rest.split(',').next()?.parse().ok())
        .and_then(|t| OffsetDateTime::from_unix_timestamp(t).ok());
    Ok(
        json!({"version":version(&p.read("/usr/bin/sw_vers",&["-productVersion"])?),
        "build":version(&p.read("/usr/bin/sw_vers",&["-buildVersion"])?),"boot_utc":sec.map(utc)}),
    )
}

pub(super) fn disk(p: &Probe, data: &mut Value) {
    let info = p
        .read("/usr/sbin/diskutil", &["info", "/"])
        .unwrap_or_default();
    let smart = info
        .lines()
        .find_map(|line| line.trim().strip_prefix("SMART Status:"))
        .map(str::trim);
    match smart {
        Some("Verified" | "Failing") => data["smart_status"] = json!(smart),
        _ => data["issues"] = json!(["smart_unavailable"]),
    }
}

fn battery_power(mv: u64, current: &str) -> Option<i64> {
    // ioreg may print a negative current as an unsigned two's-complement value.
    let ma = current
        .parse::<i64>()
        .ok()
        .or_else(|| current.parse::<u64>().ok().map(|n| n as i64))?;
    if !(1..=100000).contains(&mv) || !(-100000..=100000).contains(&ma) {
        return None;
    }
    let mw = mv as i64 * ma / 1000;
    (mw.abs() <= 1_000_000).then_some(mw)
}

#[test]
fn battery_direction_and_units() {
    assert_eq!(battery_power(12000, "18446744073709550616"), Some(-12000));
    assert_eq!(battery_power(12000, "-1000"), Some(-12000));
    assert_eq!(battery_power(12000, "500"), Some(6000));
    assert_eq!(battery_power(0, "500"), None);
}

pub(super) fn battery(p: &Probe) -> io::Result<Value> {
    let rows = p.read(
        "/usr/sbin/ioreg",
        &["-r", "-c", "AppleSmartBattery", "-w", "0"],
    )?;
    if rows
        .lines()
        .filter(|line| line.contains("<class AppleSmartBattery,"))
        .count()
        > 1
    {
        return Ok(json!({"issue":"battery_links_partial"}));
    }
    let number = |key: &str| {
        rows.split(&format!("\"{key}\"")).skip(1).find_map(|s| {
            s.trim_start()
                .strip_prefix('=')?
                .trim_start()
                .split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse::<u64>()
                .ok()
        })
    };
    let field = |key: &str| {
        rows.lines().find_map(|line| {
            let (name, value) = line.split_once(" = ")?;
            name.trim_end()
                .ends_with(&format!("\"{key}\""))
                .then(|| value.trim())
        })
    };
    let voltage = field("Voltage")
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| (1..=100000).contains(v));
    let power = voltage
        .and_then(|mv| battery_power(mv, field("InstantAmperage").or_else(|| field("Amperage"))?));
    let external = match field("ExternalConnected") {
        Some("Yes") => Some(true),
        Some("No") => Some(false),
        _ => None,
    };
    let cycles = number("CycleCount");
    let charge = number("CurrentCapacity").filter(|v| *v <= 100);
    if cycles.is_none() && charge.is_none() {
        return Ok(Value::Null);
    }
    Ok(
        json!({"voltage_mv":voltage,"battery_power_mw":power,"external_power":external,"battery_id":1,"cycles":cycles,"charge_percent":charge,"design_mah":number("DesignCapacity"),"full_mah":number("AppleRawMaxCapacity").or_else(||number("NominalChargeCapacity"))}),
    )
}

fn memory_bytes(s: &str) -> Option<u64> {
    let (num, unit) = s.split_at_checked(s.len().checked_sub(1)?)?;
    let shift = match unit {
        "K" => 10,
        "M" => 20,
        "G" => 30,
        "T" => 40,
        _ => return None,
    };
    num.parse::<u64>().ok()?.checked_mul(1 << shift)
}

pub(super) fn performance(p: &Probe) -> io::Result<Value> {
    let rows = p.read("/usr/bin/top", &["-l", "2", "-s", "1", "-n", "0"])?;
    let last = |k: &str| rows.lines().rev().find_map(|l| l.strip_prefix(k));
    let cpu = last("CPU usage:")
        .and_then(|l| {
            l.split_whitespace()
                .rev()
                .nth(1)?
                .trim_end_matches('%')
                .parse::<f64>()
                .ok()
        })
        .map(|idle| 100. - idle);
    let used = last("PhysMem:").and_then(|l| memory_bytes(l.split_whitespace().next()?));
    let io = p
        .read("/usr/sbin/iostat", &["-d", "-c", "2", "-w", "1"])
        .unwrap_or_default();
    let rate = io
        .lines()
        .next_back()
        .and_then(|l| l.split_whitespace().nth(2)?.parse::<f64>().ok());
    Ok(json!({"cpu_percent":cpu,"used_memory_bytes_approx":used,"first_disk_mb_per_second":rate}))
}
